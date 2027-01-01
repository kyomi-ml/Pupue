//! Reader for the specific fragmented MP4 layout written by crate::mp4.
//! Parse only bounded box metadata. mdat payloads stay on disk until copied.
use crate::{
    codec::Config,
    video::{ticks, Acceleration, Video, AAC_FRAMES, RATE, SECOND},
};
use anyhow::{ensure, Context, Result};
use std::io::{Read, Seek, SeekFrom};

const INVALID: &str = "Select a compatible Silune MP4 recording";
const MAX_TIME: u64 = 31 * 86_400 * SECOND as u64;
pub struct Layout {
    pub video: Video,
    pub decoder: Config,
    pub audio: Vec<String>,
    pub ms: u64,
    pub offset: u64,
    lead: u32,
}
pub struct Sample {
    pub track: u8,
    pub dts: u64,
    pub pts: u64,
    pub duration: u64,
    pub key: bool,
    pub offset: u64,
    pub size: u32,
}

fn number(bytes: &[u8], start: usize) -> Result<u32> {
    Ok(u32::from_be_bytes(
        bytes.get(start..start + 4).context(INVALID)?.try_into()?,
    ))
}
pub(super) fn take<'a>(data: &mut &'a [u8], kind: &[u8; 4]) -> Result<&'a [u8]> {
    let n = number(data, 0)? as usize;
    ensure!(n >= 8 && n <= data.len() && &data[4..8] == kind, INVALID);
    let (a, b) = data.split_at(n);
    *data = b;
    Ok(&a[8..])
}
fn child<'a>(mut data: &'a [u8], kind: &[u8; 4]) -> Result<&'a [u8]> {
    // Unlike the library's prefix scan, remux and recovery require the
    // complete box. A child cannot extend beyond the end of its parent.
    loop {
        let tag: [u8; 4] = data.get(4..8).context(INVALID)?.try_into()?;
        let body = take(&mut data, &tag)?;
        if tag == *kind {
            return Ok(body);
        }
    }
}
fn header(r: &mut impl Read) -> Result<([u8; 4], usize)> {
    let mut bytes = [0; 8];
    r.read_exact(&mut bytes)?;
    let size = number(&bytes, 0)? as usize;
    ensure!(size >= 8, INVALID);
    Ok((bytes[4..].try_into()?, size - 8))
}
fn metadata(r: &mut impl Read, len: usize) -> Result<Vec<u8>> {
    ensure!(len <= 256 * 1024, "MP4 metadata limit");
    let mut bytes = vec![0; len];
    r.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn parameter_set<'a>(data: &mut &'a [u8]) -> Result<&'a [u8]> {
    let n = u16::from_be_bytes(data.get(..2).context(INVALID)?.try_into()?) as usize;
    let unit = data.get(2..2 + n).context(INVALID)?;
    *data = &data[2 + n..];
    Ok(unit)
}

fn avc_config(bytes: &[u8]) -> Result<Config> {
    let mut data = bytes.get(6..).context(INVALID)?;
    let sps = parameter_set(&mut data)?;
    ensure!(sps.len() >= 4 && sps[0] & 31 == 7, INVALID);
    data = data.strip_prefix(&[1]).context(INVALID)?;
    let pps = parameter_set(&mut data)?;
    ensure!(
        data.is_empty() && !pps.is_empty() && pps[0] & 31 == 8,
        INVALID
    );
    Ok(Config::H264(crate::avc::Parameters {
        sps: sps.to_vec(),
        pps: pps.to_vec(),
    }))
}

fn hevc_config(encoder: Acceleration, bytes: &[u8]) -> Result<Config> {
    // The writer emits one complete VPS, SPS and PPS in this order.
    // Feed the bounded sets back through the encoder's profile parser.
    let mut data = bytes.get(23..).context(INVALID)?;
    let mut annex_b = Vec::with_capacity(data.len());
    for kind in 32..=34 {
        data = data.strip_prefix(&[0x80 | kind, 0, 1]).context(INVALID)?;
        let unit = parameter_set(&mut data)?;
        // Silune writes single-layer HEVC (nuh_layer_id = 0).
        ensure!(
            unit.len() >= 3 && unit[0] == kind << 1 && unit[1] >> 3 == 0,
            INVALID
        );
        annex_b.extend_from_slice(&[0, 0, 0, 1]);
        annex_b.extend_from_slice(unit);
    }
    ensure!(data.is_empty(), INVALID);
    Config::from_packet(encoder, &annex_b)
}

