//! Read-only capability information for the Windows distribution. No image,
//! external bundle discovery, registration or programmer is linked here.
pub const BUNDLED_USB: (u16, u16) = (0x1038, 0x1820);
pub const BOOTLOADER_ADDRESS: usize = 0x7000;
pub const UNAVAILABLE: &str = "Firmware is not included in the desktop-only edition.";

pub struct Desktop;
impl Desktop {
    pub fn summary(&self) -> &'static str {
        UNAVAILABLE
    }
    pub fn is_verified(&self) -> bool {
        false
    }
}

pub fn bundle_status() -> Desktop {
    Desktop
}
pub fn backup_folder() -> std::path::PathBuf {
    crate::paths::app_data_dir().join("firmware-backups")
}
pub fn show_notices() -> i32 {
    println!("Desktop-only edition. No firmware or programmer included.");
    0
}
pub fn show_usb() -> i32 {
    println!(
        "Default profile USB VID:PID {:04X}:{:04X} (no device queried)",
        BUNDLED_USB.0, BUNDLED_USB.1
    );
    0
}
