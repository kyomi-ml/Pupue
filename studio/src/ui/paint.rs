use super::{
    canvas::{Align::*, Area, Canvas},
    model::{quality, Control, Model, CONTROLS},
};
use anyhow::Result;

const WHITE: u32 = 0xf5f5f7;
const LABEL: u32 = 0xb6b6bf;
const DIM: u32 = 0xa4a4ab;
const BLACK: u32 = 0x141416;
const RED: u32 = 0xff625a;
pub const WIDTH: f32 = 440.;
pub const HEIGHT: f32 = 504.;

fn clock(ms: u64) -> String {
    let seconds = ms / 1000;
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn lights(c: &mut Canvas, hover: Option<Control>) {
    for (i, color) in [0xff5f57, 0xffbd2e, 0x28c840].iter().enumerate() {
        let x = 21. + i as f32 * 20.;
        let r = Area(x - 6., 16., 12., 12.);
        c.rect(r, 6., *color, 1., 0.);
        c.rect(r.inset(0.35), 5.65, 0, 0.16, 0.65);
    }
    if matches!(
        hover,
        Some(Control::Close | Control::Minimize | Control::Expand)
    ) {
        for (x, y, a, b) in [
            (18.5, 19.5, 23.5, 24.5),
            (18.5, 24.5, 23.5, 19.5),
            (37.5, 22., 44.5, 22.),
            (58., 21., 58., 19.),
            (58., 19., 60., 19.),
            (62., 25., 64., 25.),
            (64., 25., 64., 23.),
        ] {
            c.line((x, y), (a, b), 0, 0.65, 1.3);
        }
    }
}

fn meter(c: &mut Canvas, m: &Model) -> Result<()> {
    let recording = m.active() && m.started;
    let alert = !m.stats.disconnected.is_empty();
    let status = if !m.status.is_empty() {
        m.status.as_str()
    } else if m.stats.paused {
        m.tr("На паузе", "Paused")
    } else if recording {
        m.tr("Идёт запись", "Recording")
    } else {
        m.tr("Студия готова", "Ready to record")
    };
    let dot = if m.error || recording && !m.stats.paused {
        RED
    } else if m.stats.paused {
        0xffbd2e
    } else {
        LABEL
    };
    c.rect(Area(37., 70., 7., 7.), 3.5, dot, 1., 0.);
    c.text(
        Area(52., 61., 243., 24.),
        status,
        13,
        true,
        Left,
        WHITE,
        false,
    )?;
    c.text(
        Area(34., 82., 235., 49.),
        &clock(m.stats.elapsed_ms),
        37,
        true,
        Left,
        WHITE,
        false,
    )?;
    let hint = if alert {
        m.tr("Источник звука отключён", "Audio source disconnected")
            .to_owned()
    } else if !m.detail.is_empty() {
        m.detail.clone()
    } else {
        let tracks = match m.sources().map(|s| s.len()).unwrap_or_default() {
            0 => m.tr("Без звука", "Silent").to_owned(),
            1 => "AAC  ·  48 kHz".into(),
            n => format!("{}  +  {}  ·  AAC", m.tr("Микс", "Mix"), n),
        };
        format!("MP4  ·  H.264  ·  {tracks}")
    };
    if m.error || m.status.len() > 2 && !m.active() && !m.detail.is_empty() {
        c.rect(Area(29., 131., 378., 27.), 8., 0, 0.60, 0.);
    }
    let width = if m.error || !m.active() { 366. } else { 242. };
    c.text(
        Area(37., 131., width, 26.),
        &hint,
        12,
        false,
        Left,
        if m.error || alert { 0xffb8b2 } else { 0xd4d4d8 },
        false,
    )?;
    if recording && !m.stats.levels.is_empty() {
        c.rect(Area(306., 67., 95., 84.), 14., 0x080809, 0.78, 0.);
        let n = m.stats.levels.len() as f32;
        let space = 64. / n;
        for (i, level) in m.stats.levels.iter().enumerate() {
            let x = 353. - 32. + space * (i as f32 + 0.5) - 4.;
            c.rect(Area(x, 82., 8., 54.), 4., 0xffffff, 0.12, 0.);
            let height = (54. * (1. + level.max(0.001).log10() / 3.)).clamp(2., 54.);
            c.rect(Area(x, 136. - height, 8., height), 4., WHITE, 1., 0.);
        }
    }
    Ok(())
}

pub fn draw(c: &mut Canvas, m: &Model, hover: Option<Control>) -> Result<()> {
    c.render(|c| {
        lights(c, hover);
        c.text(
            Area(96., 6., 248., 32.),
            "Silune Studio",
            14,
            true,
            Center,
            WHITE,
            false,
        )?;
        for (control, icon) in [(Control::Snapshot, "\u{e722}"), (Control::More, "\u{e712}")] {
            let r = control.area(m.active());
            if hover == Some(control) && m.available(control) {
                c.rect(r.inset(2.), 11., WHITE, 0.10, 0.);
            }
            c.text(
                r,
                icon,
                16,
                false,
                Center,
                if m.available(control) {
                    WHITE
                } else {
                    0x686870
                },
                true,
            )?;
        }
        meter(c, m)?;
        for top in [188., 292.] {
            let area = Area(18., top, 404., 92.);
            c.rect(area, 16., 0xffffff, 0.057, 0.);
            c.rect(area.inset(0.5), 15.5, 0xffffff, 0.09, 1.);
            c.line((61., top + 46.), (406., top + 46.), 0xffffff, 0.085, 1.);
        }
        let rows = [
            (
                Control::Source,
                "\u{e7f8}",
                if m.crop.is_some() {
                    m.tr("Область", "Region")
                } else {
                    m.tr("Источник", "Source")
                },
                m.crop
                    .map(|r| format!("{} × {} · {}", r.width, r.height, m.source_label()))
                    .unwrap_or_else(|| m.source_label().to_owned()),
            ),
            (
                Control::Quality,
                "\u{e714}",
                m.tr("Качество", "Quality"),
                quality(m.prefs.video),
            ),
            (
                Control::Sound,
                "\u{e767}",
                m.tr("Звук", "Audio"),
                m.sound_label(m.sound).into(),
            ),
            (
                Control::Mic,
                "\u{e720}",
                m.tr("Микрофон", "Microphone"),
                m.mic_label().into(),
            ),
        ];
        for (control, icon, label, value) in rows {
            let r = control.area(m.active());
            let y = r.1;
            let enabled = m.available(control);
            if hover == Some(control) && enabled {
                c.rect(r.inset(2.), 12., 0xffffff, 0.07, 0.);
            }
            c.text(Area(29., y, 26., 46.), icon, 16, false, Center, LABEL, true)?;
            c.text(Area(62., y, 104., 46.), label, 14, true, Left, WHITE, false)?;
            c.text(
                Area(164., y, 213., 46.),
                &value,
                13,
                false,
                Right,
                if enabled { 0xd0d0d5 } else { DIM },
                false,
            )?;
            if enabled {
                for x in [0., 1.] {
                    c.line(
                        (390. + x * 4., y + 21. + x * 4.),
                        (394. + x * 4., y + 25. - x * 4.),
                        DIM,
                        1.,
                        1.4,
                    );
                }
            }
        }
        let d = Control::Destination.area(false);
        if hover == Some(Control::Destination) && !m.active() {
            c.rect(d, 9., 0xffffff, 0.055, 0.);
        }
        c.text(
            Area(29., d.1, 26., 35.),
            "\u{e838}",
            15,
            false,
            Center,
            DIM,
            true,
        )?;
        let folder = m.folder();
        let value = folder.file_name().unwrap_or_default().to_string_lossy();
        let parent = folder
            .parent()
            .and_then(|p| p.file_name())
            .unwrap_or_default()
            .to_string_lossy();
        let short = if parent.is_empty() {
            value.to_string()
        } else {
            format!("{parent}  /  {value}")
        };
        c.text(
            Area(62., d.1, 255., 35.),
            &short,
            13,
            false,
            Left,
            LABEL,
            false,
        )?;
        if m.available(Control::Destination) {
            c.text(
                Area(322., d.1, 82., 35.),
                m.tr("Изменить", "Change"),
                12,
                true,
                Right,
                LABEL,
                false,
            )?;
        }
        for control in CONTROLS {
            if !matches!(
                control,
                Control::Folder | Control::Lab | Control::Pause | Control::Primary
            ) {
                continue;
            }
            if control == Control::Pause && !m.active() {
                continue;
            }
            let r = control.area(m.active());
            let focus = hover == Some(control) && m.available(control);
            let base = control == Control::Primary && !m.active();
            let fill = if base {
                if focus {
                    0xffffff
                } else {
                    0xe9e9eb
                }
            } else if m.active() && control == Control::Primary {
                0x552c2d
            } else if focus {
                0x38383c
            } else {
                0x27272b
            };
            c.rect(
                r,
                14.,
                fill,
                if m.available(control) { 1. } else { 0.6 },
                0.,
            );
            c.rect(
                r.inset(0.5),
                13.5,
                0xffffff,
                if base { 0.75 } else { 0.11 },
                1.,
            );
            let icon = match control {
                Control::Folder => "\u{e8b7}",
                Control::Pause if m.stats.paused => "\u{e768}",
                Control::Pause => "\u{e769}",
                Control::Lab => "Lab",
                _ => "",
            };
            if !icon.is_empty() {
                let lab = control == Control::Lab;
                c.text(r, icon, if lab { 14 } else { 17 }, lab, Center, WHITE, !lab)?;
            } else {
                let x = r.0 + if m.active() { 21. } else { 29. };
                if m.active() {
                    c.rect(Area(x, r.1 + 16., 12., 12.), 3., RED, 1., 0.);
                } else {
                    c.rect(Area(x, r.1 + 15., 14., 14.), 7., BLACK, 1., 1.4);
                    c.rect(Area(x + 3., r.1 + 18., 8., 8.), 4., BLACK, 1., 0.);
                }
                c.text(
                    Area(r.0 + 26., r.1, r.2 - 31., r.3),
                    &m.label(control),
                    15,
                    true,
                    Center,
                    if base { BLACK } else { WHITE },
                    false,
                )?;
            }
        }
        Ok(())
    })
}
