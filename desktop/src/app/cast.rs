//! New capture output is always opt-in. Component management is a separate
//! action and neither installing it nor opening its sheet can start sharing.
use super::*;
#[derive(Default)]
pub(crate) struct CameraPanel {
    pub info: Value,
    pub guard: Value,
    pub setup: Option<bool>,
}
impl Recorder {
    pub(crate) fn camera_review_current(&self) -> bool {
        self.camera.guard.is_array() && self.camera.guard == self.state["liveGuard"]
    }
    pub fn camera_only(&self) -> bool {
        self.active() && self.state["cameraOnly"] == true
    }
    pub fn sharing(&self) -> bool {
        self.camera_only() || self.active() && self.state["stats"]["virtual_camera"].is_string()
    }
    pub fn camera_title(&self) -> &'static str {
        if !self.sharing() {
            return "cast.panel";
        }
        match s(&self.state["stats"]["virtual_camera"]) {
            "ready" => "cast.ready",
            "sending" => "cast.sending",
            "lost" => "cast.failure",
            _ => "cast.starting",
        }
    }
}
impl App {
    pub(crate) fn camera_stoppable(&self) -> bool {
        self.media.sharing()
            && self.media.state["started"] == true
            && (self.media.state["pending"] != true
                || self.media.camera_only() && self.media.state["taking"] == true)
            && !self.pending("recording", "camera_output")
            && !self.pending("recording", "stop")
    }
    pub(crate) fn camera_pending(&self) -> bool {
        ["camera_component", "camera_setup", "camera_output"]
            .into_iter()
            .any(|op| self.pending("recording", op))
            || self.media.state["pending"] == true
    }
    pub(super) fn camera_sheet(&mut self) {
        self.media.camera = Default::default();
        if !self.pending("recording", "camera_setup")
            && !self.pending("recording", "camera_component")
        {
            self.recording(json!({"op":"camera_component"}))
        }
    }
    pub(super) fn camera_action(&mut self, k: &str) {
        if k == "cast.off" && self.camera_stoppable() {
            if self.media.camera_only() && self.media.state["taking"] == true {
                self.recording(json!({"op":"stop"}));
            } else {
                self.recording(json!({"op":"camera_output","enabled":false}));
            }
            return;
        }
        if self.camera_pending() {
            return;
        }
        let m = &self.media;
        match k {
            "cast.on"
                if self.panel() == Some(Panel::Custom("cast.panel"))
                    && m.can_publish()
                    && !m.sharing()
                    && m.camera.info["installed"] == true
                    && m.camera.info["supported"] == true =>
            {
                self.media.camera.guard = m.state["liveGuard"].clone();
                self.media.camera.setup = None;
                self.show(Panel::Custom("cast.review"));
            }
            "cast.install" | "cast.remove"
                if self.panel() == Some(Panel::Custom("cast.panel"))
                    && !m.busy()
                    && m.camera.info.is_object() =>
            {
                let install = k == "cast.install";
                if install == (m.camera.info["installed"] == true)
                    || install
                        && (m.camera.info["bundled"] != true || m.camera.info["supported"] != true)
                {
                    return;
                }
                self.media.camera.guard = m.state["liveGuard"].clone();
                self.media.camera.setup = Some(install);
                self.show(Panel::Custom("cast.review"));
            }
            "cast.confirm"
                if self.panel() == Some(Panel::Custom("cast.review"))
                    && m.camera_review_current() =>
            {
                match m.camera.setup {
                    Some(install) if !m.busy() => self.recording(
                        json!({"op":"camera_setup","install":install,"guard":m.camera.guard}),
                    ),
                    None if m.can_publish()
                        && !m.sharing()
                        && m.camera.info["installed"] == true
                        && m.camera.info["supported"] == true =>
                    {
                        self.recording(
                            json!({"op":"camera_output","enabled":true,"guard":m.camera.guard}),
                        )
                    }
                    _ => {}
                }
            }
            "cast.reload" => self.camera_sheet(),
            _ => {}
        }
    }
    pub(super) fn camera_reply(&mut self, p: Pending, data: Value) {
        if p.op == "camera_output" {
            self.accept_media(data)
        } else {
            self.media.camera.info = data["component"].clone();
            if data["restart"] == true {
                self.note(self.t("cast.restart").to_owned(), false);
            }
        }
        if p.page == self.page && self.panel() == Some(Panel::Custom("cast.review")) {
            self.leave_panel();
        }
    }
}
