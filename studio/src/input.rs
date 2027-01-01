//! Windows and displays stay on one D3D11 device. A display set uses an
//! explicit list, never a desktop-wide capture across an unselected screen.
use crate::{
    capture::{Capture, Target},
    convert::{Converter, Crop},
    gpu::{self, Device},
    session::{Hardware, Pipeline},
};
use anyhow::{bail, ensure, Context, Result};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{Direct3D11::*, Dxgi::Common::*},
    Media::MediaFoundation::IMFSample,
};

pub(crate) struct Layout {
    pub size: (u32, u32),
    positions: Vec<Crop>,
}

pub(crate) fn layout(rects: impl Iterator<Item = RECT>) -> Result<Layout> {
    let list: Vec<_> = rects.take(9).collect();
    ensure!((2..=8).contains(&list.len()), "Select 2–8 displays");
    let (mut x, mut y, mut right, mut bottom) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for r in &list {
        ensure!(r.left < r.right && r.top < r.bottom, "Empty display");
        x = x.min(r.left);
        y = y.min(r.top);
        right = right.max(r.right);
        bottom = bottom.max(r.bottom);
    }
    let size = (right.abs_diff(x), bottom.abs_diff(y));
    ensure!(
        size.0 <= 16384 && size.1 <= 16384 && size.0 * size.1 <= 8192 * 4320,
        "Display area too large"
    );
    let positions = list
        .into_iter()
        .map(|r| Crop {
            x: r.left.abs_diff(x),
            y: r.top.abs_diff(y),
            width: r.right.abs_diff(r.left),
            height: r.bottom.abs_diff(r.top),
        })
        .collect();
    Ok(Layout { size, positions })
}

struct Tile {
    capture: Capture,
    dest: Crop,
    last: u64,
}
type Captured = ((u32, u32), ID3D11Texture2D);

pub(crate) struct Frames {
    duplicate: Option<crate::duplication::Display>,
    fallback: Option<(usize, [u8; 32], u32, crate::capture::CaptureOptions)>,
    tiles: Vec<Tile>,
    surface: Option<ID3D11Texture2D>,
    size: (u32, u32),
}

pub(crate) fn surface(gpu: &Device, size: (u32, u32), read: bool) -> Result<ID3D11Texture2D> {
    colour_surface(gpu, size, read, false)
}

pub(crate) fn colour_surface(
    gpu: &Device,
    size: (u32, u32),
    read: bool,
    pq: bool,
) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: size.0,
        Height: size.1,
        MipLevels: 1,
        ArraySize: 1,
        Format: if pq {
            DXGI_FORMAT_R10G10B10A2_UNORM
        } else {
            DXGI_FORMAT_B8G8R8A8_UNORM
        },
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: if read {
            D3D11_USAGE_STAGING
        } else {
            D3D11_USAGE_DEFAULT
        },
        CPUAccessFlags: if read {
            D3D11_CPU_ACCESS_READ.0 as u32
        } else {
            0
        },
        BindFlags: if read {
            0
        } else {
            (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32
        },
        ..Default::default()
    };
    let mut texture = None;
    // SAFETY: descriptors have a single level and slice. All dimensions were
    // validated before allocation, and the optional view is device-local.
    unsafe {
        gpu.device
            .CreateTexture2D(&desc, None, Some(&mut texture))?;
        let texture = texture.context("Missing display texture")?;
        if !read {
            let mut view = None;
            gpu.device
                .CreateRenderTargetView(&texture, None, Some(&mut view))?;
            gpu.context
                .ClearRenderTargetView(&view.context("Missing render target")?, &[0., 0., 0., 1.]);
        }
        Ok(texture)
    }
}

