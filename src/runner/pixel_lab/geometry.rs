use super::super::Detector;
use super::trial::Stage;
use windows_sys::Win32::Foundation::{POINT, RECT};

pub(super) type Area = (i32, i32, i32, i32);

#[derive(Clone, Copy, Debug)]
pub(super) struct Layout {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub zone: Area,
    pub ink: u32,
    pub background: u32,
    scale: f64,
}

impl Layout {
    pub fn new(
        display: Area,
        zone: Area,
        dpi: u32,
        detector: &Detector,
    ) -> Result<Self, &'static str> {
        let (mx, my, mw, mh) = display;
        let (x, y, w, h) = zone;
        if mw < 560 || mh < 425 || w < 1 || h < 1 {
            return Err("geometry");
        }
        let scale = (f64::from(dpi.max(96)) / 96.0)
            .min(f64::from(mw - 32) / 660.0)
            .min(f64::from(mh - 32) / 488.0);
        let width = (330.0 * scale).round() as i32 * 2;
        let height = (244.0 * scale).round() as i32 * 2;
        let left = (x + w / 2 - width / 2).clamp(mx, mx + mw - width);
        let top = (y + h / 2 - height / 2).clamp(my, my + mh - height);
        let [r, g, b] = detector.color.map(|channel| channel.clamp(0, 255) as u32);
        let background = [17u8, 0, 255]
            .into_iter()
            .find(|&v| detector.matching_pixels(&[v, v, v, 255]) == 0)
            .ok_or("contrast")?;
        let layout = Self {
            x: left,
            y: top,
            w: width,
            h: height,
            zone,
            ink: r | (g << 8) | (b << 16),
            background: u32::from(background) * 0x10101,
            scale,
        };
        let margin = layout.px(26);
        if x - left < margin
            || x - left + w + 1 > width - margin
            || y - top < height / 2 - layout.px(61)
            || y - top + h > height / 2 + layout.px(61)
        {
            return Err("geometry");
        }
        Ok(layout)
    }

    pub fn px(&self, n: i32) -> i32 {
        (f64::from(n) * self.scale).round() as i32
    }

    pub fn pad(&self) -> RECT {
        RECT {
            left: self.px(62),
            top: self.px(343),
            right: self.w - self.px(62),
            bottom: self.px(418),
        }
    }

    pub fn contains_pad(&self, point: POINT) -> bool {
        let r = self.pad();
        (r.left..r.right).contains(&point.x) && (r.top..r.bottom).contains(&point.y)
    }

    pub fn point(&self, stage: Stage) -> Option<(i32, i32)> {
        let (x, y, w, h) = self.zone;
        // The right edge is exclusive. No DIP rounding on the actual stimulus.
        let dx = if stage.center() {
            w / 2
        } else if stage == Stage::Phase(1) {
            w
        } else {
            return None;
        };
        Some((x - self.x + dx, y - self.y + h / 2))
    }

    pub fn center_matches(&self, pixels: &[u8]) -> bool {
        let (_, _, w, h) = self.zone;
        let pos = (((h / 2) * w + w / 2) as usize) * 4;
        pixels
            .get(pos..pos + 3)
            .is_some_and(|p| u32::from_le_bytes([p[2], p[1], p[0], 0]) == self.ink)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_target_in_physical_pixels_on_offset_and_scaled_screens() {
        for dpi in [96, 120, 144, 192] {
            for (w, h) in [(1, 1), (4, 6), (5, 8), (20, 21)] {
                let target = (-930, 614, w, h);
                let layout = Layout::new(
                    (-1920, 70, 1920, 1200),
                    target,
                    dpi,
                    &Detector::new([244, 73, 230], 30),
                )
                .unwrap();
                for phase in [2, 4] {
                    let (x, y) = layout.point(Stage::Phase(phase)).unwrap();
                    assert_eq!((x + layout.x, y + layout.y), (-930 + w / 2, 614 + h / 2));
                }
                let (x, _) = layout.point(Stage::Phase(1)).unwrap();
                assert_eq!(x + layout.x, -930 + w);
                assert!(layout.point(Stage::Ready).is_none());
                let mut pixels = vec![0; (w * h * 4) as usize];
                let idx = ((h / 2 * w + w / 2) * 4) as usize;
                assert!(!layout.center_matches(&pixels));
                pixels[idx..idx + 3].copy_from_slice(&[230, 73, 244]);
                assert!(layout.center_matches(&pixels));
            }
        }
    }
    #[test]
    fn invalid_geometry_or_unavoidable_matches_block_the_test() {
        let screen = (0, 0, 1920, 1080);
        for zone in [(959, 0, 5, 8), (1, 538, 5, 8), (0, 0, 1920, 1080)] {
            assert_eq!(
                Layout::new(screen, zone, 96, &Detector::default()).unwrap_err(),
                "geometry"
            );
        }
        let zone = (958, 536, 5, 8);
        assert_eq!(
            Layout::new(screen, zone, 96, &Detector::new([127; 3], 255)).unwrap_err(),
            "contrast"
        );
        let dark = Layout::new(screen, zone, 96, &Detector::new([0; 3], 70)).unwrap();
        assert_eq!(dark.background, 0xffffff);
    }
}
