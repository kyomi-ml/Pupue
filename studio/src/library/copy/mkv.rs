//! Matroska remux. Silune MP4 stores length-prefixed AVC/HEVC, AV1 OBUs
//! and raw AAC frames. Copy each packet and decoder configuration verbatim.
use super::{
    fragments::{Fragments, Layout, Sample},
    running, Metadata,
};
use crate::codec::Config;
use anyhow::{ensure, Context, Result};
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::atomic::AtomicBool;

const CUES: u32 = 0x1c53bb6b;
// Match the original video clock. Convert each absolute AAC timestamp
// independently to avoid accumulating error at 48 kHz.
const NS: u64 = 100;

#[derive(Default)]
struct Ebml(Vec<u8>);
impl Ebml {
    fn header(&mut self, id: u32, len: usize) {
        self.0
            .extend_from_slice(&id.to_be_bytes()[(id.leading_zeros() / 8) as usize..]);
        let mut bytes = 1;
        while len >= (1usize << (bytes * 7)) - 1 {
            bytes += 1;
        }
        let value = (len as u64) | (1u64 << (bytes * 7));
        self.0.extend_from_slice(&value.to_be_bytes()[8 - bytes..]);
    }
    fn bytes(&mut self, id: u32, data: &[u8]) {
        self.header(id, data.len());
        self.0.extend_from_slice(data);
    }
    fn uint(&mut self, id: u32, n: u64) {
        self.bytes(
            id,
            &n.to_be_bytes()[(n.leading_zeros() / 8).min(7) as usize..],
        );
    }
    fn master(&mut self, id: u32, write: impl FnOnce(&mut Ebml)) {
        let mut content = Self::default();
        write(&mut content);
        self.bytes(id, &content.0);
    }
}
fn header() -> Vec<u8> {
    let mut b = Ebml::default();
    b.master(0x1a45dfa3, |h| {
        h.uint(0x4286, 1);
        h.uint(0x42f7, 1);
        h.uint(0x42f2, 4);
        h.uint(0x42f3, 8);
        h.bytes(0x4282, b"matroska");
        h.uint(0x4287, 4);
        h.uint(0x4285, 2);
    });
    b.0.extend_from_slice(&0x18538067u32.to_be_bytes());
    b.0
}
fn directory(duration: u64, cues: u64, unit: u64) -> Vec<u8> {
    let mut b = Ebml::default();
    b.master(0x114d9b74, |h| {
        h.master(0x4dbb, |s| {
            s.bytes(0x53ab, &CUES.to_be_bytes());
            s.bytes(0x53ac, &cues.to_be_bytes());
        })
    });
    b.master(0x1549a966, |i| {
        i.uint(0x2ad7b1, NS * unit);
        i.bytes(0x4489, &(duration as f64 / unit as f64).to_be_bytes());
        i.bytes(0x4d80, b"Silune");
        i.bytes(0x5741, b"Silune");
    });
    b.0
}

fn tracks(info: &Layout, duration: u64, meta: Option<&Metadata>) -> Result<Vec<u8>> {
    let mut b = Ebml::default();
    b.master(0x1654ae6b, |tracks| {
        for id in 1..=1 + info.audio.len() {
            tracks.master(0xae, |t| {
                t.uint(0xd7, id as u64);
                t.uint(0x73c5, id as u64);
                t.uint(0x83, if id == 1 { 1 } else { 2 });
                t.uint(0x88, u64::from(id <= 2));
                t.uint(0x9c, 0);
                t.bytes(0x22b59c, b"und");
                if id == 1 {
                    let id: &[u8] = match &info.decoder {
                        Config::H264(_) => b"V_MPEG4/ISO/AVC",
                        Config::Hevc(_) => b"V_MPEGH/ISO/HEVC",
                        Config::Av1(_) => b"V_AV1",
                    };
                    t.bytes(0x86, id);
                    t.bytes(0x63a2, &info.decoder.mp4().2);
                    t.uint(0x23e383, duration * NS);
                    t.master(0xe0, |v| {
                        v.uint(0xb0, u64::from(info.video.width));
                        v.uint(0xba, u64::from(info.video.height));
                        v.master(0x55b0, |c| {
                            let hdr = info.video.encoder.hdr();
                            c.uint(0x55b1, if hdr { 9 } else { 1 }); // matrix
                            c.uint(0x55b2, if hdr { 10 } else { 8 }); // bits per channel
                            c.uint(0x55b9, 1); // limited range
                            c.uint(0x55ba, if hdr { 16 } else { 1 }); // PQ or Rec.709
                            c.uint(0x55bb, if hdr { 9 } else { 1 }); // primaries
                        });
                    });
                } else {
                    t.bytes(0x86, b"A_AAC");
                    t.bytes(0x63a2, &[0x11, 0x90]);
                    t.bytes(0x536e, info.audio[id - 2].as_bytes());
                    t.master(0xe1, |a| {
                        a.bytes(0xb5, &48000f64.to_be_bytes());
                        a.uint(0x9f, 2);
                    });
                }
            });
        }
    });
    if let Some(m) = meta.filter(|m| !m.markers_ms.is_empty()) {
        let marks = &m.markers_ms;
        ensure!(
            marks.windows(2).all(|p| p[0] <= p[1]) && marks.last().is_some_and(|&n| n < info.ms),
            "Invalid marker times"
        );
        b.master(0x1043a770, |chapters| {
            chapters.master(0x45b9, |edition| {
                for (i, &ms) in marks.iter().enumerate() {
                    edition.master(0xb6, |a| {
                        a.uint(0x73c4, (i + 1) as u64);
                        a.uint(0x91, ms * 1_000_000);
                        let end = marks.get(i + 1).copied().unwrap_or(info.ms).max(ms + 1);
                        a.uint(0x92, end * 1_000_000);
                        a.master(0x80, |name| {
                            name.bytes(0x85, format!("Marker {}", i + 1).as_bytes())
                        });
                    });
                }
            })
        });
    }
    Ok(b.0)
}

