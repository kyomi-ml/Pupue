//! Embed the application icon (tray + Explorer) and Windows version metadata
//! into the single exe via the Windows SDK resource compiler.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn kit_rc_candidates() -> Vec<PathBuf> {
    let mut roots = vec![
        PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin"),
        PathBuf::from(r"C:\Program Files\Windows Kits\10\bin"),
    ];
    roots.retain(|root| root.is_dir());
    let mut found = Vec::new();
    for root in roots {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        versions.sort();
        versions.reverse();
        for version in versions {
            let candidate = version.join("x64").join("rc.exe");
            if candidate.is_file() {
                found.push(candidate);
            }
        }
    }
    found
}

#[path = "src/product_version.rs"]
mod product_version;

fn main() {
    println!("cargo:rerun-if-changed=packaging/version-map.txt");
    println!("cargo:rerun-if-changed=src/product_version.rs");
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let resource = out_dir.join("pupue-resource.res");
    // ProductVersion follows the public version. FileVersion must also
    // upgrade the installed 7.x EXE during an in-place MSI migration.
    let msi = product_version::windows_version(env!("CARGO_PKG_VERSION"))
        .expect("Register this product line in packaging/version-map.txt");
    println!("cargo:rustc-env=SILUNE_MSI_VERSION={msi}");
    let file = format!("{msi}.0");
    let version = concat!(
        env!("CARGO_PKG_VERSION_MAJOR"),
        ".",
        env!("CARGO_PKG_VERSION_MINOR"),
        ".",
        env!("CARGO_PKG_VERSION_PATCH"),
        ".0"
    );
    let rc = out_dir.join("silune.rc");
    let source = include_str!("assets/app.rc")
        .replace("SILUNE_FILE_TUPLE", &file.replace('.', ","))
        .replace("SILUNE_FILE_STRING", &file)
        .replace("SILUNE_VERSION_TUPLE", &version.replace('.', ","))
        .replace("SILUNE_VERSION_STRING", version);
    std::fs::write(&rc, source).expect("write versioned Silune Windows resources");

    let mut candidates: Vec<OsString> = Vec::new();
    if let Some(explicit) = env::var_os("RC") {
        candidates.push(explicit);
    }
    candidates.push(OsString::from("rc.exe"));
    candidates.extend(kit_rc_candidates().into_iter().map(Into::into));

    let mut errors = Vec::new();
    for candidate in &candidates {
        let attempt = Command::new(candidate)
            .arg("/nologo")
            .arg("/fo")
            .arg(&resource)
            .arg(&rc)
            .current_dir(&manifest)
            .status();
        match attempt {
            Ok(status) if status.success() => {
                println!("cargo:rustc-link-arg-bins={}", resource.display());
                return;
            }
            Ok(status) => errors.push(format!("{}: exit {}", candidate.to_string_lossy(), status)),
            Err(error) => errors.push(format!("{}: {error}", candidate.to_string_lossy())),
        }
    }
    panic!(
        "cannot compile assets/app.rc with rc.exe (install Windows SDK or set RC): {}",
        errors.join("; ")
    );
}
