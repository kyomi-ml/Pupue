//! Store only user moves/resizes. A temporary presentation must not become
//! the default after a restart. Coordinates are physical screen pixels.
use super::preferences::CompactSize;
use std::path::Path;
use windows::Win32::{
    Foundation::RECT,
    Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONULL},
    UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
};

/// A missing size is the old 5.0.0 frame("mini") request. Keep it working
/// even with an older client while new clients can choose any widget size.
pub(super) fn widget_rect(
    anchor: RECT,
    work: RECT,
    dpi: u32,
    size: Option<CompactSize>,
    snap: bool,
) -> Option<RECT> {
    let (width, height) = match size {
        Some(CompactSize::Nano) => (220, 48),
        Some(CompactSize::Mini) => (320, 112),
        Some(CompactSize::Compact) => (385, 220),
        None => (385, 240),
    };
    let scaled = |n: i32| (n * dpi.clamp(96, 960) as i32 + 48) / 96;
    let axis = |pos: i32, min: i32, end: i32, length: i32| {
        let available = end.checked_sub(min)?;
        if available < 1 {
            return None;
        }
        let span = scaled(length).min(available);
        let max = end - span;
        let mut start = pos.clamp(min, max);
        if snap {
            if start - min <= scaled(10) {
                start = min;
            } else if max - start <= scaled(10) {
                start = max;
            }
        }
        Some((start, start + span))
    };
    let (left, right) = axis(anchor.left, work.left, work.right, width)?;
    let (top, bottom) = axis(anchor.top, work.top, work.bottom, height)?;
    Some(RECT {
        left,
        top,
        right,
        bottom,
    })
}

#[derive(Clone, Copy, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Placement {
    rect: [i32; 4],
    dpi: u32,
}
impl Placement {
    pub fn from_window(r: RECT, dpi: u32) -> Self {
        Self {
            rect: [r.left, r.top, r.right, r.bottom],
            dpi,
        }
    }
    pub(super) fn rect(self) -> Option<RECT> {
        let [left, top, right, bottom] = self.rect;
        if !(72..=960).contains(&self.dpi)
            || !(362..=65536).contains(&right.checked_sub(left)?)
            || !(216..=65536).contains(&bottom.checked_sub(top)?)
        {
            return None;
        }
        Some(RECT {
            left,
            top,
            right,
            bottom,
        })
    }
    fn fit(self, work: RECT, dpi: u32) -> Option<RECT> {
        let rect = self.rect()?;
        if !(72..=960).contains(&dpi)
            || work.right - work.left < 362
            || work.bottom - work.top < 216
        {
            return None;
        }
        let scaled =
            |px: i32| (f64::from(px) * f64::from(dpi) / f64::from(self.dpi)).round() as i32;
        let width = scaled(rect.right - rect.left).clamp(362, work.right - work.left);
        let height = scaled(rect.bottom - rect.top).clamp(216, work.bottom - work.top);
        let left = rect.left.clamp(work.left, work.right - width);
        let top = rect.top.clamp(work.top, work.bottom - height);
        Some(RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        })
    }
    pub fn save(self, data: &Path) -> Result<(), String> {
        self.rect().ok_or("Некорректный размер окна")?;
        let bytes = serde_json::to_vec(&self).map_err(|e| e.to_string())?;
        crate::config::replace_file(&data.join("silune-window.json"), &bytes)
            .map_err(|e| e.to_string())
    }
    pub fn restore(data: &Path) -> Option<RECT> {
        let bytes =
            crate::safeio::read_limited(&data.join("silune-window.json"), 8192, false).ok()?;
        let saved: Self = serde_json::from_slice(&bytes).ok()?;
        let rect = saved.rect()?;
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut x, mut y) = (0, 0);
        // All pointers refer to stack values alive for the duration of these
        // synchronous queries. A detached monitor falls back to initial layout.
        unsafe {
            let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONULL);
            if monitor.is_invalid() || !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return None;
            }
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).ok()?;
        }
        saved.fit(info.rcWork, x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn widgets_fit_secondary_monitor_and_snap_only_after_drag() {
        let work = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1040,
        };
        let mouse = RECT {
            left: -1916,
            top: 850,
            right: 0,
            bottom: 0,
        };
        for (size, width, height) in [
            (None, 385, 240),
            (Some(CompactSize::Nano), 220, 48),
            (Some(CompactSize::Mini), 320, 112),
            (Some(CompactSize::Compact), 385, 220),
        ] {
            let r = widget_rect(mouse, work, 96, size, false).unwrap();
            assert_eq!(r.left, -1916);
            assert_eq!((r.right - r.left, r.bottom - r.top), (width, height));
            assert!(r.bottom <= work.bottom);
            let scaled = widget_rect(mouse, work, 192, size, true).unwrap();
            assert_eq!(scaled.left, -1920);
            assert_eq!(
                (scaled.right - scaled.left, scaled.bottom - scaled.top),
                (2 * width, 2 * height)
            );
        }
        assert!(widget_rect(mouse, RECT::default(), 96, None, true).is_none());
    }
    #[test]
    fn keeps_window_in_work_area_across_dpi_and_topology_changes() {
        let old = Placement {
            rect: [-910, 690, -110, 1190],
            dpi: 96,
        };
        let work = RECT {
            left: -1600,
            top: 0,
            right: 0,
            bottom: 960,
        };
        let next = old.fit(work, 144).unwrap();
        assert_eq!(
            (next.left, next.top, next.right, next.bottom),
            (-1200, 210, 0, 960)
        );
        let next = old.fit(work, 192).unwrap();
        assert_eq!(
            (next.left, next.top, next.right, next.bottom),
            (-1600, 0, 0, 960)
        );
        assert!(Placement { dpi: 0, ..old }.fit(work, 96).is_none());
        assert!(Placement {
            rect: [i32::MIN, 0, 1, 1],
            dpi: 96
        }
        .rect()
        .is_none());
    }
    #[test]
    fn position_roundtrips_and_invalid_files_are_ignored() {
        let data = tempfile::tempdir().unwrap();
        let file = data.path().join("silune-window.json");
        let p = Placement {
            rect: [0, 0, 888, 576],
            dpi: 96,
        };
        p.save(data.path()).unwrap();
        let read: Placement = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(p.rect, read.rect);
        std::fs::write(&file, b"{").unwrap();
        assert!(Placement::restore(data.path()).is_none());
    }
}
