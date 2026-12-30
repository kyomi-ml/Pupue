//! Deterministic capture fixture. No microphone, speaker, network or desktop.
use crate::video::{Video, RATE};

pub fn pulse(start: u64, channel: u32, block: &mut crate::audio::AudioBlock) {
    let hz = (400 + channel * 200) as f32;
    for (i, pair) in block.chunks_exact_mut(2).enumerate() {
        let local = (start + i as u64) % u64::from(RATE);
        let sample = if local < u64::from(RATE / 50) {
            ((std::f32::consts::TAU * hz * local as f32 / RATE as f32).sin() * 2500.0) / 32768.0
        } else {
            0.0
        };
        pair.fill(sample);
    }
}

// The same legal-range sample levels in the high bits of P010 words.
pub fn reference_frame(video: Video, frame: u64, bytes: &mut [u8]) {
    if !video.encoder.hdr() {
        return nv12(video, frame, bytes);
    }
    let n = video.nv12_size();
    nv12(video, frame, &mut bytes[..n]);
    for i in (0..n).rev() {
        bytes[2 * i + 1] = bytes[i];
        bytes[2 * i] = 0;
    }
}

/// Luma bands and an exact binary frame number, readable after lossy compression.
pub fn nv12(video: Video, frame: u64, bytes: &mut [u8]) {
    let w = video.width as usize;
    let h = video.height as usize;
    let (luma, chroma) = bytes.split_at_mut(w * h);
    let cell = w / 32;
    let marker = (frame * (w as u64) / video.fps as u64) % w as u64;
    let flash = frame % u64::from(video.fps) == 0;
    for (row, line) in luma.chunks_exact_mut(w).enumerate() {
        if row < h / 8 {
            line.fill(16);
            for (bit, chunk) in line.chunks_exact_mut(cell).take(32).enumerate() {
                if frame & (1 << bit) != 0 {
                    chunk.fill(235);
                }
            }
        } else if row < h / 4 {
            line.fill(if flash { 235 } else { 16 });
        } else {
            line.fill(20 + (160 * row / h) as u8);
            let start = marker as usize;
            line[start..(start + w / 32).min(w)].fill(224);
        }
    }
    chroma.fill(128);
}
