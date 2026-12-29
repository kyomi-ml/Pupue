//! Native silver backdrop. Distort its sampling coordinates along the inward
//! normal of each rounded edge. Only the bounded background needs resampling.
use crate::scene::{Optics, Rect};

#[derive(PartialEq)]
pub struct SurfaceKey {
    pub w: f32,
    pub h: f32,
    pub optics: Optics,
}
#[derive(Default)]
pub struct Base {
    size: (f32, f32),
    pixels: Vec<u8>,
}
fn gray(v: f32) -> [u8; 4] {
    let l = v.clamp(0., 252.) as u8;
    [l + 1, l, l, 255]
}
impl SurfaceKey {
    pub fn raster(&self, cache: &mut Base) -> (u32, u32, Vec<u8>) {
        let ratio = (844. / self.w).min(1.).min(690. / self.h);
        let w = (self.w * ratio).ceil() as u32;
        let h = (self.h * ratio).ceil() as u32;
        let stride = w as usize * 4;
        // The procedural surface does not depend on the selected page or
        // scroll. Keep a single base texture bounded to the current view.
        if cache.size != (self.w, self.h) {
            cache.pixels.resize(stride * h as usize, 0);
            for (y, line) in cache.pixels.chunks_exact_mut(stride).enumerate() {
                let v = (y as f32 + 0.5) / ratio / self.h;
                for (x, pixel) in line.chunks_exact_mut(4).enumerate() {
                    let u = (x as f32 + 0.5) / ratio / self.w;
                    pixel.copy_from_slice(&gray(backdrop(u, v)));
                }
            }
            cache.size = (self.w, self.h);
        }
        let mut pixels = cache.pixels.clone();
        let mut spans = Vec::with_capacity(self.optics.panes.len() * 2);
        // Only the rounded 12-DIP bevel can refract. Merge overlapping spans
        // so each affected pixel uses exactly the same ordered set of panes.
        for (y, line) in pixels.chunks_exact_mut(stride).enumerate() {
            let fy = (y as f32 + 0.5) / ratio;
            spans.clear();
            let mut add = |a: f32, b: f32| {
                let lo = ((a * ratio).floor() as usize).min(w as usize);
                let hi = ((b * ratio).ceil() as usize).min(w as usize);
                if lo < hi {
                    spans.push((lo, hi));
                }
            };
            for &(r, rad) in &self.optics.panes {
                if fy < r.y || fy > r.bottom() {
                    continue;
                }
                let band = rad.max(12.);
                if fy <= r.y + band || fy >= r.bottom() - band {
                    add(r.x, r.right());
                } else {
                    add(r.x, r.x + 12.);
                    add(r.right() - 12., r.right());
                }
            }
            spans.sort_unstable();
            let mut last = 0;
            for &(from, to) in &spans {
                for x in from.max(last)..to {
                    let fx = (x as f32 + 0.5) / ratio;
                    let (mut u, mut v, mut shine) = (fx, fy, 0.);
                    for &(r, rad) in &self.optics.panes {
                        if fy < r.y || fy > r.bottom() || fx < r.x || fx > r.right() {
                            continue;
                        }
                        let Some((dx, dy, d)) = normal(r, rad, fx, fy) else {
                            continue;
                        };
                        let t = (1. - d / 12.).clamp(0., 1.);
                        let shift = 13. * t * t * (1.4 - t * 0.4);
                        u += dx * shift;
                        v += dy * shift;
                        shine += t * t * (9. + (dy + 0.42 * dx) * 7.)
                            + ((1.7 - d).max(0.) * 14.) * (0.65 + 0.35 * dy);
                    }
                    if shine != 0. {
                        line[x * 4..x * 4 + 4]
                            .copy_from_slice(&gray(backdrop(u / self.w, v / self.h) + shine));
                    }
                }
                last = last.max(to);
            }
        }
        (w, h, pixels)
    }
}
fn normal(r: Rect, rad: f32, x: f32, y: f32) -> Option<(f32, f32, f32)> {
    let rad = rad.min(r.h * 0.5).min(r.w * 0.5);
    let (px, py) = (r.cx() - x, r.cy() - y);
    let qx = px.abs() - (r.w * 0.5 - rad);
    let qy = py.abs() - (r.h * 0.5 - rad);
    let q = qx.max(qy);
    if q < rad - 12. && qx.min(qy) < 0. {
        return None;
    }
    let (dx, dy, d) = if qx > 0. && qy > 0. {
        let len = (qx * qx + qy * qy).sqrt();
        (px.signum() * qx / len, py.signum() * qy / len, rad - len)
    } else if qx > qy {
        (px.signum(), 0., rad - qx)
    } else {
        (0., py.signum(), rad - qy)
    };
    (0. ..=12.).contains(&d).then_some((dx, dy, d))
}
fn bell(x: f32) -> f32 {
    let x2 = 1. + x * x * 0.2;
    let d = x2 * x2;
    1. / (d * d * x2)
}
fn backdrop(x: f32, y: f32) -> f32 {
    let curve = 0.41 - 0.18 * (x * std::f32::consts::TAU + 0.32).sin() - 0.12 * x;
    let a = (x - 0.19) * 3.9;
    let b = (y - 0.09 + 0.14 * x) * 4.4;
    let c = (x - 0.81) * 4.;
    let d = (y - 0.95 - 0.12 * x) * 4.8;
    let sweep = y - curve;
    let fold = (y - 0.85 + 1.65 * x - 1.42 * x * x).abs();
    3. + 121. * bell(a) * bell(b)
        + 121. * bell(c) * bell(d)
        + bell(sweep * 18.) * 21.
        + bell(sweep * 85.) * 29.
        + bell((sweep + 0.033) * 32.) * 13.
        + bell(fold * 22.) * 28. * bell((x - 0.43) * 2.6)
}

