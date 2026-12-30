//! One D3D11 draw per visible layer. Nested scenes share textures and a
//! bounded transform stack instead of allocating a full-size canvas per node.
use super::{effects::Bank, Fit, Mask, Pose, DEPTH, UNIT};
use crate::{convert::Crop, gpu::Device, input::surface};
use anyhow::{ensure, Context, Result};
use windows::core::{s, PCSTR};
use windows::Win32::Graphics::{
    Direct3D::{Fxc::*, *},
    Direct3D11::*,
};
type Size = (u32, u32);

#[repr(C, align(16))]
#[derive(Default)]
struct Uniforms {
    scale_count: [f32; 4],
    input: [f32; 4],
    safe_uv: [f32; 4],
    x: [[f32; 4]; DEPTH],
    y: [[f32; 4]; DEPTH],
    limits: [[f32; 4]; DEPTH],
    grades: [[f32; 4]; DEPTH],
    keys: [[f32; 4]; DEPTH],
    opts: [[f32; 4]; DEPTH],
    lut_min: [f32; 4],
    lut_scale: [f32; 4],
    flags: [f32; 4],
}
impl Uniforms {
    fn new(
        canvas: Size,
        surface: Size,
        source: Size,
        crop: Option<Crop>,
        poses: &[Pose],
        ignore_alpha: bool,
    ) -> Result<Self> {
        ensure!(!poses.is_empty() && poses.len() <= DEPTH, "Empty transform");
        let (w, h) = (canvas.0 as f32, canvas.1 as f32);
        let (sw, sh) = (source.0 as f32, source.1 as f32);
        let input = crop
            .unwrap_or(Crop {
                x: 0,
                y: 0,
                width: source.0,
                height: source.1,
            })
            .checked(source.0, source.1)?;
        let mut u = Self {
            scale_count: [
                1. / surface.0 as f32,
                1. / surface.1 as f32,
                poses.len() as f32,
                1.,
            ],
            input: [
                input.x as f32 / sw,
                input.y as f32 / sh,
                input.width as f32 / sw,
                input.height as f32 / sh,
            ],
            ..Default::default()
        };
        let f = |v: i32| v as f32 / UNIT as f32;
        for (i, p) in poses.iter().enumerate() {
            let (left, right, top, bottom) =
                (f(p.left), 1. - f(p.right), f(p.top), 1. - f(p.bottom));
            let (tw, th) = (right - left, bottom - top);
            let dw = w * f(p.width);
            let dh = h * f(p.height);
            let cx = w * f(p.x) + dw * 0.5;
            let cy = h * f(p.y) + dh * 0.5;
            let (iw, ih) = if i + 1 == poses.len() {
                (input.width as f32, input.height as f32)
            } else {
                (w, h)
            };
            let (ax, ay) = (dw / (iw * tw), dh / (ih * th));
            let (rx, ry) = match p.fit {
                Fit::Contain => (ax.min(ay), ax.min(ay)),
                Fit::Cover => (ax.max(ay), ax.max(ay)),
                Fit::Stretch => (ax, ay),
            };
            let sx = (if p.flip_x { -1. } else { 1. }) / (iw * rx);
            let sy = (if p.flip_y { -1. } else { 1. }) / (ih * ry);
            let (sin, cos) = (p.angle as f32).to_radians().sin_cos();
            let (tx, ty) = ((left + right) * 0.5, (top + bottom) * 0.5);
            u.x[i] = [
                cos * w * sx,
                sin * h * sx,
                tx - (cos * cx + sin * cy) * sx,
                0.,
            ];
            u.y[i] = [
                -sin * w * sy,
                cos * h * sy,
                ty + (sin * cx - cos * cy) * sy,
                0.,
            ];
            let dx = 0.5 * tw.min(dw * sx.abs());
            let dy = 0.5 * th.min(dh * sy.abs());
            u.limits[i] = [tx - dx, ty - dy, tx + dx, ty + dy];
            u.scale_count[3] *= p.opacity as f32 / 100.;
            let e = &p.effects;
            if !e.empty() {
                u.flags[0] = 1.;
                u.grades[i] = [
                    e.brightness as f32 * 0.01,
                    e.contrast as f32 * 0.01,
                    e.saturation as f32 * 0.01,
                    e.warmth as f32 * 0.003,
                ];
                if let Some(rgb) = e.key {
                    u.keys[i] = [
                        ((rgb >> 16) & 255) as f32 / 255.,
                        ((rgb >> 8) & 255) as f32 / 255.,
                        (rgb & 255) as f32 / 255.,
                        e.tolerance as f32 * 0.001,
                    ];
                    u.opts[i][0] = e.softness as f32 * 0.001;
                    u.opts[i][1] = e.spill as f32 * 0.01;
                }
                u.opts[i][2] = match e.mask {
                    Mask::None => 0.,
                    Mask::Ellipse => 1.,
                    Mask::Rounded => 2.,
                    Mask::Feather => 3.,
                };
            }
        }
        u.x[0][3] = f32::from(ignore_alpha);
        let last = u.limits[poses.len() - 1];
        for (i, full_size) in [sw, sh].into_iter().enumerate() {
            let start = u.input[i] + u.input[i + 2] * last[i];
            let end = u.input[i] + u.input[i + 2] * last[i + 2];
            let mid = 0.5 * (start + end);
            u.safe_uv[i] = (start + 0.5 / full_size).min(mid);
            u.safe_uv[i + 2] = (end - 0.5 / full_size).max(mid);
        }
        Ok(u)
    }
}

