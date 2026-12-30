// Silune — native Rust launcher.
// Usage and dispatch mirror the Python 3.1.11 launcher; offline commands load
// only the modules they need.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use serde_json::{json, Value};

use pupue::cli::{Cli, MouseBenchMode};
use pupue::{
    codec, config, detect, diagnostics, doctor, firmware_update, hardware_lab, image_info,
    integrity, journal, mouse_bench, mouse_check, paths, power_diagnostics, profile_history,
    profile_secrets, profiles, recovery, release, runner,
};

fn usage_error(message: &str) -> i32 {
    eprintln!("Silune: error: {message}");
    2
}

fn profile_path(cli: &Cli) -> PathBuf {
    if cli.repair_profile
        || cli.restore_profile.is_some()
        || cli.profile_diff.is_some()
        || cli.profile_history
        || cli.recovery
        || cli.restore_point.is_some()
        || cli.list_points
        || cli.inspect_point.is_some()
    {
        return cli
            .config
            .clone()
            .unwrap_or_else(|| paths::app_data_dir().join(paths::CONFIG_NAME));
    }
    cli.config
        .clone()
        .unwrap_or_else(|| paths::config_path(paths::CONFIG_NAME))
}

fn load_quiet(path: &Path) -> config::Config {
    config::load(path, &mut |_| {})
}

/// This runs under the single-instance lock before the editor or tray can save
/// anything. A missing backup must never lock a user out of their profile.
fn preserve_settings(cfg: &config::Config, existing: bool) {
    if existing
        && cfg.path == paths::app_data_dir().join(paths::CONFIG_NAME)
        && pupue::silune::upgrade::snapshot(cfg).is_err()
    {
        eprintln!("Could not preserve desktop settings. Silune will retry on the next launch.");
    }
}

/// Decide before config_path seeds the initial profile. CLI actions never show onboarding.
fn clean_first_run(dir: &Path, no_arguments: bool) -> bool {
    no_arguments
        && [
            paths::CONFIG_NAME,
            "config.json.bak",
            "config.json.last-good",
            "onboarding-v1",
            "onboarding-v2",
        ]
        .iter()
        .all(|name| matches!(dir.join(name).try_exists(), Ok(false)))
}

#[cfg(windows)]
struct InstanceLock {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl Drop for InstanceLock {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

#[cfg(windows)]
const INSTANCE_MUTEX_NAME: &str = "Global\\pupue-trigger";

#[cfg(windows)]
fn acquire_single_instance() -> Result<Option<InstanceLock>, String> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = INSTANCE_MUTEX_NAME
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        return Err(format!(
            "cannot reserve the controller session: {}",
            std::io::Error::last_os_error()
        ));
    }
    let error = unsafe { GetLastError() };
    if error == 183 {
        unsafe {
            CloseHandle(handle);
        }
        return Ok(None);
    }
    Ok(Some(InstanceLock { handle }))
}

#[cfg(not(windows))]
struct InstanceLock;
#[cfg(not(windows))]
fn acquire_single_instance() -> Result<Option<InstanceLock>, String> {
    Ok(Some(InstanceLock))
}

/// Probe for a running Silune instance without taking ownership of its mutex.
#[cfg(windows)]
fn another_instance_running() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    let name: Vec<u16> = INSTANCE_MUTEX_NAME
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr()) };
    if handle.is_null() {
        return false;
    }
    unsafe {
        CloseHandle(handle);
    }
    true
}

#[cfg(not(windows))]
fn another_instance_running() -> bool {
    false
}

/// Mutating profile commands run before `acquire_single_instance`; they must
/// not write while a running instance owns the controller session.
fn refuse_if_instance_running(command: &str) -> Option<i32> {
    if !another_instance_running() {
        return None;
    }
    eprintln!(
        "Another Silune instance is already running; close it before using {command}. The running instance owns the controller session and profile."
    );
    Some(3)
}

