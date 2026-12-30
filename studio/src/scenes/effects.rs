//! Declarative colour and opacity controls. No scripts or GPU code are loaded from disk.
use super::book::{file_path, local_file};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mask {
    #[default]
    None,
    Ellipse,
    Rounded,
    Feather,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Effects {
    pub brightness: i16,
    pub contrast: i16,
    pub saturation: i16,
    pub warmth: i16,
    pub key: Option<u32>,
    pub tolerance: u16,
    pub softness: u16,
    pub spill: u8,
    pub mask: Mask,
    pub matte: Option<PathBuf>,
    pub lut: Option<PathBuf>,
    pub strength: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grade: Option<crate::filter::Grade>,
}
impl Default for Effects {
    fn default() -> Self {
        Self {
            brightness: 0,
            contrast: 0,
            saturation: 0,
            warmth: 0,
            key: None,
            tolerance: 220,
            softness: 100,
            spill: 50,
            mask: Mask::None,
            matte: None,
            lut: None,
            strength: 100,
            grade: None,
        }
    }
}
impl Effects {
    pub fn empty(&self) -> bool {
        *self == Self::default()
    }
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            [self.brightness, self.contrast, self.saturation, self.warmth]
                .iter()
                .all(|v| (-100..=100).contains(v)),
            "Colour adjustment out of range"
        );
        ensure!(
            self.tolerance <= 1000
                && (1..=1000).contains(&self.softness)
                && self.spill <= 100
                && self.strength <= 100
                && self.key.is_none_or(|key| key <= 0xffffff),
            "Invalid key colour or strength"
        );
        if let Some(path) = &self.matte {
            file_path(path, false)?;
        }
        if let Some(grade) = &self.grade {
            ensure!(self.lut.is_none(), "Use a filter or a LUT");
            grade.decode()?;
        }
        if let Some(path) = &self.lut {
            ensure!(local_file(path)? == "cube", "Use a .cube lookup table");
        }
        Ok(())
    }
}