pub(crate) fn compile(entry: PCSTR, profile: PCSTR) -> Result<Vec<u8>> {
    let source = include_bytes!("composite.hlsl");
    let mut blob = None;
    // SAFETY: the source is embedded at build time. Both entry and profile
    // are static terminated strings. The bytecode is copied before releasing COM.
    unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            s!("Silune scene"),
            None,
            None,
            entry,
            profile,
            D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut blob,
            None,
        )?;
        let b = blob.context("Empty shader")?;
        Ok(
            std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())
                .to_vec(),
        )
    }
}
pub(super) struct Painter {
    pub texture: ID3D11Texture2D,
    pub canvas: Size,
    size: Size,
    rtv: ID3D11RenderTargetView,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    blend: ID3D11BlendState,
    linear: ID3D11SamplerState,
    params: ID3D11Buffer,
}
impl Painter {
    pub fn new(gpu: &Device, size: Size) -> Result<Self> {
        let texture = surface(gpu, size, false)?;
        let (mut rtv, mut vs, mut ps, mut blend, mut linear, mut params) =
            (None, None, None, None, None, None);
        let dev = &gpu.device;
        let mut b = D3D11_BLEND_DESC::default();
        b.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_SRC_ALPHA,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let samp = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            MaxAnisotropy: 1,
            ..Default::default()
        };
        let buffer = D3D11_BUFFER_DESC {
            ByteWidth: std::mem::size_of::<Uniforms>() as u32,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            Usage: D3D11_USAGE_DEFAULT,
            ..Default::default()
        };
        // SAFETY: all inputs are valid for the duration of these calls.
        // COM wrappers own the returned objects, including on partial failure.
        unsafe {
            dev.CreateRenderTargetView(&texture, None, Some(&mut rtv))?;
            dev.CreateVertexShader(&compile(s!("vertex"), s!("vs_5_0"))?, None, Some(&mut vs))?;
            dev.CreatePixelShader(&compile(s!("pixel"), s!("ps_5_0"))?, None, Some(&mut ps))?;
            dev.CreateBlendState(&b, Some(&mut blend))?;
            dev.CreateSamplerState(&samp, Some(&mut linear))?;
            dev.CreateBuffer(&buffer, None, Some(&mut params))?;
        }
        Ok(Self {
            texture,
            canvas: size,
            size,
            rtv: rtv.context("No scene surface")?,
            vs: vs.context("No vertex shader")?,
            ps: ps.context("No pixel shader")?,
            blend: blend.context("No blend state")?,
            linear: linear.context("No sampler")?,
            params: params.context("No layer constants")?,
        })
    }

    pub fn begin(&self, gpu: &Device) {
        let ctx = &gpu.context;
        let vp = D3D11_VIEWPORT {
            Width: self.size.0 as f32,
            Height: self.size.1 as f32,
            MaxDepth: 1.,
            ..Default::default()
        };
        // SAFETY: all immediate-context commands run on the media owner,
        // with no input layout or vertex buffers for the vertex-id triangle.
        unsafe {
            ctx.ClearRenderTargetView(&self.rtv, &[0., 0., 0., 1.]);
            ctx.OMSetRenderTargets(Some(&[Some(self.rtv.clone())]), None);
            ctx.OMSetBlendState(&self.blend, None, u32::MAX);
            ctx.RSSetViewports(Some(&[vp]));
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetShader(&self.ps, None);
            ctx.PSSetSamplers(0, Some(&[Some(self.linear.clone())]));
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.params.clone())]));
        }
    }
    pub fn draw(&self, gpu: &Device, src: &Image, poses: &[Pose]) -> Result<()> {
        self.filtered(gpu, src, poses, &Bank::default())
    }
    pub fn filtered(&self, gpu: &Device, src: &Image, poses: &[Pose], bank: &Bank) -> Result<()> {
        let mut constants = Uniforms::new(
            self.canvas,
            self.size,
            src.size,
            src.region,
            poses,
            src.opaque,
        )?;
        let fx = &poses.last().context("Missing layer")?.effects;
        let (matte, lut) = bank.get(fx)?;
        constants.flags[1] = f32::from(matte.is_some());
        if let Some(curve) = lut {
            constants.lut_min = curve.low;
            constants.lut_scale = curve.scale;
            constants.flags[2] = fx.strength as f32 / 100.;
        }
        // SAFETY: the C representation is exactly the HLSL cbuffer with
        // float4 alignment. UpdateSubresource copies it before returning.
        unsafe {
            gpu.context.UpdateSubresource(
                &self.params,
                0,
                None,
                (&constants as *const Uniforms).cast(),
                0,
                0,
            );
            gpu.context.PSSetShaderResources(
                0,
                Some(&[
                    Some(src.view.clone()),
                    matte.map(|image| image.view.clone()),
                    lut.map(|curve| curve.texture.view.clone()),
                ]),
            );
            gpu.context.Draw(3, 0);
        }
        Ok(())
    }
    pub fn finish(&self, gpu: &Device) {
        // SAFETY: unbind the source and output before downstream video
        // processing or subsequent updates to reused textures.
        unsafe {
            gpu.context
                .PSSetShaderResources(0, Some(&[None, None, None]));
            gpu.context.OMSetRenderTargets(None, None);
        }
    }
}

