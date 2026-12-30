//! Scale, frame and grade decoded BGRA pixels. Both the scrubber and final
//! stream use this path. Positions are normalized within the available crop.
use super::{
    decode::Picture,
    project::{Join, Look, Settings},
};
use anyhow::{ensure, Result};

#[derive(Clone, Copy)]
struct Sample {
    lo: usize,
    hi: usize,
    weight: u32,
}
fn axis(source: usize, output: usize, scale: f64, offset: i16) -> Vec<Option<Sample>> {
    let span = source as f64 * scale;
    let pos = (output as f64 - span) * (1. + f64::from(offset) / 100.) * 0.5;
    (0..output)
        .map(|p| {
            let v = (p as f64 + 0.5 - pos) / scale;
            if v < 0. || v >= source as f64 {
                return None;
            }
            let u = (v - 0.5).clamp(0., source as f64 - 1.);
            let lo = u as usize;
            Some(Sample {
                lo,
                hi: (lo + 1).min(source - 1),
                weight: ((u - lo as f64) * 256.).round() as u32,
            })
        })
        .collect()
}
fn grade(pixel: &mut [u8], look: Look) {
    let sat = |n: i32| n.clamp(0, 255) as u8;
    let b = i32::from(pixel[0]);
    let g = i32::from(pixel[1]);
    let r = i32::from(pixel[2]);
    match look {
        Look::Natural => {}
        Look::Mono => pixel[..3].fill(((54 * r + 183 * g + 19 * b + 128) >> 8) as u8),
        Look::Negative => pixel[..3].iter_mut().for_each(|c| *c = 255 - *c),
        Look::Contrast => pixel[..3]
            .iter_mut()
            .for_each(|c| *c = sat((i32::from(*c) - 128) * 5 / 4 + 128)),
        Look::Warm => {
            pixel[0] = sat(b * 7 / 8);
            pixel[2] = sat(r * 9 / 8 + 4);
        }
        Look::Cool => {
            pixel[0] = sat(b * 9 / 8 + 4);
            pixel[2] = sat(r * 7 / 8);
        }
    }
}

pub fn paint(frame: &mut [u8], w: usize, h: usize, pic: &Picture, s: &Settings) -> Result<()> {
    ensure!(
        frame.len() == w * h * 4 && pic.bgra.len() >= pic.w * pic.h * 4,
        "Invalid render surface"
    );
    if (w, h) == (pic.w, pic.h) && s.zoom == 100 {
        frame.copy_from_slice(&pic.bgra[..w * h * 4]);
        if s.look != Look::Natural {
            for pixel in frame.chunks_exact_mut(4) {
                grade(pixel, s.look);
            }
        }
        return Ok(());
    }
    let sx = w as f64 / pic.w as f64;
    let sy = h as f64 / pic.h as f64;
    let scale = (if s.fit { sx.min(sy) } else { sx.max(sy) }) * f64::from(s.zoom) / 100.;
    let xs = axis(pic.w, w, scale, s.x);
    let ys = axis(pic.h, h, scale, s.y);
    for (row, y) in frame.chunks_exact_mut(w * 4).zip(ys) {
        let Some(y) = y else {
            row.fill(0);
            continue;
        };
        let lo = &pic.bgra[y.lo * pic.w * 4..];
        let hi = &pic.bgra[y.hi * pic.w * 4..];
        for (pixel, x) in row.chunks_exact_mut(4).zip(&xs) {
            let Some(x) = x else {
                pixel.fill(0);
                continue;
            };
            for (i, c) in pixel[..3].iter_mut().enumerate() {
                let a = x.lo * 4 + i;
                let b = x.hi * 4 + i;
                let weighted = |line: &[u8]| {
                    u32::from(line[a]) * (256 - x.weight) + u32::from(line[b]) * x.weight
                };
                *c = ((weighted(lo) * (256 - y.weight) + weighted(hi) * y.weight + 32768) >> 16)
                    as u8;
            }
            pixel[3] = 255;
            if s.look != Look::Natural {
                grade(pixel, s.look);
            }
        }
    }
    Ok(())
}