/// Offline self-check: config, seal, codec, detector and (for a packaged build)
/// the firmware bundle. Mirrors the Python launcher output.
/// Read-only board diagnostic for problems after flashing or driver changes.
/// It opens the HID link, performs the normal handshake, requests SELFTEST and
/// STATS, then closes. It never sends a gate/trigger/timing command.
fn board_status(cfg: &config::Config) -> i32 {
    let link = pupue::hidlink::RawHidLink::new(cfg);
    if !link.connect() {
        eprintln!("Board: cannot connect ({:?})", link.last_error());
        return 1;
    }
    let handshake = link.handshake();
    println!(
        "Handshake: ok={} protocol={:?} firmware={:?} build={:?} key_match={:?} board_id={:?} caps={:?} error={:?}",
        handshake.ok,
        handshake.proto,
        handshake.firmware,
        handshake.build,
        handshake.key_match,
        handshake.board_id,
        handshake.capabilities,
        handshake.error
    );
    match link.read_selftest(1200) {
        Some(info) => println!(
            "Selftest: {}",
            serde_json::to_string(&pupue::hidlink::selftest_to_json(&info))
                .unwrap_or_else(|_| "{}".into())
        ),
        None => println!("Selftest: no answer"),
    }
    match link.read_stats(1200) {
        Some(stats) => println!(
            "Stats: {}",
            serde_json::to_string(&stats.to_json()).unwrap_or_else(|_| "{}".into())
        ),
        None => println!("Stats: no answer"),
    }
    link.close();
    if handshake.ok {
        0
    } else {
        1
    }
}

fn selftest(cfg: &config::Config, warnings: &[String], deep: bool) -> i32 {
    let protocol = codec::Codec::new(config::DEFAULT_AUTH_KEY);
    let (dmin, dmax, hmin, hmax) = cfg.timing();
    let report = protocol.build_with(
        codec::CMD_SET_TIMING,
        0,
        &[dmin as u8, dmax as u8, hmin as u8, hmax as u8],
        0,
        None,
    );
    let valid_report = report.len() == codec::PACKET_SIZE
        && codec::verify(&report, config::DEFAULT_AUTH_KEY, None, &[0; 4]).ok;
    let detector = detect::Detector::from_config(cfg);
    let r = detector.color[0].clamp(0, 255) as u8;
    let g = detector.color[1].clamp(0, 255) as u8;
    let b = detector.color[2].clamp(0, 255) as u8;
    let frame = [b, g, r, 255u8];
    let valid_pixel = detector.ratio_present(&frame) == (true, 1.0);
    let (width, height) = cfg.zone_px(true);
    println!("Config: {}", cfg.path.display());
    println!(
        "Capture zone: {width}x{height} | Protocol: v{}",
        codec::PROTO_VERSION
    );
    let valid_source = cfg.source_ok && warnings.is_empty();
    let has_seal = cfg.data.contains_key(integrity::SEAL_FIELD);
    let valid_seal = !has_seal || integrity::check(&cfg.data).0;
    println!(
        "Primary profile: {}",
        if valid_source {
            "OK"
        } else {
            "FAILED (missing, fallback or invalid values)"
        }
    );
    println!(
        "Seal: {}",
        if has_seal {
            if valid_seal {
                "OK"
            } else {
                "FAILED"
            }
        } else {
            "unsealed"
        }
    );
    println!("Codec: {}", if valid_report { "OK" } else { "FAILED" });
    println!("Detector: {}", if valid_pixel { "OK" } else { "FAILED" });

    // Honest firmware-bundle state: never claim "OK" when the bundle is absent.
    #[cfg(feature = "desktop-only")]
    let valid_bundle = true;
    #[cfg(feature = "desktop-only")]
    println!("Firmware bundle: not included (desktop-only)\nFlash: disabled");
    #[cfg(not(feature = "desktop-only"))]
    let valid_bundle = {
        let mut valid_bundle = true;
        let bundle = firmware_update::bundle_status();
        match &bundle {
            firmware_update::BundleStatus::Verified { .. } => {
                match firmware_update::verify_bundle() {
                    Ok(_) => println!("Firmware bundle: OK (verified manifest and asset hashes)"),
                    Err(error) => {
                        valid_bundle = false;
                        println!("Firmware bundle: FAILED ({error})");
                    }
                }
            }
            firmware_update::BundleStatus::Missing { .. } => {
                println!("Firmware bundle: {}", bundle.summary());
            }
            firmware_update::BundleStatus::Invalid { .. } => {
                valid_bundle = false;
                println!("Firmware bundle: {}", bundle.summary());
            }
        }
        println!(
            "Flash: {}",
            if bundle.is_verified() {
                "available"
            } else {
                "disabled (firmware bundle unavailable)"
            }
        );

        valid_bundle
    };
    let mut valid_deep = true;
    if deep {
        let dpapi_ok = profile_secrets::protect_bytes(b"pupue-deep-selftest")
            .ok()
            .and_then(|token| profile_secrets::unprotect_bytes(&token).ok())
            .is_some_and(|plain| plain == b"pupue-deep-selftest");
        println!(
            "DPAPI round-trip: {}",
            if dpapi_ok { "OK" } else { "FAILED" }
        );
        valid_deep &= dpapi_ok;

        let release_dir = paths::app_dir();
        if release_dir.join("pupue.release.json").is_file() {
            match release::verify_release(&release_dir, Some(pupue::VERSION), None) {
                Ok(_) => println!("Release manifest: OK (Ed25519 signature + SHA-256)"),
                Err(error) => {
                    valid_deep = false;
                    println!("Release manifest: FAILED ({error})");
                }
            }
        } else {
            println!("Release manifest: not present (portable exe without external manifest)");
        }
    }

    let ok =
        valid_report && valid_pixel && valid_source && valid_seal && valid_bundle && valid_deep;
    println!("selftest: {}", if ok { "OK" } else { "FAILED" });
    if ok {
        0
    } else {
        1
    }
}

