//! Single owner of desktop state. Workers accept bounded, sequenced requests.
//! A late reply cannot overwrite a more recent recording revision.
use crate::{input::Interaction, locale::Locale, scene::*};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};

pub(crate) mod broadcast;
mod cast;
pub(crate) mod clips;
pub(crate) mod editor;
mod events;
pub(crate) mod extra;
mod lab;
pub(crate) mod recording;
mod remote;
mod rules;
pub(crate) mod scenes;
#[cfg(test)]
mod tests;
use clips::Clips;
use extra::Tools;
use recording::Recorder;

impl std::fmt::Debug for Effect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Effect::Feedback(c, _) => f.debug_tuple("Feedback").field(c).finish(),
            Effect::SaveNotice(_) => f.write_str("SaveNotice"),
            Effect::ReplayProgress(_) => f.write_str("ReplayProgress"),
            Effect::Request { seq, data } => f
                .debug_struct("Request")
                .field("seq", seq)
                .field("action", &data["action"])
                .finish(),
            Effect::Window(op) => f.debug_tuple("Window").field(op).finish(),
            Effect::Clipboard(_) => f.write_str("Clipboard"),
            Effect::Paste => f.write_str("Paste"),
            Effect::Player(_) => f.write_str("Player"),
        }
    }
}
pub enum Effect {
    Feedback(Cue, u8),
    SaveNotice(String),
    ReplayProgress(Option<String>),
    Request { seq: u64, data: Value },
    Window(WindowOp),
    Clipboard(String),
    Paste,
    Player(PlayerAction),
}
#[derive(Debug, Clone, Copy)]
pub enum Cue {
    ReplaySaved,
    Navigate,
    Toggle,
    Tap,
}
#[derive(Debug)]
pub enum PlayerAction {
    Open(String),
    Play,
    Pause,
    Seek(f64),
    Mute(bool),
    Close,
}
#[derive(Default, Debug, Clone)]
pub struct Playback {
    pub playing: bool,
    pub muted: bool,
    pub current: f64,
    pub duration: f64,
    pub ready: bool,
    pub failed: bool,
}
pub(crate) fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
pub(crate) fn n(v: &Value) -> u64 {
    v.as_u64().unwrap_or_default()
}
pub(crate) fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
pub(crate) fn strval(v: &Value) -> String {
    match v {
        Value::String(x) => x.clone(),
        Value::Null => String::new(),
        _ => v.to_string(),
    }
}
pub(crate) fn time(ms: u64, clock: bool) -> String {
    let seconds = ms / 1000;
    let m = seconds / 60;
    let h = m / 60;
    if clock || h > 0 {
        format!("{h:02}:{:02}:{:02}", m % 60, seconds % 60)
    } else {
        format!("{m:02}:{:02}", seconds % 60)
    }
}
#[derive(Debug)]
struct Layer {
    panel: Panel,
    return_focus: String,
    scroll: f32,
}
#[derive(Debug)]
pub(super) struct Pending {
    pub action: String,
    pub op: String,
    pub request: Value,
    pub page: u64,
}
pub struct App {
    pub(crate) tr: Locale,
    pub(crate) prefs: Value,
    pub(crate) initial: Value,
    pub(crate) live: bool,
    pub(crate) first: bool,
    pub(crate) dev: bool,
    pub(crate) tab: Tab,
    layers: Vec<Layer>,
    page: u64,
    pub(crate) input: Interaction,
    pub(crate) scroll: f32,
    positions: [f32; 7],
    pub(crate) notice: Option<(String, bool, u64)>,
    pub(crate) now: u64,
    last_cue: Option<u64>,
    pub(crate) visible: bool,
    pub(crate) media: Recorder,
    pub(crate) clips: Clips,
    pub(crate) editor: editor::Edit,
    pub(crate) scenes: scenes::Scenes,
    pub(crate) tools: Tools,
    pub(crate) fields: HashMap<String, String>,
    pub(crate) search: String,
    pub(crate) seq: u64,
    waiting: HashMap<u64, Pending>,
    effects: VecDeque<Effect>,
    prefs_disk: Value,
    pub(crate) system_still: bool,
    pub(crate) system_opaque: bool,
    pub(crate) system_contrast: bool,
    pub(crate) closing: bool,
    pub(crate) dirty: bool,
}
impl App {
    pub fn new(live: bool, locale: &str) -> Self {
        Self::with_appearance(live, locale, Value::Null, false)
    }
    pub fn with_appearance(live: bool, locale: &str, prefs: Value, first: bool) -> Self {
        let mut app = Self {
            tr: Locale::new(locale),
            prefs: json!({"still":false,"opaque":false,"scale":100}),
            initial: Value::Null,
            live,
            first: false,
            dev: false,
            tab: Tab::Home,
            layers: Vec::new(),
            page: 0,
            input: Interaction::default(),
            scroll: 0.,
            positions: Default::default(),
            notice: None,
            now: 0,
            last_cue: None,
            visible: true,
            media: Recorder::default(),
            clips: Clips::default(),
            editor: editor::Edit::default(),
            scenes: Default::default(),
            tools: Tools::default(),
            fields: HashMap::new(),
            search: String::new(),
            seq: 0,
            waiting: HashMap::new(),
            effects: VecDeque::new(),
            prefs_disk: Value::Null,
            system_still: false,
            system_opaque: false,
            system_contrast: false,
            closing: false,
            dirty: true,
        };
        if prefs.is_object() {
            app.first = first && prefs["onboarded"] != true;
            app.prefs = prefs;
            app.tr.update(&app.prefs, app.first);
        }
        app.request(json!({"action":"init"}));
        app.inspect();
        app.refresh_clips();
        app
    }
    pub fn accessibility(&mut self, still: bool, opaque: bool, contrast: bool) {
        self.system_still = still;
        self.system_opaque = opaque;
        self.system_contrast = contrast;
        self.dirty = true;
    }
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }
    pub fn focus(&self) -> &str {
        &self.input.focus
    }
    pub fn tab(&self) -> Tab {
        self.tab
    }
    pub fn panel(&self) -> Option<Panel> {
        self.layers.last().map(|l| l.panel)
    }
    pub fn trigger_visible(&self) -> bool {
        self.live || self.prefs["showTrigger"] == true
    }
    pub fn motion(&self) -> bool {
        !self.system_still && self.prefs["still"] != true
    }
    pub fn opaque(&self) -> bool {
        self.system_opaque || self.prefs["opaque"] == true || self.high_contrast()
    }
    pub fn high_contrast(&self) -> bool {
        self.system_contrast || self.prefs["highContrast"] == true
    }
    pub(crate) fn save_notices(&self) -> bool {
        self.prefs["saveNotices"] != false
    }
    pub fn scale(&self) -> f32 {
        self.prefs["scale"]
            .as_f64()
            .unwrap_or(100.)
            .clamp(90., 110.) as f32
            / 100.
    }
    pub fn effect(&mut self) -> Option<Effect> {
        self.effects.pop_front()
    }
    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        self.tr.get(key)
    }
    pub(crate) fn field(&self, key: &str) -> &str {
        self.fields.get(key).map_or("", String::as_str)
    }
    fn note(&mut self, text: impl Into<String>, warn: bool) {
        self.notice = Some((text.into(), warn, self.now + if warn { 6800 } else { 3200 }));
        self.dirty = true;
    }
    fn invalid(&mut self) {
        self.note(self.t("rec.invalid").to_owned(), true)
    }
    pub(crate) fn pending(&self, action: &str, op: &str) -> bool {
        self.waiting
            .values()
            .any(|p| p.action == action && p.op == op)
    }
    fn request(&mut self, mut data: Value) {
        if self.waiting.len() >= 96 {
            self.note(self.t("rec.working").to_string(), true);
            return;
        }
        let action = s(&data["action"]).to_string();
        let request = if matches!(action.as_str(), "recording" | "clips") {
            &data["request"]
        } else {
            &data
        };
        let op = s(&request[if action == "workspaceLoad" {
            "key"
        } else {
            "op"
        }])
        .to_string();
        // The profile worker writes in FIFO order. Each write carries a new
        // snapshot, including the clear after a successful profile save.
        if self.pending(&action, &op)
            && !matches!(
                op.as_str(),
                "list"
                    | "close"
                    | "discover_games"
                    | "thumbnail"
                    | "inspect"
                    | "learn"
                    | "editor"
                    | "edit_sources"
            )
            && !matches!(
                action.as_str(),
                "preferences" | "workspaceSave" | "pause" | "vault"
            )
        {
            return;
        }
        self.seq += 1;
        let seq = self.seq;
        self.waiting.insert(
            seq,
            Pending {
                action,
                request: if op == "broadcast" || op == "remote" {
                    Value::Null
                } else {
                    request.clone()
                },
                op,
                page: self.page,
            },
        );
        data["seq"] = json!(seq);
        self.effects.push_back(Effect::Request { seq, data });
    }
    pub fn reply(&mut self, seq: u64, result: Result<Value, String>) {
        self.dirty = true;
        if seq == 0 {
            match result {
                Ok(data) => {
                    if data["compact"].is_object() {
                        self.compact_reply(data["compact"].clone());
                    }
                    if data["render"].is_object() {
                        self.accept_render(&data["render"], true);
                    }
                    if data["recording"].is_object() {
                        self.accept_media(data["recording"].clone());
                    }
                    if data["library"]["saved"] == true {
                        self.refresh_clips();
                    } else if data["library"]["saved"] == false {
                        self.index_warning(&data["library"]["path"], &data["library"]["error"]);
                    } else if let Some(error) = data["library"]["error"].as_str() {
                        self.note(error, true);
                    }
                }
                Err(error) => self.note(error, true),
            }
            return;
        }
        let Some(p) = self.waiting.remove(&seq) else {
            return;
        };
        let data = match result {
            Err(e) => {
                if p.action == "preferences" && !self.pending("preferences", "") {
                    self.apply_saved_preferences(self.prefs_disk.clone());
                }
                if p.action == "clips" && self.editor_error(&p, &e) {
                    return;
                }
                if p.op == "thumbnail" {
                    self.next_thumbnail();
                    return;
                }
                if p.op == "preview" {
                    self.media.preview_failed = true;
                    if p.page != self.page {
                        return;
                    }
                }
                if matches!(p.op.as_str(), "scenes" | "scene_preview" | "build_filter") {
                    if p.page != self.page {
                        return;
                    }
                    self.scenes.error = e.clone();
                }
                if p.op == "learn" {
                    self.input.chord = None;
                }
                if p.action == "recording" && p.op == "inspect" {
                    self.media.failure = e.clone();
                }
                if p.action == "clips" && p.op == "list" {
                    self.clips.failure = e.clone();
                }
                if matches!(p.op.as_str(), "start" | "stop") {
                    self.closing = false;
                }
                if p.action == "labDisplay" {
                    self.tools.cancel_display();
                }
                self.note(e, true);
                return;
            }
            Ok(data) => data,
        };
        match p.action.as_str() {
            "init" => {
                self.first = data["firstRun"] == true;
                self.prefs = data["prefs"].clone();
                self.prefs_disk = self.prefs.clone();
                let ru = self.tr.ru();
                self.tr.update(&self.prefs, self.first);
                self.tools.init(&data);
                self.initial = data;
                if self.trigger_visible() {
                    self.start_tools();
                }
                if ru != self.tr.ru() {
                    self.inspect();
                }
            }
            "preferences" => {
                self.prefs_disk = data.clone();
                if !self.pending("preferences", "") {
                    self.apply_saved_preferences(data);
                }
            }
            "recording" => self.media_reply(p, data),
            "clips" => self.clip_reply(p, data),
            _ => self.tool_reply(p, data),
        }
    }
    fn apply_saved_preferences(&mut self, prefs: Value) {
        let visible = self.trigger_visible();
        let ru = self.tr.ru();
        self.prefs = prefs;
        self.tr.update(&self.prefs, self.first);
        if self.tr.ru() != ru {
            self.inspect();
        }
        self.sync_trigger_visibility(visible);
    }
    fn trigger_panel(panel: Panel) -> bool {
        matches!(
            panel,
            Panel::Draft
                | Panel::Pixel
                | Panel::Profiles
                | Panel::Diagnostics
                | Panel::Vault
                | Panel::Custom(
                    "archive" | "response" | "extraChoice" | "conflict" | "profile" | "info"
                )
        )
    }
    fn sync_trigger_visibility(&mut self, before: bool) {
        if before == self.trigger_visible() {
            return;
        }
        if !before {
            self.start_tools();
            return;
        }
        if self.tab == Tab::Extra {
            self.navigate(Tab::Home);
        } else if let Some(index) = self
            .layers
            .iter()
            .position(|l| Self::trigger_panel(l.panel))
        {
            // A search result can open diagnostics above any page.
            while self.layers.len() > index {
                self.leave_panel();
            }
        }
        if self.tools.confirm["action"] != "distribution" {
            self.tools.confirm = Value::Null;
        }
        self.input.pressed.clear();
        self.tools.hide();
    }
    fn preference(&mut self, key: &str, value: Value) {
        if self.initial.is_null() {
            return;
        }
        let before = self.trigger_visible();
        if key == "showTrigger" {
            if value == false && (self.live || self.tools.dirty()) {
                self.note(
                    self.t(if self.live {
                        "clip.activeDevice"
                    } else {
                        "Есть изменения. Сохранить"
                    })
                    .to_string(),
                    true,
                );
                return;
            }
            self.prefs["startTrigger"] = json!(false);
        }
        if key == "startTrigger" && !before {
            return;
        }
        self.prefs[key] = value;
        if key == "onboarded" {
            self.first = false;
        }
        if key == "lang" {
            self.tr.update(&self.prefs, self.first);
            self.inspect();
        }
        self.sync_trigger_visibility(before);
        self.request(json!({"action":"preferences","prefs":self.prefs}));
    }
    fn leave_panel(&mut self) {
        if let Some(prev) = self.layers.pop() {
            self.page += 1;
            self.scroll = prev.scroll;
            self.input.focus = prev.return_focus;
            self.input.held = None;
            match prev.panel {
                Panel::Custom("scene.obsReport") => self.scenes.import = Value::Null,
                Panel::Custom("scene.obs") => {
                    self.fields.remove("scene.obsFile");
                }
                Panel::Custom("remote.setup") => self.clear_grants(),
                Panel::Custom("cast.review") => {
                    self.media.camera.guard = Value::Null;
                    self.media.camera.setup = None;
                }
                Panel::Custom("live.setup") => self.clear_live(),
                Panel::Player => self.close_player(),
                Panel::Editor => self.close_editor(),
                Panel::Keys => self.end_learn(),
                Panel::Rules => self.close_rules(),
                Panel::Rule => self.media.rule = Default::default(),
                Panel::Display | Panel::Pixel => self.close_display(),
                _ => {}
            }
        }
    }
    fn dismiss(&mut self) {
        while !self.layers.is_empty() {
            self.leave_panel();
        }
    }
    fn navigate(&mut self, tab: Tab) {
        if tab == Tab::Extra && !self.trigger_visible() {
            return;
        }
        self.dismiss();
        if self.tab != tab {
            self.finish_lab("switch");
            self.positions[self.tab as usize] = self.scroll;
            self.tab = tab;
            self.page += 1;
            self.scroll = self.positions[tab as usize];
            self.input.focus.clear();
            self.notice = None;
            if tab != Tab::Settings {
                self.dev = false;
            }
            match tab {
                Tab::Clips | Tab::Home => self.refresh_clips(),
                Tab::Scenes => self.load_scenes(),
                Tab::Extra | Tab::Lab => self.enter_tools(),
                _ => {}
            }
        }
        if tab == Tab::Settings && self.input.gesture.press(self.now) {
            self.dev = true;
            self.scroll = 0.;
        }
    }
    fn show(&mut self, panel: Panel) {
        if self.panel() == Some(panel) || self.layers.len() >= 8 {
            return;
        }
        if Self::trigger_panel(panel) && !self.trigger_visible() {
            return;
        }
        if self.panel() == Some(Panel::Editor) {
            self.editor.playing = None;
        }
        self.layers.push(Layer {
            panel,
            return_focus: std::mem::take(&mut self.input.focus),
            scroll: self.scroll,
        });
        self.page += 1;
        self.scroll = 0.;
        self.notice = None;
        self.input.held = None;
        match panel {
            Panel::Custom("remote.setup") => {
                self.clear_grants();
                self.fields
                    .entry("remote.port".into())
                    .or_insert_with(|| "4455".into());
            }
            Panel::Custom("cast.panel") => self.camera_sheet(),
            Panel::Custom("live.setup") => self.setup_live(),
            Panel::Custom("scene.keys") => self.load_scenes(),
            Panel::Search => {
                self.search.clear();
                self.input.focus = "query".into();
                self.input.cursor = 0;
                self.input.anchor = 0;
            }
            Panel::Sources
            | Panel::Crop
            | Panel::Quality
            | Panel::Folder
            | Panel::Sound
            | Panel::Mixer
            | Panel::Channel
            | Panel::AudioDevices
            | Panel::Headphones
            | Panel::Keys
            | Panel::Moments
            | Panel::Overlays
            | Panel::Replay => self.media_panel(panel),
            Panel::Editor
            | Panel::EditPart
            | Panel::EditOutput
            | Panel::EditSources
            | Panel::EditCaptions
            | Panel::EditCaption => self.editor_panel(panel),
            Panel::Filters
            | Panel::Library
            | Panel::Budget
            | Panel::Erase
            | Panel::Detail
            | Panel::Import
            | Panel::Player => self.clip_panel(panel),
            _ => self.tool_panel(panel),
        }
    }
    pub(crate) fn live_exit(&self) -> bool {
        self.media.sending() || self.media.uplink() || self.pending("recording", "broadcast")
    }
    pub(crate) fn can_finish(&self) -> bool {
        !self.closing
            && !self.pending("recording", "broadcast")
            && !self.pending("recording", "start")
            && !self.pending("recording", "stop")
    }
    pub fn request_close(&mut self, force: bool) {
        self.dirty = true;
        // A tray-owned frame stays alive in the background. The explicit
        // emergency STOP command still shuts down through the native host.
        if !force && self.live {
            self.effects.push_back(Effect::Window(WindowOp::Hide));
            return;
        }
        if !force && self.closing {
            return;
        }
        if !force && self.editor.running() {
            self.show(Panel::Custom("renderQuit"));
            return;
        }
        if !force && (self.media.busy() || self.live_exit() || self.pending("recording", "start")) {
            self.show(Panel::Quit);
            return;
        }
        if !force && self.tools.dirty() {
            self.show(Panel::Custom("unsaved"));
            return;
        }
        self.dismiss();
        self.effects.push_back(Effect::Window(WindowOp::Quit));
    }
    pub fn command(&mut self, cmd: Command) {
        self.dirty = true;
        if self.visible
            && self.prefs["uiSounds"] == true
            && self
                .last_cue
                .is_none_or(|last| self.now.saturating_sub(last) >= 80)
        {
            let volume = self.prefs["soundVolume"].as_u64().unwrap_or(50).min(100) as u8;
            let cue = match &cmd {
                Command::TogglePref("uiSounds") | Command::Field(_) | Command::Window(_) => None,
                Command::Page(tab) if *tab == self.tab => None,
                Command::Page(_) | Command::Back => Some(Cue::Navigate),
                Command::TogglePref(_) | Command::Write(_, _) => Some(Cue::Toggle),
                _ => Some(Cue::Tap),
            };
            if let Some(cue) = cue.filter(|_| volume > 0) {
                self.effects.push_back(Effect::Feedback(cue, volume));
                self.last_cue = Some(self.now);
            }
        }
        if cmd != Command::Page(Tab::Settings) {
            self.input.gesture.reset();
        }
        match cmd {
            Command::Page(tab) => self.navigate(tab),
            Command::Show(panel) => self.show(panel),
            Command::Back => self.leave_panel(),
            Command::Window(WindowOp::Close) => self.request_close(false),
            Command::Window(op) => self.effects.push_back(Effect::Window(op)),
            Command::TogglePref(k) => self.preference(k, json!(self.prefs[k] != true)),
            Command::Write(k, v) => self.preference(k, v),
            Command::Rec(data) => self.recording(data),
            Command::Lib(data) => self.library(data),
            Command::Main(data) => self.request(data),
            Command::Field(_) => {}
            Command::Do("dismiss", _) => self.dismiss(),
            Command::Do("notice", _) => self.notice = None,
            Command::Do("finish", _) => {
                if self.panel() == Some(Panel::Quit) && self.can_finish() {
                    self.leave_panel();
                    if self.media.active() {
                        self.recording(json!({"op":"stop"}));
                        self.closing = self.pending("recording", "stop");
                    } else if self.media.busy() {
                        self.closing = true;
                    } else {
                        self.request_close(false);
                    }
                }
            }
            Command::Do("action", v) => {
                self.leave_panel();
                self.command_from_search(n(&v) as usize);
            }
            Command::Do(k, v) if k.starts_with("rule.") => self.rule_do(k, v),
            Command::Do(k, _) if k.starts_with("cast.") => self.camera_action(k),
            Command::Do(k, _) if k.starts_with("remote.") => self.remote_do(k),
            Command::Do(k, v) if k.starts_with("live.") => self.live_do(k, v),
            Command::Do(k, v) if k.starts_with("rec.") => self.media_do(k, v),
            Command::Do(k, v) if k.starts_with("edit.") => self.edit_do(k, v),
            Command::Do(k, v) if k.starts_with("scene.") => self.scene_do(k, v),
            Command::Do(k, v) if k.starts_with("clip.") => self.clip_do(k, v),
            Command::Do(k, v) => self.tool_do(k, v),
        }
    }
    pub fn set_visible(&mut self, visible: bool) {
        let changed = self.visible != visible;
        self.visible = visible;
        if changed && visible {
            self.restore_clips();
        } else if changed {
            self.blur();
            self.media.preview = None;
            self.suspend_clips();
        }
        self.dirty = true;
    }
    pub fn blur(&mut self) {
        self.finish_lab("focus");
        self.close_display();
        self.input.gesture.reset();
        self.input.pressed.clear();
        self.input.hover.clear();
        self.input.pointer = None;
        self.input.drag_start = None;
        self.input.lens.drag = None;
        self.input.held = None;
        self.input.surrogate = None;
        self.end_learn();
        self.dirty = true;
    }
    pub fn set_time(&mut self, now: u64) {
        self.now = now;
    }
    pub fn escape_window(&self) -> bool {
        self.panel().is_none() && !self.lab_active() && !self.learning()
    }
    pub fn clipboard_error(&mut self) {
        self.note(self.t("lab.exportFailed").to_string(), true);
    }
    pub fn advance(&mut self, now: u64) {
        self.now = now;
        if self
            .notice
            .as_ref()
            .is_some_and(|(_, _, until)| *until <= now)
        {
            self.notice = None;
            self.dirty = true;
        }
        if self.visible && self.input.lens.tick(now) {
            self.dirty = true;
        }
        self.clip_tick();
        self.editor_tick();
        self.tool_tick();
    }
    pub fn next_delay(&self) -> Option<u32> {
        let lens = if self.visible && self.input.lens.active() {
            Some(8)
        } else {
            None
        };
        let notice = self
            .notice
            .as_ref()
            .map(|(_, _, t)| t.saturating_sub(self.now).clamp(1, 6800) as u32);
        [
            lens,
            notice,
            self.clip_delay(),
            self.tool_delay(),
            self.editor_delay(),
        ]
        .into_iter()
        .flatten()
        .min()
    }
    pub fn layout(&mut self, w: i32, h: i32, dpi: u32) -> Frame {
        let mut scene = crate::view::draw(self, w, h, dpi);
        self.tools.viewport = rect(0., 0., scene.w, scene.h);
        self.tools.zoom = scene.scale;
        if self.scroll > scene.max_scroll {
            self.scroll = scene.max_scroll;
            scene = crate::view::draw(self, w, h, dpi);
        }
        self.input.lens.settle(scene.lens, self.now, !self.motion());
        self.dirty = false;
        scene
    }
}
