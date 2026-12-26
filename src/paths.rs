//! Configuration and log locations for the native Windows build.
//!
//! Source/debug runs use the repository (or executable) sidecar like the Python
//! source mode. Release builds prefer an adjacent config, then the per-user
//! profile in %LOCALAPPDATA%\Pupue, then a bundled template. Environment
//! overrides (PUPUE_APP_DIR, PUPUE_DATA_DIR, PUPUE_BUNDLE_DIR) keep tests and
//! portable installations isolated.

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::config;

pub const CONFIG_NAME: &str = "config.json";
pub const LOG_NAME: &str = "pupue.log";

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn debug_source_mode() -> bool {
    cfg!(debug_assertions)
}

/// Folder the application treats as its own (where a sidecar config lives).
pub fn app_dir() -> PathBuf {
    if let Some(path) = env_path("PUPUE_APP_DIR") {
        return path;
    }
    if debug_source_mode() {
        return PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Folder that holds read-only resources shipped with the application.
pub fn bundle_dir() -> PathBuf {
    env_path("PUPUE_BUNDLE_DIR").unwrap_or_else(app_dir)
}

#[allow(dead_code)]
fn local_app_data() -> Option<PathBuf> {
    let values = [
        std::env::var_os("LOCALAPPDATA"),
        std::env::var_os("PUPUE_DATA_DIR"),
    ];
    for value in values.into_iter().flatten() {
        let path = PathBuf::from(value);
        if path.is_absolute() {
            return Some(path);
        }
    }
    None
}

/// Per-user data directory (%LOCALAPPDATA%\Pupue). Falls back to app_dir().
pub fn app_data_dir() -> PathBuf {
    if let Some(path) = env_path("PUPUE_DATA_DIR") {
        if path.is_absolute() {
            return path;
        }
    }
    match std::env::var_os("LOCALAPPDATA") {
        Some(base) if !base.is_empty() => {
            let base = PathBuf::from(base);
            if base.is_absolute() {
                return base.join("Pupue");
            }
            app_dir()
        }
        _ => app_dir(),
    }
}

/// The reports directory used by diagnostics, journals and mouse benches.
pub fn reports_dir() -> PathBuf {
    app_data_dir().join("reports")
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn backup_path(path: &Path) -> PathBuf {
    with_suffix(path, ".bak")
}

fn last_good_path(path: &Path) -> PathBuf {
    with_suffix(path, ".last-good")
}

fn has_config(path: &Path) -> bool {
    path.is_file() || backup_path(path).is_file() || last_good_path(path).is_file()
}

fn writable(target: &Path) -> bool {
    if target.exists() {
        return fs::OpenOptions::new().append(true).open(target).is_ok();
    }
    let Some(parent) = target.parent() else {
        return false;
    };
    if !parent.is_dir() {
        return false;
    }
    let probe = parent.join(format!(
        ".pupue-write-{}-{}.tmp",
        std::process::id(),
        timestamp_key()
    ));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(mut file) => {
            let _ = file.write_all(b"");
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn timestamp_key() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn seed_content(path: &Path) -> Option<Vec<u8>> {
    for file in [path.to_path_buf(), backup_path(path)] {
        if let Ok(content) = config::read_file(&file) {
            if config::decode_config(&content, false).is_ok() {
                return Some(content);
            }
        }
    }
    None
}

fn seed_profile(profile: &Path, content: &[u8]) -> bool {
    // Best effort: copy the exact bytes once and never overwrite a profile.
    if let Some(parent) = profile.parent() {
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let Ok(_lock) = config::ProfileLock::acquire(profile) else {
        return false;
    };
    if has_config(profile) {
        return true;
    }
    let written = config::replace_file(profile, content).is_ok();
    if written {
        let _ = crate::privacy::restrict_acl(profile);
    }
    written
}

/// The per-user profile in %LOCALAPPDATA%\Pupue is the single source of truth
/// for release builds. On first launch it is seeded from the portable defaults
/// compiled into the exe; the exe folder is never used for writable config.
/// Source/debug runs still use the repository sidecar for development/tests.
pub fn config_path(name: &str) -> PathBuf {
    let sidecar = app_dir().join(name);
    if debug_source_mode() {
        return sidecar;
    }
    let profile = app_data_dir().join(name);
    if has_config(&profile) {
        return profile;
    }
    if seed_profile(&profile, crate::embedded::DEFAULT_CONFIG) {
        return profile;
    }
    // Last-resort compatibility with an external template bundle, if the
    // AppData folder itself is unusable.
    let bundled = bundle_dir().join(name);
    if let Some(content) = seed_content(&bundled) {
        if seed_profile(&profile, &content) {
            return profile;
        }
        return bundled;
    }
    profile
}

pub fn update_profile_field(
    profile: &Path,
    key: &str,
    value: Value,
) -> Result<(), config::ConfigError> {
    let path = profile.to_path_buf();
    if debug_source_mode() {
        // Source mode allows editing the sidecar; bundled resources are only
        // read-only when they live outside app_dir in a release build.
    } else {
        let bundle = fs::canonicalize(bundle_dir()).unwrap_or_else(|_| bundle_dir());
        let app = fs::canonicalize(app_dir()).unwrap_or_else(|_| app_dir());
        let resolved = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if bundle != app && resolved.starts_with(&bundle) {
            return Err(config::ConfigError::Permission(
                "profile is bundled".to_string(),
            ));
        }
    }
    if !path.is_file() || !writable(&path) {
        return Err(config::ConfigError::Permission(
            "profile is unavailable for editing".to_string(),
        ));
    }
    config::update_profile_field(&path, key, value)
}

/// Writable log path. An absolute setting wins; relative names always live in
/// the per-user data directory so MSI upgrades/uninstalls cannot delete logs
/// and privacy documentation matches reality. Never use an ephemeral bundle.
pub fn log_path(name: &str) -> PathBuf {
    let path = Path::new(name);
    if path.is_absolute() {
        return path.to_path_buf();
    }
    app_data_dir().join(name)
}

/// Resolve a path-looking config value (absolute stays absolute).
pub fn settings_path(value: &str, default: &str) -> PathBuf {
    let name = if value.is_empty() { default } else { value };
    if Path::new(name).is_absolute() {
        PathBuf::from(name)
    } else {
        log_path(name)
    }
}

/// Short human-readable description used by the banner / diagnostics.
pub fn describe() -> String {
    format!(
        "native, app={}, bundle={}, data={}",
        app_dir().display(),
        bundle_dir().display(),
        app_data_dir().display()
    )
}

/// A bundled profile must not be edited in place.
pub fn is_bundled(profile: &Path) -> bool {
    let bundle = fs::canonicalize(bundle_dir()).unwrap_or_else(|_| bundle_dir());
    let app = fs::canonicalize(app_dir()).unwrap_or_else(|_| app_dir());
    let resolved = fs::canonicalize(profile).unwrap_or_else(|_| profile.to_path_buf());
    bundle != app && resolved.starts_with(bundle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffix_helpers_match_python_names() {
        let p = Path::new("C:\\x\\config.json");
        assert_eq!(backup_path(p), PathBuf::from("C:\\x\\config.json.bak"));
        assert_eq!(
            last_good_path(p),
            PathBuf::from("C:\\x\\config.json.last-good")
        );
    }

    #[test]
    fn debug_build_uses_repo_sidecar() {
        let path = config_path(CONFIG_NAME);
        assert!(path.ends_with("config.json"));
        assert_eq!(
            path.parent().unwrap(),
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        );
    }

    #[test]
    fn relative_logs_live_in_user_data_directory() {
        assert_eq!(log_path("pupue.log"), app_data_dir().join("pupue.log"));
        let absolute = PathBuf::from("C:\\logs\\custom.log");
        assert_eq!(log_path("C:\\logs\\custom.log"), absolute);
    }
}
