//! Single-program MPEG-TS for SRT. The muxer never sees private stems.
//! All timestamps are based on the same origin as the first transmitted IDR.
use super::Unit;
use anyhow::{ensure, Context, Result};
use bytes::Bytes;
use futures_util::SinkExt;
use srt_tokio::SrtSocket;
use std::time::Instant;

const PMT: u16 = 0x1000;
const VIDEO: u16 = 0x100;
const AUDIO: u16 = 0x101;
pub(super) struct Transport {
    pub socket: SrtSocket,
    mux: Tables,
    data: Vec<u8>,
}
impl Transport {
    pub fn new(socket: SrtSocket, audio: bool) -> Self {
        Self {
            socket,
            mux: Tables::new(audio),
            data: Vec::with_capacity(188 * 15),
        }
    }
    pub async fn send(&mut self, unit: &Unit, at: u64) -> Result<usize> {
        self.data.clear();
        self.mux.push(unit, at, &mut self.data)?;
        // Seven complete TS packets fit into an ordinary 1316 byte live payload.
        for chunk in self.data.chunks(1316) {
            self.socket
                .feed((Instant::now(), Bytes::copy_from_slice(chunk)))
                .await?;
        }
        Ok(self.data.len())
    }
}
fn crc(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for b in data {
        crc ^= u32::from(*b) << 24;
        for _ in 0..8 {
            crc = if crc >> 31 == 1 {
                crc << 1 ^ 0x04c11db7
            } else {
                crc << 1
            };
        }
    }
    crc
}
fn complete(data: &mut Vec<u8>) {
    let size = data.len() - 3 + 4;
    data[1] = 0xb0 | ((size >> 8) as u8 & 0xf);
    data[2] = size as u8;
    data.extend_from_slice(&crc(data).to_be_bytes());
}
fn head(pid: u16, seq: &mut u8, start: bool, extra: bool) -> [u8; 4] {
    let n = *seq;
    *seq = (n + 1) & 15;
    [
        0x47,
        ((pid >> 8) as u8) | (u8::from(start) << 6),
        pid as u8,
        0x10 | n | (u8::from(extra) << 5),
    ]
}
fn psi(out: &mut Vec<u8>, pid: u16, seq: &mut u8, data: &[u8]) {
    let start = out.len();
    out.extend_from_slice(&head(pid, seq, true, false));
    out.push(0);
    out.extend_from_slice(data);
    out.resize(start + 188, 0xff);
}
fn pts(t: u64) -> [u8; 5] {
    [
        0x21 | ((t >> 29) as u8 & 14),
        (t >> 22) as u8,
        ((t >> 14) as u8 & 0xfe) | 1,
        (t >> 7) as u8,
        ((t << 1) as u8) | 1,
    ]
}
fn annex(avcc: &[u8], out: &mut Vec<u8>) -> Result<()> {
    let mut data = avcc;
    while !data.is_empty() {
        let n = u32::from_be_bytes(data.get(..4).context("Short NAL")?.try_into()?) as usize;
        data = &data[4..];
        ensure!(n != 0 && n <= data.len(), "Invalid NAL");
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(&data[..n]);
        data = &data[n..];
    }
    Ok(())
}
fn adts(size: usize) -> Result<[u8; 7]> {
    ensure!(size <= 8184, "AAC frame too large for ADTS");
    let len = size + 7;
    // AAC-LC, 48 kHz, stereo, variable bit rate, one raw data block.
    Ok([
        0xff,
        0xf1,
        0x4c,
        0x80 | (len >> 11) as u8,
        (len >> 3) as u8,
        ((len & 7) << 5) as u8 | 0x1f,
        0xfc,
    ])
}
struct Tables {
    pat: Vec<u8>,
    pmt: Vec<u8>,
    seq: [u8; 4],
    last: Option<u64>,
    pes: Vec<u8>,
}
impl Tables {
    fn new(audio: bool) -> Self {
        let mut pat = vec![
            0,
            0,
            0,
            0,
            1,
            0xc1,
            0,
            0,
            0,
            1,
            0xe0 | (PMT >> 8) as u8,
            PMT as u8,
        ];
        complete(&mut pat);
        let mut pmt = vec![
            2,
            0,
            0,
            0,
            1,
            0xc1,
            0,
            0,
            0xe0 | (VIDEO >> 8) as u8,
            VIDEO as u8,
            0xf0,
            0,
            0x1b,
            0xe0 | (VIDEO >> 8) as u8,
            VIDEO as u8,
            0xf0,
            0,
        ];
        if audio {
            pmt.extend_from_slice(&[0x0f, 0xe0 | (AUDIO >> 8) as u8, AUDIO as u8, 0xf0, 0]);
        }
        complete(&mut pmt);
        Self {
            pat,
            pmt,
            seq: [0; 4],
            last: None,
            pes: vec![],
        }
    }
    fn push(&mut self, unit: &Unit, at: u64, out: &mut Vec<u8>) -> Result<()> {
        let time = at.saturating_mul(9) / 1000;
        if unit.idr() || self.last.is_none_or(|t| time.saturating_sub(t) >= 9000) {
            psi(out, 0, &mut self.seq[0], &self.pat);
            psi(out, PMT, &mut self.seq[1], &self.pmt);
            self.last = Some(time);
        }
        let audio = unit.audio;
        let pes = &mut self.pes;
        pes.clear();
        pes.extend_from_slice(&[
            0,
            0,
            1,
            if audio { 0xc0 } else { 0xe0 },
            0,
            0,
            0x84,
            0x80,
            5,
        ]);
        pes.extend_from_slice(&pts(time + 63000));
        if audio {
            pes.extend_from_slice(&adts(unit.data.len())?);
            pes.extend_from_slice(&unit.data);
            let len = u16::try_from(pes.len() - 6)?;
            pes[4..6].copy_from_slice(&len.to_be_bytes());
        } else {
            pes.extend_from_slice(&[0, 0, 0, 1, 9, 0xf0]);
            if let Some(avc) = &unit.key {
                for nal in [&avc.sps, &avc.pps] {
                    pes.extend_from_slice(&[0, 0, 0, 1]);
                    pes.extend_from_slice(nal);
                }
            }
            annex(&unit.data, pes)?;
        }
        let pid = if audio { AUDIO } else { VIDEO };
        let seq = &mut self.seq[if audio { 3 } else { 2 }];
        let mut first = true;
        let mut data = pes.as_slice();
        while !data.is_empty() {
            let pcr = first && !audio;
            let take = data.len().min(if pcr { 176 } else { 184 });
            let fill = 184 - take;
            out.extend_from_slice(&head(pid, seq, first, fill != 0));
            if fill > 0 {
                let end = out.len() + fill;
                out.push((fill - 1) as u8);
                if fill >= 2 {
                    out.push(if pcr {
                        0x10 | if unit.idr() { 0x40 } else { 0 }
                    } else {
                        0
                    });
                }
                if pcr {
                    let t = time;
                    out.extend_from_slice(&[
                        (t >> 25) as u8,
                        (t >> 17) as u8,
                        (t >> 9) as u8,
                        (t >> 1) as u8,
                        ((t & 1) << 7) as u8 | 0x7e,
                        0,
                    ]);
                }
                out.resize(end, 0xff);
            }
            out.extend_from_slice(&data[..take]);
            data = &data[take..];
            first = false;
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tables_have_valid_lengths_crc_and_headers() {
        assert_eq!(crc(b"123456789"), 0x0376e6e7);
        for stereo in [true, false] {
            let m = Tables::new(stereo);
            for table in [&m.pat, &m.pmt] {
                assert_eq!(table.len(), usize::from(table[2]) + 3);
                assert_eq!(crc(table), 0);
            }
            assert_eq!(m.pmt.len(), if stereo { 26 } else { 21 });
        }
        assert_eq!(pts(0), [0x21, 0, 1, 0, 1]);
        assert!(adts(8185).is_err());
        assert!(annex(&[0, 0, 0, 1], &mut vec![]).is_err());
    }
}
