use super::*;
#[derive(Default)]
pub(crate) struct Grants {
    pub record: bool,
    pub scenes: bool,
}
impl App {
    pub(crate) fn remote_label(&self) -> &'static str {
        let r = &self.media.state["remote"];
        if r["connected"] == true {
            "remote.connected"
        } else if r.is_object() {
            "remote.waiting"
        } else {
            "rec.off"
        }
    }
    pub(crate) fn valid_remote(&self) -> bool {
        let password = self.field("remote.secret");
        (12..=128).contains(&password.len())
            && password.trim() == password
            && (1024..=65535).contains(&n(&self.number("remote.port")))
    }
    pub(super) fn clear_grants(&mut self) {
        self.media.grants = Default::default();
        self.fields.remove("remote.secret");
    }
    pub(super) fn remote_do(&mut self, action: &str) {
        if self.pending("recording", "remote") {
            return;
        }
        let active = self.media.state["remote"].is_object();
        let rights = &mut self.media.grants;
        match action {
            "remote.record" if !active => rights.record = !rights.record,
            "remote.scenes" if !active => rights.scenes = !rights.scenes,
            "remote.start"
                if !active
                    && self.panel() == Some(Panel::Custom("remote.setup"))
                    && self.valid_remote() =>
            {
                let data = json!({"op":"remote","config":{
                    "port":self.number("remote.port"),"password":self.field("remote.secret"),
                    "record":self.media.grants.record,"scenes":self.media.grants.scenes
                }});
                self.recording(data);
            }
            "remote.stop" if active => self.recording(json!({"op":"remote","config":null})),
            _ => {}
        }
    }
}