fn video_entry(entry: &mut &[u8]) -> Result<(Video, Config)> {
    let kind: [u8; 4] = entry.get(4..8).context(INVALID)?.try_into()?;
    let desc = take(entry, &kind)?;
    let dims = number(desc, 24)?;
    let mut boxes = desc.get(78..).context(INVALID)?;
    let (encoder, bytes) = match &kind {
        b"avc1" => (Acceleration::Hardware, take(&mut boxes, b"avcC")?),
        b"hvc1" => {
            let bytes = take(&mut boxes, b"hvcC")?;
            // Silune writes either two 8-bit depths or a Main 10 profile
            // with both depths set to 10. The colour box must agree below.
            let encoder = match bytes.get(17..19) {
                Some([0xf8, 0xf8]) => Acceleration::Hevc,
                Some([0xfa, 0xfa]) if bytes[1] & 31 == 2 => Acceleration::HevcHdr,
                _ => anyhow::bail!(INVALID),
            };
            (encoder, bytes)
        }
        b"av01" => (Acceleration::Av1, take(&mut boxes, b"av1C")?),
        _ => anyhow::bail!(INVALID),
    };
    let video = Video {
        width: dims >> 16,
        height: dims & 65535,
        encoder,
        ..Video::default()
    }
    .validate()?;
    let decoder = match encoder {
        Acceleration::Hevc | Acceleration::HevcHdr => hevc_config(encoder, bytes)?,
        Acceleration::Av1 => Config::from_packet(encoder, bytes.get(4..).context(INVALID)?)?,
        _ => avc_config(bytes)?,
    };
    // Only accept the exact configuration generated by Silune. This also
    // checks the fixed fields and their agreement with the sequence header.
    ensure!(decoder.mp4().2 == bytes, INVALID);
    if encoder.hdr() || !boxes.is_empty() {
        let colour = if encoder.hdr() {
            b"nclx\0\x09\0\x10\0\x09\0" // BT.2020, PQ, non-constant luminance, limited
        } else {
            b"nclx\0\x01\0\x01\0\x01\0" // Rec.709, limited
        };
        ensure!(
            take(&mut boxes, b"colr")? == colour && boxes.is_empty(),
            INVALID
        );
    }
    Ok((video, decoder))
}

impl Layout {
    pub fn read(r: &mut (impl Read + Seek)) -> Result<Self> {
        Self::parse(r, false)
    }
    pub(in crate::library) fn interrupted(r: &mut (impl Read + Seek)) -> Result<Self> {
        Self::parse(r, true)
    }
    fn parse(r: &mut (impl Read + Seek), partial: bool) -> Result<Self> {
        r.rewind()?;
        let (tag, n) = header(r)?;
        ensure!(
            &tag == b"ftyp" && n == 24 && metadata(r, n)?.starts_with(b"iso6"),
            INVALID
        );
        let (tag, n) = header(r)?;
        ensure!(&tag == b"moov", INVALID);
        let moov = metadata(r, n)?;
        let mut data = moov.as_slice();
        let mvhd = take(&mut data, b"mvhd")?;
        ensure!(number(mvhd, 12)? == 1000, INVALID);
        let ms = u64::from(number(mvhd, 16)?);
        ensure!(
            (partial && ms == 0) || (1..=MAX_TIME / 10_000).contains(&ms),
            INVALID
        );
        let mut picture = None;
        let mut audio = Vec::new();
        let mut lead = 0;
        for index in 0..7 {
            if index > 0 && data.get(4..8) == Some(b"mvex") {
                break;
            }
            let mut trak = take(&mut data, b"trak")?;
            ensure!(number(take(&mut trak, b"tkhd")?, 12)? == index + 1, INVALID);
            if index == 0 && trak.get(4..8) == Some(b"edts") {
                let mut edits = take(&mut trak, b"edts")?;
                let edit = take(&mut edits, b"elst")?;
                lead = number(edit, 12)?;
                ensure!(
                    edits.is_empty()
                        && edit.len() == 20
                        && number(edit, 0)? == 0
                        && number(edit, 4)? == 1
                        && number(edit, 8)? == 0
                        && number(edit, 16)? == 1 << 16
                        && (15..=60).any(|fps| crate::mp4::composition_lead(fps) == lead),
                    INVALID
                );
            }
            let mdia = take(&mut trak, b"mdia")?;
            ensure!(trak.is_empty(), INVALID);
            let handler = child(mdia, b"hdlr")?;
            let clock = number(child(mdia, b"mdhd")?, 12)?;
            let table = child(child(mdia, b"minf")?, b"stbl")?;
            let stsd = child(table, b"stsd")?;
            ensure!(number(stsd, 4)? == 1, INVALID);
            let mut entry = &stsd[8..];
            if index == 0 {
                ensure!(
                    handler.get(8..12) == Some(b"vide") && clock == SECOND as u32,
                    INVALID
                );
                picture = Some(video_entry(&mut entry)?);
            } else {
                ensure!(
                    handler.get(8..12) == Some(b"soun") && clock == RATE,
                    INVALID
                );
                let desc = take(&mut entry, b"mp4a")?;
                ensure!(
                    number(desc, 16)? == 0x00020010 && number(desc, 24)? == RATE << 16,
                    INVALID
                );
                let esds = child(&desc[28..], b"esds")?;
                ensure!(esds.ends_with(&[5, 2, 0x11, 0x90, 6, 1, 2]), INVALID);
                let label = handler
                    .get(24..)
                    .and_then(|b| b.strip_suffix(&[0]))
                    .context(INVALID)?;
                ensure!(
                    (1..=160).contains(&label.len()) && !label.contains(&0),
                    INVALID
                );
                audio.push(std::str::from_utf8(label)?.to_owned());
            }
            ensure!(entry.is_empty(), INVALID);
        }
        let mvex = take(&mut data, b"mvex")?;
        let mehd = child(mvex, b"mehd")?;
        ensure!(
            data.is_empty()
                && mehd.len() == 12
                && (partial || u64::from_be_bytes(mehd[4..].try_into()?) == ms),
            INVALID
        );
        let (video, decoder) = picture.context(INVALID)?;
        ensure!(lead == 0 || video.encoder.h264(), INVALID);
        Ok(Self {
            video,
            decoder,
            audio,
            ms,
            offset: r.stream_position()?,
            lead,
        })
    }
}