impl Frames {
    pub fn start(gpu: &Device, target: Target, cursor: bool, fps: u32) -> Result<Self> {
        Self::open(gpu, target, cursor, fps, false, Default::default())
    }
    fn open(
        gpu: &Device,
        target: Target,
        cursor: bool,
        fps: u32,
        pq: bool,
        options: crate::capture::CaptureOptions,
    ) -> Result<Self> {
        // Never change a selected window or a set of displays into a whole-screen capture.
        let target = if let Target::Auto { handle } = target {
            let wgc = Target::Monitor { handle };
            if !cursor && !pq && !crate::capture::hdr::enabled(wgc) {
                if let Ok(d) = crate::duplication::Display::open(gpu, handle) {
                    return Ok(Self {
                        size: d.size,
                        duplicate: Some(d),
                        tiles: vec![],
                        surface: None,
                        fallback: crate::capture::display::identity(handle)
                            .map(|id| (handle, id, fps, options)),
                    });
                }
            }
            wgc
        } else {
            target
        };
        ensure!(
            !pq || matches!(target, Target::Monitor { .. } | Target::Window { .. }),
            "Choose one HDR window or display with Windows Graphics Capture"
        );
        if let Target::Duplicate { handle } = target {
            let d = crate::duplication::Display::open(gpu, handle)?;
            return Ok(Self {
                size: d.size,
                duplicate: Some(d),
                fallback: None,
                tiles: vec![],
                surface: None,
            });
        }
        if let Target::Displays { handles } = target {
            let rects = Target::display_rects(&handles)?;
            let l = layout(rects.iter().map(|(_, r)| *r))?;
            let surface = Some(surface(gpu, l.size, false)?);
            let mut tiles = Vec::new();
            for ((target, _), dest) in rects.into_iter().zip(l.positions) {
                let capture = Capture::open(gpu, target, cursor, fps, false, options)?;
                tiles.push(Tile {
                    capture,
                    dest,
                    last: 0,
                });
            }
            return Ok(Self {
                duplicate: None,
                fallback: None,
                tiles,
                surface,
                size: l.size,
            });
        }
        let capture = Capture::open(gpu, target, cursor, fps, pq, options)?;
        let size = (capture.size.Width as u32, capture.size.Height as u32);
        let dest = Crop {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        };
        Ok(Self {
            duplicate: None,
            fallback: None,
            tiles: vec![Tile {
                capture,
                dest,
                last: 0,
            }],
            surface: None,
            size,
        })
    }

    pub fn received(&self) -> u64 {
        if let Some(d) = &self.duplicate {
            return d.received;
        }
        self.tiles
            .iter()
            .map(|t| t.capture.received)
            .min()
            .unwrap_or_default()
    }