/// A broad caustic that follows the tab lens and fades at rest. The texture
/// never changes when the lens moves, so motion does not re-rasterize glass.
pub fn reflection() -> Vec<u8> {
    let mut rgba = vec![0; 384 * 192 * 4];
    for (i, pixel) in rgba.chunks_exact_mut(4).enumerate() {
        let x = (i % 384) as f32 / 192. - 1.;
        let y = (i / 384) as f32 / 192.;
        let v = y - 0.42 - 0.22 * (x * 3.1 + 0.45).sin();
        let light =
            (12. * bell(v * 22.) + 18. * bell(v * 5.)) * (1. - x * x).powi(3) * (1. - y * y);
        pixel.fill(light.round() as u8);
    }
    rgba
}

/// Small, self-contained viewfinder mark for the empty capture stage.
pub fn symbol() -> Vec<u8> {
    let mut data = vec![0; 256 * 192 * 4];
    for (i, p) in data.chunks_exact_mut(4).enumerate() {
        let x = (i % 256) as f32 - 127.5;
        let y = (i / 256) as f32 - 95.5;
        let mut z = 0.;
        let mut alpha = 0.;
        for (a, tx, ty, light) in [
            (-0.25f32, -25., -9., 1.),
            (0.23, 23., -2., 0.9),
            (0., 0., 6., 0.66),
        ] {
            let u = (x - tx) * a.cos() + (y - ty) * a.sin();
            let v = (y - ty) * a.cos() - (x - tx) * a.sin();
            let (qx, qy) = (u.abs() - 38., v.abs() - 25.);
            let depth = 36. - (qx.max(0.).hypot(qy.max(0.)) + qx.max(qy).min(0.));
            if depth > -1. {
                let shine = 0.56 - 0.31 * (u / 82. + v / 66.) + 0.29 * bell((u + v + 90.) * 0.025);
                let mat = if a == 0. {
                    35. + 122. * bell((u - 72.) * 0.016) * bell((v - 66.) * 0.022)
                        + 92. * bell((v + 70.) * 0.035)
                        + 56. * bell((u + 93.) * 0.025)
                } else {
                    212. * shine * light
                };
                let brightness =
                    (mat + 76. * bell(depth * 0.5) + 33. * bell(depth * 0.18)).min(255.);
                let coverage = (depth + 1.).clamp(0., 1.);
                z = z * (1. - coverage) + brightness * coverage;
                alpha = alpha + (1. - alpha) * coverage;
            }
        }
        if x.hypot(y - 6.) <= 26. {
            z = 250.;
            alpha = 1.;
        }
        p.copy_from_slice(&[z as u8, z as u8, z as u8, (alpha * 255.) as u8]);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::rect;
    #[test]
    fn refraction_matches_round_mask() {
        let r = rect(10., 10., 140., 60.);
        assert_eq!(normal(r, 24., 10., 10.), None);
        assert_eq!(normal(r, 24., 80., 40.), None);
        assert_eq!(normal(r, 24., 80., 11.), Some((0., 1., 1.)));
        assert_eq!(normal(r, 24., 149., 40.), Some((-1., 0., 1.)));
    }
}
