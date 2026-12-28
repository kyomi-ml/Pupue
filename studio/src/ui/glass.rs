//! Precompute a static silver backdrop and refract its contours through
//! the rounded meter. No desktop sampling, continuous blur or idle animation.
use super::canvas::Area;
pub const METER: Area = Area(18., 48., 404., 126.);

fn silver(x: f32, y: f32) -> f32 {
    let t = x - 321. + 0.34 * (y - 129.) - 0.0026 * (y - 105.).powi(2);
    let at = |c: f32, width: f32| 1. / (1. + ((t - c) / width).powi(2));
    let band = (at(5., 40.) * 23.
        + at(21., 15.) * 66.
        + at(25., 2.8) * 90.
        + at(-19., 6.) * 25.
        + at(74., 26.) * 36.)
        * (1. - ((y - 102.) / 200.).powi(2)).max(0.);
    let wave = (t * 0.52).cos() * at(-19., 45.) * 5.;
    17. + (138. - y).max(0.) * 0.045 + (band + wave) * ((x - 177.) / 132.).clamp(0., 1.)
}

fn sample(x: f32, y: f32, scale: f32, glass: bool) -> f32 {
    let Area(l, t, w, h) = METER;
    let r = 19.;
    let dx = x - (l + w * 0.5);
    let dy = y - (t + h * 0.5);
    let qx = dx.abs() - w * 0.5 + r;
    let qy = dy.abs() - h * 0.5 + r;
    let rad = (qx.max(0.).powi(2) + qy.max(0.).powi(2)).sqrt();
    let depth = r - rad - qx.max(qy).min(0.);
    if depth < -1. || !glass {
        return if depth >= 0. {
            37.
        } else if y < 190. && glass {
            17. + (silver(x, y) - 17.) * 0.16 * ((190. - y) / 18.).clamp(0., 1.)
        } else {
            17.
        };
    }
    let nx = dx.signum() * qx.max(0.) / rad.max(0.001);
    let ny = dy.signum() * qy.max(0.) / rad.max(0.001);
    let bevel = (1. - depth / 11.).clamp(0., 1.);
    let delta = bevel * bevel * 14.;
    let lens = silver(x - nx * delta, y - ny * delta);
    let edge = (1. - (depth * scale - 0.5).abs() / 1.1).max(0.);
    let strength = (0.5 - ny * 0.38 - nx * 0.1).clamp(0., 1.);
    let reflection = edge * (26. + strength * 67.) + bevel.powi(3) * strength * 18.;
    let glass = lens * 0.96 + 13. + (t + h - y) * 0.058 + reflection;
    glass * (depth * scale + 0.5).clamp(0., 1.) + 17. * (0.5 - depth * scale).clamp(0., 1.)
}

pub fn raster(width: i32, height: i32, scale: f32, glass: bool) -> Vec<u32> {
    let mut image = vec![0xff121214; (width * height) as usize];
    for y in 0..height.min((190. * scale).ceil() as i32) {
        for x in 0..width {
            let value = sample(
                (x as f32 + 0.5) / scale,
                (y as f32 + 0.5) / scale,
                scale,
                glass,
            );
            let k = value.round().clamp(0., 250.) as u32;
            image[(y * width + x) as usize] = 0xff000000 | (k + 1) << 16 | (k + 1) << 8 | (k + 3);
        }
    }
    image
}