pub struct Fragments {
    at: u64,
    len: u64,
    number: u32,
    next: Vec<Option<u64>>,
    lead: u32,
}
impl Fragments {
    pub(super) fn composition(&self) -> bool {
        self.lead > 0
    }
    pub(in crate::library) fn position(&self) -> u64 {
        self.at
    }
    pub fn new(layout: &Layout, len: u64) -> Self {
        Self {
            at: layout.offset,
            len,
            number: 0,
            next: vec![None; layout.audio.len() + 1],
            lead: layout.lead,
        }
    }
    pub fn read(&mut self, r: &mut (impl Read + Seek), samples: &mut Vec<Sample>) -> Result<bool> {
        r.seek(SeekFrom::Start(self.at))?;
        let (tag, n) = header(r)?;
        if &tag == b"mfra" {
            ensure!(
                self.number > 0 && self.at + 8 + n as u64 == self.len && n >= 16,
                INVALID
            );
            ensure!(self.next.iter().all(Option::is_some), "Empty track");
            return Ok(false);
        }
        ensure!(&tag == b"moof" && self.number < 10_000_000, INVALID);
        let metadata = metadata(r, n)?;
        let mut data = metadata.as_slice();
        self.number += 1;
        ensure!(
            number(take(&mut data, b"mfhd")?, 4)? == self.number,
            INVALID
        );
        let (tag, payload) = header(r)?;
        ensure!(&tag == b"mdat" && payload <= i32::MAX as usize, INVALID);
        let mut offset = self.at + n as u64 + 16;
        let end = offset + payload as u64;
        ensure!(end <= self.len, INVALID);
        samples.clear();
        let mut prev = 0;
        while !data.is_empty() {
            let mut traf = take(&mut data, b"traf")?;
            let tfhd = take(&mut traf, b"tfhd")?;
            let id = number(tfhd, 4)? as usize;
            ensure!(
                tfhd.len() == 8
                    && number(tfhd, 0)? == 0x20000
                    && id > prev
                    && id <= self.next.len(),
                INVALID
            );
            ensure!(prev != 0 || id == 1, INVALID);
            prev = id;
            let tfdt = take(&mut traf, b"tfdt")?;
            ensure!(tfdt.len() == 12 && number(tfdt, 0)? == 1 << 24, INVALID);
            let mut base = u64::from_be_bytes(tfdt[4..].try_into()?);
            ensure!(
                self.next[id - 1].is_none_or(|t| t == base)
                    && (id != 1 || self.number != 1 || base == 0),
                INVALID
            );
            let run = take(&mut traf, b"trun")?;
            let count = number(run, 4)? as usize;
            let flags = number(run, 0)?;
            let reordered = id == 1 && self.composition();
            let stride = if reordered { 16 } else { 12 };
            ensure!(
                traf.is_empty()
                    && flags == (if reordered { 0xf01 } else { 0x701 })
                    && (1..=4096).contains(&count)
                    && run.len() == 12 + stride * count
                    && u64::from(number(run, 8)?) == offset - self.at,
                INVALID
            );
            let time = |t: u64| if id == 1 { t } else { ticks(t, RATE) as u64 };
            for (i, sample) in run[12..].chunks_exact(stride).enumerate() {
                let duration = number(sample, 0)?;
                let size = number(sample, 4)?;
                let key = id != 1 || i == 0;
                ensure!(
                    number(sample, 8)? == if key { 0x02000000 } else { 0x01010000 },
                    INVALID
                );
                ensure!(duration > 0 && size > 0 && base <= MAX_TIME, INVALID);
                ensure!(
                    if id == 1 {
                        size <= 64 * 1024 * 1024
                    } else {
                        duration == AAC_FRAMES && size <= 8192
                    },
                    INVALID
                );
                let dts = time(base);
                let pts = if reordered {
                    let delta = i64::from(number(sample, 12)?) - i64::from(self.lead);
                    ensure!(
                        delta.unsigned_abs() <= u64::from(self.lead) && (!key || delta == 0),
                        INVALID
                    );
                    dts.checked_add_signed(delta).context(INVALID)?
                } else {
                    dts
                };
                base += u64::from(duration);
                let until = time(base);
                ensure!(
                    until <= MAX_TIME && offset + u64::from(size) <= end,
                    INVALID
                );
                samples.push(Sample {
                    track: id as u8,
                    dts,
                    pts,
                    duration: until - dts,
                    key,
                    offset,
                    size,
                });
                offset += u64::from(size);
            }
            if reordered {
                // Reordered streams contain exactly the same presentation and
                // decode boundaries per GOP. Assign durations in display order
                // to retain the final fractional tick for M4A and recovery.
                let clock = samples
                    .iter()
                    .map(|s| (s.dts, s.duration))
                    .collect::<Vec<_>>();
                samples.sort_unstable_by_key(|s| s.pts);
                for (s, (dts, duration)) in samples.iter_mut().zip(clock) {
                    ensure!(s.pts == dts, INVALID);
                    s.duration = duration;
                }
            }
            self.next[id - 1] = Some(base);
        }
        ensure!(offset == end && !samples.is_empty(), INVALID);
        samples.sort_unstable_by_key(|s| (s.pts, s.track));
        self.at = end;
        Ok(true)
    }
}

