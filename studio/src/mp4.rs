//! Small fragmented ISO BMFF writer. Each fragment is independently decodable,
//! with one video GOP and zero or more raw AAC-LC audio tracks.
use crate::{
    codec,
    video::{Video, AAC_FRAMES, RATE, SECOND},
};
use anyhow::{ensure, Context, Result};
use std::io::Write;

#[derive(Clone, Debug)]
pub struct Format {
    pub video: Video,
    pub decoder: codec::Config,
    pub audio: Vec<String>,
}

#[derive(Default)]
struct Boxes(Vec<u8>);
impl Boxes {
    fn push(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes)
    }
    fn u16(&mut self, v: u16) {
        self.push(&v.to_be_bytes())
    }
    fn u32(&mut self, v: u32) {
        self.push(&v.to_be_bytes())
    }
    fn u64(&mut self, v: u64) {
        self.push(&v.to_be_bytes())
    }
    fn zeros(&mut self, n: usize) {
        self.0.resize(self.0.len() + n, 0);
    }
    fn atom(&mut self, tag: &[u8; 4], body: impl FnOnce(&mut Self)) {
        let start = self.0.len();
        self.u32(0);
        self.push(tag);
        body(self);
        let len = (self.0.len() - start) as u32;
        self.0[start..start + 4].copy_from_slice(&len.to_be_bytes());
    }
    fn matrix(&mut self) {
        for v in [65536, 0, 0, 0, 65536, 0, 0, 0, 0x40000000] {
            self.u32(v);
        }
    }
    fn video_entry(&mut self, f: &Format) {
        let (entry, tag, config) = f.decoder.mp4();
        self.atom(entry, |b| {
            b.zeros(6);
            b.u16(1);
            b.zeros(16);
            b.u16(f.video.width as u16);
            b.u16(f.video.height as u16);
            b.u32(72 << 16);
            b.u32(72 << 16);
            b.u32(0);
            b.u16(1);
            b.zeros(32);
            b.u16(24);
            b.u16(0xffff);
            b.atom(tag, |c| c.push(&config));
            // CICP primaries, transfer and matrix. Both paths use limited range.
            b.atom(b"colr", |c| {
                c.push(b"nclx");
                for tag in if f.video.encoder.hdr() {
                    [9, 16, 9]
                } else {
                    [1, 1, 1]
                } {
                    c.u16(tag);
                }
                c.push(&[0]);
            });
        });
    }
    fn audio_entry(&mut self, id: u16) {
        self.atom(b"mp4a", |b| {
            b.zeros(6);
            b.u16(1);
            b.zeros(8);
            b.u16(2);
            b.u16(16);
            b.u32(0);
            b.u32(RATE << 16);
            b.atom(b"esds", |b| {
                b.u32(0);
                b.push(&[0x03, 25]);
                b.u16(id);
                b.push(&[0]);
                b.push(&[0x04, 17, 0x40, 0x15, 0, 0x10, 0]);
                b.u32(160000);
                b.u32(160000);
                // MPEG-4 AAC LC, sampling index 3 (48 kHz), stereo.
                b.push(&[0x05, 2, 0x11, 0x90, 0x06, 1, 2]);
            });
        });
    }

    fn track(&mut self, id: u32, name: &str, f: &Format, lead: u32) {
        let video = id == 1;
        self.atom(b"trak", |b| {
            b.atom(b"tkhd", |b| {
                b.u32(if id <= 2 { 3 } else { 2 });
                b.u64(0);
                b.u32(id);
                b.u32(0);
                b.u32(0);
                b.u64(0);
                b.u16(0);
                b.u16(if video { 0 } else { 1 });
                b.u16(if video { 0 } else { 0x100 });
                b.u16(0);
                b.matrix();
                b.u32(if video { f.video.width << 16 } else { 0 });
                b.u32(if video { f.video.height << 16 } else { 0 });
            });
            if video && lead != 0 {
                // All composition offsets stay nonnegative. One open-ended
                // edit trims the decoder lead from the movie timeline so
                // both Media Foundation and FFmpeg present frame zero at 0.
                b.atom(b"edts", |b| {
                    b.atom(b"elst", |b| {
                        b.u32(0);
                        b.u32(1);
                        b.u32(0);
                        b.u32(lead);
                        b.u32(1 << 16);
                    });
                });
            }
            b.atom(b"mdia", |b| {
                b.atom(b"mdhd", |b| {
                    b.u32(0);
                    b.u64(0);
                    b.u32(if video { SECOND as u32 } else { RATE });
                    b.u32(0);
                    b.u16(0x55c4);
                    b.u16(0);
                });
                b.atom(b"hdlr", |b| {
                    b.u64(0);
                    b.push(if video { b"vide" } else { b"soun" });
                    b.zeros(12);
                    b.push(name.as_bytes());
                    b.push(&[0]);
                });
                b.atom(b"minf", |b| {
                    if video {
                        b.atom(b"vmhd", |b| {
                            b.u32(1);
                            b.u64(0);
                        });
                    } else {
                        b.atom(b"smhd", |b| b.u64(0));
                    }
                    b.atom(b"dinf", |b| {
                        b.atom(b"dref", |b| {
                            b.u32(0);
                            b.u32(1);
                            b.atom(b"url ", |b| b.u32(1));
                        })
                    });
                    b.atom(b"stbl", |b| {
                        b.atom(b"stsd", |b| {
                            b.u32(0);
                            b.u32(1);
                            if video {
                                b.video_entry(f)
                            } else {
                                b.audio_entry(id as u16)
                            }
                        });
                        for t in [b"stts", b"stsc", b"stco"] {
                            b.atom(t, |b| b.u64(0));
                        }
                        b.atom(b"stsz", |b| b.zeros(12));
                    });
                });
            });
        });
    }
}