pub fn combine(out: &mut [u8], next: &[u8], width: usize, join: Join, progress: u16) {
    let t = u32::from(progress);
    match join {
        Join::Cut => out.copy_from_slice(next),
        Join::Fade => {
            for (a, b) in out.iter_mut().zip(next) {
                *a = ((u32::from(*a) * (65535 - t) + u32::from(*b) * t + 32767) / 65535) as u8;
            }
        }
        Join::Dip => {
            let value = t.abs_diff(32768) * 2;
            if t >= 32768 {
                out.copy_from_slice(next)
            }
            for a in out.iter_mut() {
                *a = ((u32::from(*a) * value) >> 16) as u8;
            }
        }
        Join::Slide => {
            let take = (width * t as usize / 65535) * 4;
            for (a, b) in out
                .chunks_exact_mut(width * 4)
                .zip(next.chunks_exact(width * 4))
            {
                a.copy_within(take.., 0);
                a[width * 4 - take..].copy_from_slice(&b[..take]);
            }
        }
    }
}

/// Studio-range BT.709, matching the colr box written by the muxer. Each UV
/// pair averages all four pixels of its corresponding 2x2 luma block.
pub fn nv12(src: &[u8], dst: &mut [u8], w: usize, h: usize) -> Result<()> {
    ensure!(
        w % 2 == 0 && h % 2 == 0 && src.len() == w * h * 4 && dst.len() == w * h * 3 / 2,
        "Invalid NV12 surface"
    );
    let (luma, chroma) = dst.split_at_mut(w * h);
    for (pair, rows) in src.chunks_exact(w * 8).enumerate() {
        let line = &mut luma[pair * w * 2..][..w * 2];
        let uv = &mut chroma[pair * w..][..w];
        for x in (0..w).step_by(2) {
            let (mut r, mut g, mut b) = (0, 0, 0);
            for k in [x, x + 1, w + x, w + x + 1] {
                let p = &rows[k * 4..];
                let (blue, green, red) = (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]));
                line[k] = (16 + ((47 * red + 157 * green + 16 * blue + 128) >> 8)) as u8;
                b += blue;
                g += green;
                r += red;
            }
            uv[x] = (128 + ((-26 * r - 87 * g + 113 * b + 512) >> 10)).clamp(16, 240) as u8;
            uv[x + 1] = (128 + ((112 * r - 102 * g - 10 * b + 512) >> 10)).clamp(16, 240) as u8;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn studio_range_black_white_and_saturated_primaries() {
        for (color, want) in [
            ([0, 0, 0, 255], [16, 128, 128]),
            ([255; 4], [235, 128, 128]),
            ([0, 0, 255, 255], [63, 102, 240]),
            ([255, 0, 0, 255], [32, 240, 118]),
        ] {
            let mut out = [0; 6];
            nv12(&color.repeat(4), &mut out, 2, 2).unwrap();
            assert_eq!([out[0], out[4], out[5]], want);
            assert!(out[1..4].iter().all(|v| *v == want[0]));
        }
    }
    #[test]
    fn transition_is_bounded_and_pan_can_reach_either_edge() {
        let mut a = [3; 32];
        let b = [33; 32];
        combine(&mut a, &b, 4, Join::Slide, 32768);
        assert_eq!(
            a,
            [vec![3; 8], vec![33; 8], vec![3; 8], vec![33; 8]]
                .concat()
                .as_slice()
        );
        combine(&mut a, &b, 4, Join::Dip, 32768);
        assert_eq!(a, [0; 32]);
        assert_eq!(axis(10, 4, 1., -100)[0].unwrap().lo, 0);
        assert_eq!(axis(10, 4, 1., 100)[3].unwrap().lo, 9);
    }
}
