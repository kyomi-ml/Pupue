//! H.264 transform output is Annex B; MP4 stores length-prefixed NALs.
use anyhow::{bail, ensure, Context, Result};

#[derive(Debug, Clone)]
pub struct Parameters {
    pub sps: Vec<u8>,
    pub pps: Vec<u8>,
}

fn start_code(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut i = 2;
    while i < bytes.len() {
        if bytes[i] > 1 {
            i += 3;
            continue;
        }
        if bytes[i] == 1 && bytes[i - 1] == 0 && bytes[i - 2] == 0 {
            return Some((
                if i >= 3 && bytes[i - 3] == 0 {
                    i - 3
                } else {
                    i - 2
                },
                i + 1,
            ));
        }
        i += 1;
    }
    None
}

pub fn nals(mut src: &[u8]) -> impl Iterator<Item = &[u8]> {
    src = start_code(src).map(|(_, i)| &src[i..]).unwrap_or_default();
    std::iter::from_fn(move || {
        while !src.is_empty() {
            let (end, next) = start_code(src).unwrap_or((src.len(), src.len()));
            let unit = &src[..end];
            src = &src[next..];
            if !unit.is_empty() {
                return Some(unit);
            }
        }
        None
    })
}

impl Parameters {
    pub fn from_annex_b(data: &[u8]) -> Result<Self> {
        let mut sps = None;
        let mut pps = None;
        for nal in nals(data) {
            match nal[0] & 31 {
                7 => sps = Some(nal),
                8 => pps = Some(nal),
                _ => (),
            }
        }
        let sps = sps.context("No H.264 SPS")?;
        let pps = pps.context("No H.264 PPS")?;
        ensure!(
            (4..=65535).contains(&sps.len()) && pps.len() <= 65535,
            "Invalid parameter sets"
        );
        Ok(Self {
            sps: sps.to_vec(),
            pps: pps.to_vec(),
        })
    }
    pub fn config(&self) -> Vec<u8> {
        let mut data = vec![1, self.sps[1], self.sps[2], self.sps[3], 0xff, 0xe1];
        data.extend_from_slice(&(self.sps.len() as u16).to_be_bytes());
        data.extend_from_slice(&self.sps);
        data.push(1);
        data.extend_from_slice(&(self.pps.len() as u16).to_be_bytes());
        data.extend_from_slice(&self.pps);
        data
    }
}

pub fn sample(data: &[u8]) -> Result<(bool, Vec<u8>)> {
    let mut out = Vec::with_capacity(data.len().min(1024 * 1024));
    let mut key = false;
    let mut slices = false;
    for nal in nals(data) {
        match nal[0] & 31 {
            5 => {
                key = true;
                slices = true
            }
            1..=4 => slices = true,
            7 | 8 | 9 | 12 => continue,
            _ => (),
        }
        let len = u32::try_from(nal.len())?;
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(nal);
    }
    if !slices {
        bail!("Encoder returned no H.264 slices")
    }
    Ok((key, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_start_codes_and_emulation_prevention() {
        let bytes = b"\0\0\0\x01\x67\x4d\0\x1f\0\0\x01\x68\x34\0\0\0\x01\x65\0\0\x03\x01\x42";
        let p = Parameters::from_annex_b(bytes).unwrap();
        assert_eq!(&p.sps, &[0x67, 0x4d, 0, 31]);
        let (key, payload) = sample(bytes).unwrap();
        assert!(key);
        assert_eq!(payload, b"\0\0\0\x06\x65\0\0\x03\x01\x42");
    }
    #[test]
    fn empty_or_parameter_only_is_not_a_picture() {
        for data in [
            b"".as_ref(),
            b"\0\0\x01",
            b"\0\0\x01\x67\x01",
            b"\0\0\x01\0\0\x01",
        ] {
            assert!(sample(data).is_err());
        }
    }
}
