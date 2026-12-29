//! Optional local monitoring for a microphone on explicitly chosen headphones.
//! Render a bounded block without ever waiting on the recording thread.
use super::*;
use crate::{audio::BLOCK, video::AAC_FRAMES};

pub struct Monitor {
    render: IAudioRenderClient,
    client: IAudioClient,
    capacity: u32,
    active: bool,
    scratch: [f32; BLOCK],
}

pub fn validate(sources: &[Source], destination: Option<&str>) -> Result<()> {
    let enabled = sources.iter().any(|s| s.strip.monitor);
    ensure!(
        enabled == destination.is_some(),
        "Choose headphones for monitoring"
    );
    if enabled {
        ensure!(
            destination.is_some_and(|s| !s.is_empty() && s.len() < 1024 && !s.contains('\0')),
            "Invalid headphones"
        );
        for s in sources {
            ensure!(
                !s.strip.monitor || matches!(s.endpoint, Endpoint::Input { .. }),
                "Only microphones can be monitored"
            );
            ensure!(
                !matches!(
                    s.endpoint,
                    Endpoint::Output { .. } | Endpoint::OtherApplications { .. }
                ),
                "Use individual applications to avoid recording the monitor twice"
            );
        }
    }
    Ok(())
}
impl Monitor {
    pub fn open(id: &str) -> Result<Self> {
        let device = physical(Some(id), eRender)?;
        let format = super::stereo();
        // SAFETY: a shared float output is explicitly selected. A failed
        // initialization cannot silently switch output to another device.
        unsafe {
            let client = device.Activate::<IAudioClient>(CLSCTX_ALL, None)?;
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                    SECOND / 10,
                    0,
                    &format,
                    None,
                )
                .context("Cannot open selected headphones")?;
            let capacity = client.GetBufferSize()?;
            ensure!(capacity >= AAC_FRAMES, "Headphone buffer too small");
            let render = client.GetService::<IAudioRenderClient>()?;
            Ok(Self {
                client,
                render,
                capacity,
                active: false,
                scratch: [0.; BLOCK],
            })
        }
    }
    pub fn push(&mut self, data: &AudioBlock) -> Result<bool> {
        // SAFETY: a positive number of stereo frames is acquired and released
        // once on this thread. Copying bytes avoids assuming pointer alignment.
        unsafe {
            if self
                .capacity
                .saturating_sub(self.client.GetCurrentPadding()?)
                < AAC_FRAMES
            {
                return Ok(false);
            }
            for (dst, s) in self.scratch.iter_mut().zip(data) {
                *dst = s.clamp(-1., 1.);
            }
            let out = self.render.GetBuffer(AAC_FRAMES)?;
            if out.is_null() {
                self.render.ReleaseBuffer(0, 0)?;
                bail!("Headphone output unavailable");
            }
            std::ptr::copy_nonoverlapping(self.scratch.as_ptr().cast::<u8>(), out, BLOCK * 4);
            self.render.ReleaseBuffer(AAC_FRAMES, 0)?;
            if !self.active {
                self.client.Start()?;
                self.active = true;
            }
            Ok(true)
        }
    }
    pub fn pause(&mut self) -> Result<()> {
        if self.active {
            // SAFETY: all previous GetBuffer calls have returned their data.
            unsafe {
                self.client.Stop()?;
                self.active = false;
                self.client.Reset()?;
            }
        }
        Ok(())
    }
}
impl Drop for Monitor {
    fn drop(&mut self) {
        let _ = self.pause();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monitoring_is_opt_in_and_cannot_loop_back_into_recording() {
        let mut mic = Source::new("Mic", Endpoint::Input { id: None });
        let mut output = Source::new("Audio", Endpoint::Output { id: None });
        assert!(validate(std::slice::from_ref(&mic), None).is_ok());
        mic.strip.monitor = true;
        assert!(validate(std::slice::from_ref(&mic), None).is_err());
        assert!(validate(std::slice::from_ref(&mic), Some("device")).is_ok());
        assert!(validate(&[mic.clone(), output.clone()], Some("device")).is_err());
        output.endpoint = Endpoint::OtherApplications { exclude_pid: 42 };
        assert!(validate(&[mic.clone(), output.clone()], Some("device")).is_err());
        output.endpoint = Endpoint::Application { pid: 42 };
        assert!(validate(&[mic, output], Some("device")).is_ok());
    }
}
