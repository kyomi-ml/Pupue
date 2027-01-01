//! An HDR source stays FP16 until the first GPU-only conversion. All
//! regular capture clients keep BGRA8. Direct HDR recording receives RGB10 PQ.
use super::Target;
use crate::{
    gpu::{adapters, Device},
    scenes::compile_shader,
};
use anyhow::{Context, Result};
use windows::core::{s, Interface};
use windows::Win32::{
    Foundation::HWND,
    Graphics::{
        Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
        Direct3D11::*,
        Dxgi::{Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, IDXGIOutput6},
        Gdi::{MonitorFromWindow, HMONITOR, MONITOR_DEFAULTTONEAREST},
    },
};

pub(crate) fn enabled(target: Target) -> bool {
    // SAFETY: target.item() just checked the handle. Enumerate all adapters
    // because the display can be on a different GPU than the encoder.
    unsafe {
        let monitor = match target {
            Target::Auto { handle } | Target::Monitor { handle } => HMONITOR(handle as _),
            Target::Window { handle, .. } => {
                MonitorFromWindow(HWND(handle as _), MONITOR_DEFAULTTONEAREST)
            }
            _ => return false,
        };
        let Ok(list) = adapters() else { return false };
        for gpu in list {
            for i in 0..gpu.outputs {
                if let Ok(desc) = gpu
                    .raw
                    .EnumOutputs(i)
                    .and_then(|v| v.cast::<IDXGIOutput6>())
                    .and_then(|v| v.GetDesc1())
                {
                    if desc.Monitor == monitor && desc.AttachedToDesktop.as_bool() {
                        return desc.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
                    }
                }
            }
        }
        false
    }
}
pub(super) struct Mapper {
    target: ID3D11RenderTargetView,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    viewport: D3D11_VIEWPORT,
    // WGC pool surfaces can lack D3D11_BIND_SHADER_RESOURCE. Keep one
    // reusable FP16 copy for the shader, never keep an acquired WGC frame.
    copy: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
}

impl Mapper {
    pub fn new(gpu: &Device, output: &ID3D11Texture2D) -> Result<Self> {
        let (mut target, mut vertex, mut pixel, mut copy, mut view) =
            (None, None, None, None, None);
        let mut d = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: caller provides a validated single-level BGRA or RGB10 output on this
        // device. Embedded HLSL uses a full-screen triangle with no inputs.
        unsafe {
            output.GetDesc(&mut d);
            let dev = &gpu.device;
            dev.CreateRenderTargetView(output, None, Some(&mut target))?;
            dev.CreateVertexShader(
                &compile_shader(s!("vertex"), s!("vs_5_0"))?,
                None,
                Some(&mut vertex),
            )?;
            dev.CreatePixelShader(
                &compile_shader(
                    if d.Format
                        == windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R10G10B10A2_UNORM
                    {
                        s!("pq2020")
                    } else {
                        s!("toneMap")
                    },
                    s!("ps_5_0"),
                )?,
                None,
                Some(&mut pixel),
            )?;
            d.BindFlags = D3D11_BIND_SHADER_RESOURCE.0 as u32;
            d.Format = super::DXGI_FORMAT_R16G16B16A16_FLOAT;
            dev.CreateTexture2D(&d, None, Some(&mut copy))?;
            dev.CreateShaderResourceView(
                copy.as_ref().context("HDR input")?,
                None,
                Some(&mut view),
            )?;
        }
        Ok(Self {
            target: target.context("HDR conversion target")?,
            vertex: vertex.context("HDR vertex shader")?,
            pixel: pixel.context("HDR conversion shader")?,
            viewport: D3D11_VIEWPORT {
                Width: d.Width as f32,
                Height: d.Height as f32,
                MaxDepth: 1.,
                ..Default::default()
            },
            copy: copy.context("HDR input")?,
            view: view.context("HDR view")?,
        })
    }

    pub fn draw(&self, gpu: &Device, source: &ID3D11Texture2D) {
        let ctx = &gpu.context;
        // SAFETY: capture checked dimensions and FP16 format before the
        // copy. Unbind both views before returning to scenes and encoding.
        unsafe {
            ctx.CopyResource(&self.copy, source);
            ctx.OMSetRenderTargets(Some(&[Some(self.target.clone())]), None);
            ctx.OMSetBlendState(None, None, u32::MAX);
            ctx.RSSetViewports(Some(&[self.viewport]));
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vertex, None);
            ctx.PSSetShader(&self.pixel, None);
            ctx.PSSetShaderResources(0, Some(&[Some(self.view.clone())]));
            ctx.Draw(3, 0);
            ctx.PSSetShaderResources(0, Some(&[None]));
            ctx.OMSetRenderTargets(None, None);
        }
    }
}

