//! Double-buffered GDI surface. Draw in physical pixels only when the stage
//! changes. The small reserved area is solid, even for near-black targets.
use super::{geometry::Layout, trial::Stage};
use serde_json::Value;
use std::ptr::null_mut;
use std::sync::OnceLock;
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};

pub(super) const NAMES: [&str; 6] = [
    "background",
    "outside",
    "center",
    "cleared",
    "repeat",
    "after",
];

fn copy(lang: &str) -> &'static Value {
    static ALL: OnceLock<Value> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        serde_json::from_str(include_str!("../../../frontend/locales/pixel.json"))
            .unwrap_or_default()
    });
    all.get(lang).unwrap_or(&all["en"])
}

struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    layout: Layout,
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: this DC and bitmap belong to this paint call. Deselect
        // the bitmap before deleting it. Stock brushes stay owned by GDI.
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

impl Surface {
    fn new(to: HDC, layout: Layout) -> Option<Self> {
        // SAFETY: the target DC is live for the duration of WM_PAINT.
        unsafe {
            let dc = CreateCompatibleDC(to);
            if dc.is_null() {
                return None;
            }
            let bitmap = CreateCompatibleBitmap(to, layout.w, layout.h);
            if bitmap.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap);
            if old.is_null() {
                DeleteObject(bitmap);
                DeleteDC(dc);
                return None;
            }
            SelectObject(dc, GetStockObject(DC_PEN));
            SelectObject(dc, GetStockObject(DC_BRUSH));
            SetBkMode(dc, TRANSPARENT as i32);
            Some(Self {
                dc,
                bitmap,
                old,
                layout,
            })
        }
    }

    fn rounded(&self, r: RECT, radius: i32, fill: u32, stroke: u32) {
        // SAFETY: all drawing uses the private memory DC and stock objects.
        unsafe {
            SetDCBrushColor(self.dc, fill);
            SetDCPenColor(self.dc, stroke);
            if radius == 0 {
                FillRect(self.dc, &r, GetStockObject(DC_BRUSH));
            } else {
                RoundRect(self.dc, r.left, r.top, r.right, r.bottom, radius, radius);
            }
        }
    }

    fn text(&self, label: &str, y: i32, size: i32, weight: i32, color: u32) {
        let l = self.layout;
        let inset = l.px(if y == 380 { 81 } else { 22 });
        let mut r = RECT {
            left: inset,
            top: l.px(y - 25),
            right: l.w - inset,
            bottom: l.px(y + 25),
        };
        let utf: Vec<_> = label.encode_utf16().collect();
        // SAFETY: DrawTextW takes an explicit UTF-16 length. Each selected
        // font is restored before deletion, including on the shrink-to-fit path.
        unsafe {
            SetTextColor(self.dc, color);
            for points in (12..=size).rev() {
                let font = CreateFontW(
                    -l.px(points),
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET.into(),
                    0,
                    0,
                    CLEARTYPE_QUALITY.into(),
                    0,
                    windows_sys::w!("Segoe UI"),
                );
                if font.is_null() {
                    break;
                }
                let old = SelectObject(self.dc, font);
                let mut measure = RECT::default();
                let flags = DT_SINGLELINE | DT_NOPREFIX;
                DrawTextW(
                    self.dc,
                    utf.as_ptr(),
                    utf.len() as i32,
                    &mut measure,
                    flags | DT_CALCRECT,
                );
                let fits = measure.right - measure.left <= r.right - r.left || points == 12;
                if fits {
                    DrawTextW(
                        self.dc,
                        utf.as_ptr(),
                        utf.len() as i32,
                        &mut r,
                        flags | DT_CENTER | DT_VCENTER | DT_END_ELLIPSIS,
                    );
                }
                SelectObject(self.dc, old);
                DeleteObject(font);
                if fits {
                    break;
                }
            }
        }
    }

    fn render(&self, stage: Stage, lang: &str) {
        let texts = copy(lang);
        let text = |key: &str| texts[key].as_str().unwrap_or("");
        let l = self.layout;
        let p = |v| l.px(v);
        let frame = RECT {
            left: 0,
            top: 0,
            right: l.w,
            bottom: l.h,
        };
        self.rounded(frame, 0, 0x151413, 0x151413);
        self.rounded(frame, p(44), 0x1b1918, 0x565350);
        self.text("S I L U N E     /     L A B", 36, 13, 600, 0xb7b5b3);
        let prompt = match stage {
            Stage::Ready => "ready",
            Stage::Phase(_) => "hold",
            Stage::Release => "release",
        };
        self.text(text(prompt), 87, 27, 600, 0xfaf9f8);
        self.text(
            text(if stage == Stage::Release {
                "done"
            } else {
                "still"
            }),
            125,
            16,
            400,
            0xcac8c7,
        );
        let field = RECT {
            left: p(19),
            right: l.w - p(19),
            top: p(163),
            bottom: p(325),
        };
        self.rounded(field, p(34), l.background, 0x393736);
        let (cx, cy) = (l.w / 2, l.h / 2);
        // Keep all rings outside the central rectangle. A separate solid
        // wipe below protects large zones and non-default tolerance values.
        for (r, stroke) in [(62, 0x282625), (48, 0x383633), (34, 0x57534f)] {
            let d = p(r);
            let circle = RECT {
                left: cx - d,
                top: cy - d,
                right: cx + d + 1,
                bottom: cy + d + 1,
            };
            self.rounded(circle, 2 * d, l.background, stroke);
        }
        let (x, y, w, h) = l.zone;
        let (ax, ay) = (x - l.x, y - l.y);
        self.rounded(
            RECT {
                left: ax - 2,
                top: ay - 2,
                right: ax + w + 3,
                bottom: ay + h + 2,
            },
            0,
            l.background,
            l.background,
        );
        if let Some((x, y)) = l.point(stage) {
            // SAFETY: Layout validates the physical pixel against the surface.
            unsafe {
                SetPixelV(self.dc, x, y, l.ink);
            }
        }
        let pad = l.pad();
        self.rounded(pad, p(42), 0xdad9d7, 0xfaf9f8);
        let label = match stage {
            Stage::Ready => text("pad").to_owned(),
            Stage::Phase(i) => format!("{} / 6     ·     {}", i + 1, text(NAMES[i])),
            Stage::Release => format!("6 / 6     ·     {}", text("pad")),
        };
        self.text(&label, 380, 19, 600, 0x191715);
        for i in 0..6 {
            let on = match stage {
                Stage::Ready => false,
                Stage::Phase(at) => i <= at,
                Stage::Release => true,
            };
            let v = if on { 0xd6d4d2 } else { 0x464443 };
            let x = p(235 + 33 * i as i32);
            self.rounded(
                RECT {
                    left: x,
                    top: p(146),
                    right: x + p(25),
                    bottom: p(149),
                },
                p(3),
                v,
                v,
            );
        }
        let color = format!(
            "#{:02X}{:02X}{:02X}",
            l.ink & 255,
            (l.ink >> 8) & 255,
            l.ink >> 16
        );
        self.text(
            &format!(
                "{w} × {h} px     ·     {color}     ·     {}",
                text("escape")
            ),
            452,
            14,
            400,
            0xbfbcb9,
        );
        self.text_at_close();
    }

    fn text_at_close(&self) {
        let l = self.layout;
        let x = l.w - l.px(37);
        let y = l.px(36);
        let d = l.px(14);
        self.rounded(
            RECT {
                left: x - d,
                top: y - d,
                right: x + d + 1,
                bottom: y + d + 1,
            },
            d * 2,
            0x343231,
            0x4b4948,
        );
        let r = l.px(5);
        // SAFETY: GDI clips the two strokes to this live memory surface.
        unsafe {
            SetDCPenColor(self.dc, 0xeeeae8);
            for dy in [0, 1] {
                MoveToEx(self.dc, x - r, y - r + dy, null_mut());
                LineTo(self.dc, x + r + 1, y + r + dy + 1);
                MoveToEx(self.dc, x - r, y + r + dy, null_mut());
                LineTo(self.dc, x + r + 1, y - r + dy - 1);
            }
        }
    }
}

