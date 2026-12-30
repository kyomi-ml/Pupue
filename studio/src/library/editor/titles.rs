//! Rasterize only when text changes. No HWND or system clipboard is involved.
use anyhow::{bail, ensure, Result};
use windows::{
    core::w,
    Win32::{
        Foundation::{COLORREF, RECT},
        Graphics::Gdi::*,
    },
};

#[derive(Default)]
pub struct Stamp {
    text: String,
    width: usize,
    height: usize,
    mask: Vec<u8>,
    inset: usize,
    limit: usize,
}
impl Stamp {
    pub fn draw(
        &mut self,
        frame: &mut [u8],
        w: usize,
        h: usize,
        text: &str,
        top: bool,
    ) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let width = (w * 9 / 10).max(64);
        if self.text != text || self.width != width || self.limit != h {
            let max_h = if top { h / 4 } else { h / 3 };
            let size = (w.min(h) / if top { 14 } else { 19 }).max(10);
            let (height, mask) = raster(text, width, max_h, size)?;
            let inset = mask
                .iter()
                .enumerate()
                .filter(|(_, alpha)| **alpha > 0)
                .map(|(i, _)| (i % width).min(width - 1 - i % width))
                .min()
                .unwrap_or(0)
                .saturating_sub((size * 2 / 3).max(10));
            *self = Self {
                limit: h,
                inset,
                text: text.to_owned(),
                width,
                height,
                mask,
            };
        }
        let x = (w - width) / 2;
        let y = if top {
            h / 14
        } else {
            h - self.height - h / 14
        };
        let radius = (h.min(w) / 55).clamp(2, 18);
        for row in 0..self.height {
            let dy = radius.saturating_sub(row.min(self.height - 1 - row));
            let pad = self.inset + radius - ((radius * radius - dy * dy) as f32).sqrt() as usize;
            let base = ((row + y) * w + x) * 4;
            for pixel in pad..width - pad {
                let a = u16::from(self.mask[row * width + pixel]);
                let off = base + pixel * 4;
                for ch in &mut frame[off..off + 3] {
                    let bg = (u16::from(*ch) * 3 + 80) / 10;
                    *ch = (a + (255 - a) * bg / 255) as u8;
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn raster(
    text: &str,
    width: usize,
    max_h: usize,
    size: usize,
) -> Result<(usize, Vec<u8>)> {
    ensure!(
        (64..=3840).contains(&width) && (24..=1280).contains(&max_h),
        "Invalid text surface"
    );
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(max_h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut line = text.encode_utf16().collect::<Vec<_>>();
    // SAFETY: this private 32-bit top-down surface has exactly width*4 bytes
    // per row. Read only after GdiFlush and before releasing the bitmap.
    // Every selected GDI object is restored before deletion on every branch.
    unsafe {
        let mut pixels = std::ptr::null_mut();
        let image = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut pixels, None, 0)?;
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() || pixels.is_null() {
            if !dc.is_invalid() {
                let _ = DeleteDC(dc);
            }
            let _ = DeleteObject(image.into());
            bail!("No caption surface");
        }
        let old = SelectObject(dc, image.into());
        let mut result = None;
        if !old.is_invalid() {
            std::ptr::write_bytes(pixels.cast::<u8>(), 0, width * max_h * 4);
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, COLORREF(0xFFFFFF));
            let style = DT_CENTER | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL;
            let mut font_size = size;
            loop {
                let font = CreateFontW(
                    -(font_size as i32),
                    0,
                    0,
                    0,
                    600,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    ANTIALIASED_QUALITY,
                    0,
                    w!("Segoe UI"),
                );
                if font.is_invalid() {
                    break;
                }
                let saved = SelectObject(dc, font.into());
                if !saved.is_invalid() {
                    let border = (font_size / 3).max(3) as i32;
                    let mut area = RECT {
                        left: border,
                        top: border,
                        right: width as i32 - border,
                        bottom: max_h as i32 - border,
                    };
                    let mut metrics = area;
                    let rows = DrawTextW(dc, &mut line, &mut metrics, style | DT_CALCRECT);
                    if rows > 0 && rows + border * 2 <= max_h as i32 && metrics.right <= area.right
                    {
                        area.bottom = border + rows;
                        if DrawTextW(dc, &mut line, &mut area, style) > 0 && GdiFlush().as_bool() {
                            let height = area.bottom as usize + border as usize;
                            let raw =
                                std::slice::from_raw_parts(pixels.cast::<u8>(), width * height * 4);
                            result = Some((height, raw.chunks_exact(4).map(|p| p[1]).collect()));
                        }
                    }
                    SelectObject(dc, saved);
                }
                let _ = DeleteObject(font.into());
                if result.is_some() || font_size <= 7 {
                    break;
                }
                font_size = font_size.saturating_sub((font_size / 7).max(1));
            }
            SelectObject(dc, old);
        }
        let _ = DeleteDC(dc);
        let _ = DeleteObject(image.into());
        result.ok_or_else(|| anyhow::anyhow!("Shorten the caption or title to fit the frame"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn caption_draws_in_the_lower_third_and_releases_native_handles() {
        let mut stamp = Stamp::default();
        for (w, h) in [(640, 360), (234, 416), (720, 720)] {
            let mut frame = vec![42; w * h * 4];
            stamp
                .draw(&mut frame, w, h, "Ночной город & 朝の街", false)
                .unwrap();
            assert!(frame[..w * h * 2].iter().all(|v| *v == 42));
            assert!(frame[w * h * 2..].iter().any(|v| *v > 195));
        }
    }
}
