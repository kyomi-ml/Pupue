//! Command-line surface of Silune, kept compatible with the Python 3.1.11 launcher.
//!
//! The original launcher used argparse with one mutually-exclusive group for
//! every action-like flag. Clap expresses the same shape with an ArgGroup;
//! the order in which the dispatcher evaluates actions follows the original.

use std::path::PathBuf;

use clap::{ArgGroup, Parser, ValueEnum};

pub const ACTION_ARGS: &[&str] = &[
    "distribution_info",
    "restore_desktop",
    "selftest",
    "hardware_lab",
    "history",
    "replay",
    "usb_info",
    "board_status",
    "check_release",
    "doctor",
    "support_bundle",
    "create_point",
    "list_points",
    "inspect_point",
    "restore_point",
    "recovery",
    "rollback_app",
    "repair_profile",
    "check_update",
    "flash",
    "rollback_firmware",
    "register_board",
    "mouse_check",
    "mouse_test",
    "mouse_buttons_direct",
    "mouse_bench",
    "list_mice",
    "compare_mouse_bench",
    "record_board_health",
    "power_compare",
    "compare_reports",
    "report_trends",
    "profile_history",
    "profile_diff",
    "restore_profile",
    "licenses",
    "seal_config",
    "protect_profile",
    "enable_aim",
    "disable_aim",
    "aim_bench",
    "aim_preview",
    "control_center",
    "silune",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum MouseBenchMode {
    Direct,
    Board,
}

/// Silune desktop editor and device diagnostics.
#[derive(Debug, Parser, Default)]
#[command(
    name = "Silune",
    bin_name = "Silune",
    version,
    about = "Silune desktop editor and device diagnostics",
    allow_external_subcommands = false,
    disable_help_subcommand = true,
    group = ArgGroup::new("action").multiple(false).args(ACTION_ARGS),
    group = ArgGroup::new("json_report").args(["doctor", "aim_bench"]),
)]
pub struct Cli {
    /// Report distribution capabilities without initializing the profile.
    #[arg(long)]
    pub distribution_info: bool,

    /// Restore a verified desktop checkpoint into a new folder.
    #[arg(long, num_args=2, value_names=["BACKUP","NEW_FOLDER"])]
    pub restore_desktop: Option<Vec<PathBuf>>,

    /// Use a specific configuration file.
    #[arg(long, value_name = "CONFIG")]
    pub config: Option<PathBuf>,

    /// Observe the screen without opening a controller.
    #[arg(long = "dry-run", visible_alias = "safe-mode")]
    pub dry_run: bool,

    /// Stop after the specified duration (seconds).
    #[arg(long, value_parser = parse_seconds, value_name = "SECONDS")]
    pub seconds: Option<f64>,

    /// Connect to a board still running the legacy stock Leonardo image.
    #[arg(long)]
    pub stock: bool,

    /// Run an offline self-test.
    #[arg(long)]
    pub selftest: bool,

    /// Inspect idle controller and physical mouse for 30 s.
    #[arg(long)]
    pub hardware_lab: bool,

    /// External seconds,volts CSV for Hardware Lab.
    #[arg(long, value_name = "VOLTAGE")]
    pub voltage: Option<PathBuf>,

    /// List recorded sessions.
    #[arg(long)]
    pub history: bool,

    /// Reconstruct a recorded session offline (default: latest).
    #[arg(long, num_args = 0..=1, default_missing_value = "latest", value_name = "REPLAY")]
    pub replay: Option<String>,

    /// Show the default USB profile without opening a device.
    #[arg(long)]
    pub usb_info: bool,

    /// Probe the board read-only: handshake, self-test and live statistics.
    #[arg(long)]
    pub board_status: bool,

    /// Check GitHub Releases for a newer version (network; never downloads).
    #[arg(long)]
    pub check_release: bool,

    /// Explain the last session and verify local files offline.
    #[arg(long)]
    pub doctor: bool,

    /// Also check DPAPI, release metadata and included resources.
    #[arg(long, requires = "selftest")]
    pub deep: bool,

    /// Print machine-readable JSON (for --doctor and --aim-bench).
    #[arg(long, requires = "json_report")]
    pub json: bool,

    /// Create a sanitized support bundle directory (no keys or absolute paths).
    #[arg(long)]
    pub support_bundle: bool,

    /// Save a verified release, profile and firmware set.
    #[cfg_attr(feature = "desktop-only", arg(hide = true))]
    #[arg(long)]
    pub create_point: bool,

    /// List saved local restore points.
    #[cfg_attr(feature = "desktop-only", arg(hide = true))]
    #[arg(long)]
    pub list_points: bool,

