//! Video is confined to a child surface of the same top-level window.
use super::*;
use silune_desktop::{Playback, PlayerAction};
use silune_studio::library::player::{Input, Player, Status};
type Placement = (i32, i32, i32, i32);
pub(super) struct Panel {
    parent: isize,
    child: HWND,
    gate: MediaGate,
    player: Option<Player>,
    ready: bool,
    area: Placement,
    visible: Option<Placement>,
    rx: Option<mpsc::Receiver<Status>>,
    retired: Vec<std::thread::JoinHandle<()>>,
}
impl Panel {
    pub(super) unsafe fn new(window: HWND, gate: MediaGate) -> Self {
        let child = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            None,
            WS_CHILD | WS_CLIPSIBLINGS | WS_DISABLED | WINDOW_STYLE(4),
            0,
            0,
            1,
            1,
            Some(window),
            None,
            None,
            None,
        )
        .unwrap_or_default();
        Self {
            parent: window.0 as isize,
            child,
            gate,
            player: None,
            ready: false,
            area: (0, 0, 1, 1),
            visible: None,
            rx: None,
            retired: vec![],
        }
    }
    pub(super) fn place(&mut self, frame: &Frame) -> Option<(HWND, Option<Placement>)> {
        let s = frame.scale;
        let area = frame.player.map(|r| {
            (
                (r.x * s).round() as i32,
                (r.y * s).round() as i32,
                (r.w * s).round().max(1.) as i32,
                (r.h * s).round().max(1.) as i32,
            )
        });
        if let Some(new) = area.filter(|n| *n != self.area) {
            if let Some(player) = &self.player {
                player.send(Input::Size(new.2, new.3));
            }
            self.area = new;
        }
        let wanted = area.filter(|_| self.ready && self.player.is_some());
        if self.visible == wanted || self.child.is_invalid() {
            return None;
        }
        self.visible = wanted;
        Some((self.child, wanted))
    }
    fn retire(&mut self) {
        self.ready = false;
        self.rx = None;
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
                if self.child.is_invalid() || self.retired.len() >= 3 {
                    app.playback(failure);
                    return;
                }
                let (tx, rx) = mpsc::sync_channel(16);
                let id = self.parent;
                match Player::start(
                    self.gate.clone(),
                    token,
                    self.child.0 as isize,
                    (self.area.2, self.area.3),
                    move |state| {
                        if tx.try_send(state).is_ok() {
                            // SAFETY: queue a notification only. A retired session's dropped
                            // receiver prevents it from controlling the next clip.
                            unsafe {
                                let _ = PostMessageW(Some(hwnd(id)), VIDEO, WPARAM(0), LPARAM(0));
                            }
                        }
                    },
                ) {
                    Ok(player) => {
                        self.player = Some(player);
                        self.rx = Some(rx);
                    }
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
    pub(super) fn tick(&mut self, app: &mut App) {
        if let Some(state) = self.rx.as_ref().and_then(|r| r.try_iter().last()) {
            self.ready = state.ready;
            app.playback(Playback {
                current: state.current,
                duration: state.duration,
                muted: state.muted,
                playing: state.playing,
                failed: state.failed,
                ready: state.ready,
            });
        }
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
pub(super) unsafe fn apply(child: HWND, placement: Option<Placement>) {
    if let Some((x, y, w, h)) = placement {
        let _ = SetWindowPos(
            child,
            Some(HWND_TOP),
            x,
            y,
            w,
            h,
            SWP_SHOWWINDOW | SWP_NOACTIVATE,
        );
    } else {
        let _ = ShowWindow(child, SW_HIDE);
    }
}
