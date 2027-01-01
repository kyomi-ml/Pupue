//! A display handle is session-local and can be reused. Remember the monitor
//! interface fingerprint, never a screen number, a window title or a raw handle.
use super::{Source, Target};
use crate::convert::Crop;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::EDD_GET_DEVICE_INTERFACE_NAME;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Method {
    Auto,
    Wgc,
    Dxgi,
}

impl Target {
    pub(crate) fn display(self) -> Option<(usize, Method)> {
        match self {
            Self::Auto { handle } => Some((handle, Method::Auto)),
            Self::Monitor { handle } => Some((handle, Method::Wgc)),
            Self::Duplicate { handle } => Some((handle, Method::Dxgi)),
            Self::Window { .. } | Self::Displays { .. } => None,
        }
    }
}

impl Method {
    fn target(self, handle: usize) -> Target {
        match self {
            Self::Wgc => Target::Monitor { handle },
            Self::Dxgi => Target::Duplicate { handle },
            Self::Auto => Target::Auto { handle },
        }
    }
}

pub(crate) fn identity(handle: usize) -> Option<[u8; 32]> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: MONITORINFO is the leading field of the extended structure.
    // The device name and DISPLAY_DEVICEW storage outlive the enumeration.
    unsafe {
        if handle == 0
            || !GetMonitorInfoW(HMONITOR(handle as _), &mut info.monitorInfo).as_bool()
            || !info.szDevice.contains(&0)
        {
            return None;
        }
        let mut id = None;
        for i in 0..32 {
            let mut device = DISPLAY_DEVICEW {
                cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            if !EnumDisplayDevicesW(
                PCWSTR(info.szDevice.as_ptr()),
                i,
                &mut device,
                EDD_GET_DEVICE_INTERFACE_NAME,
            )
            .as_bool()
            {
                return id;
            }
            if !device.StateFlags.contains(DISPLAY_DEVICE_ACTIVE) {
                continue;
            }
            if id.is_some() {
                return None;
            } // ambiguous clone topology
            let end = device.DeviceID.iter().position(|v| *v == 0)?;
            let name = String::from_utf16(&device.DeviceID[..end]).ok()?;
            if name.trim().is_empty() {
                return None;
            }
            id = Some(Sha256::digest(name.to_ascii_lowercase().as_bytes()).into());
        }
    }
    None
}

/// Frame acquisition can start well after the UI selected its HMONITOR.
/// Check both sides of creation, including a deferred DXGI to WGC switch.
pub(crate) fn checked_open<T>(
    target: Option<Target>,
    expected: Option<[u8; 32]>,
    open: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let Some(key) = expected else { return open() };
    let (handle, _) = target
        .and_then(Target::display)
        .context("Choose the display again")?;
    open_matching(key, || identity(handle), open)
}

fn open_matching<T>(
    key: [u8; 32],
    current: impl Fn() -> Option<[u8; 32]>,
    open: impl FnOnce() -> Result<T>,
) -> Result<T> {
    ensure!(current() == Some(key), "The selected monitor changed");
    let session = open()?;
    ensure!(current() == Some(key), "The selected monitor changed");
    Ok(session)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Saved {
    pub id: [u8; 32],
    method: Method,
    dimensions: (u32, u32),
    // A missing field must never turn a saved region into the full display.
    // Explicit null is the full-display selection.
    #[serde(deserialize_with = "Option::deserialize")]
    crop: Option<Crop>,
    #[serde(default)]
    pub startup: bool,
    #[serde(default)]
    pub system_audio: bool,
}
impl Saved {
    pub fn from_source(source: &Source, crop: Option<Crop>) -> Result<Self> {
        let (handle, method) = source.target.display().context("Select a single display")?;
        let id = identity(handle).context("Windows did not supply a unique monitor identity")?;
        let dimensions = source.target.dimensions()?;
        if let Some(region) = crop {
            region.checked(dimensions.0, dimensions.1)?;
        }
        Ok(Self {
            id,
            method,
            dimensions,
            crop,
            startup: false,
            system_audio: false,
        })
    }

    fn match_one(&self, list: impl IntoIterator<Item = (Source, [u8; 32])>) -> Option<Source> {
        let mut matches = list.into_iter().filter(|(_, key)| key == &self.id);
        let mut source = matches.next()?.0;
        if matches.next().is_some() {
            return None;
        }
        source.target = self.method.target(source.target.display()?.0);
        Some(source)
    }
    pub fn resolve(&self) -> Result<(Source, (u32, u32), Option<Crop>)> {
        let monitors = super::monitors()?
            .into_iter()
            .filter_map(|s| Some((s.clone(), identity(s.target.display()?.0)?)));
        let source = self
            .match_one(monitors)
            .context("Reconnect or select the saved display")?;
        let size = source.target.dimensions()?;
        ensure!(
            self.crop.is_none() || size == self.dimensions,
            "Review the saved capture area after the resolution change"
        );
        if let Some(region) = self.crop {
            region.checked(size.0, size.1)?;
        }
        Ok((source, size, self.crop))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn source(handle: usize, key: u8) -> (Source, [u8; 32]) {
        (
            Source {
                label: "Display".into(),
                target: Target::Monitor { handle },
            },
            [key; 32],
        )
    }
    #[test]
    fn rebind_by_identity_only() {
        for method in [Method::Auto, Method::Wgc, Method::Dxgi] {
            let saved = Saved {
                id: [1; 32],
                method,
                dimensions: (1920, 1080),
                crop: None,
                startup: false,
                system_audio: false,
            };
            assert_eq!(
                saved
                    .match_one([source(2, 2), source(3, 1)])
                    .unwrap()
                    .target,
                method.target(3)
            );
            assert!(saved.match_one([source(1, 2)]).is_none());
            assert!(saved.match_one([source(5, 1), source(6, 1)]).is_none());
            assert!(!serde_json::to_string(&saved).unwrap().contains("handle"));
        }
    }
    #[test]
    fn saved_region_requires_an_explicit_crop_field() -> Result<()> {
        let saved = Saved {
            id: [1; 32],
            method: Method::Auto,
            dimensions: (1920, 1080),
            crop: Some(Crop {
                x: 10,
                y: 12,
                width: 100,
                height: 64,
            }),
            startup: true,
            system_audio: false,
        };
        let mut data = serde_json::to_value(&saved)?;
        assert_eq!(serde_json::from_value::<Saved>(data.clone())?, saved);
        data.as_object_mut().unwrap().remove("crop");
        assert!(serde_json::from_value::<Saved>(data.clone()).is_err());
        data["crop"] = serde_json::Value::Null;
        assert!(serde_json::from_value::<Saved>(data)?.crop.is_none());
        Ok(())
    }

    #[test]
    fn replacement_display_cannot_receive_an_open_session() {
        let key = [1; 32];
        for changed in [Some([2; 32]), None] {
            let current = std::cell::Cell::new(changed);
            assert!(open_matching(
                key,
                || current.get(),
                || -> Result<()> { panic!("stale handle") }
            )
            .is_err());
            current.set(Some(key));
            assert!(open_matching(
                key,
                || current.get(),
                || {
                    current.set(changed);
                    Ok(())
                }
            )
            .is_err());
        }
        assert!(open_matching(key, || Some(key), || Ok(())).is_ok());
    }

    #[test]
    fn window_never_becomes_a_display() {
        assert_eq!(Target::Window { handle: 1, pid: 2 }.display(), None);
        assert!(identity(0).is_none());
    }
}