impl Format {
    pub fn init(&self) -> Result<Vec<u8>> {
        self.header().map(|(data, _)| data)
    }
    pub(crate) fn header(&self) -> Result<(Vec<u8>, Timing)> {
        self.header_with_lead(0)
    }
    pub(crate) fn export_header(&self) -> Result<(Vec<u8>, Timing)> {
        ensure!(
            self.video.encoder == crate::video::Acceleration::Software
                && (15..=60).contains(&self.video.fps),
            "Unsupported offline AVC format"
        );
        self.header_with_lead(composition_lead(self.video.fps))
    }
    fn header_with_lead(&self, lead: u32) -> Result<(Vec<u8>, Timing)> {
        self.video.validate()?;
        ensure!(
            self.audio.len() <= 6
                && self
                    .audio
                    .iter()
                    .all(|n| !n.is_empty() && n.len() <= 160 && !n.contains('\0')),
            "Invalid audio track list"
        );
        let mut b = Boxes::default();
        b.atom(b"ftyp", |b| {
            b.push(b"iso6");
            b.u32(512);
            b.push(b"iso6isommp41avc1");
        });
        let mut timing = Timing {
            lead,
            ..Timing::default()
        };
        b.atom(b"moov", |b| {
            b.atom(b"mvhd", |b| {
                b.u32(0);
                b.u64(0);
                b.u32(1000);
                timing.movie = b.0.len() as u64;
                b.u32(0);
                b.u32(65536);
                b.u16(256);
                b.zeros(10);
                b.matrix();
                b.zeros(24);
                b.u32(self.audio.len() as u32 + 2);
            });
            b.track(1, "Silune", self, lead);
            for (i, name) in self.audio.iter().enumerate() {
                b.track(i as u32 + 2, name, self, 0);
            }
            b.atom(b"mvex", |b| {
                b.atom(b"mehd", |b| {
                    b.u32(1 << 24);
                    timing.fragmented = b.0.len() as u64;
                    b.u64(0);
                });
                for id in 1..=self.audio.len() as u32 + 1 {
                    b.atom(b"trex", |b| {
                        b.u32(0);
                        b.u32(id);
                        b.u32(1);
                        b.zeros(12);
                    });
                }
            });
        });
        Ok((b.0, timing))
    }
}