    /// Verify the point and compare profile field names.
    #[cfg_attr(feature = "desktop-only", arg(hide = true))]
    #[arg(long, value_name = "ID")]
    pub inspect_point: Option<String>,

    /// Recover to an unused directory.
    #[cfg_attr(feature = "desktop-only", arg(hide = true))]
    #[arg(long, num_args = 2, value_names = ["ID", "NEW_FOLDER"])]
    pub restore_point: Option<Vec<String>>,

    /// Verify local recovery options.
    #[arg(long)]
    pub recovery: bool,

    /// Restore a signed local application in a new folder.
    #[arg(long, num_args = 2, value_names = ["VERSION", "NEW_FOLDER"])]
    pub rollback_app: Option<Vec<String>>,

    /// Restore a broken profile from a sealed protected backup.
    #[arg(long)]
    pub repair_profile: bool,

    /// Check the local updates folder or one release directory.
    #[arg(long, num_args = 0..=1, default_missing_value = "", value_name = "CHECK_UPDATE")]
    pub check_update: Option<String>,

    /// Open the built-in Leonardo flasher.
    #[cfg_attr(feature = "desktop-only", arg(hide = true))]
    #[arg(long)]
    pub flash: bool,

    /// Restore an application backup on its original Leonardo.
    #[cfg_attr(feature = "desktop-only", arg(hide = true))]
    #[arg(long, value_name = "BACKUP")]
    pub rollback_firmware: Option<PathBuf>,

    /// Register a standard Silune Leonardo for recovery.
    #[cfg_attr(feature = "desktop-only", arg(hide = true))]
    #[arg(long)]
    pub register_board: bool,

    /// Observe the board's physical mouse reports with output disabled.
    #[arg(long)]
    pub mouse_check: bool,

    /// Check physical buttons and both wheel directions.
    #[arg(long)]
    pub mouse_test: bool,

    /// Measure physical button holds and quick pairs on a direct USB mouse.
    #[arg(long)]
    pub mouse_buttons_direct: bool,

    /// Record aggregate mouse report rates.
    #[arg(long, value_enum, value_name = "MODE")]
    pub mouse_bench: Option<MouseBenchMode>,

    /// List direct Windows mouse inputs for a bench run.
    #[arg(long)]
    pub list_mice: bool,

    /// Compare passive direct and USB Host Shield measurement reports.
    #[arg(long, num_args = 2, value_names = ["DIRECT", "BOARD"])]
    pub compare_mouse_bench: Option<Vec<PathBuf>>,

    /// Record idle board counters (stock or explicit verified --config).
    #[arg(long, value_name = "CSV")]
    pub record_board_health: Option<PathBuf>,

    /// Compare external voltage measurements with board disconnects.
    #[arg(long, num_args = 2, value_names = ["VOLTAGE_CSV", "HEALTH_CSV"])]
    pub power_compare: Option<Vec<PathBuf>>,

    /// Compare latency in two local Silune diagnostics reports.
    #[arg(long, num_args = 2, value_names = ["BEFORE", "AFTER"])]
    pub compare_reports: Option<Vec<PathBuf>>,

    /// List latency trends in named reports or the last 20 saved runs.
    #[arg(long, num_args = 0.., value_name = "REPORT")]
    pub report_trends: Option<Vec<PathBuf>>,

    /// List previous revisions of the selected profile.
    #[arg(long)]
    pub profile_history: bool,

    /// Preview changes from restoring a profile revision.
    #[arg(long, value_name = "REVISION")]
    pub profile_diff: Option<String>,

    /// Restore a verified revision of the selected profile.
    #[arg(long, value_name = "REVISION")]
    pub restore_profile: Option<String>,

    /// Show license notices for included components.
    #[arg(long)]
    pub licenses: bool,

    /// Seal the current profile against accidental changes.
    #[arg(long)]
    pub seal_config: bool,

    /// Seal and protect the controller key for this Windows account using DPAPI.
    #[arg(long)]
    pub protect_profile: bool,

    /// Enable the Unibot-style aim assist and reseal the profile.
    #[arg(long)]
    pub enable_aim: bool,

    /// Disable the Unibot-style aim assist and reseal the profile.
    #[arg(long)]
    pub disable_aim: bool,

    /// Benchmark the aim detector on the current screen without touching the board.
    #[arg(long)]
    pub aim_bench: bool,

    /// Save a side-by-side BMP of the aim FOV and its HSV mask.
    #[arg(long, value_name = "BMP")]
    pub aim_preview: Option<PathBuf>,

    /// Open the native settings window (requires that no Silune instance is running).
    #[arg(long)]
    pub control_center: bool,

    /// Open the Silune desktop editor offline, without connecting to a board.
    #[arg(long)]
    pub silune: bool,