pub(super) struct Image {
    pub texture: ID3D11Texture2D,
    size: Size,
    view: ID3D11ShaderResourceView,
    region: Option<Crop>,
    opaque: bool,
}
impl Image {
    pub fn new(gpu: &Device, size: Size, region: Option<Crop>, opaque: bool) -> Result<Self> {
        ensure!(
            size.0 > 0
                && size.1 > 0
                && size.0 <= 16384
                && size.1 <= 16384
                && u64::from(size.0) * u64::from(size.1) <= 8192 * 4320,
            "Scene texture too large"
        );
        if let Some(region) = region {
            region.checked(size.0, size.1)?;
        }
        let texture = surface(gpu, size, false)?;
        let mut view = None;
        // SAFETY: surface() allocated this shader-readable texture on gpu.
        unsafe {
            gpu.device
                .CreateShaderResourceView(&texture, None, Some(&mut view))?;
        }
        Ok(Self {
            texture,
            size,
            view: view.context("No image view")?,
            region,
            opaque,
        })
    }
    pub fn size(&self) -> Size {
        self.size
    }
    pub fn upload(&self, gpu: &Device, bytes: &[u8]) -> Result<()> {
        ensure!(
            bytes.len() == (self.size.0 * self.size.1 * 4) as usize,
            "Bad BGRA frame"
        );
        // SAFETY: checked tightly packed rows cover the complete texture.
        unsafe {
            gpu.context.UpdateSubresource(
                &self.texture,
                0,
                None,
                bytes.as_ptr().cast(),
                self.size.0 * 4,
                0,
            );
        }
        Ok(())
    }
}
pub(super) fn read(gpu: &Device, texture: &ID3D11Texture2D) -> Result<(Size, Vec<u8>)> {
    // SAFETY: staging texture matches the internal BGRA canvas, and only
    // validated live rows are read between a successful Map and Unmap.
    unsafe {
        let mut d = Default::default();
        texture.GetDesc(&mut d);
        let size = (d.Width, d.Height);
        ensure!(
            d.Format == windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM
                && d.Width <= 4096
                && d.Height <= 2160,
            "Invalid preview surface"
        );
        let copy = surface(gpu, size, true)?;
        let mut dst = vec![0; (d.Width * d.Height * 4) as usize];
        gpu.context.CopyResource(&copy, texture);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        gpu.context
            .Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let valid = !mapped.pData.is_null() && mapped.RowPitch >= d.Width * 4;
        if valid {
            for (i, row) in dst.chunks_exact_mut(d.Width as usize * 4).enumerate() {
                let src = mapped.pData.cast::<u8>().add(i * mapped.RowPitch as usize);
                std::ptr::copy_nonoverlapping(src, row.as_mut_ptr(), row.len());
            }
        }
        gpu.context.Unmap(&copy, 0);
        ensure!(valid, "Unreadable frame");
        Ok((size, dst))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cover_keeps_the_same_corner_markers_on_output_preview_and_grid() -> Result<()> {
        let pose = [Pose {
            fit: Fit::Cover,
            ..Default::default()
        }];
        for (canvas, preview, thumbnail) in [
            ((1080, 1080), (360, 360), (136, 136)),
            ((1080, 1920), (203, 360), (77, 136)),
            ((1366, 768), (640, 360), (240, 135)),
        ] {
            for source in [canvas, (1080, 1080)] {
                let full = Uniforms::new(canvas, canvas, source, None, &pose, false)?;
                for surface in [preview, thumbnail] {
                    let small = Uniforms::new(canvas, surface, source, None, &pose, false)?;
                    assert_eq!(small.limits[0], full.limits[0]);
                    assert_eq!(small.safe_uv, full.safe_uv);
                    assert_eq!(
                        small.scale_count[..2],
                        [1. / surface.0 as f32, 1. / surface.1 as f32]
                    );
                    for (x, y) in [(0., 0.), (1., 0.), (0., 1.), (1., 1.)] {
                        let uv =
                            |p: &Uniforms| [p.x[0], p.y[0]].map(|r| r[0] * x + r[1] * y + r[2]);
                        assert_eq!(uv(&small), uv(&full));
                        if source == canvas {
                            assert_eq!(uv(&small), [x, y]);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "D3D11 device and native shader compiler"]
    fn renders_bounds_alpha_nested_pose_and_safe_edge_sampling() -> Result<()> {
        let gpu = Device::new(
            crate::gpu::adapters()?
                .into_iter()
                .next()
                .context("Adapter required")?,
        )?;
        let paint = Painter::new(&gpu, (64, 32))?;
        let solid = Image::new(&gpu, (1, 1), None, true)?;
        solid.upload(&gpu, &[255, 0, 0, 0])?;
        let badge = Image::new(
            &gpu,
            (3, 1),
            Some(Crop {
                x: 1,
                y: 0,
                width: 1,
                height: 1,
            }),
            false,
        )?;
        badge.upload(&gpu, &[0, 255, 0, 255, 0, 0, 255, 128, 0, 255, 0, 255])?;
        let full = Pose {
            fit: Fit::Stretch,
            ..Pose::default()
        };
        paint.begin(&gpu);
        paint.draw(&gpu, &solid, std::slice::from_ref(&full))?;
        paint.draw(
            &gpu,
            &badge,
            &[
                Pose {
                    x: 2500,
                    width: 5000,
                    ..full.clone()
                },
                Pose {
                    y: 2500,
                    height: 5000,
                    ..full
                },
            ],
        )?;
        paint.finish(&gpu);
        let (_, pixels) = read(&gpu, &paint.texture)?;
        for (i, p) in pixels.chunks_exact(4).enumerate() {
            let (x, y) = (i % 64, i / 64);
            if (16..48).contains(&x) && (8..24).contains(&y) {
                assert!(
                    p[0].abs_diff(127) <= 1 && p[1] == 0 && p[2].abs_diff(128) <= 1 && p[3] == 255,
                    "{x},{y} {p:?}"
                );
            } else {
                assert_eq!(p, [255, 0, 0, 255]);
            }
        }
        Ok(())
    }
}
