//! RGB matching for the captured colour zone.
//!
//! The Python reference uses strict per-channel inequalities:
//! (pixel > target - tolerance) AND (pixel < target + tolerance) for R, G, B.
//! A pixel exactly at the tolerance edge is OUT. Any matching pixel in the
//! zone fires; the ratio is informational and never a threshold.

use serde_json::Value;

use crate::config::Config;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Detector {
    pub color: [i32; 3],
    pub tol: i32,
    pub prev_present: bool,
}

impl Default for Detector {
    fn default() -> Self {
        Self {
            color: [250, 100, 250],
            tol: 60,
            prev_present: false,
        }
    }
}

impl Detector {
    pub fn new(color: [i32; 3], tolerance: i64) -> Self {
        Self {
            color,
            tol: tolerance as i32,
            prev_present: false,
        }
    }

    pub fn from_config(cfg: &Config) -> Self {
        let color = cfg
            .get("color")
            .and_then(|v| v.as_array())
            .map(|arr| {
                let mut out = [250, 100, 250];
                for (i, slot) in out.iter_mut().enumerate() {
                    if let Some(n) = arr.get(i).and_then(Value::as_f64) {
                        if n.is_finite() {
                            *slot = n as i32;
                        }
                    }
                }
                out
            })
            .unwrap_or([250, 100, 250]);
        let tol = cfg
            .get("color_tolerance")
            .and_then(Value::as_f64)
            .unwrap_or(60.0) as i32;
        Self {
            color,
            tol,
            prev_present: false,
        }
    }

    /// Count matching pixels in a contiguous BGRA frame (4 bytes per pixel).
    pub fn matching_pixels(&self, frame: &[u8]) -> usize {
        let tol = self.tol.max(1);
        let [r, g, b] = self.color;
        let mut matched = 0usize;
        for px in frame.chunks_exact(4) {
            let cr = px[2] as i32;
            let cg = px[1] as i32;
            let cb = px[0] as i32;
            if cr > r - tol
                && cr < r + tol
                && cg > g - tol
                && cg < g + tol
                && cb > b - tol
                && cb < b + tol
            {
                matched += 1;
            }
        }
        matched
    }

    /// The capture loop and Lab use one pass over the same BGRA buffer.
    pub(crate) fn count_and_ratio(&self, frame: &[u8]) -> (usize, f64) {
        let matched = self.matching_pixels(frame);
        let total = (frame.len() / 4).max(1);
        (matched, matched as f64 / total as f64)
    }

    /// (present, ratio) — present means ANY pixel in the zone matched.
    pub fn ratio_present(&self, frame: &[u8]) -> (bool, f64) {
        let (matched, ratio) = self.count_and_ratio(frame);
        (matched > 0, ratio)
    }

    /// Rising-edge latch used by the legacy PC-side edge trigger.
    pub fn edge_fire(&mut self, present: bool) -> bool {
        let fire = present && !self.prev_present;
        self.prev_present = present;
        fire
    }

    pub fn reset_edge(&mut self) {
        self.prev_present = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(rgb: (u8, u8, u8), size: usize) -> Vec<u8> {
        let px = [rgb.2, rgb.1, rgb.0, 255];
        let mut out = Vec::with_capacity(size * size * 4);
        for _ in 0..size * size {
            out.extend_from_slice(&px);
        }
        out
    }

    fn at(rgb: (u8, u8, u8), row: usize, col: usize, size: usize) -> Vec<u8> {
        let mut frame = solid((0, 0, 0), size);
        let i = (row * size + col) * 4;
        frame[i] = rgb.2;
        frame[i + 1] = rgb.1;
        frame[i + 2] = rgb.0;
        frame[i + 3] = 255;
        frame
    }

    #[test]
    fn bgra_and_strict_tolerance() {
        let det = Detector::new([250, 100, 250], 70);
        assert!(det.ratio_present(&solid((250, 100, 250), 10)).0);
        assert!(det.ratio_present(&at((250, 100, 250), 5, 5, 10)).0);
        assert!(det.ratio_present(&at((250, 100, 250), 0, 0, 10)).0);
        assert!(det.ratio_present(&at((250, 100, 250), 9, 9, 10)).0);
        assert!(!det.ratio_present(&solid((0, 0, 0), 10)).0);
        let (present, ratio) = det.ratio_present(&at((250, 100, 250), 5, 5, 10));
        assert!(present);
        assert!((ratio - 0.01).abs() < 1e-12);
        assert!(
            det.ratio_present(&solid((250 - 69, 100 - 69, 250 - 69), 10))
                .0
        );
        assert!(
            !det.ratio_present(&solid((250 - 70, 100 - 70, 250 - 70), 10))
                .0
        );
        assert!(!det.ratio_present(&solid((250, 171, 250), 10)).0);
        // tolerance 0 is clamped to 1, so the exact colour still matches.
        assert!(
            Detector::new([250, 100, 250], 0)
                .ratio_present(&solid((250, 100, 250), 1))
                .0
        );
        assert!(
            Detector::new([250, 100, 250], 0)
                .ratio_present(&at((250, 100, 250), 0, 0, 1))
                .0
        );
    }

    #[test]
    fn one_pixel_and_empty_frames() {
        let det = Detector::new([250, 100, 250], 60);
        assert!(det.ratio_present(&[250, 100, 250, 255]).0);
        let (present, ratio) = det.ratio_present(&[]);
        assert!(!present);
        assert_eq!(ratio, 0.0);
    }

    #[test]
    fn edge_trigger() {
        let mut det = Detector::new([250, 100, 250], 60);
        assert!(det.edge_fire(true));
        assert!(!det.edge_fire(true));
        assert!(!det.edge_fire(false));
        assert!(det.edge_fire(true));
        det.reset_edge();
        assert!(det.edge_fire(true));
        assert!(!det.edge_fire(true));
    }
}
