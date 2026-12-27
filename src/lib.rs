#![recursion_limit = "512"]
//! Silune — native Rust rewrite of the Pupue 3.1.11 Windows host application.
//!
//! The library is split by responsibility: pure protocol/config logic first, then
//! Windows platform adapters, then the runtime and terminal UI. The binary entry
//! point is intentionally thin so every behavior can be tested from the library.

pub mod aim;
pub mod aim_bench;
pub mod aim_runtime;
pub mod autostart;
pub mod capture;
pub mod cli;
pub mod codec;
pub mod config;
pub mod console_input;
pub mod control_center;
pub mod detect;
pub mod diagnostics;
mod distribution;
pub mod doctor;
#[cfg(not(feature = "desktop-only"))]
pub mod embedded;
#[cfg(feature = "desktop-only")]
pub mod embedded {
    pub const DEFAULT_CONFIG: &[u8] = include_bytes!("../assets/default-config.json");
}
#[cfg(not(feature = "desktop-only"))]
pub mod firmware_update;
#[cfg(feature = "desktop-only")]
#[path = "desktop_distribution.rs"]
pub mod firmware_update;
pub mod gate_settings;
pub mod hardware_lab;
pub mod health;
pub mod hidlink;
pub mod hotkeys;
pub mod image_info;
pub mod integrity;
pub mod journal;
pub mod logger;
pub mod mouse_bench;
pub mod mouse_check;
pub mod pacing;
pub mod paths;
pub mod performance;
pub mod power_diagnostics;
pub mod priority;
pub mod privacy;
pub mod profile_history;
pub mod profile_secrets;
pub mod profiles;
pub mod profiles_transfer;
pub mod recovery;
pub mod release;
#[cfg(not(feature = "desktop-only"))]
pub mod restore_point;
pub mod runner;
pub mod safeio;
pub mod screen;
pub mod silune;
pub mod simple;
pub mod sounds;
pub mod terminal_panel;
pub mod tray;
pub mod trend;
pub mod ui;
pub mod update_check;
pub mod win_hid;
pub mod wintimer;
pub mod winusb;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
