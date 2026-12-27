//! End-to-end checks for the native binary's offline CLI surface.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};

use pupue::{config, integrity};
use serde_json::json;

fn exe() -> &'static str {
    env!("CARGO_BIN_EXE_pupue")
}

/// Mutating CLI tests (and the single-writer guard test) must not overlap.
static MUTATING_CLI: Mutex<()> = Mutex::new(());

fn mutating_cli_lock() -> MutexGuard<'static, ()> {
    MUTATING_CLI
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A config plus a private data directory; the real profile is never touched.
fn isolated_profile_dir() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    fs::create_dir_all(&data_dir).unwrap();
    let path = dir.path().join("config.json");
    (dir, path, data_dir)
}

fn run_cli(args: &[&str], config_path: &Path, data_dir: &Path) -> Output {
    Command::new(exe())
        .args(args)
        .arg("--config")
        .arg(config_path)
        .env("PUPUE_DATA_DIR", data_dir)
        .output()
        .unwrap()
}

fn read_profile(path: &Path) -> serde_json::Map<String, serde_json::Value> {
    config::decode_config(&fs::read(path).unwrap(), false).unwrap()
}

fn backup_path(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.bak", path.display()))
}

#[test]
fn version_and_help_are_available() {
    let version = Command::new(exe()).arg("--version").output().unwrap();
    assert!(version.status.success());
    let text = String::from_utf8_lossy(&version.stdout);
    assert!(
        text.contains(concat!("Silune ", env!("CARGO_PKG_VERSION"))),
        "{text}"
    );
    assert!(text.contains(pupue::VERSION));

    let help = Command::new(exe()).arg("--help").output().unwrap();
    assert!(help.status.success());
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(text.contains("Silune"));
    assert!(!text.contains("Pupue"));
    for flag in [
        "--silune",
        "--dry-run",
        "--selftest",
        "--distribution-info",
        "--restore-desktop",
        "--mouse-bench",
        "--profile-history",
        "--compare-reports",
    ] {
        assert!(text.contains(flag), "help lacks {flag}");
    }
    for flag in [
        "--flash",
        "--rollback-firmware",
        "--create-point",
        "--register-board",
    ] {
        assert_eq!(
            text.contains(flag),
            !cfg!(feature = "desktop-only"),
            "wrong visibility for {flag}"
        );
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
fn history_only_recovery_does_not_seed_a_template() {
    let _guard = mutating_cli_lock();
    for restore in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("config.json");
        let mut old = config::defaults();
        old.insert("monitor".to_owned(), json!(3));
        let raw = config::encode_config(&integrity::seal(&old), true).unwrap();
        pupue::profile_history::archive(&profile, &raw).unwrap();
        let revision = pupue::profile_history::revisions(&profile).remove(0);
        let mut cmd = Command::new(exe());
        cmd.env("PUPUE_DATA_DIR", dir.path());
        if restore {
            cmd.arg("--restore-profile").arg(&revision.id);
        } else {
            cmd.arg("--repair-profile");
        }
        let result = cmd.output().unwrap();
        assert!(result.status.success(), "{:?}", result);
        let restored = read_profile(&profile);
        assert!(integrity::check(&restored).0);
        assert_eq!(restored["monitor"], 3);
        assert!(!backup_path(&profile).exists());
    }
}

#[cfg(feature = "desktop-only")]
#[test]
fn desktop_distribution_reports_capabilities_without_profile_initialization() {
    let dir = tempfile::tempdir().unwrap();
    let distribution = Command::new(exe())
        .arg("--distribution-info")
        .env("PUPUE_DATA_DIR", dir.path())
        .output()
        .unwrap();
    let info: serde_json::Value = serde_json::from_slice(&distribution.stdout).unwrap();
    assert_eq!(info["desktop_only"], true);
    assert_eq!(info["embedded_firmware"], false);
    assert_eq!(info["firmware_writer"], false);
    assert!(!dir.path().join("config.json").exists());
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

#[test]
fn aim_flags_reseal_a_valid_profile_with_v5() {
    let _lock = mutating_cli_lock();
    let (_dir, path, data_dir) = isolated_profile_dir();
    let sealed = integrity::seal(&config::defaults());
    let initial_seal = sealed[integrity::SEAL_FIELD].as_str().unwrap().to_string();
    assert!(initial_seal.starts_with("v5:"));
    fs::write(&path, serde_json::to_vec_pretty(&sealed).unwrap()).unwrap();

    let out = run_cli(&["--enable-aim"], &path, &data_dir);
    assert!(
        out.status.success(),
        "enable failed: {}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let enabled = read_profile(&path);
    assert_eq!(enabled["aim_enabled"], true);
    let enabled_seal = enabled[integrity::SEAL_FIELD].as_str().unwrap();
    assert!(enabled_seal.starts_with("v5:"), "{enabled_seal}");
    assert_ne!(enabled_seal, initial_seal);
    assert!(integrity::check(&enabled).0);

    let out = run_cli(&["--disable-aim"], &path, &data_dir);
    assert!(
        out.status.success(),
        "disable failed: {}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let disabled = read_profile(&path);
    assert_eq!(disabled["aim_enabled"], false);
    let disabled_seal = disabled[integrity::SEAL_FIELD].as_str().unwrap();
    assert!(disabled_seal.starts_with("v5:"), "{disabled_seal}");
    assert_ne!(disabled_seal, enabled_seal);
    assert!(integrity::check(&disabled).0);
}

#[test]
fn aim_flags_refuse_an_invalid_seal_without_writing() {
    let _lock = mutating_cli_lock();
    let (_dir, path, data_dir) = isolated_profile_dir();
    let mut tampered = integrity::seal(&config::defaults());
    tampered.insert("aim_enabled".into(), json!(true));
    let original = serde_json::to_vec_pretty(&tampered).unwrap();
    fs::write(&path, &original).unwrap();

    for flag in ["--enable-aim", "--disable-aim"] {
        let out = run_cli(&[flag], &path, &data_dir);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(1),
            "{flag} was not refused: {stderr}"
        );
        assert!(stderr.contains("--seal-config"), "{flag}: {stderr}");
        assert_eq!(
            fs::read(&path).unwrap(),
            original,
            "{flag} changed the profile"
        );
        assert!(!backup_path(&path).exists(), "{flag} created a backup");
    }
}

#[test]
fn enable_aim_seals_an_unsealed_profile_with_v5() {
    let _lock = mutating_cli_lock();
    let (_dir, path, data_dir) = isolated_profile_dir();
    fs::write(
        &path,
        serde_json::to_vec_pretty(&config::defaults()).unwrap(),
    )
    .unwrap();

    let out = run_cli(&["--enable-aim"], &path, &data_dir);
    assert!(
        out.status.success(),
        "enable failed: {}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let enabled = read_profile(&path);
    assert_eq!(enabled["aim_enabled"], true);
    let seal = enabled[integrity::SEAL_FIELD].as_str().unwrap();
    assert!(seal.starts_with("v5:"), "{seal}");
    assert!(integrity::check(&enabled).0);
}

#[test]
fn seal_config_is_an_explicit_repair_for_an_invalid_seal() {
    let _lock = mutating_cli_lock();
    let (_dir, path, data_dir) = isolated_profile_dir();
    let mut tampered = integrity::seal(&config::defaults());
    tampered.insert("aim_enabled".into(), json!(true));
    tampered.insert("zone".into(), json!(9));
    fs::write(&path, serde_json::to_vec_pretty(&tampered).unwrap()).unwrap();

    let out = run_cli(&["--seal-config"], &path, &data_dir);
    assert!(
        out.status.success(),
        "repair failed: {}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let repaired = read_profile(&path);
    assert_eq!(repaired["aim_enabled"], true);
    assert_eq!(repaired["zone"], 9);
    let seal = repaired[integrity::SEAL_FIELD].as_str().unwrap();
    assert!(seal.starts_with("v5:"), "{seal}");
    assert!(integrity::check(&repaired).0);

    let out = run_cli(&["--disable-aim"], &path, &data_dir);
    assert!(
        out.status.success(),
        "disable after repair failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let disabled = read_profile(&path);
    assert_eq!(disabled["aim_enabled"], false);
    assert!(integrity::check(&disabled).0);
}

#[cfg(windows)]
#[test]
fn mutating_commands_refuse_while_another_instance_holds_the_mutex() {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let _lock = mutating_cli_lock();
    let (_dir, path, data_dir) = isolated_profile_dir();
    let original = serde_json::to_vec_pretty(&integrity::seal(&config::defaults())).unwrap();
    fs::write(&path, &original).unwrap();

    let name: Vec<u16> = "Global\\pupue-trigger"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    assert!(
        !mutex.is_null(),
        "cannot create the controller-session mutex"
    );
    let commands: [&[&str]; 5] = [
        &["--enable-aim"],
        &["--disable-aim"],
        &["--seal-config"],
        &["--protect-profile"],
        &["--restore-profile", "no-such-revision"],
    ];
    for command in commands {
        let out = run_cli(command, &path, &data_dir);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(3),
            "{command:?} was not refused: {stderr}"
        );
        assert!(
            stderr.contains("Another Silune instance"),
            "{command:?}: {stderr}"
        );
        assert_eq!(
            fs::read(&path).unwrap(),
            original,
            "{command:?} wrote the profile"
        );
        assert!(!backup_path(&path).exists(), "{command:?} created a backup");
    }
    unsafe {
        CloseHandle(mutex);
    }
}

#[test]
fn offline_aliases_reject_board_status_before_profile_loading() {
    let (_tmp, profile, data) = isolated_profile_dir();
    for flag in ["--dry-run", "--safe-mode"] {
        for command in [
            "--board-status",
            "--hardware-lab",
            "--mouse-check",
            "--flash",
        ] {
            let out = run_cli(&[flag, command], &profile, &data);
            assert_eq!(out.status.code(), Some(2), "{flag} {command}");
            assert!(
                String::from_utf8_lossy(&out.stderr).contains("cannot be combined with --dry-run")
            );
            assert!(!profile.exists());
        }
    }
}

#[test]
fn shipped_profile_is_sealed_before_first_save() {
    let defaults = config::decode_config(pupue::embedded::DEFAULT_CONFIG, false).unwrap();
    assert!(integrity::check(&defaults).0);
    assert!(defaults["config_seal"].as_str().unwrap().starts_with("v5:"));
}
