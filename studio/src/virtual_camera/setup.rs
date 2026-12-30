//! The main installer never invokes this code. Only an explicit setup
//! confirmation may install or remove the fixed, embedded system component.
use anyhow::{bail, ensure, Result};
use std::io::Write;
use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt};
use std::ptr::null_mut;
use std::sync::Mutex;
use windows_sys::{core::w, Win32::System::ApplicationInstallationAndServicing::*};

#[cfg(bundled_camera)]
const PACKAGE: &[u8] = include_bytes!(env!("SILUNE_CAMERA_MSI"));
#[cfg(not(bundled_camera))]
const PACKAGE: &[u8] = &[];

const PRODUCT: windows_sys::core::PCWSTR = w!("{8456E342-43C5-4242-84D5-3D9CAD149FFE}");
static SERIAL: Mutex<()> = Mutex::new(());
pub(crate) fn installed() -> bool {
    // SAFETY: the MSI product GUID is a static, null-terminated constant.
    unsafe { MsiQueryProductStateW(PRODUCT) == INSTALLSTATE_DEFAULT }
}
pub(crate) fn available() -> bool {
    !PACKAGE.is_empty()
}

struct InstallerUi(INSTALLUILEVEL);
impl Drop for InstallerUi {
    fn drop(&mut self) {
        // SAFETY: the process-wide UI setting was changed under SERIAL.
        unsafe {
            MsiSetInternalUI(self.0, null_mut());
        }
    }
}
pub(crate) fn change(add: bool) -> Result<bool> {
    let _guard = SERIAL
        .try_lock()
        .map_err(|_| anyhow::anyhow!("Camera setup busy"))?;
    ensure!(
        add != installed(),
        "Camera installation changed. Review it again"
    );
    let mut path = Vec::new();
    let mut temp = None;
    let mut pinned = None;
    if add {
        ensure!(
            available() && super::supported(),
            "Use the packaged Windows 11 build"
        );
        let mut file = tempfile::Builder::new()
            .prefix("Silune-Camera-")
            .suffix(".msi")
            .tempfile()?;
        file.write_all(PACKAGE)?;
        file.as_file().sync_all()?;
        let name = file.into_temp_path();
        // Pin the completed payload read-only while the elevation prompt is
        // open. Never accept a path, installer options or product ID from UI.
        let mut guard = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&name)?;
        use std::io::Read;
        let mut copy = Vec::new();
        (&mut guard)
            .take(PACKAGE.len() as u64 + 1)
            .read_to_end(&mut copy)?;
        ensure!(copy == PACKAGE, "Camera component verification failed");
        path.extend(name.as_os_str().encode_wide().chain([0]));
        temp = Some(name);
        pinned = Some(guard);
    }
    // SAFETY: Windows Installer handles elevation and rollback. The temporary
    // package stays open read-only through this synchronous call. Removal uses
    // the product code of this optional package, never the main application.
    let code = unsafe {
        let previous = MsiSetInternalUI(INSTALLUILEVEL_NONE | INSTALLUILEVEL_UACONLY, null_mut());
        ensure!(
            previous != INSTALLUILEVEL_NOCHANGE,
            "Windows Installer unavailable"
        );
        let _restore = InstallerUi(previous);
        if add {
            MsiInstallProductW(
                path.as_ptr(),
                w!("REBOOT=ReallySuppress MSIRESTARTMANAGERCONTROL=Disable"),
            )
        } else {
            MsiConfigureProductExW(
                PRODUCT,
                INSTALLLEVEL_DEFAULT,
                INSTALLSTATE_ABSENT,
                w!("REBOOT=ReallySuppress MSIRESTARTMANAGERCONTROL=Disable"),
            )
        }
    };
    drop(pinned);
    drop(temp);
    match code {
        0 => {
            ensure!(installed() == add, "Camera component status changed");
            Ok(false)
        }
        3010 => Ok(true),
        1602 | 1223 => bail!("Camera setup cancelled"),
        _ => bail!("Camera setup failed (Windows Installer {code})"),
    }
}
