use super::*;
use std::sync::Arc;
pub(super) const DEFAULT_SAVE_VOLUME: u64 = 10;
pub(super) const DEFAULT_REPLAY_SECONDS: u64 = 120;

pub(crate) struct ReplayEstimate {
    pub bytes: u64,
    pub ram_bytes: u64,
    pub ram_seconds: u64,
    pub lower_kbps: Option<u64>,
}
#[derive(Default)]
enum ReplayProgress {
    #[default]
    Idle,
    Waiting(u64),
    Shown,
}

#[derive(Default)]
pub(crate) struct Recorder {
    progress: ReplayProgress,
    // Lifetime totals survive capture restarts. The first snapshot is a baseline,
    // so attaching a window never replays notices for earlier saves.
    saved_replays: Option<u64>,
    saved_recordings: Option<u64>,
    pub stream: super::broadcast::Publish,
    pub grants: super::remote::Grants,
    pub state: Value,
    pub failure: String,
    pub preview: Option<Arc<str>>,
    pub preview_failed: bool,
    pub preview_blank: bool,
    pub sources: Value,
    pub gpus: Value,
    pub audio: Value,
    pub cameras: Value,
    pub camera: super::cast::CameraPanel,
    pub layers: Value,
    pub rule: super::rules::RuleForm,
    pub confirm_rule: Option<u64>,
    pub voice: bool,
    pub gpu: Value,
    pub encoder: String,
    pub sources_more: bool,
    pub quality_more: bool,
    pub history: bool,
    pub full: bool,
    pub channel: usize,
    pub strip: Value,
    pub bus_page: usize,
    pub shortcuts: Vec<Value>,
    pub selected: usize,
}
impl Recorder {
    pub fn active(&self) -> bool {
        self.state["active"] == true
    }
    pub fn busy(&self) -> bool {
        self.active() || self.state["lab"] == true || self.state["photo"] == true
    }
    pub fn switch_source(&self) -> bool {
        if self.state["scene"].is_string() {
            return false;
        }
        !self.busy()
            || (self.active()
                && self.state["rules"]["active"].is_null()
                && self.state["stats"]["paused"] == true
                && self.state["pending"] != true)
    }
    pub fn ready(&self) -> bool {
        (self.state["source"].is_object() || self.state["scene"].is_string()) && !self.busy()
    }
    pub fn sound_label(&self) -> &'static str {
        match s(&self.state["sound"]) {
            "output" => "rec.output",
            "app" => "rec.app",
            "split" => "rec.split",
            _ => "rec.off",
        }
    }
    pub fn length(&self) -> u64 {
        if self.uplink() || self.camera_only() {
            0
        } else {
            n(&self.state["replay"]["seconds"])
        }
    }
    // Draft settings have not yet been applied to the worker's replay budget.
    pub fn encoded_rate(kbps: u64, tracks: usize) -> u64 {
        kbps.saturating_add(160 * tracks.min(6) as u64)
            .saturating_mul(125)
    }
    pub fn replay_estimate(&self, seconds: u64) -> ReplayEstimate {
        let rate = n(&self.state["replayBudget"]["bytes_per_second"]);
        self.estimate_at(seconds, rate, n(&self.state["video"]["kbps"]))
    }
    pub fn estimate_at(&self, seconds: u64, rate: u64, kbps: u64) -> ReplayEstimate {
        let budget = &self.state["replayBudget"];
        let ram_bytes = n(&budget["ram_bytes"]);
        let padding = n(&budget["padding_seconds"]);
        let span = seconds.saturating_add(padding);
        let bytes = rate.saturating_mul(span);
        let ram_seconds = ram_bytes
            .checked_div(rate)
            .unwrap_or_default()
            .saturating_sub(padding)
            .min(1200);
        let lower_kbps = if bytes > ram_bytes {
            let excess = rate - ram_bytes / span;
            kbps.checked_sub(excess.div_ceil(125)).filter(|&v| v >= 128)
        } else {
            None
        };
        ReplayEstimate {
            bytes,
            ram_bytes,
            ram_seconds,
            lower_kbps,
        }
    }
    pub fn replay_shortfall(&self) -> bool {
        let stats = &self.state["stats"];
        let ms = n(&stats["replay_ms"]);
        // Only completed GOPs can be counted. Allow for the current video
        // keyframe and delayed audio before suggesting a smaller buffer.
        let delay = n(&self.state["replayBudget"]["padding_seconds"]) * 1000;
        let settled = n(&stats["elapsed_ms"]).saturating_sub(delay);
        self.active() && ms > 0 && ms < settled.min(self.length() * 1000)
    }
    pub fn saving_clip(&self) -> bool {
        self.active() && self.length() != 0 && n(&self.state["stats"]["pending_clips"]) != 0
    }

    pub fn replay_key(&self) -> Option<(&str, String, u64)> {
        let binding = rows(&self.state["bindings"]).iter().find(|b| {
            b["command"] == "clip"
                && (b["seconds"].is_null() || b["seconds"].as_u64() == Some(self.length()))
                && valid_chord(n(&b["key"]), n(&b["modifiers"]))
        })?;
        let key = chord(n(&binding["key"]), n(&binding["modifiers"]));
        match s(&binding["gesture"]) {
            "hold" => Some(("rec.holdToSave", key, n(&binding["hold_ms"]))),
            "press" => Some(("rec.pressToSave", key, 0)),
            _ => None,
        }
    }

    pub fn time(&self) -> String {
        time(n(&self.state["stats"]["elapsed_ms"]), true)
    }
    pub fn label(&self) -> &'static str {
        if self.state["lab"] == true {
            return "rec.working";
        }
        if self.camera_only() {
            "cast.off"
        } else if self.uplink() {
            "live.end"
        } else if self.active() {
            "rec.stop"
        } else if self.state["replay"]["also_record"] == false {
            "rec.buffer"
        } else {
            "rec.start"
        }
    }
    pub fn movie_format(&self) -> &'static str {
        if self.uplink() {
            return "H.264";
        }
        if self.state["lab"] == true && self.state["labGpu"] != true {
            return "MP4 · H.264";
        }
        match s(&self.state["video"]["encoder"]) {
            "hevc" => "MP4 · HEVC",
            "hevc_hdr" => "MP4 · HEVC HDR",
            "av1" => "MP4 · AV1",
            _ => "MP4 · H.264",
        }
    }
    pub fn optional_codec(&self) -> bool {
        matches!(self.encoder.as_str(), "hevc" | "av1" | "hevc_hdr")
    }
    pub fn quality(&self, full: bool) -> String {
        if self.camera_only() {
            return if full {
                "1280 × 720 · 30 FPS"
            } else {
                "720p · 30 FPS"
            }
            .into();
        }
        let v = &self.state["video"];
        let (w, h, f) = (n(&v["width"]), n(&v["height"]), n(&v["fps"]));
        let (w, h, f) = if w == 0 { (1920, 1080, 60) } else { (w, h, f) };
        if full {
            format!("{w} × {h} · {f} FPS")
        } else {
            format!("{h}p · {f} FPS")
        }
    }
    pub fn route_mask(&self) -> u64 {
        self.strip["routes"]
            .as_u64()
            .or_else(|| self.state["mixer"]["channels"][self.channel]["assigned"].as_u64())
            .unwrap_or(1)
    }
}
pub(crate) fn chord(key: u64, mods: u64) -> String {
    let mut names = vec![];
    for (m, f) in [(2, "Ctrl"), (1, "Alt"), (4, "Shift")] {
        if mods & m != 0 {
            names.push(f.to_string());
        }
    }
    names.push(match key {
        5 | 6 => format!("XButton {}", key - 4),
        112..=135 => format!("F{}", key - 111),
        96..=105 => format!("Num {}", key - 96),
        48..=57 | 65..=90 => (key as u8 as char).to_string(),
        _ => "—".into(),
    });
    names.join(" + ")
}
pub(crate) fn command_label(key: &str) -> &'static str {
    match key {
        "scene" => "scene.keys",
        "clip" => "rec.clip",
        "mark" => "rec.marker",
        "snapshot" => "rec.screenshot",
        "copy_last" => "rec.copyLast",
        "pause" => "rec.pause",
        _ => "rec.title",
    }
}
pub(crate) fn valid_chord(key: u64, mods: u64) -> bool {
    matches!(key,5|6|48..=57|65..=90|96..=105|112..=122|124..=135)
        && (!(48..112).contains(&key) || mods & 3 != 0)
        && mods <= 7
        && !(key == 115 && mods & 1 != 0)
}
pub(crate) fn shortcuts_problem(list: &[Value], gate: &str, limit: u64) -> Option<&'static str> {
    for (index, b) in list.iter().enumerate() {
        let (key, mods) = (n(&b["key"]), n(&b["modifiers"]));
        if matches!((key, gate), (5, "xbutton1") | (6, "xbutton2")) {
            return Some("rec.gateKey");
        }
        if !valid_chord(key, mods) {
            return Some("rec.invalid");
        }
        let hold = n(&b["hold_ms"]);
        match s(&b["gesture"]) {
            "press" if hold == 0 => {}
            "hold" if (100..=5000).contains(&hold) => {}
            "while_held" if b["command"] == "record" && hold <= 5000 => {}
            _ => return Some("rec.invalid"),
        }
        if (b["command"] == "scene") != (n(&b["scene"]) != 0) {
            return Some("rec.invalid");
        }
        if !b["seconds"].is_null() {
            let len = n(&b["seconds"]);
            if b["command"] != "clip" || !(15..=1200).contains(&len) {
                return Some("rec.invalid");
            }
            if limit > 0 && len > limit {
                return Some("rec.shortBuffer");
            }
        }
        if list[..index].iter().any(|a| {
            n(&a["key"]) == key
                && n(&a["modifiers"]) == mods
                && ((a["gesture"] == "press") == (b["gesture"] == "press")
                    || a["gesture"] == "while_held" && n(&a["hold_ms"]) == 0
                    || b["gesture"] == "while_held" && hold == 0)
        }) {
            return Some("rec.conflict");
        }
    }
    None
}
impl App {
    pub(super) fn recording(&mut self, data: Value) {
        self.request(json!({"action":"recording","request":data}))
    }
    pub fn minimize_to_tray(&self) -> bool {
        self.prefs["minimizeToTray"] == true
    }
    pub fn capture_badge(&self) -> (&str, Option<u64>) {
        let m = &self.media;
        let d = &m.state;
        let key = if !m.active() {
            "rec.title"
        } else if d["stats"]["paused"] == true {
            "rec.pause"
        } else if m.camera_only() {
            m.camera_title()
        } else if m.sending() {
            m.stream_label()
        } else if d["started"] != true {
            "rec.working"
        } else if m.length() > 0 {
            "rec.replayReady"
        } else {
            "rec.recordingNow"
        };
        let can_save = m.active()
            && m.length() > 0
            && d["started"] == true
            && d["pending"] != true
            && n(&d["stats"]["replay_ms"]) > 0
            && !m.saving_clip()
            && !self.pending("recording", "clip");
        (
            self.t(key),
            if can_save {
                d["liveGuard"][2].as_u64()
            } else {
                None
            },
        )
    }
    pub fn save_from_tray(&mut self, expected: u64) {
        if self.capture_badge().1 == Some(expected) {
            self.recording(json!({"op":"clip","short":false}));
        }
    }
    pub(super) fn inspect(&mut self) {
        self.recording(json!({"op":"inspect","ru":self.tr.ru()}))
    }
    pub fn inline_save_notice(&mut self, message: String) {
        if self.visible && !matches!(self.notice, Some((_, true, _))) {
            self.note(message, false);
        }
    }
    fn saved(&mut self, label: &'static str) {
        if self.save_notices() {
            self.effects
                .push_back(Effect::SaveNotice(self.t(label).to_owned()));
        }
        let gain = self.prefs["replayVolume"]
            .as_u64()
            .unwrap_or(DEFAULT_SAVE_VOLUME)
            .min(100) as u8;
        if gain > 0 {
            self.effects
                .push_back(Effect::Feedback(Cue::ReplaySaved, gain));
        }
    }
    // Worker revisions arrive during capture even while the window is hidden.
    // Wait for a slow save before presenting a silent status, without a new timer.
    fn update_replay_progress(&mut self, confirmed: bool) {
        use ReplayProgress::*;
        let enabled = self.save_notices();
        if enabled && confirmed {
            // The confirmation replaces an existing progress surface in place.
            self.media.progress = Idle;
        } else if !enabled || !self.media.saving_clip() || self.media.state["error"] == true {
            if matches!(std::mem::take(&mut self.media.progress), Shown) {
                self.effects.push_back(Effect::ReplayProgress(None));
            }
        } else {
            match self.media.progress {
                Idle => self.media.progress = Waiting(self.now),
                Waiting(start) if self.now.saturating_sub(start) >= 750 => {
                    self.media.progress = Shown;
                    self.effects.push_back(Effect::ReplayProgress(Some(
                        self.t("rec.savingClip").to_owned(),
                    )));
                }
                _ => {}
            }
        }
    }
    pub(super) fn accept_media(&mut self, v: Value) {
        if n(&v["revision"]) <= n(&self.media.state["revision"]) {
            return;
        }
        if v["source"]["key"] != self.media.state["source"]["key"] {
            self.media.preview = None;
            self.media.preview_blank = false;
            self.media.preview_failed = false;
        }
        if v["learning"] != true && !self.pending("recording", "learn") {
            self.input.chord = None
        }
        if v["error"] == true
            && (self.media.state["error"] != true
                || v["status"] != self.media.state["status"]
                || v["detail"] != self.media.state["detail"])
        {
            self.note(format!("{} {}", s(&v["status"]), s(&v["detail"])), true);
        }
        let replay_saved = save_confirmed(&mut self.media.saved_replays, &v["savedReplaysTotal"]);
        if replay_saved {
            self.saved("rec.replaySaved");
        }
        if save_confirmed(&mut self.media.saved_recordings, &v["savedRecordingsTotal"]) {
            self.saved("rec.recordingSaved");
        }
        self.media.state = v;
        self.update_replay_progress(replay_saved);
        self.media.failure.clear();
        if self.closing && !self.media.busy() {
            self.closing = false;
            self.request_close(false)
        }
    }
    fn proposed_video(&self) -> Value {
        json!({"width":self.number("width"),"height":self.number("height"),"fps":self.number("fps"),"kbps":self.number("kbps"),"encoder":self.media.encoder})
    }
    pub(super) fn media_reply(&mut self, p: Pending, data: Value) {
        match p.op.as_str() {
            "camera_component" | "camera_setup" | "camera_output" => self.camera_reply(p, data),
            "scenes" | "scene_preview" | "build_filter" => self.scene_reply(p, data),
            "sources" => self.media.sources = data["items"].clone(),
            "check_codec" => {
                if p.page == self.page
                    && self.panel() == Some(Panel::Quality)
                    && p.request["video"] == self.proposed_video()
                    && p.request["gpu"] == self.media.gpu
                    && !self.media.busy()
                {
                    if data["ok"] == true {
                        self.recording(
                            json!({"op":"video","video":p.request["video"],"gpu":p.request["gpu"]}),
                        );
                    } else {
                        self.note(self.t("rec.testFailed").to_string(), true);
                    }
                }
            }
            "gpus" => self.media.gpus = data["items"].clone(),
            "audio_list" => self.media.audio = data["items"].clone(),
            "cameras" if p.page == self.page => {
                self.media.cameras = data["items"].clone();
                self.media.layers["camera"] = rows(&self.media.cameras)
                    .iter()
                    .find(|it| it["selected"] == true)
                    .map_or(Value::Null, |it| it["token"].clone());
            }
            "cameras" => {}
            "preview" => {
                if data["key"] == self.media.state["source"]["key"]
                    && self.tab == Tab::Home
                    && self.visible
                {
                    self.media.preview = data["image"].as_str().map(Arc::from);
                    self.media.preview_blank = data["blank"] == true;
                    self.media.preview_failed = false;
                }
            }
            _ => {
                self.accept_media(data);
                if p.op == "remote" {
                    self.clear_grants();
                    self.scroll = 0.;
                }
                if p.op == "broadcast" && p.page == self.page {
                    while matches!(
                        self.panel(),
                        Some(Panel::Custom("live.review" | "live.setup"))
                    ) {
                        self.leave_panel();
                    }
                }
                if p.op == "delete_rule" {
                    self.media.confirm_rule = None;
                }
                if p.page == self.page
                    && self.panel() == Some(Panel::Rule)
                    && matches!(p.op.as_str(), "add_rule" | "edit_rule" | "add_game")
                {
                    self.leave_panel();
                }
                if p.page == self.page
                    && matches!(
                        p.op.as_str(),
                        "select"
                            | "crop"
                            | "video"
                            | "folder"
                            | "replay"
                            | "bindings"
                            | "setup_cs2"
                            | "overlay"
                            | "sound"
                            | "headphones"
                            | "add_audio"
                            | "remove_audio"
                            | "channel"
                    )
                {
                    self.leave_panel();
                    if p.op == "select" && self.panel() == Some(Panel::Overlays) {
                        self.media_panel(Panel::Overlays);
                    }
                }
            }
        }
    }
    pub(super) fn media_panel(&mut self, panel: Panel) {
        let m = &mut self.media;
        let d = &m.state;
        match panel {
            Panel::Overlays => {
                m.cameras = Value::Null;
                m.layers = json!({"source":d["source"]["key"],"keys":d["overlay"]["keys"]==true,"left":d["overlay"]["left"]==true,"camera":null});
                if !s(&d["overlay"]["camera"]).is_empty() && !m.busy() {
                    self.recording(json!({"op":"cameras"}));
                }
            }
            Panel::Moments => {
                self.fields.entry("voice.phrase".into()).or_insert_with(|| {
                    if self.tr.ru() {
                        "сохранить момент".into()
                    } else {
                        "save my clip".into()
                    }
                });
            }
            Panel::Sources => {
                m.sources_more = false;
                self.fields.remove("window");
                self.recording(json!({"op":"sources"}));
            }
            Panel::Folder => {
                self.fields
                    .insert("directory".into(), s(&d["folder"]).into());
            }
            Panel::Quality => {
                m.quality_more = false;
                for k in ["width", "height", "fps", "kbps"] {
                    self.fields.insert(k.into(), strval(&d["video"][k]));
                }
                m.encoder = s(&d["video"]["encoder"]).into();
                m.gpu = d["gpu"].clone();
                m.gpus = Value::Null;
            }
            Panel::Crop => {
                for (k, v) in [
                    ("x", 0),
                    ("y", 0),
                    ("width", n(&d["source"]["size"][0])),
                    ("height", n(&d["source"]["size"][1])),
                ] {
                    self.fields.insert(
                        format!("crop.{k}"),
                        d["source"]["crop"][k].as_u64().unwrap_or(v).to_string(),
                    );
                }
            }
            Panel::Replay => {
                m.history = d["replay"].is_object();
                m.full = d["replay"]["also_record"] == true;
                self.fields.insert(
                    "seconds".into(),
                    d["replay"]["seconds"]
                        .as_u64()
                        .unwrap_or(DEFAULT_REPLAY_SECONDS)
                        .to_string(),
                );
            }
            Panel::AudioDevices | Panel::Headphones => {
                m.voice = false;
                self.recording(json!({"op":"audio_list"}));
            }
            Panel::Channel => {
                m.strip = d["mixer"]["channels"][m.channel]["settings"].clone();
                m.bus_page = 0;
                let f = &mut m.strip["filters"];
                if !f.is_object() {
                    *f = json!({});
                }
                for (id, default) in DYNAMICS {
                    self.fields.insert(
                        format!("dsp.{id}"),
                        f[id].as_i64().unwrap_or(default).to_string(),
                    );
                }
                self.fields
                    .insert("strip.name".into(), s(&m.strip["name"]).to_string());
                self.fields
                    .insert("strip.delay".into(), strval(&m.strip["delay_ms"]));
                self.fields.insert(
                    "strip.gain".into(),
                    format!("{:.0}", 100. * m.strip["volume"].as_f64().unwrap_or(1.)),
                );
            }
            Panel::Keys => {
                m.shortcuts = rows(&d["bindings"]).to_vec();
                // Keep old scene bindings in the saved list, but never select one
                // as the target of an edit to a recording shortcut.
                m.selected = m
                    .shortcuts
                    .iter()
                    .position(|b| b["command"] != "scene")
                    .unwrap_or(m.shortcuts.len());
            }
            _ => {}
        }
    }
    pub(crate) fn number(&self, id: &str) -> Value {
        self.field(id)
            .trim()
            .parse::<i64>()
            .map_or(Value::Null, |x| json!(x))
    }
    pub(crate) fn key_problem(&self) -> Option<&'static str> {
        let gate = if self.trigger_visible() {
            s(&self.tools.values["gate_button"])
        } else {
            ""
        };
        shortcuts_problem(&self.media.shortcuts, gate, self.media.length())
    }
    pub(super) fn end_learn(&mut self) {
        if self.input.chord.take().is_some() || self.media.state["learning"] == true {
            self.recording(json!({"op":"learn","enabled":false}));
        }
    }
    pub fn learning(&self) -> bool {
        self.input.chord.is_some()
    }
    pub fn receive_key(&mut self, key: u16, mods: u8) -> bool {
        let Some(index) = self.input.chord else {
            return false;
        };
        if key == 27 {
            self.end_learn();
            self.dirty = true;
            return true;
        }
        if matches!(key,16..=18|160..=165) {
            return true;
        }
        if !valid_chord(key.into(), mods.into()) {
            self.invalid();
            return true;
        }
        if index == usize::MAX {
            self.media.strip["ptt"] = json!([key, mods]);
        } else if let Some(b) = self.media.shortcuts.get_mut(index) {
            b["key"] = json!(key);
            b["modifiers"] = json!(mods);
        }
        self.dirty = true;
        self.end_learn();
        true
    }
    fn key_do(&mut self, op: &str, v: Value) {
        let m = &mut self.media;
        let i = m.selected;
        match op {
            "rec.addKey" => {
                if m.shortcuts.len() >= 24 {
                    return;
                }
                let free = (116..=135)
                    .find(|k| {
                        *k != 123
                            && !m
                                .shortcuts
                                .iter()
                                .any(|b| b["key"] == *k && b["modifiers"] == 3)
                    })
                    .unwrap_or(116);
                m.shortcuts.push(json!({"command":"clip","key":free,"modifiers":3,"gesture":"press","hold_ms":0,"seconds":null}));
                m.selected = m.shortcuts.len() - 1;
            }
            "rec.keyIndex" => {
                let index = n(&v) as usize;
                if m.shortcuts
                    .get(index)
                    .is_some_and(|b| b["command"] != "scene")
                {
                    m.selected = index;
                }
            }
            "rec.keyLearn" | "rec.pttLearn" => {
                self.input.chord = Some(if op == "rec.pttLearn" { usize::MAX } else { i });
                self.recording(json!({"op":"learn","enabled":true}));
            }
            "rec.removeKey" if i < m.shortcuts.len() => {
                m.shortcuts.remove(i);
                m.selected = m.shortcuts[..i]
                    .iter()
                    .rposition(|b| b["command"] != "scene")
                    .or_else(|| m.shortcuts.iter().position(|b| b["command"] != "scene"))
                    .unwrap_or(m.shortcuts.len());
            }
            "rec.bind" => {
                if let Some(k) = self.key_problem() {
                    self.note(self.t(k).to_string(), true);
                } else {
                    self.recording(json!({"op":"bindings","bindings":self.media.shortcuts}));
                }
            }
            _ => {
                let Some(b) = m.shortcuts.get_mut(i) else {
                    return;
                };
                match op {
                    "rec.keyCommand" => {
                        b["command"] = v;
                        b["scene"] = Value::Null;
                        b["seconds"] = Value::Null;
                        if b["gesture"] == "while_held" {
                            b["gesture"] = json!("press");
                            b["hold_ms"] = json!(0);
                        }
                    }
                    "rec.keyGesture" => {
                        b["hold_ms"] = json!(if v == "hold" { 500 } else { 0 });
                        b["gesture"] = v;
                    }
                    "rec.keyDuration" => {
                        b["seconds"] = if b["seconds"].is_null() {
                            json!(15)
                        } else {
                            Value::Null
                        }
                    }
                    "rec.keyMod" => b["modifiers"] = json!(n(&b["modifiers"]) ^ n(&v)),
                    _ => {}
                }
            }
        }
    }
    pub(super) fn media_do(&mut self, k: &str, v: Value) {
        match k {
            "rec.more" => {
                match self.panel() {
                    Some(Panel::Sources) => self.media.sources_more = !self.media.sources_more,
                    Some(Panel::Quality) => {
                        self.media.quality_more = !self.media.quality_more;
                        if self.media.quality_more && self.media.gpus.is_null() {
                            self.recording(json!({"op":"gpus"}));
                        }
                    }
                    _ => return,
                }
                self.scroll = 0.;
            }
            "rec.camera" => self.media.layers["camera"] = v,
            "rec.left" => self.media.layers["left"] = v,
            "rec.pad" => self.media.layers["keys"] = json!(self.media.layers["keys"] != true),
            "rec.layers"
                if !self.media.busy()
                    && self.media.layers["source"] == self.media.state["source"]["key"] =>
            {
                let mut payload = self.media.layers.clone();
                payload["op"] = json!("overlay");
                self.recording(payload);
            }
            "rec.preview" => {
                if self.media.state["source"].is_object() {
                    self.recording(json!({"op":"preview","key":self.media.state["source"]["key"]}));
                }
            }
            "rec.quick" => {
                if self.media.state["source"].is_null() {
                    self.show(Panel::Sources)
                } else {
                    self.recording(json!({"op":"start"}));
                }
            }
            "rec.area" => {
                let region = json!({"x":self.number("crop.x"),"y":self.number("crop.y"),"width":self.number("crop.width"),"height":self.number("crop.height")});
                if region
                    .as_object()
                    .is_some_and(|o| o.values().all(Value::is_u64))
                {
                    self.recording(json!({"op":"crop","region":region}));
                } else {
                    self.invalid();
                }
            }
            "rec.size" => {
                for (i, key) in ["width", "height", "fps", "kbps"].into_iter().enumerate() {
                    self.fields.insert(key.into(), strval(&v[i]));
                }
            }
            "rec.gpu" => self.media.gpu = v,
            "rec.encoder" => self.media.encoder = s(&v).into(),
            "rec.video" => {
                let op = if self.media.optional_codec() {
                    "check_codec"
                } else {
                    "video"
                };
                self.recording(json!({"op":op,"video":self.proposed_video(),"gpu":self.media.gpu}));
            }
            "rec.directory" => {
                self.recording(json!({"op":"folder","path":self.field("directory").trim()}))
            }
            "rec.full" => self.media.full = !self.media.full,
            "rec.history" => self.media.history = !self.media.history,
            "rec.replay" => {
                let options = if self.media.history {
                    json!({"storage":"ram","seconds":self.number("seconds"),"also_record":self.media.full})
                } else {
                    Value::Null
                };
                self.recording(json!({"op":"replay","options":options}));
            }
            "rec.voice" => self.media.voice = !self.media.voice,
            "rec.channel" => {
                self.media.channel = n(&v) as usize;
                self.show(Panel::Channel);
            }
            "rec.busPage" => {
                self.media.bus_page = n(&v) as usize;
                self.scroll = 0.;
            }
            "rec.dsp" => {
                let f = &mut self.media.strip["filters"];
                let key = s(&v);
                f[key] = json!(f[key] != true);
            }
            "rec.duck" => self.media.strip["filters"]["sidechain"] = v,
            "rec.channelSwitch" => {
                let key = s(&v);
                self.media.strip[key] = json!(self.media.strip[key] != true);
            }
            "rec.automatic" => {
                self.media.strip["routes"] = if self.media.strip["routes"].is_null() {
                    json!(self.media.route_mask())
                } else {
                    Value::Null
                }
            }
            "rec.track" => self.media.strip["routes"] = json!(self.media.route_mask() ^ n(&v)),
            "rec.ptt" => {
                self.media.strip["ptt"] = if self.media.strip["ptt"].is_null() {
                    json!([115, 0])
                } else {
                    Value::Null
                }
            }
            "rec.saveStrip" => {
                let mut strip = self.media.strip.clone();
                strip["name"] = json!(self.field("strip.name").trim());
                strip["volume"] = json!(self.number("strip.gain").as_f64().unwrap_or(-1.) / 100.);
                strip["delay_ms"] = self.number("strip.delay");
                for (key, _) in DYNAMICS {
                    strip["filters"][key] = self.number(&format!("dsp.{key}"));
                }
                self.recording(json!({"op":"channel","index":self.media.channel,"settings":strip}));
            }
            _ => self.key_do(k, v),
        }
    }
}
fn save_confirmed(total: &mut Option<u64>, update: &Value) -> bool {
    let Some(next) = update.as_u64() else {
        return false;
    };
    let advanced = total.is_some_and(|last| next > last);
    if total.is_none() || advanced {
        *total = Some(next);
    }
    advanced
}

