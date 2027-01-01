//! GPU fallback for BT.2020 PQ sources. A P010 render target exposes
//! separate integer luma and chroma views. The sample never leaves the GPU.
use super::*;
use crate::scenes::compile_shader;
use windows::core::s;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;

pub(super) struct Mapper {
    vertex: ID3D11VertexShader,
    y: ID3D11PixelShader,
    uv: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    mapping: ID3D11Buffer,
    size: (u32, u32),
    output: (u32, u32),
}

impl Mapper {
    pub(super) fn new(
        gpu: &Device,
        source: (u32, u32),
        crop: Crop,
        dest: Crop,
        v: Video,
    ) -> Result<Self> {
        crop.checked(source.0, source.1)?;
        dest.checked(v.width, v.height)?;
        ensure!(
            (dest.x | dest.y | dest.width | dest.height) & 1 == 0,
            "Invalid P010 destination"
        );
        let (w, h) = (source.0 as f32, source.1 as f32);
        let x = crop.x as f32;
        let y = crop.y as f32;
        let cw = crop.width as f32;
        let ch = crop.height as f32;
        let constants = [
            dest.x as f32,
            dest.y as f32,
            dest.width as f32,
            dest.height as f32,
            x / w,
            y / h,
            cw / w,
            ch / h,
            (x + 0.5) / w,
            (y + 0.5) / h,
            (x + cw - 0.5) / w,
            (y + ch - 0.5) / h,
        ];
        let dev = &gpu.device;
        let (mut vertex, mut luma, mut chroma, mut sampler, mut mapping) =
            (None, None, None, None, None);
        // SAFETY: the three float4 rows match PqMapping. CreateBuffer copies
        // their contents synchronously. All shader bytecode is embedded HLSL.
        unsafe {
            dev.CreateVertexShader(
                &compile_shader(s!("vertex"), s!("vs_5_0"))?,
                None,
                Some(&mut vertex),
            )?;
            dev.CreatePixelShader(
                &compile_shader(s!("p010Luma"), s!("ps_5_0"))?,
                None,
                Some(&mut luma),
            )?;
            dev.CreatePixelShader(
                &compile_shader(s!("p010Chroma"), s!("ps_5_0"))?,
                None,
                Some(&mut chroma),
            )?;
            dev.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    MaxAnisotropy: 1,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            dev.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: std::mem::size_of_val(&constants) as u32,
                    Usage: D3D11_USAGE_IMMUTABLE,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                Some(&D3D11_SUBRESOURCE_DATA {
                    pSysMem: constants.as_ptr().cast(),
                    ..Default::default()
                }),
                Some(&mut mapping),
            )?;
        }
        Ok(Self {
            vertex: vertex.context("P010 vertex shader")?,
            y: luma.context("P010 luma")?,
            uv: chroma.context("P010 chroma")?,
            sampler: sampler.context("P010 sampler")?,
            mapping: mapping.context("P010 crop mapping")?,
            size: source,
            output: (v.width, v.height),
        })
    }

    pub(super) fn draw(
        &self,
        gpu: &Device,
        src: &ID3D11Texture2D,
        dst: &ID3D11Texture2D,
    ) -> Result<()> {
        let dev = &gpu.device;
        let ctx = &gpu.context;
        let mut input = None;
        // SAFETY: source and destination are single-level textures from the
        // worker's own D3D11 device. Make every fallible view before binding.
        // Never bind both planes of the same P010 resource simultaneously.
        unsafe {
            let mut d = D3D11_TEXTURE2D_DESC::default();
            src.GetDesc(&mut d);
            ensure!(
                (d.Width, d.Height) == self.size && d.Format == DXGI_FORMAT_R10G10B10A2_UNORM,
                "Invalid PQ capture texture"
            );
            dst.GetDesc(&mut d);
            ensure!(
                (d.Width, d.Height) == self.output && d.Format == DXGI_FORMAT_P010,
                "Invalid P010 target"
            );
            dev.CreateShaderResourceView(src, None, Some(&mut input))?;
            let input = input.context("No PQ source view")?;
            let plane = |format| -> Result<ID3D11RenderTargetView> {
                let mut view = None;
                dev.CreateRenderTargetView(
                    dst,
                    Some(&D3D11_RENDER_TARGET_VIEW_DESC {
                        Format: format,
                        ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
                        ..Default::default()
                    }),
                    Some(&mut view),
                )?;
                view.context("Missing P010 plane")
            };
            let y = plane(DXGI_FORMAT_R16_UINT)?;
            let uv = plane(DXGI_FORMAT_R16G16_UINT)?;
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vertex, None);
            ctx.PSSetShaderResources(0, Some(&[Some(input)]));
            ctx.PSSetConstantBuffers(1, Some(&[Some(self.mapping.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            ctx.OMSetBlendState(None, None, u32::MAX);
            for (target, shader, divisor) in [(y, &self.y, 1), (uv, &self.uv, 2)] {
                ctx.OMSetRenderTargets(Some(&[Some(target)]), None);
                ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                    Width: (d.Width / divisor) as f32,
                    Height: (d.Height / divisor) as f32,
                    MaxDepth: 1.,
                    ..Default::default()
                }]));
                ctx.PSSetShader(shader, None);
                ctx.Draw(3, 0);
                ctx.OMSetRenderTargets(None, None);
            }
            ctx.PSSetShaderResources(0, Some(&[None]));
            ctx.PSSetConstantBuffers(1, Some(&[None]));
            ctx.PSSetSamplers(0, Some(&[None]));
        }
        Ok(())
    }
}
