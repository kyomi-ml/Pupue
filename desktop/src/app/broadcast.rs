//! The sheet can reference an opt-in protected key without reading it.
use super::*;

pub(crate) fn private(id: &str) -> bool {
    matches!(id, "live.key" | "live.phrase" | "remote.secret")
}
#[derive(Default)]
pub(crate) struct Publish {
    pub preset: u8,
    pub save_key: bool,
    pub use_key: bool,
    pub muted: bool,
    pub manual_rate: bool,
    pub adaptive: bool,
    pub only: bool,
    pub no_retry: bool,
    pub guard: Value,
}
#[path = "../../../studio/src/ui/stream_profiles.rs"]
mod profiles;
pub(crate) const SERVERS: [&str; 4] = [
    profiles::ADDRESSES[0],
    profiles::ADDRESSES[1],
    "rtmps://",
    "srt://",
];
#[test]
fn protected_key_slots_match_the_desktop_presets() {
    assert!(SERVERS.starts_with(&profiles::ADDRESSES));
    assert_eq!(
        &SERVERS[profiles::ADDRESSES.len()..],
        &["rtmps://", "srt://"]
    );
}
impl Recorder {
    pub fn broadcast(&self) -> &Value {
        &self.state["stats"]["broadcast"]
    }
    pub fn sending(&self) -> bool {
        self.active() && self.broadcast().is_object()
    }
    pub fn uplink(&self) -> bool {
        self.active() && self.state["streamOnly"] == true
    }
    pub fn can_publish(&self) -> bool {
        !self.camera_only()
            && self.state["liveGuard"].is_array()
            && self.state["pending"] != true
            && self.state["lab"] != true
            && self.state["photo"] != true
            && self.state["rules"]["active"].is_null()
            && (self.ready()
                || (self.active()
                    && self.state["started"] == true
                    && self.state["stats"]["paused"] != true))
    }
    pub fn stream_label(&self) -> &'static str {
        match s(&self.broadcast()["state"]) {
            "connecting" => "live.connecting",
            "retry" => "live.retry",
            "waiting" => "live.waiting",
            "live" => "live.on",
            "failed" => "live.failed",
            _ => "live.setup",
        }
    }
}