/// Keep seek offsets for the local VOD player. A partial recording remains
/// a sequence of self-contained fragments even if finalization is interrupted.
#[derive(Default)]
pub(crate) struct Timing {
    movie: u64,
    fragmented: u64,
    lead: u32,
    duration: u64,
    skip: u32,
    entries: Vec<(u64, u64)>,
}
impl Timing {
    pub(crate) fn for_recovery(movie: u64, fragmented: u64) -> Self {
        Self {
            movie,
            fragmented,
            ..Self::default()
        }
    }
    pub(crate) fn keyframe(&mut self, sequence: u32, offset: u64, start: u64, end: u64) {
        self.duration = end.div_ceil((SECOND / 1000) as u64);
        // Keep the index below 1 MiB even for very long captures.
        if self.entries.len() >= 65536 {
            let mut keep = false;
            self.entries.retain(|_| {
                keep = !keep;
                keep
            });
            self.skip += 1;
        }
        if (sequence - 1) & ((1 << self.skip) - 1) == 0 {
            self.entries.push((start + u64::from(self.lead), offset));
        }
    }
    pub(crate) fn finish(&self, out: &mut (impl Write + std::io::Seek)) -> Result<()> {
        use std::io::SeekFrom;
        ensure!(
            self.movie > 0 && self.fragmented > 0 && !self.entries.is_empty(),
            "Missing movie header"
        );
        let mut b = Boxes::default();
        b.atom(b"mfra", |b| {
            b.atom(b"tfra", |b| {
                b.u32(1 << 24);
                b.u32(1);
                b.u32(0);
                b.u32(self.entries.len() as u32);
                for &(pts, offset) in &self.entries {
                    b.u64(pts);
                    b.u64(offset);
                    b.push(&[1, 1, 1]);
                }
            });
            let total = b.0.len() + 16;
            b.atom(b"mfro", |b| {
                b.u32(0);
                b.u32(total as u32);
            });
        });
        out.write_all(&b.0)?;
        out.seek(SeekFrom::Start(self.fragmented))?;
        out.write_all(&self.duration.to_be_bytes())?;
        out.seek(SeekFrom::Start(self.movie))?;
        out.write_all(
            &u32::try_from(self.duration)
                .unwrap_or(u32::MAX)
                .to_be_bytes(),
        )?;
        Ok(())
    }
}

// Offline AVC runs at 15–60 fps with at most four pictures of reorder.
pub(crate) const MAX_REORDER: u64 = 4;
pub(crate) fn composition_lead(fps: u32) -> u32 {
    (MAX_REORDER as u32 * SECOND as u32).div_ceil(fps)
}

/// Timing and sizes for a contiguous track. Only the small fragment header
/// must be rewritten to move an intact fragment into another timeline.
#[derive(Clone, Debug, Default)]
pub struct Run {
    pub base: u64,
    pub durations: Vec<u32>,
    pub sizes: Vec<u32>,
    pub data: Vec<u8>,
    /// PTS - DTS plus decoder lead in 100 ns units, only for offline AVC.
    /// Recording and replay leave this empty and use their original trun.
    pub(crate) composition: Vec<u32>,
}

impl Run {
    pub fn add(&mut self, base: u64, duration: u32, sample: &[u8]) -> Result<()> {
        ensure!(
            duration > 0 && !sample.is_empty(),
            "Missing audio/video data"
        );
        ensure!(
            self.sizes.len() < 8192 && self.data.len() + sample.len() <= 128 * 1024 * 1024,
            "Media fragment exceeded its budget"
        );
        if self.sizes.is_empty() {
            self.base = base;
        }
        self.sizes.push(sample.len() as u32);
        self.durations.push(duration);
        self.data.extend_from_slice(sample);
        Ok(())
    }
    pub fn add_aac(&mut self, base: u64, data: &[u8]) -> Result<()> {
        self.add(base, AAC_FRAMES, data)
    }
    pub fn end(&self) -> u64 {
        self.base + self.durations.iter().map(|n| u64::from(*n)).sum::<u64>()
    }

    fn validate_composition(&self) -> Result<()> {
        if self.composition.is_empty() {
            return Ok(());
        }
        let lead = self.composition[0];
        ensure!(
            self.composition.len() == self.sizes.len()
                && self.composition.len() == self.durations.len()
                && (1..=composition_lead(15)).contains(&lead),
            "Invalid composition table"
        );
        // An independently decodable closed GOP must present exactly one
        // picture on every frame boundary, including the final drained GOP.
        let mut dts = self.base;
        let mut pts = Vec::with_capacity(self.sizes.len());
        for (&duration, &offset) in self.durations.iter().zip(&self.composition) {
            ensure!(
                duration > 0 && offset <= 2 * lead,
                "Invalid composition offset or duration"
            );
            pts.push(
                dts.checked_add_signed(i64::from(offset) - i64::from(lead))
                    .context("Invalid presentation timestamp")?,
            );
            dts = dts
                .checked_add(u64::from(duration))
                .context("Invalid decode timestamp")?;
        }
        pts.sort_unstable();
        let mut expected = self.base;
        for (time, duration) in pts.into_iter().zip(&self.durations) {
            ensure!(
                time == expected,
                "Missing, duplicate or cross-GOP presentation timestamp"
            );
            expected += u64::from(*duration);
        }
        Ok(())
    }
}

