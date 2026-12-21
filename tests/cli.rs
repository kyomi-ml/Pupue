//! End-to-end checks for the native binary's offline CLI surface.

use std::fs;
use std::process::Command;

use pupue::{config, integrity};

fn exe() -> &'static str {
    env!("CARGO_BIN_EXE_pupue")
}

#[test]
fn version_and_help_are_available() {
    let version = Command::new(exe()).arg("--version").output().unwrap();
    assert!(version.status.success());
    let text = String::from_utf8_lossy(&version.stdout);
    assert!(text.contains("Pupue 4.0.0"), "{text}");
    assert!(text.contains(pupue::VERSION));

    let help = Command::new(exe()).arg("--help").output().unwrap();
    assert!(help.status.success());
    let text = String::from_utf8_lossy(&help.stdout);
    for flag in [
        "--dry-run",
        "--selftest",
        "--flash",
        "--mouse-bench",
        "--profile-history",
        "--compare-reports",
    ] {
        assert!(text.contains(flag), "help lacks {flag}");
    }
}

#[test]
fn selftest_accepts_a_valid_sealed_profile() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let data = integrity::seal(&config::defaults());
    fs::write(&path, serde_json::to_vec_pretty(&data).unwrap()).unwrap();
    let out = Command::new(exe())
        .args(["--config", path.to_str().unwrap(), "--selftest"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    for expected in [
        "Primary profile: OK",
        "Seal: OK",
        "Codec: OK",
        "Detector: OK",
        "selftest: OK",
    ] {
        assert!(stdout.contains(expected), "missing {expected} in {stdout}");
    }
}

#[test]
fn selftest_rejects_a_tampered_seal_without_touching_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let mut data = integrity::seal(&config::defaults());
    data.insert("zone".into(), serde_json::json!(9));
    fs::write(&path, serde_json::to_vec_pretty(&data).unwrap()).unwrap();
    let before = fs::read(&path).unwrap();
    let out = Command::new(exe())
        .args(["--config", path.to_str().unwrap(), "--selftest"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Seal: FAILED"), "{stdout}");
    assert_eq!(
        fs::read(&path).unwrap(),
        before,
        "selftest must be read-only"
    );
}

#[test]
fn profile_history_on_an_empty_temp_folder_has_a_readable_answer() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("config.json");
    let out = Command::new(exe())
        .args(["--config", profile.to_str().unwrap(), "--profile-history"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("История") || stdout.contains("ревизий"),
        "{stdout}"
    );
    assert!(
        !profile.exists(),
        "reading history must not create a profile"
    );
}

#[test]
fn missing_compare_files_fail_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("missing-before.txt");
    let b = dir.path().join("missing-after.txt");
    let out = Command::new(exe())
        .args([
            "--compare-reports",
            a.to_str().unwrap(),
            b.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Cannot compare reports"), "{stderr}");
}