    pub fn next(&mut self, gpu: &Device) -> Result<Captured> {
        let start = Instant::now();
        let timeout = if self.duplicate.is_some() {
            Duration::from_millis(1500)
        } else {
            Duration::from_secs(3)
        };
        loop {
            match self.poll(gpu) {
                Ok(Some(frame)) => {
                    self.fallback = None;
                    return Ok(frame);
                }
                Ok(None) if start.elapsed() <= timeout => {}
                result => {
                    if let Some((handle, id, fps, options)) = self.fallback.take() {
                        self.duplicate.take();
                        let target = Target::Monitor { handle };
                        *self =
                            crate::capture::display::checked_open(Some(target), Some(id), || {
                                Self::open(gpu, target, false, fps, false, options)
                            })?;
                        return self.next(gpu);
                    }
                    result?;
                    bail!("The selected source stopped delivering video");
                }
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    pub fn poll(&mut self, gpu: &Device) -> Result<Option<Captured>> {
        if let Some(d) = &mut self.duplicate {
            let frame = d.poll(gpu)?;
            self.size = d.size;
            return Ok(frame.map(|frame| (self.size, frame)));
        }
        let mut ready = true;
        for tile in &mut self.tiles {
            let Some(texture) = tile.capture.latest(gpu)?.cloned() else {
                ready = false;
                continue;
            };
            let size = (
                tile.capture.size.Width as u32,
                tile.capture.size.Height as u32,
            );
            if let Some(output) = &self.surface {
                let r = tile.dest;
                ensure!(
                    size == (r.width, r.height),
                    "Display size changed. Select the displays again."
                );
                if tile.last != tile.capture.received {
                    // SAFETY: layout and per-frame dimension checks bound the
                    // entire BGRA texture to its destination in the canvas.
                    unsafe {
                        gpu.context
                            .CopySubresourceRegion(output, 0, r.x, r.y, 0, &texture, 0, None);
                    }
                    tile.last = tile.capture.received;
                }
            } else {
                return Ok(Some((size, texture)));
            }
        }
        if ready {
            return Ok(Some((
                self.size,
                self.surface.clone().context("Missing canvas")?,
            )));
        }
        Ok(None)
    }
}

enum Feed {
    Plain(Box<Frames>),
    Scene(Box<crate::scenes::Player>),
}
pub struct VideoInput {
    layers: Option<crate::overlay::Layers>,
    layers_failed: bool,
    frames: Feed,
    converter: Option<Converter>,
    output: Option<crate::virtual_camera::Output>,
    graphics: Option<Hardware>,
    crop: Option<Crop>,
    crop_size: Option<(u32, u32)>,
}

pub(crate) fn check_region(expected: Option<(u32, u32)>, source: (u32, u32)) -> Result<()> {
    ensure!(
        expected.is_none_or(|size| size == source),
        "Review the capture area after the resolution change"
    );
    Ok(())
}

impl VideoInput {
    pub fn start(p: &Pipeline, target: Target, crop: Option<Crop>, cursor: bool) -> Result<Self> {
        Self::open(
            p.hardware(),
            p.config(),
            Some(target),
            crop,
            cursor,
            None,
            Default::default(),
        )
    }

    /// Same path as an interactive capture. The timing fixture supplies
    /// its own synthetic HWND and never requests borderless permission.
    pub fn timed(p: &Pipeline, target: Target, fast_poll: bool) -> Result<Self> {
        Self::open(
            p.hardware(),
            p.config(),
            Some(target),
            None,
            false,
            None,
            crate::capture::CaptureOptions {
                fast_poll,
                borderless: false,
            },
        )
    }

    pub(crate) fn configured(p: &Pipeline, settings: &crate::recorder::Settings) -> Result<Self> {
        Self::for_output(p.hardware(), p.config(), settings)
    }
    fn for_output(
        hw: Option<&Hardware>,
        cfg: crate::video::Video,
        settings: &crate::recorder::Settings,
    ) -> Result<Self> {
        ensure!(
            !cfg.encoder.hdr() || !settings.overlay.enabled(),
            "Turn off overlays for HDR recording"
        );
        let mut v =
            crate::capture::display::checked_open(settings.target, settings.display_key, || {
                Self::open(
                    hw,
                    cfg,
                    settings.target,
                    settings.crop,
                    settings.cursor,
                    settings.scene.as_deref(),
                    settings.capture,
                )
            })?;
        if settings.scene.is_none() {
            v.crop_size = settings.crop_size;
            v.decorate(
                settings.overlay,
                settings.target.context("Missing capture input")?,
            );
        }
        Ok(v)
    }

    #[cfg(test)]
    pub(crate) fn simulated_output(
        settings: &crate::recorder::Settings,
        output: crate::virtual_camera::Output,
    ) -> Result<Self> {
        let mut v = Self::for_output(None, crate::virtual_camera::format(), settings)?;
        v.output = Some(output);
        Ok(v)
    }
    pub(crate) fn camera_only(settings: &crate::recorder::Settings) -> Result<Self> {
        let mut v = Self::for_output(None, crate::virtual_camera::format(), settings)?;
        v.share(true)?;
        Ok(v)
    }
    pub(crate) fn share(&mut self, enabled: bool) -> Result<()> {
        if enabled {
            ensure!(self.output.is_none(), "Camera session already running");
            self.output = Some(crate::virtual_camera::Output::start()?);
        } else {
            self.output = None;
        }
        Ok(())
    }
    pub(crate) fn output_status(&self) -> Option<crate::virtual_camera::Status> {
        self.output
            .as_ref()
            .map(crate::virtual_camera::Output::status)
    }
    fn open(
        hw: Option<&Hardware>,
        cfg: crate::video::Video,
        target: Option<Target>,
        crop: Option<Crop>,
        cursor: bool,
        scene: Option<&crate::scenes::Program>,
        options: crate::capture::CaptureOptions,
    ) -> Result<Self> {
        let graphics = if hw.is_none() {
            let owner = target
                .and_then(|t| t.display())
                .and_then(|(h, _)| gpu::owner(h));
            let adapter = gpu::adapters()?
                .into_iter()
                .min_by_key(|a| Some(a.luid) != owner)
                .context("No graphics adapter")?;
            let device = Device::new(adapter)?;
            let pool = device.surfaces(cfg)?;
            Some(Hardware { device, pool })
        } else {
            None
        };
        let hw = hw
            .or(graphics.as_ref())
            .context("Graphics device missing")?;
        ensure!(
            !cfg.encoder.hdr() || scene.is_none(),
            "Use a single HDR source without a scene"
        );
        let (frames, crop) = match scene {
            Some(show) => (
                Feed::Scene(Box::new(crate::scenes::Player::start(
                    &hw.device,
                    show,
                    target,
                    crop,
                    cursor,
                    (cfg.width, cfg.height, cfg.fps),
                )?)),
                None,
            ),
            None => (
                Feed::Plain(Box::new(Frames::open(
                    &hw.device,
                    target.context("Select a capture source")?,
                    cursor,
                    cfg.fps,
                    cfg.encoder.hdr(),
                    options,
                )?)),
                crop,
            ),
        };
        Ok(Self {
            layers: None,
            layers_failed: false,
            frames,
            converter: None,
            output: None,
            graphics,
            crop,
            crop_size: None,
        })
    }

    pub fn received(&self) -> u64 {
        match &self.frames {
            Feed::Plain(f) => f.received(),
            Feed::Scene(s) => s.received(),
        }
    }

    pub(crate) fn capture_status(&self) -> (bool, bool, u32) {
        match &self.frames {
            Feed::Plain(f) => (
                f.duplicate.is_some(),
                f.tiles.iter().any(|t| t.capture.border_declined),
                f.duplicate.as_ref().map_or(0, |d| d.recovered),
            ),
            Feed::Scene(_) => (false, false, 0),
        }
    }

    pub(crate) fn take_scene(
        &mut self,
        hw: Option<&Hardware>,
        show: &crate::scenes::Program,
        target: Option<Target>,
        crop: Option<Crop>,
        fx: crate::scenes::Transition,
    ) -> Result<()> {
        let hw = hw
            .or(self.graphics.as_ref())
            .context("Graphics device missing")?;
        match &mut self.frames {
            Feed::Scene(v) => v.queue(&hw.device, show, target, crop, fx),
            Feed::Plain(_) => anyhow::bail!("No live scene to switch"),
        }
    }
    pub(crate) fn take_result(&mut self) -> Option<Result<()>> {
        match &mut self.frames {
            Feed::Scene(v) => v.take_result(),
            Feed::Plain(_) => None,
        }
    }

    pub(crate) fn decorate(&mut self, options: crate::overlay::Options, target: Target) {
        if options.enabled() {
            self.layers = Some(crate::overlay::Layers::start(options, target));
        }
    }
    pub(crate) fn overlay_status(&self) -> (bool, bool, bool) {
        if let Feed::Scene(s) = &self.frames {
            return s.status();
        }
        let camera = self.layers.as_ref().is_some_and(|l| l.live());
        let lost = self.layers.as_ref().is_some_and(|l| l.lost());
        (camera, lost, self.layers_failed)
    }

    pub fn frame(&mut self, p: &Pipeline) -> Result<IMFSample> {
        self.frame_at(p, 0)
    }
    pub(crate) fn frame_at(&mut self, p: &Pipeline, ms: u64) -> Result<IMFSample> {
        self.render(p.hardware(), p.config(), ms, true)?
            .context("No recording surface")
    }
    pub(crate) fn send_camera(&mut self, ms: u64) -> Result<()> {
        self.render(None, crate::virtual_camera::format(), ms, false)?;
        Ok(())
    }
    fn render(
        &mut self,
        hw: Option<&Hardware>,
        cfg: crate::video::Video,
        ms: u64,
        encode: bool,
    ) -> Result<Option<IMFSample>> {
        let hw = hw
            .or(self.graphics.as_ref())
            .context("Graphics device missing")?;
        let (source, texture) = match &mut self.frames {
            Feed::Plain(f) => f.next(&hw.device)?,
            Feed::Scene(s) => ((cfg.width, cfg.height), s.compose(&hw.device, ms)?),
        };
        // Validate the region before a single pixel reaches an overlay, a
        // camera-only session, or the encoder, even on the first resumed frame.
        if self.crop.is_some() {
            check_region(self.crop_size, source)?;
            self.crop_size = Some(source);
        }
        let texture = if let Some(layers) = &mut self.layers {
            match layers.compose(&hw.device, source, self.crop, &texture) {
                Ok(frame) => frame,
                Err(_) => {
                    self.layers = None;
                    self.layers_failed = true;
                    texture
                }
            }
        } else {
            texture
        };
        if let Some(output) = &mut self.output {
            output.frame(&hw.device, source, self.crop, &texture, ms);
        }
        if !encode {
            return Ok(None);
        }
        if self.converter.as_ref().is_none_or(|c| c.size() != source) {
            self.converter = Some(Converter::new(&hw.device, source, self.crop, cfg)?);
        }
        self.converter
            .as_mut()
            .context("Missing converter")?
            .convert(&hw.device, &hw.pool, &texture)
            .map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crop_checks_resolution_even_before_camera_only_output() {
        assert!(check_region(Some((1920, 1080)), (1920, 1080)).is_ok());
        assert!(check_region(Some((1920, 1080)), (2560, 1440)).is_err());
        assert!(check_region(Some((1920, 1080)), (1080, 1920)).is_err());
        assert!(check_region(None, (1080, 1920)).is_ok());
    }
    #[test]
    fn multi_display_negative_origin_and_gaps() {
        let screens = [
            RECT {
                left: -1920,
                top: 60,
                right: 0,
                bottom: 1140,
            },
            RECT {
                left: 0,
                top: 0,
                right: 2560,
                bottom: 1440,
            },
            RECT {
                left: 100,
                top: -900,
                right: 1700,
                bottom: 0,
            },
        ];
        let l = layout(screens.into_iter()).unwrap();
        assert_eq!(l.size, (4480, 2340));
        assert_eq!((l.positions[0].x, l.positions[0].y), (0, 960));
        assert_eq!((l.positions[1].x, l.positions[1].y), (1920, 900));
        assert_eq!(
            l.positions[2],
            Crop {
                x: 2020,
                y: 0,
                width: 1600,
                height: 900
            }
        );
        for r in l.positions {
            r.checked(l.size.0, l.size.1).unwrap();
        }
    }
    #[test]
    fn invalid_or_unbounded_layout_never_allocates() {
        let r = RECT {
            left: i32::MIN,
            top: 0,
            right: i32::MAX,
            bottom: 128,
        };
        assert!(layout([r, r].into_iter()).is_err());
        assert!(layout([RECT::default(); 2].into_iter()).is_err());
        assert!(layout([r].into_iter()).is_err());
        assert!(layout([r; 9].into_iter()).is_err());
        assert!(Target::Displays { handles: [0; 8] }.check().is_err());
    }
}