#[test]
fn composition_reader_checks_edit_lead_and_keeps_display_durations() -> Result<()> {
    let mut fragment = crate::mp4::Fragment::empty(0);
    for (time, duration) in [(0, 3), (3, 3), (6, 4), (10, 3)] {
        fragment.video.add(time, duration, &[1])?;
    }
    fragment.video.composition = vec![10, 17, 7, 6];
    let mut bytes = vec![];
    fragment.write(&mut bytes, 1, 0, 0)?;
    let read = |bytes: &[u8], lead| -> Result<_> {
        let layout = Layout {
            video: Video::default(),
            decoder: Config::H264(crate::avc::Parameters {
                sps: vec![],
                pps: vec![],
            }),
            audio: vec![],
            ms: 1,
            offset: 0,
            lead,
        };
        let mut reader = Fragments::new(&layout, bytes.len() as u64);
        let mut samples = vec![];
        ensure!(reader.read(&mut std::io::Cursor::new(bytes), &mut samples)?);
        Ok(samples)
    };
    let samples = read(&bytes, 10)?;
    assert_eq!(
        samples
            .iter()
            .map(|s| (s.dts, s.pts, s.duration))
            .collect::<Vec<_>>(),
        [(0, 0, 3), (6, 3, 3), (10, 6, 4), (3, 10, 3)]
    );
    assert!(read(&bytes, 0).is_err());
    assert!(read(&bytes, 11).is_err());
    let trun = bytes
        .windows(4)
        .position(|w| w == b"trun")
        .context("Missing trun")?;
    // Replace a B picture's offset with the lead, duplicating tick 6.
    let offset = trun + 4 + 12 + 2 * 16 + 12;
    bytes[offset..offset + 4].copy_from_slice(&10u32.to_be_bytes());
    assert!(read(&bytes, 10).is_err());
    Ok(())
}