fn print_history(profile: &Path) -> i32 {
    let revisions = profile_history::revisions(profile);
    if revisions.is_empty() {
        diagnostics::print_rows(&[(
            "История".into(),
            "Предыдущих ревизий профиля нет".into(),
            None,
        )]);
        return 0;
    }
    let rows: Vec<diagnostics::Row> = revisions
        .iter()
        .map(|revision| {
            let stamp = revision
                .saved_at
                .with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string();
            (revision.id.clone(), stamp, None)
        })
        .collect();
    diagnostics::print_rows(&rows);
    0
}

fn run() -> i32 {
    let cli = Cli::parse();
    if cli.distribution_info {
        let desktop = cfg!(feature = "desktop-only");
        println!(
            "{}",
            serde_json::json!({"version":pupue::VERSION,"windows_version":env!("SILUNE_MSI_VERSION"),
                "release_channel": if pupue::VERSION.starts_with("0.") { "preview" } else { "stable" },
                "desktop_only":desktop,"embedded_firmware":!desktop,"firmware_writer":!desktop})
        );
        return 0;
    }
    if let Some(paths) = &cli.restore_desktop {
        return match pupue::silune::upgrade::restore(&paths[0], &paths[1]) {
            Ok(()) => {
                println!("Verified desktop settings restored to a new folder.");
                0
            }
            Err(error) => {
                eprintln!("Desktop restore failed: {error}");
                1
            }
        };
    }

    // Argument constraints mirror the argparse launcher.
    if cli.voltage.is_some() && !cli.hardware_lab {
        return usage_error("--voltage requires --hardware-lab");
    }
    let recovery = cli.flash || cli.rollback_firmware.is_some();
    let board_read = cli.hardware_lab
        || cli.mouse_check
        || cli.mouse_test
        || matches!(cli.mouse_bench, Some(MouseBenchMode::Board));
    if cli.dry_run && cli.requires_board() {
        return usage_error("commands that use the controller cannot be combined with --dry-run");
    }
    if cfg!(feature = "desktop-only")
        && (cli.flash || cli.rollback_firmware.is_some() || cli.register_board)
    {
        eprintln!("Firmware operations are unavailable in the desktop-only edition.");
        return 1;
    }
    if cli.mouse_device.is_some()
        && cli.mouse_bench != Some(MouseBenchMode::Direct)
        && !cli.mouse_buttons_direct
    {
        return usage_error(
            "--mouse-device requires --mouse-bench direct or --mouse-buttons-direct",
        );
    }
    if let Some(hz) = cli.configured_polling_hz {
        if cli.mouse_bench.is_none() || !(1..=10_000).contains(&hz) {
            return usage_error(
                "--configured-polling-hz requires --mouse-bench and a value between 1 and 10000",
            );
        }
    }

    // --- Offline, board-free commands -------------------------------------
    if cli.licenses {
        println!(
            "Silune\n{}\n{}",
            include_str!("../desktop/assets/LICENSE-lucide.txt"),
            include_str!("../THIRD_PARTY_NOTICES.md")
        );
        return firmware_update::show_notices();
    }
    if let Some(compare) = &cli.power_compare {
        return power_diagnostics::run_power_compare(&compare[0], &compare[1]);
    }
    if let Some(compare) = &cli.compare_reports {
        return diagnostics::run_compare_reports(&compare[0], &compare[1]);
    }
    if let Some(reports) = &cli.report_trends {
        return diagnostics::run_report_trends(reports);
    }
    if let Some(source) = &cli.check_update {
        return recovery::check_update(source);
    }
    if cli.history {
        return journal::show(None);
    }
    if let Some(replay) = &cli.replay {
        return journal::show(Some(replay));
    }

    let ordinary_launch = std::env::args_os().len() == 1;
    let first_run =
        !cfg!(debug_assertions) && clean_first_run(&paths::app_data_dir(), ordinary_launch);
    let existing = !cfg!(debug_assertions)
        && cli.config.is_none()
        && (ordinary_launch || cli.silune || cli.control_center || cli.studio)
        && paths::app_data_dir().join(paths::CONFIG_NAME).is_file();
    let profile = profile_path(&cli);

    // Direct mouse commands: they need a profile for exclusion rules only.
    if cli.list_mice
        || cli.compare_mouse_bench.is_some()
        || cli.mouse_bench == Some(MouseBenchMode::Direct)
        || cli.mouse_buttons_direct
    {
        if let Some(compare) = &cli.compare_mouse_bench {
            return mouse_bench::run_mouse_bench_comparison(&compare[0], &compare[1]);
        }
        let cfg = load_quiet(&profile);
        if cli.list_mice {
            return mouse_bench::list_direct_mice(&cfg);
        }
        if cli.mouse_buttons_direct {
            return mouse_check::run_direct_button_test(&cfg, cli.seconds, cli.mouse_device);
        }
        return mouse_bench::run_mouse_bench(
            &cfg,
            "direct",
            cli.seconds.unwrap_or(300.0),
            cli.mouse_device,
            cli.configured_polling_hz,
        );
    }

    if cli.check_release {
        use pupue::update_check::Stable;
        return match pupue::update_check::check_stable() {
            Ok(Stable::Empty) => {
                println!("Стабильная версия ещё не опубликована.");
                0
            }
            Ok(Stable::Update(release)) => {
                println!(
                    "Доступна новая версия Silune {}: {}",
                    release.version, release.url
                );
                0
            }
            Ok(Stable::Current) => {
                println!("Silune {} — актуальная версия.", pupue::VERSION);
                0
            }
            Err(error) => {
                eprintln!("Проверка обновлений не удалась: {error}");
                1
            }
        };
    }
    if cli.usb_info {
        let bundle = firmware_update::bundle_status();
        println!("Firmware bundle: {}", bundle.summary());
        println!(
            "Flash: {}",
            if bundle.is_verified() {
                "available"
            } else {
                "disabled"
            }
        );
        match image_info::bundled() {
            Ok(image) => {
                println!(
                    "Встроенный образ · {} · SHA-256 {}",
                    image.short_id, image.application_sha256
                );
            }
            Err(error) => {
                println!("Встроенный образ не проверен: {error}");
            }
        }
        return firmware_update::show_usb();
    }
    if cli.doctor {
        return if cli.json {
            doctor::run_json(&profile)
        } else {
            doctor::run(&profile)
        };
    }
    if cli.support_bundle {
        return match doctor::write_support_bundle(&profile) {
            Ok(path) => {
                println!("Support bundle saved: {}", path.display());
                0
            }
            Err(error) => {
                eprintln!("Cannot create support bundle: {error}");
                1
            }
        };
    }
    if cli.create_point
        || cli.list_points
        || cli.inspect_point.is_some()
        || cli.restore_point.is_some()
    {
        #[cfg(not(feature = "desktop-only"))]
        return pupue::restore_point::command(&cli, &profile);
        #[cfg(feature = "desktop-only")]
        return usage_error(
            "Use the desktop backups in Profiles and --restore-desktop in this edition.",
        );
    }
    if cli.recovery || cli.rollback_app.is_some() {
        return recovery::inventory(&profile, cli.rollback_app.as_deref());
    }
    if cli.profile_history {
        return print_history(&profile);
    }
    if let Some(revision) = &cli.profile_diff {
        match profile_history::changed_settings(&profile, revision) {
            Ok(changes) if changes.is_empty() => {
                diagnostics::print_rows(&[(
                    "Профиль".into(),
                    "Настройки совпадают с этой ревизией".into(),
                    None,
                )]);
            }
            Ok(changes) => {
                let rows: Vec<diagnostics::Row> = changes
                    .into_iter()
                    .map(|(key, value, _)| (key, value, None))
                    .collect();
                diagnostics::print_rows(&rows);
            }
            Err(error) => {
                eprintln!("Cannot access profile history: {error}");
                return 1;
            }
        }
        return 0;
    }
    if let Some(revision) = &cli.restore_profile {
        if let Some(code) = refuse_if_instance_running("--restore-profile") {
            return code;
        }
        return match profile_history::restore(&profile, revision) {
            Ok(()) => {
                println!("Profile restored. It will be loaded on the next launch.");
                0
            }
            Err(error) => {
                eprintln!("Cannot access profile history: {error}");
                1
            }
        };
    }

    // --- Load and verify the profile --------------------------------------
    let mut warnings: Vec<String> = Vec::new();
    let mut cfg = config::load(&profile, &mut |warning| warnings.push(warning.to_string()));

    if !recovery {
        if cli.selftest {
            return selftest(&cfg, &warnings, cli.deep);
        }
        let unavailable = !cfg.source_ok || !cfg.seal_ok || cfg.profile_restricted;
        let ordinary_window = ordinary_launch
            && (first_run
                || unavailable
                || !pupue::silune::controller_on_launch(&paths::app_data_dir()));
        if cli.control_center || cli.silune || cli.studio || ordinary_window {
            if !cfg.source_ok && cli.config.is_some() {
                eprintln!("No readable primary profile. Start Silune once so it can create the default config, then use --silune.");
                return 1;
            }
            if !cfg.seal_ok && cli.config.is_some() {
                eprintln!(
    "The profile seal is invalid; repair it with '--seal-config' before opening the Control Center."
                );
                return 1;
            }
            let _instance = match acquire_single_instance() {
                Ok(Some(lock)) => lock,
                Ok(None) => {
                    eprintln!("Another Silune instance is already running. Use its tray menu to open Silune.");
                    return 3;
                }
                Err(error) => {
                    eprintln!("{error}");
                    return 1;
                }
            };
            if unavailable {
                // Never use or overwrite an unreadable controller profile.
                // Keep recording settings, media and UI preferences available.
                cfg = config::Config::from_defaults(&profile);
                cfg.profile_restricted = true;
            } else {
                preserve_settings(&cfg, existing);
            }
            pupue::screen::set_dpi_aware();
            let result = if first_run {
                pupue::silune::welcome(cfg)
            } else {
                pupue::silune::offline(cfg)
            };
            return match result {
                Ok(()) => 0,
                Err(error) => {
                    eprintln!("{error}");
                    1
                }
            };
        }
        if cli.protect_profile {
            if let Some(code) = refuse_if_instance_running("--protect-profile") {
                return code;
            }
            return match config::protect_profile(&profile) {
                Ok(()) => {
                    println!("Profile sealed. Windows user protection enabled.");
                    0
                }
                Err(error) => {
                    eprintln!("Cannot protect profile: {error}");
                    1
                }
            };
        }
        if cli.seal_config {
            if let Some(code) = refuse_if_instance_running("--seal-config") {
                return code;
            }
            if !cfg.source_ok {
                eprintln!("Restore a readable primary profile before sealing it.");
                return 1;
            }
            cfg.data = integrity::seal(&cfg.data);
            cfg.seal_ok = true;
            return match cfg.reseal() {
                Ok(_) => {
                    println!("Profile sealed: {}", cfg.path.display());
                    0
                }
                Err(error) => {
                    eprintln!("Cannot seal profile: {error}");
                    1
                }
            };
        }
    }

    // Integrity gate: invalid sealed profiles run capture-only.
    let (seal_ok, reason) = integrity::check(&cfg.data);
    let blocked_profile =
        !cfg.source_ok || (cfg.data.contains_key(integrity::SEAL_FIELD) && !seal_ok);
    cfg.profile_restricted = blocked_profile;
    if !seal_ok && (blocked_profile || !cfg.get_bool("dry_run").unwrap_or(false)) {
        warnings.push(reason);
    }
    if blocked_profile {
        warnings.push("Profile could not be verified. Capture-only mode is active. Back up your files before requesting --repair-profile.".into());
        cfg.set("log_to_file", Value::Bool(false));
    }
    if cli.dry_run || blocked_profile {
        cfg.set("dry_run", Value::Bool(true));
    }
    if cli.stock {
        cfg.set("hid_vid", json!("0x2341"));
        cfg.set("hid_pid", json!("0x8036"));
        cfg.set(
            "auth_key",
            json!(format!("0x{:08X}", config::STOCK_AUTH_KEY)),
        );
        cfg.set("board_trigger", Value::Bool(true));
        cfg.set("hid_serial", json!(""));
        cfg.set("expected_build", json!(""));
    }

    // --- Commands that need exclusive access to the controller ------------
    let _instance = match acquire_single_instance() {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            eprintln!("Another Silune instance is already running.");
            return 3;
        }
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };

    if ordinary_launch && !blocked_profile {
        preserve_settings(&cfg, existing);
    }

    #[cfg(not(feature = "desktop-only"))]
    if cli.flash {
        let bundle = firmware_update::bundle_status();
        if !bundle.is_verified() {
            eprintln!(
                "Firmware bundle unavailable for --flash: {}",
                bundle.summary()
            );
            eprintln!("Flash disabled. Install a verified firmware_update bundle or set PUPUE_FIRMWARE_BUNDLE.");
            return 1;
        }
    }
    #[cfg(not(feature = "desktop-only"))]
    if recovery {
        return firmware_update::run_wizard(Some(&cfg), cli.rollback_firmware.as_deref());
    }
    #[cfg(not(feature = "desktop-only"))]
    if cli.register_board {
        return firmware_update::register_board();
    }
    if cli.board_status {
        return board_status(&cfg);
    }
    if let Some(output) = &cli.record_board_health {
        if cli.config.is_some() && blocked_profile && !cli.stock {
            eprintln!("A valid sealed profile is required for a custom board.");
            return 1;
        }
        let link = pupue::hidlink::RawHidLink::new(&cfg);
        let mut health_link = hardware_lab::BenchHealthLink::new(&link);
        let duration = cli.seconds.unwrap_or(360.0);
        return match power_diagnostics::record_health(output, duration, &mut health_link, None) {
            Ok(count) => {
                println!(
                    "Recorded {count} board health samples to {}",
                    output.display()
                );
                0
            }
            Err(error) => {
                eprintln!("Cannot record board health: {error}");
                1
            }
        };
    }
    if board_read {
        if blocked_profile && !cli.stock {
            eprintln!("A verified controller profile is needed for observation.");
            return 1;
        }
        if cli.hardware_lab {
            return hardware_lab::run(&cfg, cli.seconds.unwrap_or(30.0), cli.voltage.as_deref());
        }
        if cli.mouse_bench == Some(MouseBenchMode::Board) {
            return mouse_bench::run_mouse_bench(
                &cfg,
                "board",
                cli.seconds.unwrap_or(300.0),
                None,
                cli.configured_polling_hz,
            );
        }
        if cli.mouse_test {
            return mouse_check::run_mouse_check(&cfg, cli.seconds, true);
        }
        return mouse_check::run_mouse_check(&cfg, cli.seconds, false);
    }

    if cli.repair_profile {
        return match recovery::repair(&profile, true) {
            Some(message) => {
                println!("{message}");
                0
            }
            None => {
                eprintln!("No repair performed. Check the original file, its size and access, and the protected recovery copy.");
                1
            }
        };
    }

    warnings.extend(profiles::binding_conflicts(&cfg.data));
    let allow_flash = !(cfg.get_bool("dry_run").unwrap_or(false) || blocked_profile);
    runner::run_simple(&mut cfg, cli.seconds, &warnings, allow_flash)
}

