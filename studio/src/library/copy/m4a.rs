//! Remux every AAC-LC track into one fragmented audio-only file. Rebuild
//! headers from validated fields, then copy contiguous audio ranges from disk.
use super::{
    fragments::{take, Fragments, Layout, Sample},
    running,
};
use crate::{mp4::Format, mux::audio_position, video::AAC_FRAMES};
use anyhow::{ensure, Context, Result};
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::atomic::AtomicBool;

fn atom(out: &mut Vec<u8>, tag: &[u8; 4], bytes: &[u8]) {
    out.extend_from_slice(&((bytes.len() + 8) as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(bytes);
}
fn header(info: Layout) -> Result<Vec<u8>> {
    // Use our own muxer's track descriptions, including the original labels,
    // default selection, alternate group, sample rate and AAC extradata.
    let count = info.audio.len();
    let init = Format {
        video: info.video,
        decoder: info.decoder,
        audio: info.audio,
    }
    .init()?;
    let mut boxes = init.as_slice();
    take(&mut boxes, b"ftyp")?;
    let mut source = take(&mut boxes, b"moov")?;
    let mut movie = Vec::new();
    let mut mvhd = take(&mut source, b"mvhd")?.to_vec();
    mvhd[16..20].copy_from_slice(&u32::try_from(info.ms)?.to_be_bytes());
    atom(&mut movie, b"mvhd", &mvhd);
    take(&mut source, b"trak")?; // Skip video. Keep AAC track IDs 2..7.
    for _ in 0..count {
        atom(&mut movie, b"trak", take(&mut source, b"trak")?);
    }
    let mut ext = take(&mut source, b"mvex")?;
    let mut mvex = Vec::new();
    let mut mehd = take(&mut ext, b"mehd")?.to_vec();
    mehd[4..].copy_from_slice(&info.ms.to_be_bytes());
    atom(&mut mvex, b"mehd", &mehd);
    take(&mut ext, b"trex")?;
    mvex.extend_from_slice(ext);
    atom(&mut movie, b"mvex", &mvex);
    let mut out = Vec::new();
    atom(&mut out, b"ftyp", b"iso6\0\0\x02\0iso6isommp41");
    atom(&mut out, b"moov", &movie);
    Ok(out)
}

fn fragment(samples: &[Sample], sequence: u32) -> Result<(Vec<u8>, u64)> {
    let mut moof = Vec::new();
    let mut mfhd = vec![0; 4];
    mfhd.extend_from_slice(&sequence.to_be_bytes());
    atom(&mut moof, b"mfhd", &mfhd);
    let mut payload = 0u64;
    let mut offsets = Vec::new();
    for run in samples.chunk_by(|a, b| a.track == b.track) {
        let first = &run[0];
        let mut traf = Vec::new();
        atom(&mut traf, b"tfhd", &[0, 2, 0, 0, 0, 0, 0, first.track]);
        let mut tfdt = vec![1, 0, 0, 0];
        tfdt.extend_from_slice(&audio_position(first.pts).to_be_bytes());
        atom(&mut traf, b"tfdt", &tfdt);
        // data-offset-present, sample-duration-present, sample-size-present.
        let mut trun = vec![0, 0, 3, 1];
        trun.extend_from_slice(&(run.len() as u32).to_be_bytes());
        offsets.push((moof.len() + 8 + traf.len() + 8 + trun.len(), payload));
        trun.extend_from_slice(&[0; 4]);
        for s in run {
            ensure!(s.offset == samples[0].offset + payload, "Invalid AAC range");
            trun.extend_from_slice(&AAC_FRAMES.to_be_bytes());
            trun.extend_from_slice(&s.size.to_be_bytes());
            payload += u64::from(s.size);
        }
        atom(&mut traf, b"trun", &trun);
        atom(&mut moof, b"traf", &traf);
    }
    for (pos, offset) in offsets {
        let at = i32::try_from(moof.len() as u64 + 16 + offset)?;
        moof[pos..pos + 4].copy_from_slice(&at.to_be_bytes());
    }
    let mut out = Vec::new();
    atom(&mut out, b"moof", &moof);
    out.extend_from_slice(&u32::try_from(payload + 8)?.to_be_bytes());
    out.extend_from_slice(b"mdat");
    Ok((out, payload))
}

pub(super) fn write(
    input: &mut (impl Read + Seek),
    out: &mut impl Write,
    stop: &AtomicBool,
) -> Result<()> {
    let len = input.seek(SeekFrom::End(0))?;
    let info = Layout::read(input)?;
    ensure!(!info.audio.is_empty(), "rec.compactNoAac");
    let mut reader = Fragments::new(&info, len);
    let duration = info.ms;
    out.write_all(&header(info)?)?;
    let mut samples = Vec::new();
    let mut sequence = 0;
    let mut video_end = 0;
    let mut buf = vec![0; 128 * 1024];
    while reader.read(input, &mut samples)? {
        running(stop)?;
        let last = samples.iter().rfind(|s| s.track == 1).context("No video")?;
        video_end = last.pts + last.duration;
        samples.retain(|s| s.track != 1);
        if samples.is_empty() {
            continue;
        }
        samples.sort_unstable_by_key(|s| s.offset);
        sequence += 1;
        let (prefix, mut left) = fragment(&samples, sequence)?;
        out.write_all(&prefix)?;
        input.seek(SeekFrom::Start(samples[0].offset))?;
        while left > 0 {
            running(stop)?;
            let n = left.min(buf.len() as u64) as usize;
            input.read_exact(&mut buf[..n])?;
            out.write_all(&buf[..n])?;
            left -= n as u64;
        }
    }
    ensure!(
        sequence > 0 && video_end.div_ceil(10_000) == duration,
        "Incomplete recording"
    );
    Ok(())
}
