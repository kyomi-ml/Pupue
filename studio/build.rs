//! Optional camera MSI is produced first by scripts/build_camera.ps1.
//! Ordinary cargo builds without a payload still support the installed source.
fn main() {
    println!("cargo:rerun-if-env-changed=SILUNE_CAMERA_MSI");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(bundled_camera)");
    if let Some(value) = std::env::var_os("SILUNE_CAMERA_MSI") {
        let path = std::path::Path::new(&value);
        assert!(
            path.is_absolute()
                && path.file_name().and_then(|n| n.to_str()) == Some("SiluneCamera.msi"),
            "Build the camera component before packaging"
        );
        let blob = std::fs::read(path).expect("camera MSI unavailable");
        assert!(
            (32768..=16 * 1024 * 1024).contains(&blob.len())
                && blob.starts_with(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]),
            "Invalid camera package"
        );
        println!("cargo:rerun-if-changed={}", path.display());
        println!("cargo:rustc-cfg=bundled_camera");
    }
}