pub(super) fn draw(target: HDC, layout: Layout, stage: Stage, lang: &str) -> bool {
    let Some(surface) = Surface::new(target, layout) else {
        return false;
    };
    surface.render(stage, lang);
    // SAFETY: the memory bitmap matches the client dimensions.
    unsafe { BitBlt(target, 0, 0, layout.w, layout.h, surface.dc, 0, 0, SRCCOPY) != 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::Detector;

    fn offscreen(layout: Layout) -> Surface {
        // SAFETY: use the screen DC only to select a compatible pixel format.
        // We never read from it or display anything on the desktop.
        unsafe {
            let screen = GetDC(null_mut());
            assert!(!screen.is_null());
            let surface = Surface::new(screen, layout);
            ReleaseDC(null_mut(), screen);
            surface.unwrap()
        }
    }

    #[test]
    fn rendered_pixels_reach_the_real_detector_at_native_scale() {
        for (dpi, lang, rgb) in [
            (96, "ru", [250, 100, 242]),
            (120, "de", [1, 0, 0]),
            (144, "ja", [255, 255, 255]),
            (192, "en", [121, 171, 33]),
        ] {
            let detector = Detector::new(rgb, 32);
            let (x, y, w, h) = (-991, 551, 5, 8);
            let l = Layout::new((-1920, 0, 1920, 1200), (x, y, w, h), dpi, &detector).unwrap();
            let target = offscreen(l);
            for stage in std::iter::once(Stage::Ready)
                .chain((0..6).map(Stage::Phase))
                .chain([Stage::Release])
            {
                assert!(draw(target.dc, l, stage, lang));
                let mut zone = Vec::new();
                for dy in 0..h {
                    for dx in 0..=w {
                        // SAFETY: these are in-bounds reads of our own memory bitmap.
                        let ink = unsafe { GetPixel(target.dc, x - l.x + dx, y - l.y + dy) };
                        let center = stage.center() && dx == w / 2 && dy == h / 2;
                        let outside = stage == Stage::Phase(1) && dx == w && dy == h / 2;
                        assert_eq!(
                            ink,
                            if center || outside {
                                l.ink
                            } else {
                                l.background
                            }
                        );
                        if dx != w {
                            let [r, g, b, _] = ink.to_le_bytes();
                            zone.extend_from_slice(&[b, g, r, 255]);
                        }
                    }
                }
                assert_eq!(detector.matching_pixels(&zone), usize::from(stage.center()));
                assert_eq!(l.center_matches(&zone), stage.center());
            }
        }
    }

    #[test]
    #[ignore = "optional offscreen render for visual QA"]
    fn export_pixel_preview() {
        let dir = std::path::PathBuf::from(std::env::var_os("SILUNE_PIXEL_PREVIEW_DIR").unwrap());
        let l = Layout::new(
            (0, 0, 1920, 1080),
            (958, 536, 5, 8),
            96,
            &Detector::new([250, 100, 250], 70),
        )
        .unwrap();
        for (name, stage, lang) in [
            ("ready", Stage::Ready, "ru"),
            ("center", Stage::Phase(2), "ru"),
            ("done", Stage::Release, "ru"),
            ("de", Stage::Ready, "de"),
        ] {
            let target = offscreen(l);
            assert!(draw(target.dc, l, stage, lang));
            let mut pixels = vec![0u8; (4 * l.w * l.h) as usize];
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = l.w;
            info.bmiHeader.biHeight = -l.h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            // SAFETY: read our deselected bitmap as top-down BGRA with stride 4*w.
            unsafe {
                SelectObject(target.dc, target.old);
                assert_eq!(
                    GetDIBits(
                        target.dc,
                        target.bitmap,
                        0,
                        l.h as u32,
                        pixels.as_mut_ptr().cast(),
                        &mut info,
                        DIB_RGB_COLORS
                    ),
                    l.h
                );
            }
            std::fs::write(dir.join(format!("lab-{name}-{}x{}.bgra", l.w, l.h)), pixels).unwrap();
        }
    }
}
