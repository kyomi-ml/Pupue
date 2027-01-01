//! Explicit DXGI Desktop Duplication for a user-selected display only.
//! A different encoder GPU needs one reusable readback surface. The normal
//! same-adapter path stays entirely on the GPU and releases each frame promptly.
use crate::{
    capture::Target,
    gpu::{self, Device},
    input::surface,
};
use anyhow::{bail, ensure, Context, Result};
use windows::{
    core::Interface,
    Win32::Graphics::{
        Direct3D11::*,
        Dxgi::{Common::*, *},
    },
};

struct Bridge {
    staging: ID3D11Texture2D,
    source: Device,
}

impl Bridge {
    fn copy(
        &self,
        gpu: &Device,
        input: &ID3D11Texture2D,
        output: &ID3D11Texture2D,
        width: u32,
    ) -> Result<()> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the source frame, staging and output textures use the same
        // dimensions and BGRA format. The output device copies mapped data
        // during UpdateSubresource; no pointer escapes past Unmap.
        unsafe {
            let context = &self.source.context;
            context.CopyResource(&self.staging, input);
            context.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let valid = !mapped.pData.is_null() && mapped.RowPitch >= width * 4;
            if valid {
                gpu.context
                    .UpdateSubresource(output, 0, None, mapped.pData, mapped.RowPitch, 0);
            }
            context.Unmap(&self.staging, 0);
            ensure!(valid, "Invalid DXGI transfer pitch");
        }
        Ok(())
    }
}

pub(crate) struct Display {
    session: Option<IDXGIOutputDuplication>,
    identity: Option<[u8; 32]>,
    pub recovered: u32,
    ready: bool,
    bridge: Option<Bridge>,
    image: ID3D11Texture2D,
    handle: usize,
    pub size: (u32, u32),
    pub received: u64,
}

impl Display {
    pub fn open(gpu: &Device, handle: usize) -> Result<Self> {
        Target::Duplicate { handle }.check()?;
        for adapter in gpu::adapters()? {
            for i in 0..adapter.outputs {
                // SAFETY: the DXGI objects remain live, and the borrowed
                // monitor is matched exactly before asking for duplication.
                let output = unsafe { adapter.raw.EnumOutputs(i)? };
                let desc = unsafe { output.GetDesc()? };
                if desc.Monitor.0 as usize != handle || !desc.AttachedToDesktop.as_bool() {
                    continue;
                }
                let remote = if adapter.luid != gpu.adapter.luid {
                    Some(Device::new(adapter)?)
                } else {
                    None
                };
                let device = remote.as_ref().unwrap_or(gpu);
                let output: IDXGIOutput1 = output.cast()?;
                // SAFETY: device was created on the adapter that owns output.
                let session = unsafe { output.DuplicateOutput(&device.device) }
                    .context("Cannot duplicate display. Try Windows Graphics Capture.")?;
                let format = unsafe { session.GetDesc() };
                ensure!(
                    matches!(
                        format.Rotation,
                        DXGI_MODE_ROTATION_IDENTITY | DXGI_MODE_ROTATION_UNSPECIFIED
                    ),
                    "Use Windows Graphics Capture for rotated displays"
                );
                let size = (format.ModeDesc.Width, format.ModeDesc.Height);
                ensure!(
                    size.0 > 0
                        && size.1 > 0
                        && size.0 <= 16384
                        && size.1 <= 16384
                        && size.0 * size.1 <= 8192 * 4320,
                    "Invalid output size"
                );
                let bridge = if let Some(source) = remote {
                    Some(Bridge {
                        staging: surface(&source, size, true)?,
                        source,
                    })
                } else {
                    None
                };
                return Ok(Self {
                    session: Some(session),
                    identity: crate::capture::display::identity(handle),
                    recovered: 0,
                    ready: false,
                    bridge,
                    image: surface(gpu, size, false)?,
                    handle,
                    size,
                    received: 0,
                });
            }
        }
        bail!("Selected display no longer available")
    }

