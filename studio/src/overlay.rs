//! Optional camera and directional-key layers composed on the recorder's
//! existing D3D11 device. No screen-wide readback, window or input hooks.
use crate::{camera, capture::Target, convert::Crop, gpu::Device, input::surface};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use windows::Win32::{
    Graphics::Direct3D11::{ID3D11Texture2D, D3D11_BOX},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub keys: bool,
    pub camera: Option<camera::Id>,
    pub left: bool,
}
impl Options {
    pub fn enabled(self) -> bool {
        self.keys || self.camera.is_some()
    }
}
const BUTTONS: [VIRTUAL_KEY; 6] = [VK_LEFT, VK_UP, VK_DOWN, VK_RIGHT, VK_LBUTTON, VK_RBUTTON];
fn visible_keys(target: Target) -> Option<u8> {
    let Target::Window { handle, pid } = target else {
        return None;
    };
    // SAFETY: only examine the focus identifiers for the explicitly selected
    // foreground window. Do not query key state in a child, menu or text box.
    // No character, modifier, scan code, typed text or history is collected.
    unsafe {
        let front = GetForegroundWindow();
        if front.0.is_null() || front.0 as usize != handle {
            return None;
        }
        let mut own = 0;
        let tid = GetWindowThreadProcessId(front, Some(&mut own));
        if tid == 0 || own != pid {
            return None;
        }
        let mut info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(tid, &mut info).ok()?;
        if info.hwndFocus != front
            || info.hwndActive != front
            || !info.hwndCaret.0.is_null()
            || info.flags.0 != 0
        {
            return None;
        }
        let mut value = 0;
        for (i, key) in BUTTONS.iter().enumerate() {
            value |= u8::from(GetAsyncKeyState(i32::from(key.0)) < 0) << i;
        }
        (GetForegroundWindow() == front).then_some(value)
    }
}

fn draw_keys(buffer: &mut Vec<u8>, cell: usize, pressed: u8) {
    let width = cell * 6;
    buffer.resize(width * cell * 4, 0);
    for y in 0..cell {
        for x in 0..width {
            let i = x / cell;
            let act = pressed & (1 << i) != 0;
            let u = ((x % cell) as i32 * 32 + 16) / cell as i32 - 16;
            let v = (y as i32 * 32 + 16) / cell as i32 - 16;
            let edge = (u.abs() - 9).max(0).pow(2) + (v.abs() - 9).max(0).pow(2);
            let (a, b) = match i {
                0 => (u, v),
                1 => (v, u),
                2 => (-v, u),
                _ => (-u, v),
            };
            let icon = if i < 4 {
                (a + 7 - b.abs()).abs() <= 1 && b.abs() <= 7
                    || (b.abs() <= 1 && (-6..=7).contains(&a))
            } else {
                let dx = if i == 4 { u } else { -u };
                let rim = dx.abs().pow(2) + (v.abs() - 3).max(0).pow(2);
                (28..=49).contains(&rim) || ((-6..=0).contains(&dx) && v < 0 && rim < 40)
            };
            let gray = match (icon, act, edge) {
                (true, true, _) => 15,
                (true, false, _) => 235,
                (_, _, e) if e > 25 => 16,
                (_, _, e) if e > 12 => 90,
                (_, true, _) => 241,
                _ => 40,
            };
            let offset = (y * width + x) * 4;
            buffer[offset..offset + 4].copy_from_slice(&[gray, gray, gray, 255]);
        }
    }
}

