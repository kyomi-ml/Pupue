//! Windowless launcher for the tray-only Pupue experience.
//!
//! Double-click this binary (or a shortcut to it) to start without any console
//! window. All actions live in the notification-area icon. The regular
//! `pupue.exe` remains the console CLI and also enters tray mode when started
//! without CLI arguments.
#![windows_subsystem = "windows"]

include!("../main.rs");