impl App {
    pub(super) fn clear_live(&mut self) {
        for key in ["live.key", "live.phrase", "live.address"] {
            self.fields.remove(key);
        }
        self.media.stream.save_key = false;
        self.media.stream.use_key = false;
        self.media.stream.guard = Value::Null;
    }
    pub(super) fn setup_live(&mut self) {
        self.clear_live();
        self.media.stream.only = false;
        if matches!(s(&self.media.state["video"]["encoder"]), "hevc" | "av1") {
            self.media.stream.manual_rate = true;
        }
        self.fields
            .entry("live.rate".into())
            .or_insert_with(|| "6000".into());
        self.fields
            .entry("live.delay".into())
            .or_insert_with(|| "180".into());
        let index = self.media.stream.preset as usize;
        self.fields
            .insert("live.address".into(), SERVERS[index].into());
    }
    pub(crate) fn live_error(&self) -> Option<&'static str> {
        let form = &self.media.stream;
        let srt = form.preset == 3;
        let address = self.field("live.address").trim();
        if !self.media.can_publish() || self.media.sending() {
            return Some("live.select");
        }
        let scheme_ok = if srt {
            address.starts_with("srt://")
        } else {
            address.starts_with("rtmp://") || address.starts_with("rtmps://")
        };
        if !scheme_ok
            || address
                .chars()
                .any(|c| c.is_whitespace() || "@?#\\".contains(c))
            || address.split_once("://").is_none_or(|(_, rest)| {
                rest.is_empty()
                    || if srt {
                        rest.rsplit_once(':')
                            .is_none_or(|(_, p)| p.parse::<u16>().unwrap_or(0) == 0)
                    } else {
                        !rest.trim_matches('/').contains('/')
                    }
            })
        {
            return Some("live.addressHelp");
        }
        let key = self.field("live.key");
        let existing = form.use_key
            && form.preset < 2
            && self.media.state["savedKeys"][form.preset as usize] == true;
        if (!srt && !existing && key.is_empty()) || key.trim() != key || key.len() > 512 {
            return Some("live.keyHelp");
        }
        if srt {
            let phrase = self.field("live.phrase");
            if !phrase.is_empty() && !(10..=79).contains(&phrase.len()) {
                return Some("live.phraseHelp");
            }
            if !(20..=8000).contains(&n(&self.number("live.delay"))) {
                return Some("rec.invalid");
            }
        }
        if !form.only && self.media.state["video"]["encoder"] == "hevc_hdr" {
            return Some("rec.hdrSingle");
        }
        if !form.only
            && !form.manual_rate
            && matches!(s(&self.media.state["video"]["encoder"]), "hevc" | "av1")
        {
            return Some("rec.codecLive");
        }
        if form.manual_rate && !(256..=100_000).contains(&n(&self.number("live.rate"))) {
            return Some("rec.invalid");
        }
        None
    }
    pub(super) fn live_do(&mut self, k: &str, v: Value) {
        if self.pending("recording", "broadcast") {
            return;
        }
        match k {
            "live.preset" => {
                let Some(index) = v.as_u64().filter(|v| *v < 4) else {
                    return;
                };
                if index as u8 != self.media.stream.preset {
                    self.media.stream.preset = index as u8;
                    self.clear_live();
                    self.fields
                        .insert("live.address".into(), SERVERS[index as usize].into());
                }
            }
            "live.storeKey" if self.media.stream.preset < 2 && !self.media.stream.use_key => {
                self.media.stream.save_key = !self.media.stream.save_key;
            }
            "live.savedKey"
                if self.media.stream.preset < 2
                    && self.media.state["savedKeys"][self.media.stream.preset as usize] == true =>
            {
                self.media.stream.use_key = !self.media.stream.use_key;
                self.media.stream.save_key = false;
                self.fields.remove("live.key");
            }
            "live.dropKey" if self.media.stream.preset < 2 => {
                self.media.stream.use_key = false;
                self.media.stream.save_key = false;
                self.recording(json!({"op":"forget_stream_key","preset":self.media.stream.preset}));
            }
            "live.sound" => self.media.stream.muted = !self.media.stream.muted,
            "live.separate" => self.media.stream.manual_rate = !self.media.stream.manual_rate,
            "live.adapt" => self.media.stream.adaptive = !self.media.stream.adaptive,
            "live.reconnect" => self.media.stream.no_retry = !self.media.stream.no_retry,
            "live.only" => self.media.stream.only = !self.media.stream.only,
            "live.review" => {
                if let Some(reason) = self.live_error() {
                    self.note(self.t(reason).to_string(), true);
                    return;
                }
                self.media.stream.guard = self.media.state["liveGuard"].clone();
                self.show(Panel::Custom("live.review"));
            }
            "live.go" if self.panel() == Some(Panel::Custom("live.review")) => {
                if self.media.stream.guard != self.media.state["liveGuard"]
                    || self.live_error().is_some()
                {
                    self.leave_panel();
                    self.note(self.t("live.changed").to_owned(), true);
                    return;
                }
                let form = &self.media.stream;
                let target = json!({
                    "address":self.field("live.address").trim(),"key":self.field("live.key"),
                    "passphrase":if form.preset==3 {self.field("live.phrase")}else{""},
                    "latency_ms":if form.preset==3{self.number("live.delay")}else{json!(180)},
                    "kbps":form.manual_rate.then(||self.number("live.rate")),
                    "adaptive":form.manual_rate && form.adaptive,"reconnect":!form.no_retry,
                    "sound":!form.muted,
                });
                self.recording(json!({"op":"broadcast","target":target,
                    "key_mode":if form.use_key{"saved"}else if form.save_key{"save"}else{"session"},
                    "guard":form.guard,"only":form.only&&!self.media.active()}));
            }
            "live.end" if self.media.sending() || self.media.uplink() => {
                self.recording(json!({"op":"broadcast","target":null}));
            }
            _ => {}
        }
    }
}