// One timed BlockGroup per cluster. Use decode order and a signed relative
// timecode for reordered AVC. The ordinary recording format retains 100 ns.
#[derive(Default)]
struct Packet {
    cluster: Ebml,
    block: Ebml,
    inner: Ebml,
}
impl Packet {
    fn header(&mut self, s: &Sample, prev: u64, unit: u64) -> Result<&[u8]> {
        let Self {
            cluster,
            block,
            inner,
        } = self;
        cluster.0.clear();
        block.0.clear();
        inner.0.clear();
        let pts = s.pts / unit;
        let dts = s.dts / unit;
        let delta = i16::try_from(pts as i64 - dts as i64)?;
        inner.uint(0x9b, (s.pts + s.duration) / unit - pts);
        if !s.key {
            inner.bytes(0xfb, &((prev / unit) as i64 - pts as i64).to_be_bytes());
        }
        let size = s.size as usize;
        inner.header(0xa1, 4 + size);
        inner.0.push(0x80 | s.track);
        inner.0.extend_from_slice(&delta.to_be_bytes());
        inner.0.push(0);
        block.uint(0xe7, dts);
        block.header(0xa0, inner.0.len() + size);
        block.0.extend_from_slice(&inner.0);
        cluster.header(0x1f43b675, block.0.len() + size);
        cluster.0.extend_from_slice(&block.0);
        Ok(&cluster.0)
    }
}

pub(super) fn write(
    input: &mut (impl Read + Seek),
    out: &mut (impl Write + Seek),
    meta: Option<&Metadata>,
    stop: &AtomicBool,
) -> Result<()> {
    let len = input.seek(SeekFrom::End(0))?;
    let info = Layout::read(input)?;
    let mut reader = Fragments::new(&info, len);
    let mut samples = Vec::new();
    ensure!(reader.read(input, &mut samples)?, "Empty MP4");
    let frame = samples.iter().find(|s| s.track == 1).context("No video")?;
    let header = header();
    out.write_all(&header)?;
    out.write_all(&[0; 8])?;
    // At 100 microseconds per tick an offset of ±3.27 seconds fits i16.
    let unit = if reader.composition() { 1_000 } else { 1 };
    let dirs = directory(0, 0, unit);
    let fields = tracks(&info, frame.duration, meta)?;
    out.write_all(&dirs)?;
    out.write_all(&fields)?;
    let mut pos = (dirs.len() + fields.len()) as u64;
    let mut packet = Packet::default();
    let mut buf = vec![0u8; 128 * 1024];
    let mut video_pts = 0;
    let mut video_end = 0;
    let mut end = 0;
    let mut cues = Vec::new();
    let mut key = 0u64;
    let mut stride = 1;
    loop {
        if reader.composition() {
            samples.sort_unstable_by_key(|s| (s.dts, s.track));
        }
        for s in &samples {
            running(stop)?;
            if s.track == 1 && s.key {
                if cues.len() >= 65536 {
                    let mut keep = false;
                    cues.retain(|_| {
                        keep = !keep;
                        keep
                    });
                    stride *= 2;
                }
                if key % stride == 0 {
                    cues.push((s.pts / unit, pos));
                }
                key += 1;
            }
            let prefix = packet.header(s, video_pts, unit)?;
            out.write_all(prefix)?;
            input.seek(SeekFrom::Start(s.offset))?;
            let mut left = s.size as usize;
            while left > 0 {
                running(stop)?;
                let n = left.min(buf.len());
                input.read_exact(&mut buf[..n])?;
                out.write_all(&buf[..n])?;
                left -= n;
            }
            pos += (prefix.len() + s.size as usize) as u64;
            if s.track == 1 {
                video_pts = s.pts;
                video_end = video_end.max(s.pts + s.duration);
            }
            end = end.max(s.pts + s.duration);
        }
        if !reader.read(input, &mut samples)? {
            break;
        }
    }
    ensure!(video_end.div_ceil(10_000) == info.ms, "Incomplete video");
    let mut index = Ebml::default();
    index.master(CUES, |c| {
        for (pts, offset) in cues {
            c.master(0xbb, |p| {
                p.uint(0xb3, pts);
                p.master(0xb7, |t| {
                    t.uint(0xf7, 1);
                    t.uint(0xf1, offset);
                });
            });
        }
    });
    out.write_all(&index.0)?;
    let size = pos + index.0.len() as u64;
    ensure!(size < (1 << 56) - 1, "Matroska size limit");
    out.seek(SeekFrom::Start(header.len() as u64))?;
    out.write_all(&(size | (1 << 56)).to_be_bytes())?;
    out.write_all(&directory(end, pos, unit))?;
    Ok(())
}

