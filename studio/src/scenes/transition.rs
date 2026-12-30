//! Studio transfers are explicit. The edit book is never read by the output clock.
use super::{
    book::file_path,
    paint::{Image, Painter},
    Fit, Pose, UNIT,
};
use crate::gpu::Device;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Cut,
    Fade,
    Slide,
    Stinger,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Transition {
    pub kind: Kind,
    pub ms: u32,
    /// Cue, in thousandths of the animation.
    pub cue: u16,
    /// Optional silent full-frame local clip. The built-in shutter is the default.
    pub path: Option<PathBuf>,
}
impl Default for Transition {
    fn default() -> Self {
        Self {
            kind: Kind::Cut,
            ms: 350,
            cue: 500,
            path: None,
        }
    }
}
impl Transition {
    pub fn check(&self) -> Result<()> {
        ensure!(
            self.kind == Kind::Cut || (80..=5000).contains(&self.ms),
            "Transition duration must be 80 to 5000 ms"
        );
        ensure!((100..=900).contains(&self.cue), "Invalid cue");
        if let Some(path) = &self.path {
            ensure!(
                self.kind == Kind::Stinger,
                "Choose a stinger for a transition file"
            );
            file_path(path, true)?;
        }
        Ok(())
    }
}
/// Extra GPU surfaces exist only as long as two programs overlap.
pub(super) struct Frames {
    pub from: Image,
    pub to: Image,
    pub panel: Option<Image>,
}
impl Frames {
    pub fn new(gpu: &Device, size: (u32, u32), fx: &Transition) -> Result<Self> {
        let panel = if fx.kind == Kind::Stinger && fx.path.is_none() {
            let frame = Image::new(gpu, (256, 1), None, true)?;
            let mut line = [0u8; 1024];
            for (i, p) in line.chunks_exact_mut(4).enumerate() {
                let t = i as f32 / 255.;
                let v = (23. + 96. * t + 100. * (1. - (t - 0.72).abs() * 5.).max(0.).powi(2)) as u8;
                p.copy_from_slice(&[v + 3, v + 1, v, 255]);
            }
            frame.upload(gpu, &line)?;
            Some(frame)
        } else {
            None
        };
        Ok(Self {
            from: Image::new(gpu, size, None, true)?,
            to: Image::new(gpu, size, None, true)?,
            panel,
        })
    }
    pub fn blend(
        &self,
        gpu: &Device,
        paint: &Painter,
        fx: &Transition,
        t: f32,
        clip: Option<&Image>,
    ) -> Result<()> {
        let full = Pose {
            fit: Fit::Stretch,
            ..Default::default()
        };
        let progress = t * t * (3. - 2. * t);
        paint.begin(gpu);
        let draw = || -> Result<()> {
            match fx.kind {
                Kind::Cut => paint.draw(gpu, &self.to, &[full]),
                Kind::Fade => {
                    paint.draw(gpu, &self.from, std::slice::from_ref(&full))?;
                    paint.draw(
                        gpu,
                        &self.to,
                        &[Pose {
                            opacity: (progress * 100.).round() as u8,
                            ..full
                        }],
                    )
                }
                Kind::Slide => {
                    let shift = (progress * UNIT as f32).round() as i32;
                    paint.draw(
                        gpu,
                        &self.from,
                        &[Pose {
                            x: -shift,
                            ..full.clone()
                        }],
                    )?;
                    paint.draw(
                        gpu,
                        &self.to,
                        &[Pose {
                            x: UNIT - shift,
                            ..full
                        }],
                    )
                }
                Kind::Stinger => {
                    let cue = fx.cue as f32 * 0.001;
                    let image = if t < cue { &self.from } else { &self.to };
                    paint.draw(gpu, image, std::slice::from_ref(&full))?;
                    let travel = if t < cue {
                        t / cue - 1.
                    } else {
                        (t - cue) / (1. - cue)
                    };
                    if let Some(clip) = clip {
                        let opacity = ((1. - travel.abs()) * 400.).round().clamp(0., 100.) as u8;
                        paint.draw(gpu, clip, &[Pose { opacity, ..full }])?;
                    } else if let Some(panel) = &self.panel {
                        // A diagonal curtain covers the entire cut, including the corners.
                        paint.draw(
                            gpu,
                            panel,
                            &[Pose {
                                x: (travel * 15_000.) as i32 - 2500,
                                y: -5000,
                                width: 15000,
                                height: 20000,
                                angle: 12,
                                ..full
                            }],
                        )?;
                    }
                    Ok(())
                }
            }
        };
        let res = draw();
        paint.finish(gpu);
        res
    }
}
