//! Low-overhead Windows media engine. No dependency on an input device or profile.
#![deny(unsafe_op_in_unsafe_fn)]
pub mod audio;
pub mod avc;
pub mod camera;
pub mod capture;
mod companion;
pub mod convert;
mod duplication;
pub mod encode;
pub mod gpu;
pub mod input;
pub mod library;
pub mod mf;
pub mod mp4;
pub mod mux;
pub mod overlay;
pub mod pattern;
mod preview;
pub mod recorder;
pub mod replay;
pub mod session;
pub mod shortcut;
pub mod snapshot;
pub mod speech;
pub mod ui;
pub mod video;
pub mod wasapi;
pub mod worker;