fn regions(area: Crop, left: bool) -> (Option<Crop>, Option<Crop>) {
    let unit = (area.width / 64).min(area.height / 30).min(20);
    let margin = (area.width.min(area.height) / 60).clamp(2, 20);
    let cam = (unit >= 2).then(|| {
        let width = unit * 16;
        let height = unit * 9;
        Crop {
            x: if left {
                area.x + margin
            } else {
                area.x + area.width - margin - width
            },
            y: area.y + margin,
            width,
            height,
        }
    });
    let cell = (area.width / 24).min(area.height / 8).clamp(16, 44);
    let keys =
        (area.width >= cell * 6 + 2 * margin && area.height >= cell + 2 * margin).then(|| Crop {
            x: area.x + margin,
            y: area.y + area.height - margin - cell,
            width: cell * 6,
            height: cell,
        });
    (cam, keys)
}
fn resize_camera(frame: &[u8], to: &mut Vec<u8>, region: Crop) {
    let (w, h) = (region.width as usize, region.height as usize);
    to.resize(w * h * 4, 0);
    for y in 0..h {
        let src_y = y * camera::H / h;
        for x in 0..w {
            let src = (src_y * camera::W + x * camera::W / w) * 4;
            let dst = (y * w + x) * 4;
            to[dst..dst + 4].copy_from_slice(&frame[src..src + 4]);
        }
    }
}
pub(crate) struct Layers {
    options: Options,
    target: Target,
    camera: Option<camera::Camera>,
    canvas: Option<((u32, u32), ID3D11Texture2D)>,
    portrait: Vec<u8>,
    keys: Vec<u8>,
    last_keys: Option<(u8, u32)>,
}
impl Layers {
    pub fn start(options: Options, target: Target) -> Self {
        Self {
            options,
            target,
            camera: options.camera.and_then(|id| camera::Camera::spawn(id).ok()),
            canvas: None,
            portrait: vec![],
            keys: vec![],
            last_keys: None,
        }
    }
    pub fn lost(&self) -> bool {
        self.options.camera.is_some() && self.camera.is_none()
    }
    pub fn live(&self) -> bool {
        self.camera.is_some() && !self.portrait.is_empty()
    }
    pub fn compose(
        &mut self,
        gpu: &Device,
        size: (u32, u32),
        crop: Option<Crop>,
        source: &ID3D11Texture2D,
    ) -> Result<ID3D11Texture2D> {
        let area = crop
            .unwrap_or(Crop {
                x: 0,
                y: 0,
                width: size.0,
                height: size.1,
            })
            .checked(size.0, size.1)?;
        let (camera, keys) = regions(area, self.options.left);
        let keys = if self.options.keys {
            keys.zip(visible_keys(self.target))
        } else {
            None
        };
        if let Some(cam) = &mut self.camera {
            match cam.update() {
                Ok(changed) => {
                    if let Some(r) = camera {
                        if changed
                            || (!self.portrait.is_empty()
                                && self.portrait.len() != r.width as usize * r.height as usize * 4)
                        {
                            resize_camera(&cam.pixels, &mut self.portrait, r);
                        }
                    }
                }
                Err(_) => {
                    self.camera = None;
                    self.portrait.clear();
                }
            }
        }
        let camera = camera.filter(|_| self.live());
        if keys.is_none() && camera.is_none() {
            return Ok(source.clone());
        }
        if self.canvas.as_ref().is_none_or(|(sz, _)| *sz != size) {
            self.canvas = Some((size, surface(gpu, size, false)?));
        }
        let out = &self.canvas.as_ref().expect("canvas created above").1;
        // SAFETY: source and canvas are BGRA textures on this device. The
        // source box is the validated capture size within the pooled frame.
        unsafe {
            let mut desc = Default::default();
            source.GetDesc(&mut desc);
            ensure!(
                size.0 <= desc.Width && size.1 <= desc.Height,
                "Capture frame resized"
            );
            let bounds = D3D11_BOX {
                right: size.0,
                bottom: size.1,
                back: 1,
                ..Default::default()
            };
            gpu.context
                .CopySubresourceRegion(out, 0, 0, 0, 0, source, 0, Some(&bounds));
        }
        if let Some(r) = camera {
            upload(gpu, out, size, r, &self.portrait)?;
        }
        if let Some((r, buttons)) = keys {
            if self.last_keys != Some((buttons, r.height)) {
                draw_keys(&mut self.keys, r.height as usize, buttons);
                self.last_keys = Some((buttons, r.height));
            }
            upload(gpu, out, size, r, &self.keys)?;
        }
        Ok(out.clone())
    }
}
fn upload(
    gpu: &Device,
    out: &ID3D11Texture2D,
    size: (u32, u32),
    r: Crop,
    bytes: &[u8],
) -> Result<()> {
    r.checked(size.0, size.1)?;
    ensure!(
        bytes.len() == r.width as usize * r.height as usize * 4,
        "Overlay size mismatch"
    );
    let bounds = D3D11_BOX {
        left: r.x,
        top: r.y,
        right: r.x + r.width,
        bottom: r.y + r.height,
        front: 0,
        back: 1,
    };
    // SAFETY: validated box, contiguous four-byte pixels, synchronous copy.
    unsafe {
        gpu.context
            .UpdateSubresource(out, 0, Some(&bounds), bytes.as_ptr().cast(), r.width * 4, 0)
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layout_is_confined_to_selected_area_and_has_no_text_input() {
        for width in [1, 32, 96, 120, 128, 512, 1920, 8192] {
            for height in [1, 80, 480, 1080, 2160] {
                let crop = Crop {
                    x: 15,
                    y: 17,
                    width,
                    height,
                };
                for left in [false, true] {
                    let (cam, keys) = regions(crop, left);
                    for r in [cam, keys].into_iter().flatten() {
                        r.checked(crop.x + width, crop.y + height).unwrap();
                        assert!(r.x >= crop.x && r.y >= crop.y);
                    }
                }
            }
        }
        let mut idle = vec![];
        draw_keys(&mut idle, 32, 0);
        for i in 0..6 {
            let mut active = vec![];
            draw_keys(&mut active, 32, 1 << i);
            let mut changed = 0;
            for (p, (a, b)) in idle.chunks_exact(4).zip(active.chunks_exact(4)).enumerate() {
                if a != b {
                    changed += 1;
                    assert_eq!((p / 32) % 6, i);
                }
            }
            assert!(changed > 350);
        }
        assert_eq!(
            BUTTONS,
            [VK_LEFT, VK_UP, VK_DOWN, VK_RIGHT, VK_LBUTTON, VK_RBUTTON]
        );
        assert!(visible_keys(Target::Monitor { handle: 0 }).is_none());
    }
    #[test]
    #[ignore = "requires a hardware D3D11 device"]
    fn d3d_camera_and_key_uploads_cover_only_their_selected_regions() -> Result<()> {
        use windows::Win32::Graphics::Direct3D11::{D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ};
        let _runtime = crate::mf::MediaRuntime::start()?;
        let gpu = Device::new(crate::gpu::adapters()?.remove(0))?;
        let size = (1280, 720);
        let dest = surface(&gpu, size, false)?;
        let read = surface(&gpu, size, true)?;
        let area = Crop {
            x: 32,
            y: 16,
            width: 800,
            height: 640,
        };
        let (cam, keys) = regions(area, false);
        let (cam, keys) = (cam.unwrap(), keys.unwrap());
        let mut frame = vec![];
        resize_camera(&vec![118; camera::W * camera::H * 4], &mut frame, cam);
        upload(&gpu, &dest, size, cam, &frame)?;
        draw_keys(&mut frame, keys.height as usize, 1);
        upload(&gpu, &dest, size, keys, &frame)?;
        // SAFETY: mapped rows are read within the dimensions of the matching
        // staging resource. No reference survives the corresponding Unmap.
        unsafe {
            gpu.context.CopyResource(&read, &dest);
            let mut region = D3D11_MAPPED_SUBRESOURCE::default();
            gpu.context
                .Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut region))?;
            let at = |x: u32, y: u32| {
                *region
                    .pData
                    .cast::<u8>()
                    .add((region.RowPitch * y + x * 4) as usize)
            };
            let values = [
                at(cam.x, cam.y),
                at(cam.x + cam.width - 1, cam.y + cam.height - 1),
                at(cam.x - 1, cam.y),
                at(keys.x, keys.y),
                at(keys.x + keys.width, keys.y),
                at(0, 0),
            ];
            gpu.context.Unmap(&read, 0);
            assert_eq!(values, [118, 118, 0, 16, 0, 0]);
        }
        Ok(())
    }
}