#[test]
fn offline_avc_roundtrips_in_decode_order() -> Result<()> {
    use crate::{
        mf::MediaRuntime,
        mux::Movie,
        session::{reference, Pipeline},
        video::{Acceleration, Video},
    };
    use std::{fs::File, os::windows::process::CommandExt};
    let _runtime = MediaRuntime::start()?;
    let dir = tempfile::tempdir()?;
    let mp4 = dir.path().join("quality.mp4");
    let mkv = dir.path().join("quality.mkv");
    let v = Video {
        width: 1280,
        height: 720,
        fps: 30,
        kbps: 6000,
        encoder: Acceleration::Software,
    };
    let movie = reference(Pipeline::export(v)?, 3, 1, Movie::create(&mp4)?)?;
    assert_eq!(movie.frames(), 90);
    let mut input = File::open(&mp4)?;
    let layout = Layout::read(&mut input)?;
    let mut reader = Fragments::new(&layout, input.metadata()?.len());
    let mut samples = vec![];
    let mut count = 0;
    let mut inverted = false;
    while reader.read(&mut input, &mut samples)? {
        for sample in samples.iter().filter(|s| s.track == 1) {
            assert_eq!(sample.pts, crate::video::ticks(count, v.fps) as u64);
            inverted |= sample.pts < sample.dts;
            count += 1;
        }
    }
    assert_eq!(count, 90);
    assert_eq!(inverted, reader.composition());
    write(
        &mut input,
        &mut File::create(&mkv)?,
        None,
        &AtomicBool::new(false),
    )?;
    if let Some(ffmpeg) = std::env::var_os("FFMPEG") {
        for path in [&mp4, &mkv] {
            let result = std::process::Command::new(&ffmpeg)
                .creation_flags(0x08000000)
                .args(["-nostdin", "-hide_banner", "-xerror", "-i"])
                .arg(path)
                .args([
                    "-vf",
                    "showinfo",
                    "-fps_mode",
                    "passthrough",
                    "-f",
                    "null",
                    "-",
                ])
                .output()?;
            let log = String::from_utf8_lossy(&result.stderr);
            ensure!(result.status.success(), "Independent decode failed");
            let rows = log
                .lines()
                .filter(|line| line.contains("Parsed_showinfo") && line.contains("pts_time:"))
                .collect::<Vec<_>>();
            assert_eq!(rows.len(), 90);
            let b_frames = rows.iter().filter(|line| line.contains("type:B")).count();
            assert_eq!(b_frames > 0, inverted);
            println!(
                "{:?}: 90 decoded pictures, {b_frames} B-frames",
                path.extension().unwrap()
            );
            for (index, line) in rows.iter().enumerate() {
                let time = line
                    .split_once("pts_time:")
                    .unwrap()
                    .1
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .parse::<f64>()?;
                ensure!(
                    (time - index as f64 / 30.).abs() < 0.001,
                    "Unexpected timestamp at frame {index}: {time}"
                );
            }
        }
    }
    Ok(())
}
