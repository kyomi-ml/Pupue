//! Embedded original Silune interface sounds, mixed locally for short events.
//!
//! Playback is strictly optional (sound_enabled, default true) and local. No
//! network, no external player, no new window: WAV bytes live in the exe and
//! Windows winmm plays them asynchronously via PlaySoundW(SND_MEMORY).

use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    AppOpen,
    AppClose,
    MenuOpen,
    MenuClose,
    Pause,
    Resume,
    TriggerOn,
    TriggerOff,
    Success,
    Warning,
    Error,
    UpdateReady,
    Mute,
    Unmute,
}

static ENABLED: AtomicBool = AtomicBool::new(true);

pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::SeqCst);
}

pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

impl Sound {
    fn bytes(self) -> &'static [u8] {
        match self {
            Sound::AppOpen => include_bytes!("../assets/sounds/app_open.wav"),
            Sound::AppClose => include_bytes!("../assets/sounds/app_close.wav"),
            Sound::MenuOpen => include_bytes!("../assets/sounds/menu_open.wav"),
            Sound::MenuClose => include_bytes!("../assets/sounds/menu_close.wav"),
            Sound::Pause => include_bytes!("../assets/sounds/pause.wav"),
            Sound::Resume => include_bytes!("../assets/sounds/resume.wav"),
            Sound::TriggerOn => include_bytes!("../assets/sounds/trigger_enable.wav"),
            Sound::TriggerOff => include_bytes!("../assets/sounds/trigger_disable.wav"),
            Sound::Success => include_bytes!("../assets/sounds/success.wav"),
            Sound::Warning => include_bytes!("../assets/sounds/warning.wav"),
            Sound::Error => include_bytes!("../assets/sounds/error.wav"),
            Sound::UpdateReady => include_bytes!("../assets/sounds/update_ready.wav"),
            Sound::Mute => include_bytes!("../assets/sounds/mute.wav"),
            Sound::Unmute => include_bytes!("../assets/sounds/unmute.wav"),
        }
    }
}

#[cfg(windows)]
fn play_bytes(bytes: &'static [u8], flags: u32) -> bool {
    if cfg!(test) {
        return false;
    }
    use windows_sys::Win32::Media::Audio::PlaySoundW;
    use windows_sys::Win32::Media::Audio::{SND_MEMORY, SND_NODEFAULT};
    let flags = flags | SND_MEMORY | SND_NODEFAULT;
    unsafe { PlaySoundW(bytes.as_ptr().cast::<u16>(), std::ptr::null_mut(), flags) != 0 }
}

/// Start a sound asynchronously. Starting another sound replaces the current
/// one (standard PlaySound behavior), which is fine for short UI feedback.
pub fn play(sound: Sound) {
    if !is_enabled() {
        return;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Media::Audio::SND_ASYNC;
        let _ = play_bytes(sound.bytes(), SND_ASYNC);
    }
    #[cfg(not(windows))]
    {
        let _ = sound;
    }
}

/// Blocking variant used only for the short close sound so the process does
/// not exit before winmm has played it.
pub fn play_sync(sound: Sound) {
    if !is_enabled() {
        return;
    }
    #[cfg(windows)]
    {
        let _ = play_bytes(sound.bytes(), 0);
    }
    #[cfg(not(windows))]
    {
        let _ = sound;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_embedded_sound_is_a_wav() {
        for sound in [
            Sound::AppOpen,
            Sound::AppClose,
            Sound::MenuOpen,
            Sound::MenuClose,
            Sound::Pause,
            Sound::Resume,
            Sound::TriggerOn,
            Sound::TriggerOff,
            Sound::Success,
            Sound::Warning,
            Sound::Error,
            Sound::UpdateReady,
            Sound::Mute,
            Sound::Unmute,
        ] {
            let bytes = sound.bytes();
            assert!(bytes.len() > 44, "{sound:?} is too short");
            assert_eq!(&bytes[0..4], b"RIFF", "{sound:?} must be RIFF WAV");
            assert_eq!(&bytes[8..12], b"WAVE", "{sound:?} must be WAVE");
        }
    }
}
