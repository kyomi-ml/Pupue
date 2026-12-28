//! A retained DIB for the native window and its owner-drawn buttons.
//! One draw pass for all controls. Uncovered pixels are copied without
//! rerunning layout, text shaping or backdrop refraction.
use anyhow::{ensure, Result};
use std::collections::BTreeMap;
use windows::{
    core::w,
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::*,
            Gdi::*,
        },
    },
};
use windows_numerics::Vector2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area(pub f32, pub f32, pub f32, pub f32);
impl Area {
    fn rect(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.0,
            top: self.1,
            right: self.0 + self.2,
            bottom: self.1 + self.3,
        }
    }
    pub fn inset(self, amount: f32) -> Self {
        Self(
            self.0 + amount,
            self.1 + amount,
            self.2 - amount * 2.,
            self.3 - amount * 2.,
        )
    }
    pub fn px(self, scale: f32) -> RECT {
        let r = self.rect();
        let px = |v: f32| (v * scale).round() as i32;
        RECT {
            left: px(r.left),
            top: px(r.top),
            right: px(r.right),
            bottom: px(r.bottom),
        }
    }
}

fn colour(rgb: u32, alpha: f32) -> D2D1_COLOR_F {
    let ch = |shift: u32| ((rgb >> shift) & 255) as f32 / 255.;
    D2D1_COLOR_F {
        r: ch(16),
        g: ch(8),
        b: ch(0),
        a: alpha,
    }
}
fn format() -> D2D1_PIXEL_FORMAT {
    D2D1_PIXEL_FORMAT {
        format: DXGI_FORMAT_B8G8R8A8_UNORM,
        alphaMode: D2D1_ALPHA_MODE_IGNORE,
    }
}

struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    pixels: *mut u8,
    len: usize,
}
impl Surface {
    fn new(w: i32, h: i32) -> Result<Self> {
        ensure!(
            w > 0 && h > 0 && w <= 4096 && h <= 4096,
            "Invalid Studio size"
        );
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: a 32-bit top-down DIB has exactly width*4 bytes per row.
        // The memory DC is restored before the DIB is released.
        unsafe {
            let mut pixels = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut pixels, None, 0)?;
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() || pixels.is_null() {
                let _ = DeleteObject(bitmap.into());
                if !dc.is_invalid() {
                    let _ = DeleteDC(dc);
                }
                anyhow::bail!("Cannot allocate Studio back buffer");
            }
            let old = SelectObject(dc, bitmap.into());
            Ok(Self {
                dc,
                bitmap,
                old,
                pixels: pixels.cast(),
                len: (w * h * 4) as usize,
            })
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: the target has already been released before the surface.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Center,
    Right,
}
pub struct Canvas {
    target: ID2D1DCRenderTarget,
    brushes: ID2D1SolidColorBrush,
    fonts: BTreeMap<(u8, bool, bool), IDWriteTextFormat>,
    factory: IDWriteFactory,
    backdrop: ID2D1Bitmap,
    surface: Surface,
    pub size: RECT,
    pub scale: f32,
}

impl Canvas {
    pub fn new(width: i32, height: i32, scale: f32, glass: bool) -> Result<Self> {
        let surface = Surface::new(width, height)?;
        let size = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        let dpi = scale * 96.;
        let image = super::glass::raster(width, height, scale, glass);
        // SAFETY: the single-threaded renderer and all its resources are
        // created, used and dropped on the panel's GUI thread.
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let target = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                dpiX: dpi,
                dpiY: dpi,
                pixelFormat: format(),
                ..Default::default()
            })?;
            target.BindDC(surface.dc, &size)?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brushes = target.CreateSolidColorBrush(&colour(0, 1.), None)?;
            let backdrop = target.CreateBitmap(
                D2D_SIZE_U {
                    width: width as u32,
                    height: height as u32,
                },
                Some(image.as_ptr().cast()),
                (width * 4) as u32,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: format(),
                    dpiX: dpi,
                    dpiY: dpi,
                },
            )?;
            Ok(Self {
                target,
                brushes,
                fonts: BTreeMap::new(),
                factory,
                backdrop,
                surface,
                size,
                scale,
            })
        }
    }

    pub fn render(&mut self, draw: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        // SAFETY: one BeginDraw/EndDraw pair even if layout fails.
        unsafe {
            self.target.BeginDraw();
            self.target.DrawBitmap(
                &self.backdrop,
                None,
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
            let result = draw(self);
            self.target.EndDraw(None, None)?;
            result
        }
    }

    pub fn copy(&self, dst: HDC, r: RECT) {
        // SAFETY: the paint or draw-item callback owns the destination DC
        // during this call, and GDI clips the copy to the dirty region.
        unsafe {
            let _ = BitBlt(
                dst,
                0,
                0,
                r.right - r.left,
                r.bottom - r.top,
                Some(self.surface.dc),
                r.left,
                r.top,
                SRCCOPY,
            );
        }
    }

    pub fn pixels(&self) -> Vec<u8> {
        // SAFETY: after EndDraw, synchronize the DIB and return an owned copy.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.surface.pixels, self.surface.len).to_vec()
        }
    }

    pub fn rect(&self, r: Area, radius: f32, rgb: u32, opacity: f32, stroke: f32) {
        let round = D2D1_ROUNDED_RECT {
            rect: r.rect(),
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: the brush and target share a resource domain.
        unsafe {
            self.brushes.SetColor(&colour(rgb, opacity));
            if stroke == 0. {
                self.target.FillRoundedRectangle(&round, &self.brushes);
            } else {
                self.target
                    .DrawRoundedRectangle(&round, &self.brushes, stroke, None);
            }
        }
    }

    pub fn line(&self, p: (f32, f32), q: (f32, f32), rgb: u32, opacity: f32, width: f32) {
        let v = |(x, y)| Vector2 { X: x, Y: y };
        // SAFETY: DrawLine takes vector arguments by value.
        unsafe {
            self.brushes.SetColor(&colour(rgb, opacity));
            self.target.DrawLine(v(p), v(q), &self.brushes, width, None);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        r: Area,
        s: &str,
        size: u8,
        bold: bool,
        align: Align,
        rgb: u32,
        icon: bool,
    ) -> Result<()> {
        let key = (size, bold, icon);
        // SAFETY: the format is cached for this GUI thread only. Input text
        // is an explicit-length UTF-16 slice, not a NUL-terminated buffer.
        unsafe {
            if let std::collections::btree_map::Entry::Vacant(slot) = self.fonts.entry(key) {
                let font = self.factory.CreateTextFormat(
                    if icon {
                        w!("Segoe Fluent Icons")
                    } else {
                        w!("Segoe UI")
                    },
                    None,
                    if bold {
                        DWRITE_FONT_WEIGHT_SEMI_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    },
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size as f32,
                    w!("en-US"),
                )?;
                font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let clip = self.factory.CreateEllipsisTrimmingSign(&font)?;
                font.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    &clip,
                )?;
                slot.insert(font);
            }
            let font = &self.fonts[&key];
            font.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            self.brushes.SetColor(&colour(rgb, 1.));
            self.target.DrawText(
                &s.encode_utf16().collect::<Vec<_>>(),
                font,
                &r.rect(),
                &self.brushes,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(())
    }
}
