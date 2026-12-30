//! Native editing session. The library stores projects and is the sole
//! authority for revisions. Only form fields and a single JPEG live here.
use super::*;
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct Edit {
    pub id: u64,
    pub original_item: Option<Value>,
    pub doc: Value,
    pub selected: usize,
    pub position: u64,
    pub image: Option<Arc<str>>,
    pub frame_error: bool,
    pub error: String,
    pub render: Value,
    pub draft: Value,
    pub section: u64,
    pub captions: Option<usize>,
    pub list: Value,
    pub playing: Option<(u64, u64)>,
    pub exit_after: bool,
    preview_due: Option<u64>,
    pub filter_due: Option<u64>,
    desired_offset: u64,
}
impl Edit {
    pub fn transcribing(&self) -> bool {
        self.running() && self.render["auto"] == true
    }
    pub fn caption_space(&self) -> bool {
        (rows(&self.doc["project"]["captions"]).len() as u64) < n(&self.doc["caption_limit"])
    }
    pub fn speech_available(&self) -> bool {
        self.doc["speech"][self.selected] == true
            && n(&self.part()["settings"]["freeze"]) == 0
            && self.caption_space()
    }
    pub fn running(&self) -> bool {
        matches!(s(&self.render["state"]), "running" | "canceling")
    }
    pub fn queued(&self) -> bool {
        self.render["pending"] == true
    }
    pub fn owns_output(&self) -> bool {
        self.render["owner"] == self.id && self.render["revision"] == self.doc["revision"]
    }
    pub fn parts(&self) -> &[Value] {
        rows(&self.doc["project"]["parts"])
    }
    pub fn part(&self) -> &Value {
        self.parts().get(self.selected).unwrap_or(&Value::Null)
    }
    pub fn output(&self) -> &Value {
        &self.doc["project"]["output"]
    }
    pub fn duration(&self) -> u64 {
        n(&self.doc["duration"])
    }
    pub fn start(&self, index: usize) -> u64 {
        n(&self.doc["starts"][index])
    }
    fn select_at(&mut self, ms: u64) {
        self.position = ms.min(self.duration().saturating_sub(1));
        self.selected = rows(&self.doc["starts"])
            .partition_point(|s| n(s) <= self.position)
            .saturating_sub(1);
    }
    pub fn source_time(&self) -> u64 {
        let opt = &self.part()["settings"];
        const MS: u64 = 10_000;
        let start = self.doc["start_ticks"][self.selected]
            .as_u64()
            .unwrap_or_else(|| self.start(self.selected).saturating_mul(MS));
        let rel = self.position.saturating_mul(MS).saturating_sub(start);
        let advance = if n(&opt["freeze"]) > 0 {
            0
        } else {
            rel.saturating_mul(n(&opt["speed"])) / (100 * MS)
        };
        n(&opt["start"])
            .saturating_add(advance)
            .min(n(&opt["end"]).saturating_sub(1))
    }
    pub fn split(&self) -> bool {
        let opt = &self.part()["settings"];
        n(&opt["freeze"]) == 0 && self.source_time() > n(&opt["start"]) && self.parts().len() < 128
    }
}
pub(crate) fn edit_time(ms: u64) -> String {
    format!("{}.{:03}", time(ms, false), ms % 1000)
}
impl App {
    pub(crate) fn in_editor(&self) -> bool {
        self.layers.iter().any(|l| l.panel == Panel::Editor)
    }
    pub(crate) fn changing_edit(&self) -> bool {
        self.waiting
            .values()
            .any(|r| r.op == "editor" && r.request["command"]["kind"] != "close")
    }
    fn edit_request(&mut self, command: Value) {
        self.library(json!({"op":"editor","command":command}));
    }
    fn edit_change(&mut self, change: Value) {
        if self.changing_edit() || self.editor.doc.is_null() {
            return;
        }
        self.editor.playing = None;
        self.edit_request(json!({"kind":"modify","id":self.editor.id,"revision":self.editor.doc["revision"],"change":change}));
    }
    pub(super) fn close_editor(&mut self) {
        let e = std::mem::take(&mut self.editor);
        self.editor.render = e.render;
        if e.id != 0 {
            self.edit_request(json!({"kind":"close","id":e.id}));
        }
        self.fields.retain(|name, _| !name.starts_with("cut."));
        self.next_thumbnail();
    }
    pub(super) fn editor_panel(&mut self, p: Panel) {
        let e = &mut self.editor;
        if p != Panel::Editor {
            e.playing = None;
        }
        match p {
            Panel::Editor => self.edit_request(json!({"kind":"open","id":self.editor.id})),
            Panel::EditPart => {
                e.draft = e.part()["settings"].clone();
                e.section = 0;
                for key in [
                    "start", "end", "speed", "freeze", "zoom", "x", "y", "title", "blend",
                ] {
                    self.fields
                        .insert(format!("cut.{key}"), strval(&e.draft[key]));
                }
                for (i, g) in rows(&e.draft["gain"]).iter().enumerate() {
                    self.fields.insert(format!("cut.audio{i}"), strval(g));
                }
            }
            Panel::EditOutput => e.draft = e.output().clone(),
            Panel::EditSources => {
                self.fields.remove("cut.query");
                e.list = Value::Null;
                e.desired_offset = 0;
                self.edit_sources(0);
            }
            Panel::EditCaption => {
                let at = e.position;
                let end = e.duration();
                let mut start = at;
                let mut until = (at + 2500).min(end);
                let mut text = String::new();
                let list = rows(&e.doc["project"]["captions"]);
                if let Some(line) = e.captions.and_then(|i| list.get(i)) {
                    start = n(&line["start"]);
                    until = n(&line["end"]);
                    text = s(&line["text"]).to_owned();
                } else {
                    for c in list {
                        if n(&c["end"]) <= start {
                            continue;
                        }
                        if n(&c["start"]) > start {
                            until = until.min(n(&c["start"]));
                            break;
                        }
                        start = n(&c["end"]);
                        until = (start + 2500).min(end);
                    }
                }
                for (k, v) in [("in", start.to_string()), ("out", until.to_string())] {
                    self.fields.insert(format!("cut.{k}"), v);
                }
                for i in 0..3 {
                    self.fields.insert(
                        format!("cut.line{i}"),
                        text.lines().nth(i).unwrap_or_default().into(),
                    );
                }
            }
            _ => {}
        }
    }
    pub(super) fn filter_sources(&mut self) {
        self.editor.desired_offset = 0;
        self.editor.filter_due = Some(self.now + 160);
        self.scroll = 0.;
    }
    fn edit_sources(&mut self, offset: u64) {
        self.editor.desired_offset = offset;
        self.editor.filter_due = None;
        self.library(json!({"op":"edit_sources","query":{"offset":offset,"text":self.field("cut.query").trim()}}));
    }
    pub(super) fn editor_delay(&self) -> Option<u32> {
        if !self.visible {
            return None;
        }
        let due = match self.panel() {
            Some(Panel::Editor) if !self.pending("clips", "edit_preview") => {
                self.editor.preview_due
            }
            Some(Panel::EditSources) => self.editor.filter_due,
            _ => None,
        };
        due.map(|at| at.saturating_sub(self.now).clamp(1, 1000) as u32)
    }
    pub(super) fn editor_tick(&mut self) {
        if !self.visible {
            return;
        }
        if self.panel() == Some(Panel::EditSources)
            && self.editor.filter_due.is_some_and(|t| t <= self.now)
        {
            self.edit_sources(0);
            return;
        }
        if self.panel() != Some(Panel::Editor) || self.pending("clips", "edit_preview") {
            return;
        }
        let e = &mut self.editor;
        if e.preview_due.is_some_and(|t| t <= self.now) && e.doc.is_object() {
            if let Some((clock, start)) = e.playing {
                let target = start + self.now.saturating_sub(clock);
                if target >= e.duration() {
                    e.playing = None;
                }
                e.select_at(target);
                self.dirty = true;
            }
            e.preview_due = None;
            let request =
                json!({"op":"edit_preview","id":e.id,"revision":e.doc["revision"],"at":e.position});
            self.library(request);
        }
    }
    fn wanted_frame(&self, r: &Value) -> bool {
        let e = &self.editor;
        self.in_editor()
            && r["id"] == e.id
            && r["revision"] == e.doc["revision"]
            && r["at"] == e.position
    }
    pub(super) fn editor_error(&mut self, p: &Pending, err: &str) -> bool {
        match p.op.as_str() {
            "edit_preview" => {
                if self.wanted_frame(&p.request) {
                    if err == "Preview busy" {
                        self.editor.preview_due = Some(self.now + 100);
                    } else {
                        self.editor.playing = None;
                        self.editor.frame_error = true;
                        self.editor.image = None;
                        self.note(err, true);
                    }
                }
                true
            }
            "edit_sources" => self.panel() != Some(Panel::EditSources),
            "editor" => {
                if p.request["command"]["kind"] == "cancel" {
                    self.editor.exit_after = false;
                }
                if p.request["command"]["kind"] == "open"
                    && self.editor.id == p.request["command"]["id"]
                    && self.in_editor()
                {
                    self.editor.error = err.to_owned();
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}

impl App {
    pub(super) fn index_warning(&mut self, path: &Value, error: &Value) {
        let mut text = self.t("clip.indexFailed").to_string();
        for detail in [s(path), s(error)].into_iter().filter(|v| !v.is_empty()) {
            text.push_str(" · ");
            text.push_str(detail);
        }
        self.note(text, true);
    }
    pub(super) fn accept_render(&mut self, out: &Value, notify: bool) {
        if !out.is_object() {
            return;
        }
        let prev = &self.editor.render;
        if prev == out {
            return;
        }
        if prev["token"] == out["token"] && prev.is_object() && !self.editor.running() {
            return;
        }
        self.editor.render = out.clone();
        if self.editor.running() {
            return;
        }
        if self.panel() == Some(Panel::Custom("renderQuit")) {
            self.leave_panel();
        }
        if self.editor.exit_after {
            self.editor.exit_after = false;
            self.request_close(false);
            return;
        }
        if notify {
            if out["state"] == "transcribed" && self.in_editor() && self.editor.owns_output() {
                let key = s(&out["notice"]);
                if key == "edit.autoDone" {
                    self.edit_request(json!({"kind":"open","id":self.editor.id}));
                }
                self.note(
                    self.t(key).to_owned(),
                    !matches!(key, "edit.autoDone" | "edit.autoCanceled"),
                );
                return;
            }
            match s(&out["state"]) {
                "saved" if out["index_error"].is_string() => {
                    self.index_warning(&out["path"], &out["index_error"]);
                }
                "saved" => self.note(self.t("edit.saved").to_string(), false),
                "canceled" => self.note(self.t("edit.canceled").to_string(), false),
                "error" => self.note(s(&out["message"]), true),
                _ => {}
            }
        }
    }
    pub(super) fn edit_reply(&mut self, p: Pending, mut data: Value) {
        if p.op == "edit_preview" {
            if self.wanted_frame(&data) && self.wanted_frame(&p.request) {
                let e = &mut self.editor;
                e.image = data["image"].as_str().map(Arc::from);
                e.frame_error = e.image.is_none();
                if e.playing.is_some() {
                    e.preview_due = Some(self.now + 30);
                }
            }
            return;
        }
        if p.op == "edit_sources" {
            if self.panel() == Some(Panel::EditSources)
                && p.request["query"]["text"] == self.field("cut.query").trim()
                && p.request["query"]["offset"] == self.editor.desired_offset
            {
                self.editor.list = data;
            }
            return;
        }
        let retry = p.request["command"]["kind"] == "retry";
        self.accept_render(&data["render"], retry);
        if retry && data["render"]["id"].is_number() {
            self.refresh_clips();
        }
        if !self.in_editor() || data["id"] != self.editor.id || !data["project"].is_object() {
            return;
        }
        let cmd = &p.request["command"];
        let change = &cmd["change"];
        let kind = s(&change["kind"]);
        if n(&data["revision"]) < n(&self.editor.doc["revision"]) {
            return;
        }
        if p.page == self.page
            && cmd["kind"] == "modify"
            && matches!(
                self.panel(),
                Some(Panel::EditPart | Panel::EditCaption | Panel::EditOutput | Panel::EditSources)
            )
        {
            self.leave_panel();
        }
        let e = &mut self.editor;
        data["render"].take();
        e.doc = data;
        e.error.clear();
        let target = match kind {
            "add" => Some(e.parts().len().saturating_sub(1)),
            "move" => Some(n(&change["to"]) as usize),
            "split" | "duplicate" => Some(n(&change["index"]) as usize + 1),
            "remove" | "set" => Some(e.selected.min(e.parts().len().saturating_sub(1))),
            _ => None,
        };
        let pos = if kind == "subtitle" {
            n(&change["caption"]["start"])
        } else if let Some(i) = target {
            e.start(i)
        } else {
            e.position
        };
        e.select_at(pos);
        e.frame_error = false;
        e.preview_due = Some(self.now);
        if e.doc["recovered"] == true {
            self.note(self.t("edit.recovered").to_string(), true);
        }
        self.editor_tick();
    }
    pub(super) fn seek_edit(&mut self, ms: u64, debounce: bool) {
        let e = &mut self.editor;
        e.select_at(ms);
        e.playing = None;
        e.preview_due = Some(self.now + if debounce { 45 } else { 0 });
        self.dirty = true;
        self.editor_tick();
    }
    fn begin_editor(&mut self, id: u64) {
        if id == 0 || self.in_editor() {
            return;
        }
        if self.panel() == Some(Panel::Player) {
            self.leave_panel();
        }
        self.editor.id = id;
        self.show(Panel::Editor);
    }
    fn save_part(&mut self) {
        let mut settings = self.editor.draft.clone();
        for key in ["start", "end", "speed", "freeze", "zoom", "x", "y", "blend"] {
            let Ok(value) = self.field(&format!("cut.{key}")).parse::<i64>() else {
                self.invalid();
                return;
            };
            settings[key] = json!(value);
        }
        if n(&settings["end"]) <= n(&settings["start"])
            || n(&settings["end"]) > n(&self.editor.part()["source"]["duration"])
        {
            self.note(self.t("edit.badTrim").to_string(), true);
            return;
        }
        let freeze = n(&settings["freeze"]);
        if !(25..=400).contains(&n(&settings["speed"]))
            || !(100..=400).contains(&n(&settings["zoom"]))
            || (freeze > 0 && !(40..=60_000).contains(&freeze))
            || !(1..=5000).contains(&n(&settings["blend"]))
            || ["x", "y"].iter().any(|k| {
                !settings[*k]
                    .as_i64()
                    .is_some_and(|x| (-100..=100).contains(&x))
            })
        {
            self.invalid();
            return;
        }
        settings["title"] = json!(self.field("cut.title").trim());
        for i in 0..6 {
            let Some(level) = self
                .field(&format!("cut.audio{i}"))
                .parse::<u64>()
                .ok()
                .filter(|&x| x <= 200)
            else {
                self.invalid();
                return;
            };
            settings["gain"][i] = json!(level);
        }
        self.edit_change(json!({"kind":"set","index":self.editor.selected,"settings":settings}));
    }
    fn save_caption(&mut self) {
        let t = (0..3)
            .map(|i| self.field(&format!("cut.line{i}")).trim())
            .collect::<Vec<_>>()
            .join("\n");
        let text = t.trim();
        let parse = |key| self.field(key).parse::<u64>().ok();
        let (Some(start), Some(end)) = (parse("cut.in"), parse("cut.out")) else {
            self.invalid();
            return;
        };
        let index = self.editor.captions;
        let overlaps = rows(&self.editor.doc["project"]["captions"])
            .iter()
            .enumerate()
            .any(|(i, c)| Some(i) != index && n(&c["start"]) < end && n(&c["end"]) > start);
        if start >= end
            || end > self.editor.duration()
            || text.is_empty()
            || text.chars().count() > 240
            || overlaps
        {
            self.note(self.t("edit.badCaption").to_string(), true);
            return;
        }
        self.edit_change(json!({"kind":"subtitle","index":index,"caption":{"start":start,"end":end,"text":text}}));
    }
    pub(super) fn edit_do(&mut self, k: &str, v: Value) {
        let i = self.editor.selected;
        match k {
            "edit.open" => self.begin_editor(n(&v)),
            "edit.reload" => {
                self.editor.error.clear();
                self.editor_panel(Panel::Editor);
            }
            "edit.retry" => self.seek_edit(self.editor.position, false),
            "edit.seek" => self.seek_edit(n(&v), false),
            "edit.transport" => {
                let e = &mut self.editor;
                if e.playing.take().is_none() {
                    if e.position >= e.duration().saturating_sub(1) {
                        e.select_at(0);
                    }
                    e.playing = Some((self.now, e.position));
                    e.preview_due = Some(self.now);
                    self.editor_tick();
                }
            }
            "edit.step" => {
                let fps = n(&self.editor.output()["fps"]).clamp(1, 60);
                let frame = self.editor.position * fps / 1000;
                let next = if v == true {
                    frame + 1
                } else {
                    frame.saturating_sub(1)
                };
                self.seek_edit((next * 1000).div_ceil(fps), false);
            }
            "edit.part" => {
                if self.panel() == Some(Panel::Custom("segments")) {
                    self.leave_panel();
                }
                self.seek_edit(self.editor.start(n(&v) as usize), false);
            }
            "edit.split" if self.editor.split() => {
                self.edit_change(json!({"kind":"split","index":i,"at":self.editor.source_time()}))
            }
            "edit.move" => self.edit_change(json!({"kind":"move","index":i,"to":v})),
            "edit.undo" | "edit.redo" => self.edit_change(json!({"kind":&k[5..]})),
            "edit.duplicate" | "edit.remove" => self.edit_change(json!({"kind":&k[5..],"index":i})),
            "edit.section" => {
                self.editor.section = n(&v);
                self.scroll = 0.;
            }
            "edit.set" => {
                self.editor.draft[s(&v[0])] = v[1].clone();
            }
            "edit.fill" => {
                let t = self.editor.source_time();
                self.fields.insert(
                    format!("cut.{}", s(&v)),
                    (t + u64::from(v == "end")).to_string(),
                );
            }
            "edit.savePart" => self.save_part(),
            "edit.saveOutput" => {
                self.edit_change(json!({"kind":"output","output":self.editor.draft}))
            }
            "edit.autoStart"
                if self.panel() == Some(Panel::EditCaptions)
                    && !self.editor.running()
                    && !self.editor.queued()
                    && !self.changing_edit()
                    && self.editor.speech_available()
                    && v.as_u64().is_some_and(|track| {
                        track < n(&self.editor.part()["source"]["tracks"])
                    }) =>
            {
                self.edit_request(json!({"kind":"transcribe","id":self.editor.id,
                    "revision":self.editor.doc["revision"],"index":i,"track":v}));
            }
            "edit.subtitle" if !self.editor.transcribing() => {
                self.editor.captions = v.as_u64().map(|n| n as usize);
                self.show(Panel::EditCaption);
            }
            "edit.saveCaption" => self.save_caption(),
            "edit.delCaption" => {
                self.edit_change(json!({"kind":"delete_subtitle","index":self.editor.captions}))
            }
            "edit.page" => {
                self.scroll = 0.;
                self.edit_sources(n(&v));
            }
            "edit.add" => self.edit_change(json!({"kind":"add","id":v})),
            "edit.render"
                if !self.editor.running() && !self.editor.queued() && !self.changing_edit() =>
            {
                self.editor.playing = None;
                self.edit_request(json!({"kind":"export","id":self.editor.id,"revision":self.editor.doc["revision"]}));
            }
            "edit.resume" | "edit.cancel" if self.editor.queued() && !self.changing_edit() => {
                let kind = if k == "edit.resume" {
                    "retry"
                } else {
                    "cancel"
                };
                self.edit_request(json!({"kind":kind,"token":self.editor.render["token"]}));
            }
            "edit.cancel" | "edit.cancelQuit" if self.editor.running() && !self.changing_edit() => {
                self.editor.exit_after = k == "edit.cancelQuit";
                let command = if self.editor.transcribing() {
                    "cancel_transcription"
                } else {
                    "cancel"
                };
                self.edit_request(json!({"kind":command,"token":self.editor.render["token"]}));
            }
            "edit.playOutput" if self.editor.render["id"].is_number() => {
                self.editor.original_item = Some(self.clips.item.take());
                self.clips.item =
                    json!({"id":self.editor.render["id"],"title":self.t("edit.saved")});
                self.editor.playing = None;
                self.show(Panel::Player);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_uses_media_ticks_and_speech_eligibility_from_the_document() {
        let mut edit = Edit {
            doc: json!({"start_ticks":[0,5_005_000],"starts":[0,501],"speech":[false,true],
                "caption_limit":1,"duration":1001,"project":{"parts":[{},{
                    "settings":{"start":100,"end":1101,"speed":200,"freeze":0}
                }],"captions":[]}}),
            ..Default::default()
        };
        assert!(!edit.speech_available());
        edit.select_at(501);
        assert_eq!(edit.source_time(), 101);
        assert!(edit.speech_available());
        edit.doc["project"]["captions"] = json!([{}]);
        assert!(!edit.speech_available());
    }

    #[test]
    fn editor_preserves_copyable_path_and_retries_the_queued_version() {
        let mut a = App::new(false, "en");
        let path = r"D:\Videos\Silune Edit 01.mp4";
        a.reply(
            0,
            Ok(json!({
                "render":{"token":88,"state":"saved","owner":1,"revision":7,
                    "index_error":"Folder limit","path":path,"pending":true},
                "library":{"saved":false,"path":path,"error":"Folder limit"}
            })),
        );
        let (text, warn, _) = a.notice.as_ref().unwrap();
        assert!(*warn && text.contains(path) && text.contains("Folder limit"));
        a.command(choose("edit.open", 2));
        a.reply(a.seq, Err("offline".into()));
        let frame = a.layout(888, 576, 96);
        a.activate(frame.find("cut.copyPath").unwrap());
        assert!(a
            .effects
            .iter()
            .any(|e| matches!(e, Effect::Clipboard(p) if p == path)));
        a.activate(frame.find("cut.resume").unwrap());
        assert_eq!(
            a.waiting[&a.seq].request["command"],
            json!({"kind":"retry","token":88})
        );
        a.reply(
            a.seq,
            Ok(json!({"render":{"token":89,"state":"error","pending":true}})),
        );
        let frame = a.layout(888, 576, 96);
        a.activate(frame.find("cut.cancel").unwrap());
        assert_eq!(
            a.waiting[&a.seq].request["command"],
            json!({"kind":"cancel","token":89})
        );
    }
}