#[test]
fn composition_requires_every_display_boundary_once_within_its_gop() -> Result<()> {
    let mut fragment = Fragment::empty(0);
    for (time, duration) in [(0, 3), (3, 3), (6, 4), (10, 3)] {
        fragment.video.add(time, duration, &[1])?;
    }
    // Display order 0, 3, 6, 10. Decode order 0, 10, 3, 6.
    fragment.video.composition = vec![10, 17, 7, 6];
    let mut output = Vec::new();
    fragment.write(&mut output, 1, 0, 0)?;
    assert!(!output.is_empty());
    for invalid in [
        vec![10, 17, 7],
        vec![13, 7, 10, 10],
        vec![10, 17, 7, 3],
        vec![10, 20, 7, 6],
        vec![10, 17, 3, 6],
    ] {
        output.clear();
        fragment.video.composition = invalid;
        assert!(fragment.write(&mut output, 1, 0, 0).is_err());
        assert!(output.is_empty());
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Fragment {
    pub video: Run,
    pub audio: Vec<Run>,
}

impl Fragment {
    pub fn empty(channels: usize) -> Self {
        Self {
            video: Run::default(),
            audio: (0..channels).map(|_| Run::default()).collect(),
        }
    }
    fn tracks(&self) -> impl Iterator<Item = &Run> {
        std::iter::once(&self.video).chain(self.audio.iter())
    }
    pub fn bytes(&self) -> usize {
        self.tracks().map(|r| r.data.len()).sum()
    }
    pub fn write(
        &self,
        mut dest: impl Write,
        sequence: u32,
        video_origin: u64,
        audio_origin: u64,
    ) -> Result<()> {
        ensure!(
            !self.video.sizes.is_empty() && self.audio.len() <= 6,
            "Empty video fragment or too many tracks"
        );
        self.video.validate_composition()?;
        let mut b = Boxes::default();
        let mut offsets = vec![];
        let mut position = 0;
        b.atom(b"moof", |b| {
            b.atom(b"mfhd", |b| {
                b.u32(0);
                b.u32(sequence);
            });
            for (idx, run) in self.tracks().enumerate() {
                if run.sizes.is_empty() {
                    continue;
                }
                let video = idx == 0;
                b.atom(b"traf", |b| {
                    b.atom(b"tfhd", |b| {
                        b.u32(0x20000);
                        b.u32(1 + idx as u32);
                    });
                    b.atom(b"tfdt", |b| {
                        b.u32(1 << 24);
                        b.u64(run.base.saturating_sub(if video {
                            video_origin
                        } else {
                            audio_origin
                        }));
                    });
                    b.atom(b"trun", |b| {
                        let composition = video && !run.composition.is_empty();
                        b.u32(if composition { 0xf01 } else { 0x701 });
                        b.u32(run.sizes.len() as u32);
                        offsets.push((b.0.len(), position));
                        b.u32(0);
                        for (i, (len, duration)) in run.sizes.iter().zip(&run.durations).enumerate()
                        {
                            b.u32(*duration);
                            b.u32(*len);
                            b.u32(if video && i > 0 {
                                0x01010000
                            } else {
                                0x02000000
                            });
                            if composition {
                                b.u32(run.composition[i]);
                            }
                        }
                    });
                });
                position += run.data.len();
            }
        });
        let header = b.0.len() + 8;
        ensure!(position + header <= i32::MAX as usize, "Fragment too large");
        for (off, payload) in offsets {
            b.0[off..off + 4].copy_from_slice(&((header + payload) as u32).to_be_bytes());
        }
        b.u32((position + 8) as u32);
        b.push(b"mdat");
        dest.write_all(&b.0)?;
        for r in self.tracks() {
            dest.write_all(&r.data)?;
        }
        Ok(())
    }
}
