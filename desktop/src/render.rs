//! Direct2D drawing on one reusable, top-down 32-bit surface. Display and
//! headless tests present exactly the same bytes. No render loop while idle.
use crate::{
    glass::{self, SurfaceKey},
    scene::*,
};
use anyhow::{ensure, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{collections::HashMap, ptr, sync::Arc};
use windows::{
    core::w,
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
            Imaging::*,
        },
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    },
};
use windows_numerics::{Matrix3x2, Vector2};
fn color(c: Ink) -> D2D1_COLOR_F {
    let f = |i: u32| ((c.0 >> i) & 255) as f32 / 255.;
    D2D1_COLOR_F {
        r: f(16),
        g: f(8),
        b: f(0),
        a: f(24),
    }
}
fn bounds(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    }
}
fn round(r: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    let a = radius.clamp(0., (r.h.min(r.w) * 0.5).max(0.));
    D2D1_ROUNDED_RECT {
        rect: bounds(r),
        radiusX: a,
        radiusY: a,
    }
}
fn pt(p: (f32, f32)) -> Vector2 {
    Vector2 { X: p.0, Y: p.1 }
}
fn matrix(x: f32, y: f32, s: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: s,
        M12: 0.,
        M21: 0.,
        M22: s,
        M31: x,
        M32: y,
    }
}
struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *const u8,
    w: i32,
    h: i32,
}
impl Dib {
    fn new(w: i32, h: i32) -> Result<Self> {
        ensure!(
            w > 0 && h > 0 && w <= 16384 && h <= 16384 && i64::from(w) * i64::from(h) <= 40_000_000,
            "Invalid drawing surface"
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
        // SAFETY: uncompressed 32-bit DIB rows have no padding. The section stays
        // selected into this private DC until the matching Drop below.
        unsafe {
            let mut bits = ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() || bits.is_null() {
                let _ = DeleteObject(bitmap.into());
                if !dc.is_invalid() {
                    let _ = DeleteDC(dc);
                }
                anyhow::bail!("Cannot allocate drawing memory")
            }
            let previous = SelectObject(dc, bitmap.into());
            if previous.is_invalid() {
                let _ = DeleteDC(dc);
                let _ = DeleteObject(bitmap.into());
                anyhow::bail!("Cannot select drawing surface")
            }
            Ok(Self {
                dc,
                bitmap,
                previous,
                bits: bits.cast(),
                w,
                h,
            })
        }
    }
}
impl Drop for Dib {
    fn drop(&mut self) {
        // SAFETY: release GDI's reference first and only free our own resources.
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}
type Paths = HashMap<String, Vec<Vec<i16>>>;
struct Photo {
    key: Arc<str>,
    image: ID2D1Bitmap,
    last: u64,
}
pub struct Renderer {
    factory: ID2D1Factory,
    writer: IDWriteFactory,
    wic: IWICImagingFactory,
    target: ID2D1DCRenderTarget,
    surface: Dib,
    brush: ID2D1SolidColorBrush,
    stroke: ID2D1StrokeStyle,
    fonts: HashMap<Font, IDWriteTextFormat>,
    paths: Paths,
    icons: HashMap<&'static str, ID2D1PathGeometry>,
    photos: Vec<Photo>,
    serial: u64,
    backdrop: Option<(SurfaceKey, ID2D1Bitmap)>,
    base: glass::Base,
    reflection: Option<ID2D1Bitmap>,
    mark: Option<ID2D1Bitmap>,
}
impl Renderer {
    /// Call on the COM-initialized owner thread of the window.
    pub fn new(w: i32, h: i32) -> Result<Self> {
        let surface = Dib::new(w, h)?;
        // SAFETY: these interfaces are used only on the creating thread; no COM
        // pointer or borrowed DC is shared with the capture or library workers.
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let writer: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wic = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let format = D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            };
            let target = factory.CreateDCRenderTarget(&format)?;
            target.BindDC(
                surface.dc,
                &RECT {
                    right: w,
                    bottom: h,
                    ..Default::default()
                },
            )?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = target.CreateSolidColorBrush(&color(WHITE), None)?;
            let stroke = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 2.,
                    ..Default::default()
                },
                None,
            )?;
            let paths = serde_json::from_str(include_str!("../assets/lucide.json"))?;
            Ok(Self {
                factory,
                writer,
                wic,
                target,
                surface,
                brush,
                stroke,
                fonts: HashMap::new(),
                paths,
                icons: HashMap::new(),
                photos: Vec::new(),
                serial: 0,
                backdrop: None,
                base: Default::default(),
                reflection: None,
                mark: None,
            })
        }
    }
    pub fn resize(&mut self, w: i32, h: i32) -> Result<()> {
        if (w, h) != (self.surface.w, self.surface.h) {
            let new = Dib::new(w, h)?;
            // SAFETY: no active draw, new is kept for the duration of this binding.
            unsafe {
                self.target.BindDC(
                    new.dc,
                    &RECT {
                        right: w,
                        bottom: h,
                        ..Default::default()
                    },
                )?;
            }
            self.surface = new;
        }
        Ok(())
    }
    /// Scale into the existing back buffer without redrawing the glass or the controls.
    pub fn video(&mut self, area: Rect, scale: f32, w: u32, h: u32, pixels: &[u8]) -> Result<()> {
        ensure!(
            (1..=1280).contains(&w)
                && (1..=720).contains(&h)
                && pixels.len() == (w * h * 4) as usize,
            "Invalid video buffer"
        );
        let factor = (area.w / w as f32).min(area.h / h as f32);
        let dest = area.center(factor * w as f32, factor * h as f32);
        let (x, y, width, height) = (
            (dest.x * scale).round() as i32,
            (dest.y * scale).round() as i32,
            (dest.w * scale).round() as i32,
            (dest.h * scale).round() as i32,
        );
        ensure!(
            width > 0
                && height > 0
                && x >= 0
                && y >= 0
                && x <= self.surface.w - width
                && y <= self.surface.h - height,
            "Video outside client area"
        );
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: the media worker supplied exactly h top-down rows of w BGRA
        // pixels. The selected DIB is exclusively owned during the synchronous blit.
        let lines = unsafe {
            StretchDIBits(
                self.surface.dc,
                x,
                y,
                width,
                height,
                0,
                0,
                w as i32,
                h as i32,
                Some(pixels.as_ptr().cast()),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            )
        };
        ensure!(lines > 0, "Video blit failed");
        Ok(())
    }
    pub fn copy_to(&self, dc: HDC) -> Result<()> {
        let s = &self.surface;
        // SAFETY: caller supplies the current paint DC. GDI clips the destination.
        unsafe {
            BitBlt(dc, 0, 0, s.w, s.h, Some(s.dc), 0, 0, SRCCOPY)?;
        }
        Ok(())
    }
    /// Upload one opaque surface to a click-through notification. The system
    /// keeps the pixels after the temporary renderer and its DC are dropped.
    pub fn present_notice(&self, window: windows::Win32::Foundation::HWND) -> Result<()> {
        use windows::Win32::{
            Foundation::{COLORREF, POINT, SIZE},
            UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_OPAQUE},
        };
        let surface = &self.surface;
        let size = SIZE {
            cx: surface.w,
            cy: surface.h,
        };
        // SAFETY: the source DC remains owned by this renderer throughout the copy.
        unsafe {
            UpdateLayeredWindow(
                window,
                None,
                None,
                Some(&size),
                Some(surface.dc),
                Some(&POINT::default()),
                COLORREF(0),
                None,
                ULW_OPAQUE,
            )?;
        }
        Ok(())
    }

    pub fn pixels(&self) -> &[u8] {
        let s = &self.surface;
        // SAFETY: all writes finish before EndDraw returns. The section is owned by
        // self and rendering/resize need a unique borrow, so the slice stays valid.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(s.bits, s.w as usize * s.h as usize * 4)
        }
    }
    unsafe fn format(&mut self, f: Font) -> Result<IDWriteTextFormat> {
        if let Some(fmt) = self.fonts.get(&f) {
            return Ok(fmt.clone());
        }
        let fmt = self.writer.CreateTextFormat(
            w!("Segoe UI"),
            None,
            if f.bold {
                DWRITE_FONT_WEIGHT_SEMI_BOLD
            } else {
                DWRITE_FONT_WEIGHT_NORMAL
            },
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            f.size as f32,
            w!(""),
        )?;
        fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        fmt.SetTextAlignment(match f.align {
            Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            Align::Mid => DWRITE_TEXT_ALIGNMENT_CENTER,
            Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        })?;
        if !f.wrap {
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?
        }
        let dots = self.writer.CreateEllipsisTrimmingSign(&fmt)?;
        fmt.SetTrimming(
            &DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            },
            &dots,
        )?;
        self.fonts.insert(f, fmt.clone());
        Ok(fmt)
    }
    unsafe fn icon(&mut self, name: &'static str, r: Rect, c: Ink) -> Result<()> {
        if !self.icons.contains_key(name) {
            let Some(shapes) = self.paths.get(name) else {
                return Ok(());
            };
            let geo = self.factory.CreatePathGeometry()?;
            let sink = geo.Open()?;
            for shape in shapes {
                let points: Vec<_> = shape
                    .chunks_exact(2)
                    .map(|p| pt((p[0] as f32 / 64., p[1] as f32 / 64.)))
                    .collect();
                if let Some((&first, others)) = points.split_first() {
                    sink.BeginFigure(first, D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddLines(others);
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                }
            }
            sink.Close()?;
            self.icons.insert(name, geo);
        }
        self.brush.SetColor(&color(c));
        self.target.SetTransform(&matrix(r.x, r.y, r.w / 24.));
        self.target
            .DrawGeometry(&self.icons[name], &self.brush, 1.72, &self.stroke);
        self.target.SetTransform(&matrix(0., 0., 1.));
        Ok(())
    }

    unsafe fn bitmap(&self, w: u32, h: u32, bytes: &[u8]) -> Result<ID2D1Bitmap> {
        ensure!(
            bytes.len() == w as usize * h as usize * 4,
            "Invalid pixel buffer size"
        );
        Ok(self.target.CreateBitmap(
            D2D_SIZE_U {
                width: w,
                height: h,
            },
            Some(bytes.as_ptr().cast()),
            w * 4,
            &D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
            },
        )?)
    }
    unsafe fn decode(&self, data: &str) -> Result<ID2D1Bitmap> {
        ensure!(data.len() <= 4 * 1024 * 1024, "Picture exceeds limit");
        let bytes = STANDARD.decode(data.split_once(',').map_or(data, |v| v.1))?;
        // The app accepts only locally generated thumbnails, never external URLs.
        ensure!(
            bytes.starts_with(&[255, 216, 255]) || bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "Unknown image"
        );
        let stream = self.wic.CreateStream()?;
        stream.InitializeFromMemory(&bytes)?;
        let decoder =
            self.wic
                .CreateDecoderFromStream(&stream, ptr::null(), WICDecodeMetadataCacheOnLoad)?;
        let frame = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        ensure!(
            (1..=1920).contains(&w) && (1..=1080).contains(&h),
            "Invalid frame size"
        );
        let format = self.wic.CreateFormatConverter()?;
        format.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.,
            WICBitmapPaletteTypeCustom,
        )?;
        // Copies pixels before both the decoder and its input bytes leave scope.
        Ok(self.target.CreateBitmapFromWicBitmap(&format, None)?)
    }
    unsafe fn photo(&mut self, cell: Rect, data: &Arc<str>, cover: bool) -> Result<()> {
        let bitmap = if let Some(c) = self.photos.iter_mut().find(|p| Arc::ptr_eq(&p.key, data)) {
            c.last = self.serial;
            c.image.clone()
        } else {
            let image = self.decode(data)?;
            if self.photos.len() >= 26 {
                self.photos.remove(0);
            }
            self.photos.push(Photo {
                key: data.clone(),
                image: image.clone(),
                last: self.serial,
            });
            image
        };
        let size = bitmap.GetSize();
        let ratio = (cell.w / size.width, cell.h / size.height);
        let k = if cover {
            ratio.0.max(ratio.1)
        } else {
            ratio.0.min(ratio.1)
        };
        let dst = cell.center(size.width * k, size.height * k);
        if cover {
            // Use one contour for the photograph and the card. A rectangular
            // clip lets the JPEG bleed through the four rounded corners.
            let brush = self.target.CreateBitmapBrush(&bitmap, None, None)?;
            brush.SetTransform(&matrix(dst.x, dst.y, k));
            self.target.FillRoundedRectangle(&round(cell, 12.), &brush);
            return Ok(());
        }
        self.target
            .PushAxisAlignedClip(&bounds(cell), D2D1_ANTIALIAS_MODE_ALIASED);
        self.target.DrawBitmap(
            &bitmap,
            Some(&bounds(dst)),
            1.,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
        self.target.PopAxisAlignedClip();
        Ok(())
    }
    unsafe fn frame(&mut self, frame: &Frame, clips: &mut usize) -> Result<()> {
        self.target.Clear(Some(&color(BLACK)));
        let key = SurfaceKey {
            w: frame.w,
            h: frame.h,
            optics: frame.optics.clone(),
        };
        if !key.optics.solid {
            if self.backdrop.as_ref().is_none_or(|(prev, _)| prev != &key) {
                let (w, h, pix) = key.raster(&mut self.base);
                self.backdrop = Some((key, self.bitmap(w, h, &pix)?));
            }
            if let Some((_, image)) = &self.backdrop {
                self.target.DrawBitmap(
                    image,
                    Some(&bounds(rect(0., 0., frame.w, frame.h))),
                    1.,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
            if let Some((x, alpha)) = frame.reflection {
                if self.reflection.is_none() {
                    self.reflection = Some(self.bitmap(384, 192, &glass::reflection())?);
                }
                if let Some(image) = &self.reflection {
                    self.target.DrawBitmap(
                        image,
                        Some(&bounds(rect(
                            x - frame.w * 0.49,
                            0.,
                            frame.w * 0.98,
                            frame.h * 0.77,
                        ))),
                        alpha,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                }
            }
        } else {
            self.backdrop = None;
            self.reflection = None;
            self.base = Default::default();
        }
        let area = rect(0., 0., frame.w, frame.h);
        let mut buffer = Vec::<u16>::with_capacity(256);
        for draw in &frame.paint {
            let set = |c| self.brush.SetColor(&color(c));
            match *draw {
                Paint::Box(r, a, c) if area.intersects(r) => {
                    set(c);
                    self.target.FillRoundedRectangle(&round(r, a), &self.brush)
                }
                Paint::Edge(r, a, c, b) if area.intersects(r) => {
                    set(c);
                    self.target
                        .DrawRoundedRectangle(&round(r, a), &self.brush, b, None)
                }
                Paint::Line(a, b, c, width) => {
                    set(c);
                    self.target
                        .DrawLine(pt(a), pt(b), &self.brush, width, &self.stroke)
                }
                Paint::Text(r, ref s, f, c) if area.intersects(r) => {
                    set(c);
                    let fmt = self.format(f)?;
                    buffer.clear();
                    buffer.extend(s.encode_utf16());
                    let measure = !f.wrap && buffer.len() < 160 && r.w < 350.;
                    let layout = self.writer.CreateTextLayout(
                        &buffer,
                        &fmt,
                        if measure { 8192. } else { r.w },
                        r.h,
                    )?;
                    if measure {
                        let mut metrics = DWRITE_TEXT_METRICS::default();
                        layout.GetMetrics(&mut metrics)?;
                        if metrics.width > r.w && f.size > 11 {
                            let adjusted = (f.size as f32 * (r.w - 1.) / metrics.width)
                                .clamp(11., f.size as f32);
                            layout.SetFontSize(
                                adjusted,
                                DWRITE_TEXT_RANGE {
                                    startPosition: 0,
                                    length: buffer.len() as u32,
                                },
                            )?;
                        }
                        layout.SetMaxWidth(r.w)?;
                    }
                    self.target.DrawTextLayout(
                        pt((r.x, r.y)),
                        &layout,
                        &self.brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }
                Paint::Icon(r, name, c) if area.intersects(r) => self.icon(name, r, c)?,
                Paint::Image(r, ref data, cover) if area.intersects(r) => {
                    let _ = self.photo(r, data, cover);
                }
                Paint::Symbol(r) if area.intersects(r) => {
                    if self.mark.is_none() {
                        self.mark = Some(self.bitmap(256, 192, &glass::symbol())?);
                    }
                    if let Some(mark) = &self.mark {
                        self.target.DrawBitmap(
                            mark,
                            Some(&bounds(r)),
                            1.,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                }
                Paint::Clip(r) => {
                    self.target
                        .PushAxisAlignedClip(&bounds(r), D2D1_ANTIALIAS_MODE_ALIASED);
                    *clips += 1;
                }
                Paint::End => {
                    ensure!(*clips > 0, "Unbalanced clip");
                    self.target.PopAxisAlignedClip();
                    *clips -= 1;
                }
                _ => {}
            }
        }
        ensure!(*clips == 0, "Unclosed clip");
        self.photos.retain(|p| p.last == self.serial);
        Ok(())
    }
    pub fn render(&mut self, f: &Frame) -> Result<()> {
        ensure!(
            f.w.is_finite() && f.h.is_finite() && f.w >= 1. && f.h >= 1. && f.scale > 0.,
            "Invalid client size"
        );
        self.serial = self.serial.wrapping_add(1);
        // SAFETY: all resources originate from the same target. Always finish the
        // draw and unwind clips even if DirectWrite or image decoding failed.
        unsafe {
            self.target.SetDpi(96. * f.scale, 96. * f.scale);
            self.target.BeginDraw();
            let mut clips = 0;
            let result = self.frame(f, &mut clips);
            for _ in 0..clips {
                self.target.PopAxisAlignedClip();
            }
            self.target.EndDraw(None, None)?;
            result
        }
    }
}
