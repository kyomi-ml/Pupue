//! The UI receives transient list tokens and labels. Device IDs, process paths
//! and creation times stay in the native controller.
use super::*;
use std::collections::BTreeSet;
use windows::Win32::{Devices::FunctionDiscovery::PKEY_Device_FriendlyName, System::Threading::*};

#[derive(Clone, Debug)]
pub struct Choice {
    pub label: String,
    pub endpoint: Endpoint,
    pub created: Option<u64>,
}

pub fn process(pid: u32) -> Result<(String, u64)> {
    let (path, stamp) = process_image(pid)?;
    let name = std::path::Path::new(&path)
        .file_name()
        .context("Application name unavailable")?
        .to_string_lossy()
        .into_owned();
    Ok((name, stamp))
}

/// An exact executable path and process creation time for local matching only.
pub(crate) fn process_image(pid: u32) -> Result<(String, u64)> {
    ensure!(pid > 4, "Invalid audio application");
    // SAFETY: this read-only handle lives for the two queries, including all
    // error paths. Only the file name is exposed as a temporary UI label.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
        let result = (|| -> Result<_> {
            let mut created = FILETIME::default();
            let mut exit = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            GetProcessTimes(handle, &mut created, &mut exit, &mut kernel, &mut user)?;
            let stamp = u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
            let mut path = [0u16; 2048];
            let mut n = path.len() as u32;
            QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(path.as_mut_ptr()),
                &mut n,
            )?;
            Ok((String::from_utf16(&path[..n as usize])?, stamp))
        })();
        CloseHandle(handle)?;
        result
    }
}
fn friendly(device: &IMMDevice) -> Result<String> {
    // SAFETY: the property and its allocated display string are released on
    // both success and failure. No pointer outlives its owning COM apartment.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ)?;
        let mut value = store.GetValue(&PKEY_Device_FriendlyName)?;
        let ptr = PropVariantToStringAlloc(&value);
        let _ = PropVariantClear(&mut value);
        let ptr = ptr?;
        let label = ptr.to_string();
        CoTaskMemFree(Some(ptr.0.cast()));
        Ok(label?)
    }
}
fn sessions(device: &IMMDevice, pids: &mut BTreeSet<u32>) -> Result<()> {
    // SAFETY: session enumeration never starts a capture stream.
    unsafe {
        let manager = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?;
        let list = manager.GetSessionEnumerator()?;
        for i in 0..list.GetCount()?.min(256) {
            let Ok(ctrl) = list
                .GetSession(i)
                .and_then(|s| s.cast::<IAudioSessionControl2>())
            else {
                continue;
            };
            if ctrl.GetState()? != AudioSessionStateExpired {
                if let Ok(pid) = ctrl.GetProcessId() {
                    pids.insert(pid);
                }
            }
        }
        Ok(())
    }
}
pub fn choices() -> Result<Vec<Choice>> {
    let _runtime = crate::mf::MediaRuntime::start()?;
    let enumerator = devices()?;
    let mut list = Vec::new();
    let mut pids = BTreeSet::new();
    for flow in [eCapture, eRender] {
        // SAFETY: enumerate only active endpoints while the apartment is live.
        unsafe {
            let devices = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
            for i in 0..devices.GetCount()?.min(64) {
                let Ok(device) = devices.Item(i) else {
                    continue;
                };
                let Ok(id) = endpoint_id(&device) else {
                    continue;
                };
                let Ok(label) = friendly(&device) else {
                    continue;
                };
                let endpoint = if flow == eCapture {
                    Endpoint::Input { id: Some(id) }
                } else {
                    let _ = sessions(&device, &mut pids);
                    Endpoint::Output { id: Some(id) }
                };
                list.push(Choice {
                    label,
                    endpoint,
                    created: None,
                });
            }
        }
    }
    for source in crate::capture::windows().unwrap_or_default() {
        if let crate::capture::Target::Window { pid, .. } = source.target {
            pids.insert(pid);
        }
    }
    for pid in pids
        .into_iter()
        .filter(|&p| p != std::process::id())
        .take(256)
    {
        if let Ok((label, created)) = process(pid) {
            list.push(Choice {
                label,
                endpoint: Endpoint::Application { pid },
                created: Some(created),
            });
        }
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_uses_stable_creation_time() {
        let pid = std::process::id();
        let (_, stamp) = process(pid).unwrap();
        assert_ne!(stamp, 0);
        assert_eq!(process(pid).unwrap().1, stamp);
        assert!(process(0).is_err());
    }
    #[test]
    #[ignore = "requires local multimedia devices"]
    fn enumerate_without_starting_capture() {
        let choices = choices().unwrap();
        assert!(choices.iter().all(|c| !c.label.is_empty()));
        for ty in ["input", "output", "app"] {
            let count = choices
                .iter()
                .filter(|s| {
                    matches!(
                        (ty, &s.endpoint),
                        ("input", Endpoint::Input { .. })
                            | ("output", Endpoint::Output { .. })
                            | ("app", Endpoint::Application { .. })
                    )
                })
                .count();
            println!("Available {ty} entries: {count}");
        }
    }
}