const DYNAMICS: [(&str, i64); 7] = [
    ("cutoff_db", -45),
    ("threshold_db", -18),
    ("ratio", 4),
    ("attack_ms", 8),
    ("release_ms", 150),
    ("ceiling_db", -1),
    ("duck_db", 12),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(a: &mut App) -> Frame {
        a.layout(832, 520, 96)
    }

    #[test]
    fn only_automatic_displays_and_windows_are_offered_until_expanded() {
        let mut a = App::new(false, "ru");
        a.media.state = json!({"source":{"single":true,"size":[1920,1080]}});
        a.command(Command::Show(Panel::Sources));
        a.media.sources = json!([
            {"kind":"auto","token":1,"label":"A"},
            {"kind":"monitor","token":2,"label":"A"},
            {"kind":"duplicate","token":3,"label":"A"},
            {"kind":"window","token":4,"label":"B"}
        ]);
        let f = sheet(&mut a);
        assert!(f.find("source.1").is_some() && f.find("source.4").is_some());
        let hidden = [
            "source.2",
            "source.3",
            "cursor",
            "borderless",
            "fast_poll",
            "remember",
            "source.crop",
        ];
        assert!(hidden.iter().all(|id| f.find(id).is_none()));
        a.activate(f.find("sources.more").unwrap());
        let f = sheet(&mut a);
        assert!(hidden.iter().all(|id| f.find(id).is_some()));
        a.activate(f.find("source.crop").unwrap());
        assert_eq!(a.panel(), Some(Panel::Crop));
        a.command(Command::Back);
        assert!(sheet(&mut a).find("source.crop").is_some());
        a.command(Command::Back);
        a.command(Command::Show(Panel::Sources));
        assert!(sheet(&mut a).find("source.crop").is_none());
    }

    #[test]
    fn quality_editor_defers_adapter_scan_and_preserves_custom_input_across_toggles() {
        let mut a = App::new(false, "ru");
        a.media.state = json!({"video":{"width":1920,"height":1080,"fps":60,"kbps":20000,"encoder":"hardware"}});
        a.command(Command::Show(Panel::Quality));
        let f = sheet(&mut a);
        assert!(f.find("kbps").is_none() && f.find("codec.0").is_none());
        assert!(!a.pending("recording", "gpus"));
        a.activate(f.find("preset.fast.1").unwrap());
        assert_eq!(a.field("fps"), "144");
        a.activate(f.find("quality.more").unwrap());
        assert!(a.pending("recording", "gpus"));
        let f = sheet(&mut a);
        a.field_set(f.find("kbps").unwrap(), "48000");
        let save = f.find("video.save").unwrap();
        a.make_visible(&f, save);
        let scrolled = sheet(&mut a);
        assert!(scrolled.find("video.save").unwrap().rect.bottom() <= scrolled.content.bottom());
        a.command(do_it("rec.more"));
        let f = sheet(&mut a);
        assert_eq!(a.field("kbps"), "48000");
        assert_eq!(a.scroll, 0.);
        assert!(f.find("video.save").unwrap().rect.bottom() <= f.content.bottom());
        a.activate(f.find("video.save").unwrap());
        assert!(a.pending("recording", "video"));
    }

    #[test]
    fn new_buffer_defaults_to_two_minutes_in_ram_and_keeps_saved_choices() {
        let mut a = App::new(false, "ru");
        a.command(Command::Show(Panel::Replay));
        let controls = sheet(&mut a);
        assert!(!a.media.history);
        a.activate(controls.find("history").unwrap());
        assert_eq!(a.field("seconds"), "120");
        assert!(!a.media.full);
        let controls = sheet(&mut a);
        a.activate(controls.find("replay.save").unwrap());
        assert!(a.effects.iter().any(|e| matches!(e, Effect::Request {data,..}
            if data["request"] == json!({"op":"replay","options":{"seconds":120,"storage":"ram","also_record":false}}))));

        a.command(Command::Back);
        a.media.state = json!({"replay":{"seconds":45,"storage":"ram","also_record":true}});
        a.command(Command::Show(Panel::Replay));
        assert!(a.media.history && a.media.full);
        assert_eq!(a.field("seconds"), "45");
    }

    #[test]
    fn remembered_screen_exposes_startup_buffer_in_advanced_sources() {
        let mut a = App::new(false, "ru");
        a.media.state =
            json!({"source":{"single":true},"screen":{"remember":true,"canStart":true}});
        a.command(Command::Show(Panel::Sources));
        let controls = sheet(&mut a);
        assert!(controls.find("startup_buffer").is_none());
        a.activate(controls.find("sources.more").unwrap());
        let advanced = sheet(&mut a);
        let toggle = advanced.find("startup_buffer").unwrap();
        assert!(toggle.enabled);
        assert_eq!(
            toggle.command,
            Command::Rec(json!({"op":"startup_buffer","enabled":true}))
        );
        a.media.state["screen"]["canStart"] = json!(false);
        assert!(!sheet(&mut a).find("startup_buffer").unwrap().enabled);
    }

    #[test]
    fn replay_has_no_storage_choice_and_checks_legacy_profiles() {
        let mut a = App::new(false, "ru");
        a.media.state = json!({"replay":{"seconds":30,"storage":"ssd","also_record":true},
            "replayBudget":{"bytes_per_second":1000,"ram_bytes":31000}});
        a.command(Command::Show(Panel::Replay));
        let f = sheet(&mut a);
        assert!(f.find("storage.0").is_none());
        assert!(f.find("replay.save").unwrap().enabled);
        a.field_set(f.find("seconds").unwrap(), "60");
        assert!(!sheet(&mut a).find("replay.save").unwrap().enabled);
        assert!(f.find("replay.more").is_none());
        assert!(f.find("storage.1").is_none());
        assert!(a.media.full);
        a.field_set(f.find("seconds").unwrap(), "25");
        let sheet = sheet(&mut a);
        a.activate(sheet.find("replay.save").unwrap());
        assert!(a.effects.iter().any(|e| matches!(e, Effect::Request { data, .. }
            if data["request"]["options"] == json!({"seconds":25,"storage":"ram","also_record":true}))));
    }

    #[test]
    fn muted_legacy_tracks_require_explicit_recovery_in_the_sound_sheet() {
        let mut a = App::new(false, "ru");
        a.media.state = json!({"source":{"window":false}, "sound":"output",
            "mixer":{"channels":[{"settings":{"name":"System","mute":true,"volume":0.4,"delay_ms":42}}]}});
        a.command(Command::Show(Panel::Sound));
        let f = sheet(&mut a);
        assert!(f.find("sound.split").is_none());
        let Command::Rec(command) = &f.find("sound.silent.0").unwrap().command else {
            panic!()
        };
        assert_eq!(
            command["settings"],
            json!({"name":"System","mute":false,"volume":0.4,"delay_ms":42})
        );
        assert!(!a.pending("recording", "channel"));
        a.media.state["source"]["window"] = json!(true);
        assert!(sheet(&mut a).find("sound.split").unwrap().enabled);
        a.activate(f.find("sound.silent.0").unwrap());
        assert!(a.pending("recording", "channel"));
    }

    #[test]
    fn replay_ram_capacity_includes_audio_and_allows_gop_delay() {
        let mut m = Recorder {
            state: json!({"active":true,"video":{"kbps":20000},
                "replay":{"seconds":30,"storage":"ram"},
                "replayBudget":{"bytes_per_second":2620000,"padding_seconds":2,"ram_bytes":100663296},
                "stats":{"elapsed_ms":28000,"replay_ms":26000}}),
            ..Default::default()
        };
        let estimate = m.replay_estimate(60);
        assert_eq!(estimate.ram_seconds, 36);
        assert_eq!(estimate.bytes, 62 * 2620000);
        let kbps = estimate.lower_kbps.unwrap();
        assert!((kbps + 960) * 125 * 62 <= estimate.ram_bytes);
        assert!((kbps + 961) * 125 * 62 > estimate.ram_bytes);
        assert!(m.replay_estimate(1200).lower_kbps.is_none());
        assert!(!m.replay_shortfall());
        m.state["stats"]["elapsed_ms"] = json!(36000);
        assert!(m.replay_shortfall());
        m.state["stats"]["replay_ms"] = json!(30000);
        assert!(!m.replay_shortfall());
        m.state["replay"]["storage"] = json!("ssd");
        m.state["stats"]["replay_ms"] = json!(10000);
        assert!(m.replay_shortfall());
        m.state["active"] = json!(false);
        assert!(!m.replay_shortfall());
    }
    #[test]
    fn paired_shortcuts_follow_clip_bounds() {
        let press = json!({"command":"clip","key":6,"modifiers":0,"gesture":"press","hold_ms":0,"seconds":15});
        let hold = json!({"command":"clip","key":6,"modifiers":0,"gesture":"hold","hold_ms":500,"seconds":60});
        let pair = [press.clone(), hold];
        assert_eq!(shortcuts_problem(&pair, "", 60), None);
        assert_eq!(shortcuts_problem(&pair, "", 30), Some("rec.shortBuffer"));
        assert_eq!(
            shortcuts_problem(&pair, "xbutton2", 60),
            Some("rec.gateKey")
        );
        assert_eq!(
            shortcuts_problem(&[press.clone(), press], "", 60),
            Some("rec.conflict")
        );
        assert!(!valid_chord(123, 0));
        assert!(!valid_chord(115, 1));
        assert!(!valid_chord(65, 0));
        assert!(valid_chord(65, 2));
    }
}