    pub fn poll(&mut self, gpu: &Device) -> Result<Option<ID3D11Texture2D>> {
        Target::Duplicate {
            handle: self.handle,
        }
        .check()?;
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        // SAFETY: both out parameters live through the synchronous call.
        let session = self.session.as_ref().context("Display disconnected")?;
        let result = unsafe { session.AcquireNextFrame(0, &mut info, &mut resource) };
        match result {
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                return Ok(self.ready.then(|| self.image.clone()))
            }
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => {
                let id = self
                    .identity
                    .context("Display mode changed. Select the display again.")?;
                // DXGI allows a single duplication object per output per process.
                self.session.take();
                for delay in [0, 30, 70, 150, 250] {
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                    if crate::capture::display::identity(self.handle) != Some(id) {
                        continue;
                    }
                    if let Ok(mut next) = Self::open(gpu, self.handle) {
                        ensure!(
                            next.identity == Some(id),
                            "Display changed. Select the display again."
                        );
                        next.recovered = self.recovered.saturating_add(1);
                        next.received = self.received;
                        *self = next;
                        return Ok(None);
                    }
                }
                bail!("Display mode changed. Select the display again.")
            }
            other => other.context("DXGI frame unavailable")?,
        }
        // Pointer-only notifications do not change the desktop surface.
        let changed = !self.ready || info.LastPresentTime != 0;
        let result = (|| -> Result<()> {
            if !changed {
                return Ok(());
            }
            let input: ID3D11Texture2D = resource.context("Missing DXGI frame")?.cast()?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            // SAFETY: the acquired texture may only be copied until ReleaseFrame.
            unsafe {
                input.GetDesc(&mut d);
            }
            ensure!(
                (d.Width, d.Height) == self.size && d.Format == DXGI_FORMAT_B8G8R8A8_UNORM,
                "Display mode changed"
            );
            if let Some(bridge) = &self.bridge {
                bridge.copy(gpu, &input, &self.image, d.Width)?;
            } else {
                // SAFETY: input and output are same-size BGRA resources of the same device.
                unsafe {
                    gpu.context.CopyResource(&self.image, &input);
                }
            }
            Ok(())
        })();
        // SAFETY: one successful acquisition above, including the error path.
        unsafe {
            session.ReleaseFrame()?;
        }
        result?;
        self.ready = true;
        self.received += u64::from(changed);
        Ok(Some(self.image.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires two physical D3D11 adapters"]
    fn transfer_only_generated_pixels_between_two_adapters() -> Result<()> {
        let _runtime = crate::mf::MediaRuntime::start()?;
        let mut adapters = gpu::adapters()?.into_iter();
        let a = Device::new(adapters.next().context("First GPU missing")?)?;
        let b = Device::new(adapters.next().context("Second GPU missing")?)?;
        ensure!(a.adapter.luid != b.adapter.luid, "Expected two GPUs");
        let size = (103, 71);
        let source = surface(&a, size, false)?;
        let bridge = Bridge {
            staging: surface(&a, size, true)?,
            source: a,
        };
        let output = surface(&b, size, false)?;
        let readback = surface(&b, size, true)?;
        let mut pixels = vec![0u8; size.0 as usize * 4 * size.1 as usize];
        for (i, p) in pixels.iter_mut().enumerate() {
            *p = (i % 239) as u8;
        }
        // SAFETY: no monitor is captured. Transfer the whole known BGRA test surface.
        unsafe {
            bridge.source.context.UpdateSubresource(
                &source,
                0,
                None,
                pixels.as_ptr().cast(),
                size.0 * 4,
                0,
            );
        }
        bridge.copy(&b, &source, &output, size.0)?;
        let mut data = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: compare valid pixels only, respecting each GPU's row pitch.
        unsafe {
            b.context.CopyResource(&readback, &output);
            b.context
                .Map(&readback, 0, D3D11_MAP_READ, 0, Some(&mut data))?;
            let ok = !data.pData.is_null()
                && data.RowPitch >= size.0 * 4
                && pixels
                    .chunks_exact(size.0 as usize * 4)
                    .enumerate()
                    .all(|(i, row)| {
                        let p = data.pData.cast::<u8>().add(i * data.RowPitch as usize);
                        row == std::slice::from_raw_parts(p, row.len())
                    });
            b.context.Unmap(&readback, 0);
            ensure!(ok, "Cross-adapter readback mismatch");
        }
        Ok(())
    }
}