use super::{assets, paint::Image};
use crate::{gpu::Device, library::scene_file};
use anyhow::{bail, Context};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
const FILE_LIMIT: u64 = 12 * 1024 * 1024;
/// A red-first cube is packed in horizontal blue slices. Two bilinear
/// samples and one blend give a full trilinear lookup, without a CPU pass.
struct Table {
    size: u32,
    bytes: Vec<u8>,
    low: [f32; 3],
    high: [f32; 3],
}
fn triple<'a>(mut parts: impl Iterator<Item = &'a str>) -> Result<[f32; 3]> {
    let mut result = [0.; 3];
    for v in &mut result {
        *v = parts.next().context("Incomplete LUT row")?.parse::<f32>()?;
        ensure!(v.is_finite() && v.abs() <= 65504., "Invalid LUT value");
    }
    ensure!(parts.next().is_none(), "Expected three RGB components");
    Ok(result)
}
impl Table {
    fn open(path: &Path) -> Result<Self> {
        let f = scene_file(path)?;
        ensure!(f.metadata()?.len() <= FILE_LIMIT, "LUT larger than 12 MiB");
        let mut text = String::new();
        f.take(FILE_LIMIT + 1).read_to_string(&mut text)?;
        ensure!(text.len() as u64 <= FILE_LIMIT, "LUT too large");
        Self::parse(&text)
    }
    fn parse(text: &str) -> Result<Self> {
        let mut s = 0usize;
        let mut n = 0usize;
        let mut bytes = Vec::new();
        let mut min = None;
        let mut max = None;
        for line in text.trim_start_matches('\u{feff}').lines() {
            let row = line.split('#').next().unwrap_or_default().trim();
            if row.is_empty() {
                continue;
            }
            ensure!(row.len() <= 4096, "Long line in LUT");
            let mut fields = row.split_ascii_whitespace();
            match fields.next() {
                Some("TITLE") if n == 0 => continue,
                Some("LUT_3D_SIZE") if s == 0 => {
                    s = fields.next().context("Missing LUT edge")?.parse()?;
                    ensure!(
                        (2..=64).contains(&s) && fields.next().is_none(),
                        "Use a 3D LUT with 2 to 64 samples per side"
                    );
                    bytes.resize(s * s * s * 4, 255);
                }
                Some("DOMAIN_MIN") if n == 0 && min.is_none() => min = Some(triple(fields)?),
                Some("DOMAIN_MAX") if n == 0 && max.is_none() => max = Some(triple(fields)?),
                Some("LUT_3D_INPUT_RANGE") if n == 0 && min.is_none() && max.is_none() => {
                    let a = fields.next().context("Expected minimum")?.parse::<f32>()?;
                    let b = fields.next().context("Expected maximum")?.parse::<f32>()?;
                    ensure!(
                        fields.next().is_none() && a.is_finite() && b.is_finite(),
                        "Invalid input range"
                    );
                    min = Some([a; 3]);
                    max = Some([b; 3]);
                }
                _ if s > 0 && n < s * s * s => {
                    let rgb = triple(row.split_ascii_whitespace())?;
                    let (r, g, b) = (n % s, (n / s) % s, n / (s * s));
                    let off = 4 * (g * s * s + b * s + r);
                    for i in 0..3 {
                        bytes[off + 2 - i] = (rgb[i].clamp(0., 1.) * 255.).round() as u8;
                    }
                    n += 1;
                }
                _ => bail!("Expected 3D .cube data"),
            }
        }
        let low = min.unwrap_or([0.; 3]);
        let high = max.unwrap_or([1.; 3]);
        ensure!(
            (0..3).all(|i| (high[i] - low[i]).is_finite() && high[i] - low[i] > 0.000001),
            "Invalid LUT domain"
        );
        ensure!(s > 0 && n == s * s * s, "Incomplete LUT");
        Ok(Self {
            size: s as u32,
            bytes,
            low,
            high,
        })
    }
}
pub(super) struct Lookup {
    pub texture: Image,
    pub low: [f32; 4],
    pub scale: [f32; 4],
}
impl Lookup {
    fn upload(gpu: &Device, cube: Table) -> Result<Self> {
        let s = cube.size;
        let image = Image::new(gpu, (s * s, s), None, true)?;
        image.upload(gpu, &cube.bytes)?;
        let [a, b, c] = cube.low;
        let scale = |i: usize| 1. / (cube.high[i] - cube.low[i]);
        Ok(Self {
            texture: image,
            low: [a, b, c, s as f32],
            scale: [scale(0), scale(1), scale(2), 0.],
        })
    }
}
#[derive(Default)]
pub(super) struct Bank {
    grades: BTreeMap<String, Lookup>,
    masks: BTreeMap<PathBuf, Image>,
    tables: BTreeMap<PathBuf, Lookup>,
}
#[derive(Default)]
pub(super) struct Decoded {
    grades: BTreeMap<String, Table>,
    masks: BTreeMap<PathBuf, crate::library::scene_video::Picture>,
    tables: BTreeMap<PathBuf, Table>,
}
impl Decoded {
    pub fn load(effects: Vec<Effects>) -> Result<Self> {
        let mut bank = Self::default();
        for fx in effects {
            if let Some(path) = &fx.matte {
                if !bank.masks.contains_key(path) {
                    ensure!(
                        bank.masks.len() < 8,
                        "Use at most eight distinct image masks"
                    );
                    let frame = assets::picture(path)?;
                    bank.masks.insert(path.clone(), frame);
                }
            }
            if let Some(g) = &fx.grade {
                if !bank.grades.contains_key(&g.pixels) {
                    ensure!(
                        bank.tables.len() + bank.grades.len() < 8,
                        "Use at most eight distinct LUTs"
                    );
                    let cube = Table {
                        size: crate::filter::SIDE as u32,
                        bytes: g.decode()?,
                        low: [0.; 3],
                        high: [1.; 3],
                    };
                    bank.grades.insert(g.pixels.clone(), cube);
                }
            }
            if let Some(path) = &fx.lut {
                if !bank.tables.contains_key(path) {
                    ensure!(
                        bank.tables.len() + bank.grades.len() < 8,
                        "Use at most eight distinct LUTs"
                    );
                    let cube = Table::open(path)?;
                    bank.tables.insert(path.clone(), cube);
                }
            }
        }
        Ok(bank)
    }
    pub fn upload(self, gpu: &Device) -> Result<Bank> {
        let mut bank = Bank::default();
        for (path, frame) in self.masks {
            let image = Image::new(gpu, (frame.w as u32, frame.h as u32), None, false)?;
            image.upload(gpu, &frame.bgra)?;
            bank.masks.insert(path, image);
        }
        for (name, cube) in self.grades {
            bank.grades.insert(name, Lookup::upload(gpu, cube)?);
        }
        for (path, cube) in self.tables {
            bank.tables.insert(path, Lookup::upload(gpu, cube)?);
        }
        Ok(bank)
    }
}
impl Bank {
    pub fn get(&self, fx: &Effects) -> Result<(Option<&Image>, Option<&Lookup>)> {
        let mask = fx
            .matte
            .as_ref()
            .map(|p| self.masks.get(p).context("Mask unavailable"))
            .transpose()?;
        if let Some(grade) = &fx.grade {
            return Ok((
                mask,
                Some(
                    self.grades
                        .get(&grade.pixels)
                        .context("Filter unavailable")?,
                ),
            ));
        }
        let lut = fx
            .lut
            .as_ref()
            .map(|p| self.tables.get(p).context("LUT unavailable"))
            .transpose()?;
        Ok((mask, lut))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cube_validates_domain_rows_and_slice_order() {
        let text="# test\nTITLE \"Demo\"\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 1 1 1\nLUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1";
        let t = Table::parse(text).unwrap();
        assert_eq!(
            &t.bytes[..16],
            &[0, 0, 0, 255, 0, 0, 255, 255, 255, 0, 0, 255, 255, 0, 255, 255]
        );
        for bad in [
            text.replace("SIZE 2", "SIZE 8192"),
            text.replace("1 0 1", "1 NaN 0"),
            text.replace("DOMAIN_MAX 1", "DOMAIN_MAX 0"),
            text.replace("1 1 1\nLUT", "1 1 1\n0 0 1\nLUT"),
            text.to_string() + "\n0 0 0",
            text.replace("\n1 0 1\n", "\n"),
        ] {
            assert!(Table::parse(&bad).is_err());
        }
    }
}
