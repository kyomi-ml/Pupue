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
    if cfg!(test) || std::env::var_os("SILUNE_QUIET").is_some() {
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

// The optional desktop feedback preference is separate from controller
// notifications. Allocate a worker on first use and never queue stale taps.
#[derive(Default)]
pub(crate) struct Feedback {
    sender: Option<std::sync::mpsc::SyncSender<(silune_desktop::Cue, u8)>>,
    job: Option<std::thread::JoinHandle<()>>,
}
fn data_span(wav: &[u8]) -> Option<std::ops::Range<usize>> {
    if wav.get(..4)? != b"RIFF" || wav.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut at = 12;
    while let Some(header) = wav.get(at..at + 8) {
        let length = u32::from_le_bytes(header[4..8].try_into().ok()?) as usize;
        at += 8;
        let end = at.checked_add(length)?;
        if end > wav.len() {
            return None;
        }
        if &header[..4] == b"data" {
            return (length % 2 == 0).then_some(at..end);
        }
        at = end + (length % 2);
    }
    None
}
fn pcm(cue: silune_desktop::Cue, percent: u8) -> Vec<u8> {
    use silune_desktop::Cue;
    let bytes: &[u8] = match cue {
        Cue::Tap => include_bytes!("../assets/sounds/tap.wav"),
        Cue::Toggle => include_bytes!("../assets/sounds/toggle.wav"),
        Cue::Navigate => include_bytes!("../assets/sounds/navigate.wav"),
    };
    // The checked-in WAVs are mono 16-bit little-endian PCM. Restrict gain
    // to these samples and never change endpoint or application volume.
    let mut wav = bytes.to_owned();
    let Some(span) = data_span(bytes) else {
        return Vec::new();
    };
    for pair in wav[span].chunks_exact_mut(2) {
        let value = i16::from_le_bytes([pair[0], pair[1]]) as i32;
        pair.copy_from_slice(&((value * i32::from(percent.min(100)) / 100) as i16).to_le_bytes());
    }
    wav
}
impl Feedback {
    pub fn play(&mut self, cue: silune_desktop::Cue, volume: u8) {
        if cfg!(test) || volume == 0 || std::env::var_os("SILUNE_QUIET").is_some() {
            return;
        }
        if let Some(tx) = &self.sender {
            let _ = tx.try_send((cue, volume));
            return;
        }
        let (tx, rx) = std::sync::mpsc::sync_channel(0);
        let job = std::thread::Builder::new()
            .name("silune-feedback".into())
            .spawn(move || {
                use windows_sys::Win32::Media::Audio::{
                    PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_NOSTOP,
                };
                for (event, level) in std::iter::once((cue, volume)).chain(rx) {
                    let clip = pcm(event, level);
                    if clip.is_empty() {
                        continue;
                    }
                    // SAFETY: playback is synchronous and the complete RIFF buffer
                    // stays alive on this worker until PlaySoundW returns.
                    unsafe {
                        PlaySoundW(
                            clip.as_ptr().cast(),
                            std::ptr::null_mut(),
                            SND_MEMORY | SND_NODEFAULT | SND_NOSTOP,
                        );
                    }
                }
            });
        if let Ok(job) = job {
            self.sender = Some(tx);
            self.job = Some(job);
        }
    }
}
impl Drop for Feedback {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(job) = self.job.take() {
            let _ = job.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interface_gain_respects_pcm_header_and_silence() {
        use silune_desktop::Cue;
        for cue in [Cue::Tap, Cue::Navigate, Cue::Toggle] {
            let a = pcm(cue, 100);
            assert_eq!(&a[20..24], &[1, 0, 1, 0]);
            assert_eq!(&a[34..36], b"\x10\0");
            let span = data_span(&a).unwrap();
            assert_eq!(span.len(), 7040 * 2);
            assert!(data_span(&a[..span.end - 1]).is_none());
            let b = pcm(cue, 0);
            assert_eq!(&a[..span.start], &b[..span.start]);
            assert!(a[span.clone()].iter().any(|b| *b != 0));
            assert!(b[span].iter().all(|b| *b == 0));
        }
    }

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
