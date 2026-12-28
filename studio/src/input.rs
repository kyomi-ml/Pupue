//! A single WGC source. Keep all GPU resources on one adapter, including
//! when the final compression step explicitly runs on the CPU.
use crate::{
    capture::{Capture, Target},
    convert::{Converter, Crop},
    gpu::{self, Device},
    session::{Hardware, Pipeline},
};
use anyhow::{bail, Context, Result};
use std::time::{Duration, Instant};
use windows::Win32::Media::MediaFoundation::IMFSample;

pub struct VideoInput {
    capture: Capture,
    converter: Option<Converter>,
    graphics: Option<Hardware>,
    crop: Option<Crop>,
}

impl VideoInput {
    pub fn start(p: &Pipeline, target: Target, crop: Option<Crop>, cursor: bool) -> Result<Self> {
        let graphics = if p.hardware().is_none() {
            let adapter = gpu::adapters()?
                .into_iter()
                .next()
                .context("No graphics adapter")?;
            let device = Device::new(adapter)?;
            let pool = device.surfaces(p.config())?;
            Some(Hardware { device, pool })
        } else {
            None
        };
        let hw = p
            .hardware()
            .or(graphics.as_ref())
            .context("Graphics device missing")?;
        let capture = Capture::start(&hw.device, target, cursor, p.config().fps)?;
        Ok(Self {
            capture,
            converter: None,
            graphics,
            crop,
        })
    }

    pub fn received(&self) -> u64 {
        self.capture.received
    }

    pub fn frame(&mut self, p: &Pipeline) -> Result<IMFSample> {
        let hw = p
            .hardware()
            .or(self.graphics.as_ref())
            .context("Graphics device missing")?;
        let start = Instant::now();
        loop {
            let prev = self.capture.size;
            if let Some(texture) = self.capture.latest(&hw.device)? {
                // A resize releases the texture and latest returns None until
                // the new pool has provided a frame with matching dimensions.
                let source = (prev.Width as u32, prev.Height as u32);
                if self.converter.as_ref().is_none_or(|c| c.size() != source) {
                    self.converter =
                        Some(Converter::new(&hw.device, source, self.crop, p.config())?);
                }
                return self
                    .converter
                    .as_mut()
                    .context("Missing converter")?
                    .convert(&hw.device, &hw.pool, texture);
            }
            if start.elapsed() > Duration::from_secs(3) {
                bail!("The selected source stopped delivering video");
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }
}