/// Release builds have no console. When invoked with CLI
/// arguments from a terminal, attach to the parent console so --help,
/// --selftest and other commands still print normally. Piped output keeps the
/// inherited handles and is unaffected.
#[cfg(windows)]
fn attach_console_for_cli() {
    if std::env::args_os().len() <= 1 {
        return;
    }
    use windows_sys::Win32::System::Console::{
        AttachConsole, GetConsoleWindow, ATTACH_PARENT_PROCESS,
    };
    unsafe {
        if GetConsoleWindow().is_null() {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

#[cfg(not(windows))]
fn attach_console_for_cli() {}

/// Record release-mode panics to %LOCALAPPDATA%\Pupue\crash.log before the
/// abort. The default hook still runs afterwards (it prints when a console is
/// attached and then the process terminates as before).
fn install_panic_log() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let dir = PathBuf::from(local).join("Pupue");
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join("crash.log");
            let mut record = format!("{} {}\n", chrono::Local::now().to_rfc3339(), info);
            record.push_str(&std::backtrace::Backtrace::force_capture().to_string());
            record.push('\n');
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
            {
                let _ = file.write_all(record.as_bytes());
            }
        }
        previous(info);
    }));
}

fn main() -> ExitCode {
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new(silune_studio::filter::ARG))
    {
        return if silune_studio::filter::serve().is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new(silune_studio::camera::SCENE_ARG))
    {
        return if silune_studio::camera::serve_scene().is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new(silune_studio::camera::ARG))
    {
        return if silune_studio::camera::serve().is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new(silune_studio::speech::ARG))
    {
        return if silune_studio::speech::serve().is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new(silune_studio::worker::ARG))
    {
        return if silune_studio::worker::serve().is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    install_panic_log();
    attach_console_for_cli();
    let code = run();
    ExitCode::from(code.clamp(0, 255) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welcome_is_only_for_an_empty_profile_and_no_arguments() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert!(clean_first_run(dir, true));
        assert!(!clean_first_run(dir, false));
        for existing in [
            "config.json",
            "config.json.bak",
            "config.json.last-good",
            "onboarding-v1",
            "onboarding-v2",
        ] {
            let file = dir.join(existing);
            std::fs::write(&file, b"").unwrap();
            assert!(!clean_first_run(dir, true));
            std::fs::remove_file(file).unwrap();
        }
    }
}
