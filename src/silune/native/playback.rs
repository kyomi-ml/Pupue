//! Present frames in Silune's own back buffer. Only the newest decoded image
//! can wait for the UI, even while the user is dragging or sizing the window.
use super::*;
use silune_desktop::{Playback, PlayerAction};
use silune_studio::library::player::{Input, Player, Status, VideoFrame};
use std::sync::Mutex;

#[derive(Default)]
struct Delivery {
    status: Option<Status>,
    frame: Option<VideoFrame>,
}
pub(super) struct Panel {
    parent: isize,
    gate: MediaGate,
    player: Option<Player>,
    area: (i32, i32),
    slot: Arc<Mutex<Delivery>>,
    image: Option<VideoFrame>,
    last: Option<Status>,
    retired: Vec<std::thread::JoinHandle<()>>,
}
impl Panel {
    pub(super) fn new(window: HWND, gate: MediaGate) -> Self {
        Self {
            parent: window.0 as isize,
            gate,
            player: None,
            area: (640, 360),
            slot: Default::default(),
            image: None,
            last: None,
            retired: vec![],
        }
    }
    pub(super) fn place(&mut self, frame: &Frame) {
        if let Some(r) = frame.player {
            let new = (
                (r.w * frame.scale).round() as i32,
                (r.h * frame.scale).round() as i32,
            );
            if new != self.area {
                if let Some(player) = &self.player {
                    player.send(Input::Size(new.0, new.1));
                }
                self.area = new;
            }
        }
    }
    pub(super) fn draw(&self, frame: &Frame, renderer: &mut Renderer) {
        if let (Some(screen), Some(image)) = (frame.player, &self.image) {
            let _ = renderer.video(
                screen,
                frame.scale,
                image.width,
                image.height,
                &image.pixels,
            );
        }
    }
    fn retire(&mut self) {
        self.last = None;
        self.image = None;
        self.slot = Default::default();
        if let Some(player) = self.player.take() {
            self.retired.push(player.stop());
        }
        self.retired.retain(|h| !h.is_finished());
    }
    pub(super) fn action(&mut self, action: PlayerAction, app: &mut App) {
        let failure = Playback {
            muted: true,
            failed: true,
            ..Default::default()
        };
        let cmd = match action {
            PlayerAction::Close => {
                self.retire();
                return;
            }
            PlayerAction::Open(token) => {
                self.retire();
                if self.retired.len() >= 3 {
                    app.playback(failure);
                    return;
                }
                let slot = Arc::downgrade(&self.slot);
                let id = self.parent;
                match Player::start(self.gate.clone(), token, self.area, move |state, image| {
                    let Some(slot) = slot.upgrade() else { return };
                    let notify = {
                        let mut pending = slot.lock().unwrap_or_else(|e| e.into_inner());
                        if image.is_some() {
                            pending.frame = image;
                        }
                        pending.status.replace(state).is_none()
                    };
                    if notify {
                        // SAFETY: the message contains no pointers. A new clip owns a
                        // separate mailbox so late notifications cannot replace its frame.
                        unsafe {
                            let _ = PostMessageW(Some(hwnd(id)), VIDEO, WPARAM(0), LPARAM(0));
                        }
                    }
                }) {
                    Ok(player) => self.player = Some(player),
                    Err(_) => app.playback(failure),
                }
                return;
            }
            PlayerAction::Play => Input::Play,
            PlayerAction::Pause => Input::Pause,
            PlayerAction::Mute(v) => Input::Mute(v),
            PlayerAction::Seek(v) => Input::Seek(v),
        };
        if let Some(player) = &self.player {
            player.send(cmd);
        }
    }
    pub(super) fn tick(&mut self, app: &mut App) -> bool {
        let next = std::mem::take(&mut *self.slot.lock().unwrap_or_else(|e| e.into_inner()));
        let Some(state) = next.status else {
            return false;
        };
        let updated = next.frame.is_some();
        if updated {
            self.image = next.frame;
        }
        // Blit the latest image without rebuilding the controls or accessibility
        // tree on every tick. Transport state changes still reach the UI immediately.
        if self.last.is_none_or(|old| {
            !state.playing
                || (old.current - state.current).abs() >= 0.1
                || Status {
                    current: state.current,
                    ..old
                } != state
        }) {
            self.last = Some(state);
            app.playback(Playback {
                current: state.current,
                duration: state.duration,
                muted: state.muted,
                playing: state.playing,
                failed: state.failed,
                ready: state.ready,
            });
        }
        updated
    }
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.retire();
        for job in self.retired.drain(..) {
            let _ = job.join();
        }
    }
}
