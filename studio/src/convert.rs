//! Scale and convert BGRA to NV12 or Rec.2020 PQ RGB10 to P010 without a CPU roundtrip
//! on a hardware path. Use a single mapped staging texture for software.
mod p010;
#[cfg(test)]
mod p010_tests;
use crate::{
    gpu::{Device, Surfaces},
    mf,
    video::{Acceleration, Video},
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::mem::ManuallyDrop;
use windows::core::Interface;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::{Direct3D11::*, Dxgi::Common::*};
use windows::Win32::Media::MediaFoundation::IMFSample;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
impl Crop {
    pub fn checked(self, w: u32, h: u32) -> Result<Self> {
        ensure!(
            self.width > 0
                && self.height > 0
                && self.width <= w
                && self.height <= h
                && self.x <= w - self.width
                && self.y <= h - self.height,
            "Capture region is outside the source"
        );
        Ok(self)
    }
    fn rect(self) -> RECT {
        RECT {
            left: self.x as i32,
            top: self.y as i32,
            right: (self.x + self.width) as i32,
            bottom: (self.y + self.height) as i32,
        }
    }
    fn fit(self, v: Video) -> Self {
        let scale = (v.width as f64 / self.width as f64).min(v.height as f64 / self.height as f64);
        let width = ((self.width as f64 * scale).round() as u32 & !1).clamp(2, v.width);
        let height = ((self.height as f64 * scale).round() as u32 & !1).clamp(2, v.height);
        Self {
            x: ((v.width - width) / 2) & !1,
            y: ((v.height - height) / 2) & !1,
            width,
            height,
        }
    }
}

pub struct Converter {
    device: ID3D11VideoDevice,
    context: ID3D11VideoContext,
    enumeration: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    pq_fallback: Option<p010::Mapper>,
    staging: Option<ID3D11Texture2D>,
    bytes: Vec<u8>,
    source: (u32, u32),
    v: Video,
    serial: u32,
}

impl Converter {
    pub fn new(gpu: &Device, source: (u32, u32), crop: Option<Crop>, v: Video) -> Result<Self> {
        let v = v.validate()?;
        ensure!(source.0 <= 16384 && source.1 <= 16384, "Invalid input size");
        let crop = crop
            .unwrap_or(Crop {
                x: 0,
                y: 0,
                width: source.0,
                height: source.1,
            })
            .checked(source.0, source.1)?;
        let dest = crop.fit(v);
        let rate = DXGI_RATIONAL {
            Numerator: v.fps,
            Denominator: 1,
        };
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: source.0,
            InputHeight: source.1,
            OutputFrameRate: rate,
            OutputWidth: v.width,
            OutputHeight: v.height,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
        };
        let device: ID3D11VideoDevice = gpu.device.cast()?;
        let context: ID3D11VideoContext = gpu.context.cast()?;
        // SAFETY: stream and target coordinates were checked against both texture extents.
        // COM methods take copies of the input rectangles during each call.
        unsafe {
            let enumeration = device.CreateVideoProcessorEnumerator(&desc)?;
            let processor = device.CreateVideoProcessor(&enumeration, 0)?;
            context.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            context.VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&crop.rect()));
            context.VideoProcessorSetStreamDestRect(&processor, 0, true, Some(&dest.rect()));
            context.VideoProcessorSetOutputBackgroundColor(
                &processor,
                false,
                &D3D11_VIDEO_COLOR::default(),
            );
            let mut pq_fallback = None;
            if v.encoder.hdr() {
                let input = DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
                let output = DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020;
                let direct = enumeration
                    .cast::<ID3D11VideoProcessorEnumerator1>()
                    .and_then(|caps| {
                        caps.CheckVideoProcessorFormatConversion(
                            DXGI_FORMAT_R10G10B10A2_UNORM,
                            input,
                            DXGI_FORMAT_P010,
                            output,
                        )
                    })
                    .is_ok_and(|supported| supported.as_bool());
                if direct {
                    let ctx = context.cast::<ID3D11VideoContext1>()?;
                    ctx.VideoProcessorSetStreamColorSpace1(&processor, 0, input);
                    ctx.VideoProcessorSetOutputColorSpace1(&processor, output);
                } else {
                    pq_fallback = Some(p010::Mapper::new(gpu, source, crop, dest, v)?);
                }
            } else if let Ok(ctx) = context.cast::<ID3D11VideoContext1>() {
                ctx.VideoProcessorSetStreamColorSpace1(
                    &processor,
                    0,
                    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
                );
                ctx.VideoProcessorSetOutputColorSpace1(
                    &processor,
                    DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
                );
            }
            let mut staging = None;
            let mut bytes = vec![];
            if v.encoder == Acceleration::Software {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: v.width,
                    Height: v.height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_NV12,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_STAGING,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..Default::default()
                };
                gpu.device
                    .CreateTexture2D(&desc, None, Some(&mut staging))?;
                bytes.resize(v.nv12_size(), 0);
            }
            Ok(Self {
                device,
                context,
                enumeration,
                processor,
                pq_fallback,
                staging,
                source,
                bytes,
                v,
                serial: 0,
            })
        }
    }

    pub fn size(&self) -> (u32, u32) {
        self.source
    }
    pub fn convert(
        &mut self,
        gpu: &Device,
        pool: &Surfaces,
        texture: &ID3D11Texture2D,
    ) -> Result<IMFSample> {
        let sample = self.process(gpu, pool, texture)?;
        if self.staging.is_some() {
            return mf::sample_bytes(&self.bytes);
        }
        Ok(sample)
    }
    pub(crate) fn readback(
        &mut self,
        gpu: &Device,
        pool: &Surfaces,
        texture: &ID3D11Texture2D,
    ) -> Result<&[u8]> {
        ensure!(self.staging.is_some(), "No readback surface");
        self.process(gpu, pool, texture)?;
        Ok(&self.bytes)
    }
    fn process(
        &mut self,
        gpu: &Device,
        pool: &Surfaces,
        texture: &ID3D11Texture2D,
    ) -> Result<IMFSample> {
        let surface = pool.next_surface()?;
        if let Some(mapper) = &self.pq_fallback {
            mapper
                .draw(gpu, texture, &surface.texture)
                .context("GPU conversion to P010")?;
            return Ok(surface.sample);
        }
        // SAFETY: views reference textures on this processor's D3D11 device.
        // pInputSurface is the only non-empty ManuallyDrop field in the
        // stream. Release it exactly once even when VideoProcessorBlt fails.
        unsafe {
            let mut input = None;
            let mut output = None;
            self.device.CreateVideoProcessorInputView(
                texture,
                &self.enumeration,
                &D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                    ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                    ..Default::default()
                },
                Some(&mut input),
            )?;
            self.device.CreateVideoProcessorOutputView(
                &surface.texture,
                &self.enumeration,
                &D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                    ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                    ..Default::default()
                },
                Some(&mut output),
            )?;
            let output = output.context("Video output view")?;
            ensure!(input.is_some(), "No capture input view");
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                InputFrameOrField: self.serial,
                pInputSurface: ManuallyDrop::new(input),
                ..Default::default()
            };
            let r = self.context.VideoProcessorBlt(
                &self.processor,
                &output,
                self.serial,
                std::slice::from_ref(&stream),
            );
            ManuallyDrop::drop(&mut stream.pInputSurface);
            r.context("Video scaling or colour conversion failed")?;
            self.serial = self.serial.wrapping_add(1);
            if let Some(dst) = &self.staging {
                gpu.context.CopyResource(dst, &surface.texture);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                gpu.context
                    .Map(dst, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
                let w = self.v.width as usize;
                let stride = mapped.RowPitch as usize;
                let valid = !mapped.pData.is_null() && stride >= w;
                if valid {
                    for (i, line) in self.bytes.chunks_exact_mut(w).enumerate() {
                        // The NV12 staging texture has height + height/2 rows,
                        // each with RowPitch valid bytes while it is mapped.
                        std::ptr::copy_nonoverlapping(
                            mapped.pData.cast::<u8>().add(i * stride),
                            line.as_mut_ptr(),
                            w,
                        );
                    }
                }
                gpu.context.Unmap(dst, 0);
                ensure!(valid, "Unreadable NV12 surface");
            }
        }
        Ok(surface.sample)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crop_must_stay_inside_source_and_fit_preserves_shape() {
        let mut crop = Crop {
            x: 0,
            y: 0,
            width: 400,
            height: 400,
        };
        let out = crop.fit(Video::default());
        assert_eq!((out.x, out.y, out.width, out.height), (420, 0, 1080, 1080));
        crop.x = u32::MAX;
        assert!(crop.checked(400, 400).is_err());
    }
}