    /// Direct input number from --list-mice.
    #[arg(long, value_name = "DEVICE")]
    pub mouse_device: Option<i32>,

    /// Record the configured mouse polling rate with --mouse-bench.
    #[arg(long, value_name = "HZ")]
    pub configured_polling_hz: Option<u32>,

    /// Internal compatibility flag.
    #[arg(long, hide = true)]
    pub simple: bool,
}

fn parse_seconds(value: &str) -> Result<f64, String> {
    let duration: f64 = value
        .parse()
        .map_err(|_| "use a finite nonnegative duration".to_string())?;
    if !duration.is_finite() || duration < 0.0 {
        return Err("use a finite nonnegative duration".to_string());
    }
    Ok(duration)
}

impl Cli {
    /// Controller access must be classified before dispatching any action.
    pub fn requires_board(&self) -> bool {
        self.board_status
            || self.hardware_lab
            || self.mouse_check
            || self.mouse_test
            || matches!(self.mouse_bench, Some(MouseBenchMode::Board))
            || self.register_board
            || self.record_board_health.is_some()
            || self.flash
            || self.rollback_firmware.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn json_requires_one_supported_report() {
        for report in ["--doctor", "--aim-bench"] {
            let args = Cli::try_parse_from(["Silune", report, "--json"]).unwrap();
            assert!(args.json);
        }
        for args in [
            vec!["--json"],
            vec!["--json", "--selftest"],
            vec!["--json", "--doctor", "--aim-bench"],
        ] {
            assert!(
                Cli::try_parse_from(std::iter::once("Silune").chain(args.iter().copied())).is_err(),
                "unexpected success for {args:?}"
            );
        }
    }

    #[test]
    fn accepts_the_documented_examples() {
        for argv in [
            vec!["Silune"],
            vec!["Silune", "--dry-run"],
            vec!["Silune", "--selftest"],
            vec!["Silune", "--flash"],
            vec!["Silune", "--mouse-check", "--seconds", "10"],
            vec!["Silune", "--mouse-test"],
            vec!["Silune", "--mouse-buttons-direct", "--mouse-device", "1"],
            vec!["Silune", "--compare-reports", "before.txt", "after.txt"],
            vec!["Silune", "--report-trends"],
            vec![
                "Silune",
                "--rollback-firmware",
                r"C:\path\to\backup.pupue-fw.json",
            ],
            vec!["Silune", "--licenses"],
            vec!["Silune", "--check-release"],
            vec!["Silune", "--enable-aim"],
            vec!["Silune", "--disable-aim"],
            vec!["Silune", "--aim-bench", "--seconds", "1"],
            vec!["Silune", "--aim-preview", r"C:\temp\aim.bmp"],
            vec!["Silune", "--control-center"],
            vec!["Silune", "--silune"],
            vec!["Silune", "--board-status"],
            vec!["Silune", "--config", r"C:\path\to\config.json"],
        ] {
            Cli::try_parse_from(argv).expect("documented arguments must parse");
        }
    }

    #[test]
    fn action_flags_are_mutually_exclusive() {
        assert!(Cli::try_parse_from(["Silune", "--selftest", "--doctor"]).is_err());
        assert!(Cli::try_parse_from(["Silune", "--flash", "--history"]).is_err());
        assert!(Cli::try_parse_from(["Silune", "--check-release", "--selftest"]).is_err());
        assert!(
            Cli::try_parse_from(["Silune", "--replay", "--mouse-check", "--seconds", "3"]).is_err()
        );
    }

    #[test]
    fn replay_and_optional_values_work() {
        let cli = Cli::try_parse_from(["Silune", "--replay"]).unwrap();
        assert_eq!(cli.replay.as_deref(), Some("latest"));
        let cli = Cli::try_parse_from(["Silune", "--replay", "abc"]).unwrap();
        assert_eq!(cli.replay.as_deref(), Some("abc"));
        let cli = Cli::try_parse_from(["Silune", "--report-trends"]).unwrap();
        assert_eq!(cli.report_trends, Some(vec![]));
        let cli = Cli::try_parse_from(["Silune", "--check-update"]).unwrap();
        assert_eq!(cli.check_update.as_deref(), Some(""));
    }

    #[test]
    fn rejects_negative_or_nonfinite_seconds() {
        assert!(Cli::try_parse_from(["Silune", "--seconds", "-1"]).is_err());
        assert!(Cli::try_parse_from(["Silune", "--seconds", "nan"]).is_err());
        assert!(Cli::try_parse_from(["Silune", "--seconds", "inf"]).is_err());
        assert_eq!(
            Cli::try_parse_from(["Silune", "--seconds", "0"])
                .unwrap()
                .seconds,
            Some(0.0)
        );
    }
}
