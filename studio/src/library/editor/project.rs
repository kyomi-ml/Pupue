//! Times stored in projects are integer milliseconds. Playback and export map
//! directly to the media clock in 100 ns units, including audio crossfades.
use crate::video::{Acceleration, Video};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

const MAX_DURATION: u64 = 24 * 60 * 60 * 1000;
pub const MS: u64 = 10_000;
pub const MAX_PARTS: usize = 128;
pub const MAX_CAPTIONS: usize = 1000;

// Keep fractions of a media tick through the whole edit. Even a validated
// 24-hour source multiplied by 100 * PRECISION fits in u64.
const PRECISION: u64 = 1 << 16;
fn boundary(value: u64) -> u64 {
    // Each segment discards less than one unit. Restore exact tick boundaries
    // after a split and follow the same floor convention as video::ticks.
    (value + MAX_PARTS as u64) / PRECISION
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub id: i64,
    pub title: String,
    pub duration: u64,
    pub tracks: u8,
    pub labels: Vec<String>,
    pub signature: [u8; 32],
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    #[default]
    Landscape,
    Portrait,
    Square,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    #[default]
    Natural,
    Mono,
    Warm,
    Cool,
    Contrast,
    Negative,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Join {
    #[default]
    Cut,
    Fade,
    Slide,
    Dip,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Output {
    pub shape: Shape,
    pub side: u32,
    pub fps: u32,
    pub encoder: Acceleration,
}
impl Default for Output {
    fn default() -> Self {
        Self {
            shape: Shape::Landscape,
            side: 720,
            fps: 30,
            encoder: Acceleration::Software,
        }
    }
}
impl Output {
    pub fn format(&self, preview: bool) -> Result<Video> {
        ensure!(
            matches!(self.side, 360 | 720 | 1080) && matches!(self.fps, 24 | 25 | 30 | 50 | 60),
            "Invalid export dimensions or frame rate"
        );
        let s = if preview { 234 } else { self.side };
        let long = s * 16 / 9;
        let (width, height) = match self.shape {
            Shape::Landscape => (long, s),
            Shape::Portrait => (s, long),
            Shape::Square => (s, s),
        };
        let kbps = match s {
            1080 => 12000,
            720 => 6000,
            _ => 2500,
        } * if self.fps > 30 { 2 } else { 1 };
        Video {
            width,
            height,
            kbps,
            fps: self.fps,
            encoder: self.encoder,
        }
        .validate()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub start: u64,
    pub end: u64,
    pub speed: u16,
    pub freeze: u32,
    pub zoom: u16,
    pub x: i16,
    pub y: i16,
    pub fit: bool,
    pub look: Look,
    pub join: Join,
    pub blend: u32,
    pub title: String,
    pub gain: [u16; 6],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub source: Source,
    pub settings: Settings,
}

impl Part {
    pub fn new(source: Source) -> Self {
        let mut gain = [0; 6];
        if source.tracks > 0 {
            gain[0] = 100;
        }
        Self {
            settings: Settings {
                start: 0,
                end: source.duration,
                speed: 100,
                freeze: 0,
                zoom: 100,
                x: 0,
                y: 0,
                fit: true,
                look: Look::Natural,
                join: Join::Cut,
                blend: 300,
                title: String::new(),
                gain,
            },
            source,
        }
    }
    fn length(&self) -> u64 {
        let s = &self.settings;
        if s.freeze > 0 {
            u64::from(s.freeze) * MS * PRECISION
        } else {
            (s.end - s.start) * MS * PRECISION * 100 / u64::from(s.speed)
        }
    }
    pub fn source_time(&self, offset: u64) -> u64 {
        let s = &self.settings;
        let progress = if s.freeze > 0 {
            0
        } else {
            offset.saturating_mul(u64::from(s.speed)) / 100
        };
        (s.start * MS).saturating_add(progress).min(s.end * MS - 1)
    }
    pub fn audible(&self) -> bool {
        self.settings.freeze == 0 && self.settings.gain.iter().any(|g| *g > 0)
    }
    fn validate(&self) -> Result<()> {
        let s = &self.settings;
        ensure!(
            self.source.id > 0
                && self.source.duration <= MAX_DURATION
                && self.source.tracks <= 6
                && self.source.labels.len() == self.source.tracks as usize
                && self
                    .source
                    .labels
                    .iter()
                    .all(|l| l.chars().count() <= 72 && !l.chars().any(char::is_control))
                && self.source.title.chars().count() <= 512,
            "Invalid project source"
        );
        ensure!(
            s.start < s.end && s.end <= self.source.duration,
            "Choose an end after the start within the video"
        );
        ensure!(
            (25..=400).contains(&s.speed) && (s.freeze == 0 || (40..=60_000).contains(&s.freeze)),
            "Choose 25–400% speed or a 40–60000 ms hold"
        );
        ensure!(
            (100..=400).contains(&s.zoom)
                && (-100..=100).contains(&s.x)
                && (-100..=100).contains(&s.y),
            "Invalid crop or zoom"
        );
        ensure!(
            (1..=5000).contains(&s.blend),
            "Choose a transition up to 5 seconds"
        );
        ensure!(
            s.title.chars().count() <= 120 && !s.title.chars().any(char::is_control),
            "Use a title up to 120 characters"
        );
        ensure!(
            s.gain
                .iter()
                .enumerate()
                .all(|(i, g)| *g <= 200 && (i < self.source.tracks as usize || *g == 0)),
            "Invalid audio track or gain"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Caption {
    pub start: u64,
    pub end: u64,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub output: Output,
    pub parts: Vec<Part>,
    pub captions: Vec<Caption>,
}

#[derive(Debug, Clone)]
pub struct Layout {
    pub start_ticks: Vec<u64>,
    pub end_ticks: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Span {
    pub index: usize,
    pub previous: Option<usize>,
    pub progress: u16,
}
impl Layout {
    pub fn starts_ms(&self) -> Vec<u64> {
        self.start_ticks.iter().map(|t| t.div_ceil(MS)).collect()
    }
    pub fn duration_ms(&self) -> u64 {
        self.end_ticks.div_ceil(MS)
    }
    pub fn frames(&self, fps: u32) -> u64 {
        (self.end_ticks * u64::from(fps)).div_ceil(1000 * MS)
    }
    pub fn span(&self, project: &Project, time: u64) -> Span {
        let i = self
            .start_ticks
            .partition_point(|begin| *begin <= time)
            .saturating_sub(1);
        let s = &project.parts[i].settings;
        let t = time.saturating_sub(self.start_ticks[i]);
        let overlap = u64::from(s.blend) * MS;
        if i > 0 && s.join != Join::Cut && t < overlap {
            Span {
                index: i,
                previous: Some(i - 1),
                progress: (t * 65535 / overlap) as u16,
            }
        } else {
            Span {
                index: i,
                previous: None,
                progress: 65535,
            }
        }
    }
    pub fn source_time(&self, p: &Project, i: usize, time: u64) -> u64 {
        p.parts[i].source_time(time.saturating_sub(self.start_ticks[i]))
    }
}

impl Project {
    pub fn new(source: Source) -> Self {
        Self {
            output: Output::default(),
            parts: vec![Part::new(source)],
            captions: Vec::new(),
        }
    }
    pub fn layout(&self) -> Result<Layout> {
        self.output.format(false)?;
        ensure!(
            (1..=MAX_PARTS).contains(&self.parts.len()),
            "A project needs 1–128 segments"
        );
        let mut start_ticks = Vec::with_capacity(self.parts.len());
        let mut duration = 0;
        let mut tail = 0;
        for (i, p) in self.parts.iter().enumerate() {
            p.validate()?;
            let s = &p.settings;
            let overlap = if i > 0 && s.join != Join::Cut {
                u64::from(s.blend) * MS * PRECISION
            } else {
                0
            };
            let length = p.length();
            ensure!(
                overlap < length && (i == 0 || overlap < tail),
                "Shorten the transition or extend the adjacent clips"
            );
            let start = duration - overlap;
            start_ticks.push(boundary(start));
            duration = start + length;
            ensure!(
                duration <= MAX_DURATION * MS * PRECISION,
                "The project exceeds 24 hours"
            );
            tail = length - overlap;
        }
        let layout = Layout {
            start_ticks,
            end_ticks: boundary(duration),
        };
        ensure!(self.captions.len() <= MAX_CAPTIONS, "Too many captions");
        let mut last = 0;
        for c in &self.captions {
            ensure!(
                c.start >= last && c.start < c.end && c.end <= layout.duration_ms(),
                "Check the subtitle times and overlaps"
            );
            ensure!(
                !c.text.trim().is_empty()
                    && c.text.chars().count() <= 240
                    && !c.text.chars().any(|v| v.is_control() && v != '\n')
                    && c.text.lines().count() <= 3,
                "Use 1–3 subtitle lines, up to 240 characters"
            );
            last = c.end;
        }
        Ok(layout)
    }
    pub fn caption(&self, time: u64) -> Option<&str> {
        let at = time / MS;
        self.captions
            .get(self.captions.partition_point(|c| c.end <= at))
            .filter(|c| c.start <= at)
            .map(|c| c.text.as_str())
    }
    pub fn split(&mut self, index: usize, at: u64) -> Result<()> {
        let p = self.parts.get_mut(index).context("Choose a segment")?;
        ensure!(
            p.settings.freeze == 0 && p.settings.start < at && at < p.settings.end,
            "Select a point within the segment"
        );
        let mut right = p.clone();
        p.settings.end = at;
        right.settings.start = at;
        right.settings.join = Join::Cut;
        self.parts.insert(index + 1, right);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn demo() -> Project {
        Project::new(Source {
            id: 7,
            title: "demo".into(),
            duration: 6000,
            signature: [8; 32],
            tracks: 2,
            labels: vec!["Left".into(), "Right".into()],
        })
    }
    #[test]
    fn exact_boundaries_trim_speed_hold_and_overlap() {
        let mut p = demo();
        p.split(0, 2000).unwrap();
        p.parts[1].settings.speed = 200;
        p.parts[1].settings.join = Join::Fade;
        p.parts[1].settings.blend = 500;
        let t = p.layout().unwrap();
        assert_eq!(t.starts_ms(), [0, 1500]);
        assert_eq!(t.duration_ms(), 3500);
        let start = t.span(&p, 1500 * MS);
        assert_eq!(
            start,
            Span {
                index: 1,
                previous: Some(0),
                progress: 0
            }
        );
        assert_eq!(t.source_time(&p, 1, 1600 * MS), 2200 * MS);
        assert_eq!(t.span(&p, 2000 * MS).previous, None);
        p.parts[1].settings.freeze = 1000;
        let t = p.layout().unwrap();
        assert_eq!(t.duration_ms(), 2500);
        assert_eq!(t.source_time(&p, 1, 2499 * MS), 2000 * MS);
        assert!(!p.parts[1].audible());
        assert_eq!(p.parts[0].settings.gain, [100, 0, 0, 0, 0, 0]);
    }
    #[test]
    fn fractional_boundaries_are_shared_by_export_scrubbing_and_splits() {
        let mut p = demo();
        p.parts[0].settings.end = 1001;
        p.parts[0].settings.speed = 200;
        p.parts.resize(MAX_PARTS, p.parts[0].clone());
        let layout = p.layout().unwrap();
        assert_eq!(layout.duration_ms(), 64_064);
        assert_eq!(layout.frames(60), 3844);
        assert_eq!(layout.starts_ms()[1..3], [501, 1001]);
        let at = 1001 * MS / 2;
        assert_eq!(layout.span(&p, at - 1).index, 0);
        assert_eq!(layout.span(&p, at).index, 1);
        assert_eq!(layout.source_time(&p, 1, at + MS / 2), MS);
        p.parts.truncate(1);
        p.parts[0].source.duration = 18_120;
        p.parts[0].settings.end = 18_120;
        p.parts[0].settings.speed = 150;
        let original = p.layout().unwrap();
        for i in 1..120 {
            p.split(i - 1, i as u64 * 151).unwrap();
        }
        let split = p.layout().unwrap();
        assert_eq!(split.end_ticks, original.end_ticks);
        assert_eq!(split.duration_ms(), 12_080);
        assert_eq!(split.frames(60), 725);
        assert_eq!(split.start_ticks[3], 302 * MS);
    }
    #[test]
    fn no_triple_overlap_or_untrusted_out_of_range_data() {
        let mut p = demo();
        p.split(0, 3000).unwrap();
        p.split(1, 3600).unwrap();
        for part in &mut p.parts[1..] {
            part.settings.join = Join::Slide;
        }
        assert!(p.layout().is_err());
        p.parts[2].settings.blend = 299;
        assert!(p.layout().is_ok());
        p.parts[1].settings.gain[5] = 20;
        assert!(p.layout().is_err());
        let mut p = demo();
        p.parts[0].settings.speed = 0;
        assert!(p.layout().is_err());
        p.parts[0].settings.speed = 100;
        p.parts[0].settings.end = u64::MAX;
        assert!(p.layout().is_err());
    }
    #[test]
    fn captions_are_half_open_and_ordered() {
        let mut p = demo();
        p.captions.push(Caption {
            start: 100,
            end: 500,
            text: "Лето".into(),
        });
        p.captions.push(Caption {
            start: 500,
            end: 600,
            text: "Snow".into(),
        });
        assert!(p.layout().is_ok());
        assert_eq!(p.caption(100 * MS), Some("Лето"));
        assert_eq!(p.caption(500 * MS), Some("Snow"));
        assert_eq!(p.caption(600 * MS), None);
        p.captions[1].start = 499;
        assert!(p.layout().is_err());
    }
}
