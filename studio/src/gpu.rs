//! Direct3D resources stay on the media thread. The encoder retains samples
//! asynchronously, so the MF allocator is the sole owner of its surface pool.
use crate::{encode, video::Video};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use windows::core::Interface;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Media::MediaFoundation::*;

/// DXGI's LUID is scoped to the current boot. An explicit selection must
/// survive a restart and must never accidentally target a different model.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    pub vendor: u32,
    pub device: u32,
    pub subsystem: u32,
    pub revision: u32,
    pub instance: u32,
}
impl Card {
    pub fn brand(&self) -> &'static str {
        match self.vendor {
            0x10de => "NVIDIA",
            0x1002 => "AMD",
            0x8086 => "Intel",
            _ => "GPU",
        }
    }
}

pub struct Adapter {
    pub card: Card,
    pub name: String,
    pub luid: u64,
    pub outputs: u32,
    pub raw: IDXGIAdapter1,
}

/// Prefer encoding on the owner of the selected output to avoid copying
/// every duplicated frame through system RAM. A previous successful encoder
/// and an explicit card both take precedence over this hint.
pub(crate) fn owner(handle: usize) -> Option<u64> {
    adapters()
        .ok()?
        .into_iter()
        .find(|a| {
            (0..a.outputs).any(|i| {
                // SAFETY: the live adapter owns the queried outputs and no handle
                // is dereferenced. Only the monitor identity is compared.
                unsafe { a.raw.EnumOutputs(i).and_then(|output| output.GetDesc()) }.is_ok_and(
                    |desc| desc.AttachedToDesktop.as_bool() && desc.Monitor.0 as usize == handle,
                )
            })
        })
        .map(|a| a.luid)
}

pub fn adapters() -> Result<Vec<Adapter>> {
    let mut list = vec![];
    let mut ordinals = std::collections::BTreeMap::new();
    // SAFETY: interfaces are owned by the returned wrappers. Enumeration
    // returns DXGI_ERROR_NOT_FOUND after the last adapter or output.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for i in 0..32 {
            let raw = match factory.EnumAdapters1(i) {
                Ok(a) => a,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(e) => return Err(e.into()),
            };
            let info = raw.GetDesc1()?;
            if info.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let end = info
                .Description
                .iter()
                .position(|b| *b == 0)
                .unwrap_or(info.Description.len());
            let name = String::from_utf16_lossy(&info.Description[..end]);
            let luid = ((info.AdapterLuid.HighPart as u64) << 32) | info.AdapterLuid.LowPart as u64;
            let outputs = (0..32).take_while(|i| raw.EnumOutputs(*i).is_ok()).count() as u32;
            let key = (info.VendorId, info.DeviceId, info.SubSysId, info.Revision);
            let ordinal = ordinals.entry(key).or_insert(0);
            let card = Card {
                vendor: key.0,
                device: key.1,
                subsystem: key.2,
                revision: key.3,
                instance: *ordinal,
            };
            *ordinal += 1;
            list.push(Adapter {
                card,
                name,
                luid,
                outputs,
                raw,
            });
        }
    }
    list.sort_by_key(|a| std::cmp::Reverse(a.outputs));
    Ok(list)
}

pub struct Device {
    pub manager: IMFDXGIDeviceManager,
    pub context: ID3D11DeviceContext,
    pub device: ID3D11Device,
    pub adapter: Adapter,
}

impl Device {
    pub fn new(adapter: Adapter) -> Result<Self> {
        // SAFETY: D3D11 initializes the two out-parameters on success. MF and
        // WinRT can hold references from other threads, hence multithread protection.
        unsafe {
            let mut device = None;
            let mut context = None;
            D3D11CreateDevice(
                &adapter.raw,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device = device.context("D3D11 device")?;
            let context = context.context("D3D11 context")?;
            let multithread: ID3D11Multithread = device.cast()?;
            let _ = multithread.SetMultithreadProtected(true);
            let mut manager = None;
            let mut token = 0;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.context("DXGI media manager")?;
            manager.ResetDevice(&device, token)?;
            Ok(Self {
                manager,
                context,
                device,
                adapter,
            })
        }
    }
    pub fn surfaces(&self, v: Video) -> Result<Surfaces> {
        let v = v.validate()?;
        // SAFETY: request the allocator's exact IID and convert its owned
        // reference once. Rust wrappers release every COM reference on errors.
        unsafe {
            let mut raw = std::ptr::null_mut();
            MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut raw)?;
            ensure!(!raw.is_null(), "Null sample allocator");
            let pool = IMFVideoSampleAllocatorEx::from_raw(raw);
            pool.SetDirectXManager(&self.manager)?;
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 3)?;
            let attrs = attrs.context("DXGI allocator options")?;
            attrs.SetUINT32(&MF_SA_D3D11_BINDFLAGS, D3D11_BIND_RENDER_TARGET.0 as u32)?;
            attrs.SetUINT32(&MF_SA_D3D11_USAGE, D3D11_USAGE_DEFAULT.0 as u32)?;
            let t = encode::video_type(v, false)?;
            pool.InitializeSampleAllocatorEx(3, 10, &attrs, &t)
                .context("Create encoder texture pool")?;
            Ok(Surfaces { pool, video: v })
        }
    }
}

pub struct Surfaces {
    pool: IMFVideoSampleAllocatorEx,
    video: Video,
}
pub struct Surface {
    pub sample: IMFSample,
    pub texture: ID3D11Texture2D,
}

impl Surfaces {
    pub fn next_surface(&self) -> Result<Surface> {
        // SAFETY: GetResource is requested as ID3D11Texture2D, returns an
        // owned reference. Only single-subresource NV12 or P010 textures are accepted.
        unsafe {
            let sample = self
                .pool
                .AllocateSample()
                .context("Allocate encoder surface")?;
            let buf: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
            ensure!(buf.GetSubresourceIndex()? == 0, "Unexpected texture array");
            let mut raw = std::ptr::null_mut();
            buf.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
            ensure!(!raw.is_null(), "No encoder texture");
            let texture = ID3D11Texture2D::from_raw(raw);
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut desc);
            ensure!(
                desc.Width == self.video.width
                    && desc.Height == self.video.height
                    && desc.Format
                        == if self.video.encoder.hdr() {
                            Common::DXGI_FORMAT_P010
                        } else {
                            Common::DXGI_FORMAT_NV12
                        },
                "Unexpected encoder surface format"
            );
            Ok(Surface { sample, texture })
        }
    }

    pub fn upload(&self, device: &Device, bytes: &[u8]) -> Result<IMFSample> {
        ensure!(
            bytes.len() == self.video.surface_size(),
            "Invalid source buffer"
        );
        let s = self.next_surface()?;
        // SAFETY: geometry, plane size and pitch match the checked NV12 or P010 texture.
        unsafe {
            device.context.UpdateSubresource(
                &s.texture,
                0,
                None,
                bytes.as_ptr().cast(),
                self.video.stride(),
                0,
            );
        }
        Ok(s.sample)
    }
}
