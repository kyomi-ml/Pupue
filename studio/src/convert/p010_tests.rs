//! Off-screen check of the actual fallback shader and MF encoder surfaces.
//! The only input is a generated RGB10 texture. No encoder or capture is started.
use super::*;
use crate::{gpu::adapters, input::colour_surface, mf::MediaRuntime};

// BT.2020 non-constant luminance, studio range, ten bits. These fixed
// reference values are independent of the shader and exercise both UV lanes.
const BARS: [([u32; 3], [u16; 3]); 6] = [
    ([1023, 0, 0], [294, 387, 960]),
    ([0, 1023, 0], [658, 189, 100]),
    ([0, 0, 1023], [116, 960, 476]),
    ([0, 0, 0], [64, 512, 512]),
    ([1023, 1023, 1023], [940, 512, 512]),
    ([512, 512, 512], [502, 512, 512]),
];

fn readback(gpu: &Device, texture: &ID3D11Texture2D, v: Video) -> Result<Vec<u16>> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: v.width,
        Height: v.height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_P010,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        ..Default::default()
    };
    let mut buffer = vec![0u16; v.surface_size() / 2];
    let mut staging = None;
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: the allocator checked the P010 dimensions and format. The Y
    // plane has height rows and the UV plane has height/2 at the same pitch.
    // Copy only active bytes into disjoint rows, then unmap before assertions.
    unsafe {
        gpu.device
            .CreateTexture2D(&desc, None, Some(&mut staging))?;
        let staging = staging.context("Missing P010 staging texture")?;
        gpu.context.CopyResource(&staging, texture);
        gpu.context
            .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let valid = !mapped.pData.is_null() && mapped.RowPitch >= v.stride();
        if valid {
            for (row, dst) in buffer.chunks_exact_mut(v.width as usize).enumerate() {
                let src = mapped
                    .pData
                    .cast::<u8>()
                    .add(row * mapped.RowPitch as usize);
                std::ptr::copy_nonoverlapping(
                    src,
                    dst.as_mut_ptr().cast::<u8>(),
                    v.stride() as usize,
                );
            }
        }
        gpu.context.Unmap(&staging, 0);
        ensure!(valid, "Unreadable P010 surface");
    }
    ensure!(
        buffer.iter().all(|word| word & 63 == 0),
        "Nonzero P010 padding bits"
    );
    Ok(buffer)
}

fn check_adapter(default_index: usize) -> Result<()> {
    let index = match std::env::var("SILUNE_FIXTURE_ADAPTER") {
        Ok(value) => value
            .parse::<usize>()
            .context("Expected an adapter index")?,
        Err(std::env::VarError::NotPresent) => default_index,
        Err(e) => return Err(e.into()),
    };
    let _runtime = MediaRuntime::start()?;
    let gpu = Device::new(
        adapters()?
            .into_iter()
            .nth(index)
            .context("Unknown adapter index")?,
    )?;
    let video = Video {
        width: 192,
        height: 160,
        encoder: Acceleration::HevcHdr,
        ..Video::default()
    };
    let size = (112, 80);
    let crop = Crop {
        x: 7,
        y: 5,
        width: 96,
        height: 48,
    }
    .checked(size.0, size.1)?;
    let dest = crop.fit(video);
    assert_eq!((dest.x, dest.y, dest.width, dest.height), (0, 32, 192, 96));
    let mapper = p010::Mapper::new(&gpu, size, crop, dest, video)?;
    let src = colour_surface(&gpu, size, false, true)?;
    let pool = gpu.surfaces(video)?;
    let dst = pool.next_surface()?;
    // Bright magenta outside the odd-origin crop must never bleed through
    // its boundary, even under 2x bilinear scaling. Reuse both textures.
    let mut pixels = vec![0xfff0_03ffu32; (size.0 * size.1) as usize];
    for phase in [0, 1] {
        for y in 0..crop.height {
            for x in 0..crop.width {
                let bar = ((x / 16 + y / 24 + phase) % 6) as usize;
                let [r, g, b] = BARS[bar].0;
                let at = (crop.y + y) * size.0 + crop.x + x;
                pixels[at as usize] = r | (g << 10) | (b << 20) | (3 << 30);
            }
        }
        // SAFETY: one packed R10G10B10A2_UNORM word per pixel, with a
        // contiguous source row for every row of the owned texture.
        unsafe {
            gpu.context
                .UpdateSubresource(&src, 0, None, pixels.as_ptr().cast(), size.0 * 4, 0);
        }
        mapper.draw(&gpu, &src, &dst.texture)?;
        let data = readback(&gpu, &dst.texture, video)?;
        let (w, h) = (video.width as usize, video.height as usize);
        for y in (0..h).step_by(2) {
            for x in (0..w).step_by(2) {
                let [yy, u, v] = if (32..128).contains(&y) {
                    // Skip interpolation across interior colour transitions.
                    // Include the extreme edges of the crop and all black bars.
                    if (76..84).contains(&y)
                        || (32..192).step_by(32).any(|edge| x.abs_diff(edge) < 4)
                    {
                        continue;
                    }
                    BARS[(x / 32 + (y - 32) / 48 + phase as usize) % 6].1
                } else {
                    [64, 512, 512]
                };
                let luma = y * w + x;
                let uv = (h + y / 2) * w + x;
                let actual =
                    [luma, luma + 1, luma + w, luma + w + 1, uv, uv + 1].map(|i| data[i] >> 6);
                let expected = [yy, yy, yy, yy, u, v];
                ensure!(
                    actual
                        .iter()
                        .zip(expected)
                        .all(|(&a, b)| a.abs_diff(b) <= 1),
                    "P010 at ({x},{y}) in frame {phase}: {actual:?}, expected {expected:?}"
                );
            }
        }
    }
    println!(
        "Adapter {index} {}: RGB10 → P010, BT.2020 bars, crop and letterbox passed",
        gpu.adapter.name
    );
    Ok(())
}

#[test]
#[ignore = "D3D11 synthetic RGB10 input, selected adapter or adapter 0"]
fn rgb10_to_p010_crop_and_letterbox() -> Result<()> {
    check_adapter(0)
}

#[test]
#[ignore = "D3D11 synthetic RGB10 input, selected adapter or adapter 1"]
fn second_gpu_rgb10_to_p010() -> Result<()> {
    check_adapter(1)
}