/// Exercise both the shader and the video processor before offering HDR.
/// The fixture never opens a display, microphone, or camera.
pub(crate) struct Probe {
    mapper: Mapper,
    target: ID3D11Texture2D,
    source: ID3D11Texture2D,
    view: ID3D11RenderTargetView,
    converter: crate::convert::Converter,
}
impl Probe {
    pub fn new(gpu: &Device, v: crate::video::Video) -> Result<Self> {
        let size = (320, 180);
        let target = crate::input::colour_surface(gpu, size, false, true)?;
        let mapper = Mapper::new(gpu, &target)?;
        let mut d = D3D11_TEXTURE2D_DESC::default();
        let (mut src, mut view) = (None, None);
        // SAFETY: single-level render texture with the same dimensions as the shader input.
        unsafe {
            target.GetDesc(&mut d);
            d.Format = super::DXGI_FORMAT_R16G16B16A16_FLOAT;
            gpu.device.CreateTexture2D(&d, None, Some(&mut src))?;
            gpu.device.CreateRenderTargetView(
                src.as_ref().context("HDR test texture")?,
                None,
                Some(&mut view),
            )?;
        }
        Ok(Self {
            mapper,
            target,
            source: src.context("HDR fixture")?,
            view: view.context("HDR fixture target")?,
            converter: crate::convert::Converter::new(gpu, size, None, v)?,
        })
    }
    pub fn sample(
        &mut self,
        gpu: &Device,
        pool: &crate::gpu::Surfaces,
        l: f32,
    ) -> Result<windows::Win32::Media::MediaFoundation::IMFSample> {
        // SAFETY: view is bound to the owned fixture on this context.
        unsafe {
            gpu.context
                .ClearRenderTargetView(&self.view, &[l, l, l, 1.]);
        }
        self.mapper.draw(gpu, &self.source);
        self.converter.convert(gpu, pool, &self.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{input::surface, mf::MediaRuntime};

    #[test]
    #[ignore = "D3D11 synthetic highlights, no display capture"]
    fn fp16_preserves_highlights_and_midtone_colour() -> Result<()> {
        let _mf = MediaRuntime::start()?;
        let gpu = Device::new(adapters()?.into_iter().next().context("GPU")?)?;
        let out = surface(&gpu, (16, 16), false)?;
        let staging = surface(&gpu, (16, 16), true)?;
        let mapper = Mapper::new(&gpu, &out)?;
        let mut d = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: single-slice input has identical dimensions to the output.
        // Read only the first mapped BGRA pixel, then unmap before reuse.
        unsafe {
            out.GetDesc(&mut d);
            d.Format = crate::capture::DXGI_FORMAT_R16G16B16A16_FLOAT;
            let (mut src, mut view) = (None, None);
            gpu.device.CreateTexture2D(&d, None, Some(&mut src))?;
            let src = src.context("FP16 fixture")?;
            gpu.device
                .CreateRenderTargetView(&src, None, Some(&mut view))?;
            let view = view.context("FP16 test view")?;
            let read = |r, g, b| -> Result<[u8; 4]> {
                gpu.context.ClearRenderTargetView(&view, &[r, g, b, 1.]);
                mapper.draw(&gpu, &src);
                gpu.context.CopyResource(&staging, &out);
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                gpu.context
                    .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
                let bytes = m.pData.cast::<[u8; 4]>().read_unaligned();
                gpu.context.Unmap(&staging, 0);
                Ok(bytes)
            };
            assert_eq!(read(-0.2, 0., 0.)?, [0, 0, 0, 255]);
            let mid = read(0.18, 0., 0.)?;
            assert!((116..=119).contains(&mid[2]) && mid[..2] == [0, 0]);
            let white = read(1., 1., 1.)?;
            let light = read(2.5, 2.5, 2.5)?;
            let peak = read(12.5, 12.5, 12.5)?;
            assert!(white[0] > 220 && white[0] < light[0] && light[0] < peak[0]);
            assert_eq!(read(1., 1., 1.)?, white);
            eprintln!("GPU {}. scRGB 0.18 red / 1 / 2.5 / 12.5 -> BGRA {mid:?} {white:?} {light:?} {peak:?}", gpu.adapter.name);
        }
        Ok(())
    }
}
