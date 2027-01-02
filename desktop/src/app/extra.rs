//! Optional local input tools and inline Silune Lab. Entering developer
//! settings never opens a device. Only explicit controls can request a probe.
use super::lab::Run;
use super::*;

#[derive(Default)]
pub(crate) struct Tools {
    pub base: Value,
    pub values: Value,
    pub state: Value,
    pub monitors: Value,
    pub profile: String,
    pub conflict: Value,
    pub resolutions: Value,
    pub draft: Value,
    pub profiles: Value,
    pub preset: String,
    pub preview: Value,
    pub labels: Value,
    pub vault: Value,
    pub doctor: Value,
    pub firmware_review: bool,
    pub firmware_verified: Option<bool>,
    pub sessions: Value,
    pub performance: Value,
    pub info: Value,
    pub confirm: Value,
    pub editor: String,
    pub section: usize,
    pub display: bool,
    pub display_index: usize,
    pub pattern: usize,
    pub map_zone: bool,
    pub report: Value,
    pub compare: Value,
    pub include_setup: bool,
    pub exported: String,
    pub history: Value,
    pub lab: Option<Run>,
    pub duration: u64,
    pub lab_slot: u64,
    pub viewport: Rect,
    pub zoom: f32,
    pub lab_page: usize,
    pub devices: Value,
    pub performance_at: u64,
    pub distribution: Value,
    pub next_update: u64,
    draft_at: Option<u64>,
    poll: u64,
    last_draw: u64,
}
impl Tools {
    pub fn init(&mut self, v: &Value) {
        self.base = v["values"].clone();
        self.values = self.base.clone();
        self.state = v["state"].clone();
        self.profile = s(&v["profileName"]).into();
        self.monitors = v["monitors"].clone();
        self.duration = 15000;
        self.lab_slot = 1;
    }
    pub fn dirty(&self) -> bool {
        self.base != self.values
    }
    pub fn hide(&mut self) {
        self.draft_at = None;
        self.lab = None;
        self.display = false;
        self.lab_page = 0;
        self.devices = Value::Null;
        self.firmware_review = false;
        self.firmware_verified = None;
    }
    pub fn cancel_display(&mut self) {
        self.display = false;
        self.map_zone = false;
    }
    pub fn edits(&self) -> Value {
        let mut edits = json!({});
        if let Some(fields) = self.base.as_object() {
            for (k, v) in fields {
                if &self.values[k] != v {
                    edits[k] = self.values[k].clone();
                }
            }
        }
        edits
    }
    fn draft(&self) -> Value {
        if !self.dirty() {
            return Value::Null;
        }
        let mut base = json!({});
        let edits = self.edits();
        if let Some(fields) = edits.as_object() {
            for k in fields.keys() {
                base[k] = self.base[k].clone();
            }
        }
        json!({"base":base,"edits":edits})
    }
    fn changed(&mut self, now: u64) {
        self.draft_at = Some(now + 450);
    }
}
impl App {
    pub(super) fn start_tools(&mut self) {
        if self.initial["controllerUnavailable"] == true {
            return;
        }
        self.request(json!({"action":"workspaceLoad","key":"draft"}));
    }
    pub(super) fn enter_tools(&mut self) {
        if self.tab == Tab::Lab && self.tools.history.is_null() {
            self.request(json!({"action":"labLoad"}));
        }
        if self.trigger_visible() && self.tab == Tab::Extra {
            self.request(json!({"action":"state"}));
            self.request(json!({"action":"monitors"}));
        }
    }
    pub(super) fn tool_panel(&mut self, p: Panel) {
        match p {
            Panel::Profiles => {
                self.request(json!({"action":"profiles"}));
                self.request(json!({"action":"workspaceLoad","key":"library"}));
            }
            Panel::Vault => self.request(json!({"action":"vault","operation":"list"})),
            Panel::Diagnostics => {
                self.tools.firmware_review = false;
                self.tools.firmware_verified = None;
                self.request(json!({"action":"doctor"}));
                self.request(json!({"action":"sessions"}));
                self.request(json!({"action":"performanceSample"}));
            }
            Panel::Display => self.request(json!({"action":"monitors"})),
            Panel::Custom("report") => {
                self.tools.compare = Value::Null;
                self.tools.include_setup = false;
                self.tools.exported.clear();
                self.fields
                    .entry("lab.directory".into())
                    .or_insert_with(|| s(&self.media.state["folder"]).into());
            }
            Panel::Custom("tour") => self.tools.section = 0,
            _ => {}
        }
    }
    fn save_draft(&mut self) {
        self.tools.draft_at = None;
        self.request(json!({"action":"workspaceSave","key":"draft","record":self.tools.draft()}));
    }
    pub(super) fn update_extra(&mut self, key: &str, v: Value) {
        if !self.trigger_visible() || self.tools.base.get(key).is_none() {
            return;
        }
        self.tools.values[key] = v;
        self.tools.changed(self.now);
    }
    fn apply_edits(&mut self, data: &Value) {
        if let Some(edits) = data.as_object() {
            for (k, v) in edits {
                self.update_extra(k, v.clone())
            }
        }
    }
    fn save_profile(&mut self) {
        let mut resolutions = vec![];
        for conflict in rows(&self.tools.conflict) {
            let key = s(&conflict["key"]);
            let Some(choice) = self.tools.resolutions[key].as_bool() else {
                self.invalid();
                return;
            };
            resolutions.push(json!({"key":key,"disk":conflict["disk"],"use_draft":choice}));
        }
        self.request(json!({"action":"save","original":self.tools.base,"edits":self.tools.edits(),"connection":self.tools.state["connection"],"resolutions":resolutions}));
    }
    fn save_lab(&mut self, mut items: Vec<Value>) {
        if !self.tools.history.is_array() {
            self.request(json!({"action":"labLoad"}));
            return;
        }
        items.truncate(12);
        self.request(json!({"action":"labSave","reports":items,"expected":self.tools.history}));
    }
    pub(super) fn finish_lab(&mut self, reason: &str) {
        if let Some(run) = self.tools.lab.take() {
            self.tools.report = run.finish(self.now, reason);
            self.dirty = true;
        }
    }
    pub fn display_closed(&mut self) {
        self.tools.cancel_display();
        self.dirty = true;
    }
    pub fn lab_active(&self) -> bool {
        self.tools.lab.is_some()
    }
    pub fn display_active(&self) -> bool {
        self.tools.display
    }
    pub(super) fn close_display(&mut self) {
        if self.tools.display || self.pending("labDisplay", "") {
            self.tools.cancel_display();
            self.request(json!({"action":"labRestore"}));
        }
    }
    pub(super) fn position_on_display(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if self.tools.display && !self.tools.map_zone {
            self.tools.pattern = (self.tools.pattern + 1) % 12;
            self.dirty = true;
            return;
        }
        if self.tools.display && self.tools.map_zone {
            let m = &self.tools.monitors[self.tools.display_index];
            let (a, b) = (n(&m["width"]) as f32, n(&m["height"]) as f32);
            if a > 0. && b > 0. && w > 0. && h > 0. {
                let dx = ((x / w - 0.5) * a).round() as i32;
                let dy = ((y / h - 0.5) * b).round() as i32;
                self.update_extra("monitor", json!(self.tools.display_index + 1));
                self.update_extra("zone_offset_x", json!(dx));
                self.update_extra("zone_offset_y", json!(dy));
            }
        }
        self.leave_panel();
    }
    pub(super) fn tool_do(&mut self, k: &str, v: Value) {
        match k{
    "tour.next"=>{if self.tools.section<2{self.tools.section+=1;}else{self.tool_do("tour.skip",Value::Null);}}
    "tour.skip"=>{self.first=false;self.preference("onboarded",json!(true));self.leave_panel();}
    "appearance.apply"=>{
       let a=self.number("transparency");let b=self.number("volume");let c=self.number("replayVolume");
       if ![&a,&b,&c].iter().all(|v|v.as_u64().is_some_and(|x|x<=100)){self.invalid();return}
       self.prefs["replayVolume"]=c;self.prefs["soundVolume"]=b;self.preference("transparency",a);self.leave_panel();
    }
    "appearance.open"=>{
      for (id,key,default) in [("transparency","transparency",70),("volume","soundVolume",50),("replayVolume","replayVolume",recording::DEFAULT_SAVE_VOLUME)]{
        self.fields.insert(id.into(),self.prefs[key].as_u64().unwrap_or(default).to_string());
      }
      self.show(Panel::Custom("appearance"));
    }
    "setLanguage"=>{self.preference("lang",v);self.leave_panel();}
    "setScale"=>{self.preference("scale",v);self.leave_panel();}
    "confirm"=>{self.tools.confirm=v;self.show(Panel::Confirm);}
    "yes"=>{self.leave_panel();let data=self.tools.confirm.take();self.request(data);}
    "discard"=>{self.tools.values=self.tools.base.clone();self.save_draft();self.request_close(false);}
    "copy"=>self.effects.push_back(Effect::Clipboard(strval(&v))),
    "showInfo"=>{self.tools.info=v;self.show(Panel::Custom("info"));}
    "response"=>{self.tools.info=v;self.show(Panel::Custom("response"));}
    "lab.page"=>{self.finish_lab("switch");self.tools.lab_page=n(&v) as usize;self.scroll=0.;}
    "lab.duration"=>self.tools.duration=n(&v),
    "lab.slot"=>self.tools.lab_slot=n(&v),
    "lab.start"=>{
      let t=&mut self.tools;
      let monitor=&t.monitors[t.display_index];
      let r=t.viewport;
      let conditions=json!({"slot":t.lab_slot,"target":t.duration,"screen":[n(&monitor["width"]).max(1),n(&monitor["height"]).max(1)],
        "viewport":[r.w.max(1.) as u32,r.h.max(1.) as u32],"scale":(100.*t.zoom).round().max(1.) as u32,"zoom":self.prefs["scale"].as_u64().unwrap_or(100),"full":false});
      t.lab=Some(Run::start(self.now,t.duration,conditions));
    }
    "lab.stop"=>self.finish_lab("stopped"),
    "lab.setup"=>self.tools.include_setup = !self.tools.include_setup,
    "lab.compare"=>{self.tools.compare=v;self.leave_panel();}
    "lab.export" if !self.pending("labExport","")=>{
        let mut reports=vec![&self.tools.report];
        if self.tools.compare.is_object(){reports.push(&self.tools.compare);}
        let data=json!({"action":"labExport","reports":reports,"format":v,"includeSetup":self.tools.include_setup,
          "lang":self.tr.code,"directory":self.field("lab.directory").trim()});
        self.tools.exported.clear();
        self.request(data);
    }
    "lab.save"=>{
       let mut items=rows(&self.tools.history).to_vec();let report=self.tools.report.clone();
       items.retain(|i|i["created"]!=report["created"]);items.insert(0,report);self.save_lab(items);
    }
    "lab.select"=>{self.tools.report=v;self.show(Panel::Custom("report"));}
    "lab.delete"=>{self.show(Panel::Custom("removeReport"));}
    "lab.erase"=>{
       let mut items=rows(&self.tools.history).to_vec();
       items.retain(|i|i["created"]!=self.tools.report["created"]);self.save_lab(items);self.dismiss();
    }
    "lab.screen"|"zone" if k == "lab.screen" || self.trigger_visible()=>{
       self.tools.map_zone=k=="zone";
       self.tools.display_index=n(&self.tools.values["monitor"]).max(1) as usize-1;
       if self.tools.display_index>=rows(&self.tools.monitors).len(){self.tools.display_index=0;}
       self.show(Panel::Display);
    }
    "lab.monitor"=>self.tools.display_index=n(&v) as usize,
    "lab.pattern"=>self.tools.pattern=n(&v) as usize,
    "lab.open"=>{
       let monitor=&self.tools.monitors[self.tools.display_index];
       self.request(json!({"action":"labDisplay","index":monitor["index"],"width":monitor["width"],"height":monitor["height"]}));
    }
    "lab.pixel" if self.trigger_visible()=>{
        self.finish_lab("switch");
        self.tools.lab_page=3;
        self.scroll=0.;
    }
    _ if !self.trigger_visible()=>{}
    "firmware.review" if self.panel()==Some(Panel::Diagnostics) => {
        self.tools.firmware_review = !self.tools.firmware_review;
        self.tools.firmware_verified = None;
    }
    "firmware.check" if self.panel()==Some(Panel::Diagnostics) && self.tools.firmware_review => {
        // Inspect package metadata only. This never starts a device session or a writer.
        self.request(json!({"action":"firmwareInfo"}));
    }
    "chooseExtra"=>{self.tools.editor=s(&v).into();self.show(Panel::Custom("extraChoice"));}
    "extra"=>{self.update_extra(s(&v[0]),v[1].clone());if self.panel()==Some(Panel::Custom("extraChoice")){self.leave_panel();}}
    "reset"=>{self.tools.values=self.tools.base.clone();self.tools.conflict=Value::Null;self.save_draft();}
    "apply"=>self.save_profile(),
    "conflict"=>{self.tools.resolutions[s(&v[0])]=v[1].clone();}
    "restoreDraft"=>{
      let d=self.tools.draft.clone();self.leave_panel();self.navigate(Tab::Extra);
      if let Some(values)=d["base"].as_object(){for (k,x) in values{if self.tools.base.get(k).is_some(){self.tools.base[k]=x.clone();}}}
      self.apply_edits(&d["edits"]);
    }
    "removeDraft"=>{self.tools.draft=Value::Null;self.leave_panel();self.save_draft();}
    "presetSelect"=>{self.tools.preset=s(&v).to_owned();self.request(json!({"action":"presetRead","name":v}));}
    "presetEdit"=>{
      let name=self.field("preset.name").trim();
      self.request(json!({"action":v,"name":if v=="presetSave"{name}else{&self.tools.preset},"newName":name}));
    }
    "pasteEdits"=>{let data=self.tools.preview["edits"].clone();self.dismiss();self.navigate(Tab::Extra);self.apply_edits(&data);}
    "profileImport"=>self.request(json!({"action":"presetImport","content":self.field("portable"),"name":self.field("preset.name")})),
    "vaultPreview"=>self.request(json!({"action":"vault","operation":"preview","content":self.field("portable")})),
    "sessionCompare"=>{self.request(json!({"action":"sessionCompare","id":v[0],"other":v[1]}));}
    _=>{}
   }
    }
    pub(super) fn tool_reply(&mut self, p: Pending, data: Value) {
        match p.action.as_str() {
            "workspaceLoad" if self.trigger_visible() && p.request["key"] == "draft" => {
                // A shutdown may fall between committing a profile and clearing
                // its draft. Do not prompt to restore already committed values.
                let unapplied = data["edits"].as_object().is_some_and(|edits| {
                    edits
                        .iter()
                        .any(|(key, value)| self.tools.base.get(key) != Some(value))
                });
                if unapplied && !self.tools.dirty() {
                    self.tools.draft = data;
                    self.show(Panel::Draft);
                }
            }
            "workspaceLoad" if p.request["key"] == "library" => self.tools.labels = data,
            "save" | "reload" => {
                if data["conflicts"].is_array() {
                    self.tools.conflict = data["conflicts"].clone();
                    self.tools.resolutions = json!({});
                    self.show(Panel::Custom("conflict"));
                } else if data["values"].is_object() {
                    let changed = self.tools.values.clone();
                    self.tools.base = data["values"].clone();
                    self.tools.values = self.tools.base.clone();
                    if p.action == "save" {
                        // Preserve keystrokes made while the worker was saving.
                        if let Some(map) = changed.as_object() {
                            for (key, value) in map {
                                let was = p.request["edits"]
                                    .get(key)
                                    .unwrap_or(&p.request["original"][key]);
                                if value != was {
                                    self.tools.values[key] = value.clone();
                                }
                            }
                        }
                    }
                    self.tools.profile = s(&data["profileName"]).into();
                    self.tools.conflict = Value::Null;
                    self.save_draft();
                    if self.panel() == Some(Panel::Custom("conflict")) {
                        self.leave_panel();
                    }
                    if let Some(e) = data["applied"]["error"].as_str() {
                        self.note(e, true);
                    } else {
                        self.note(self.t("rec.ready").to_string(), false);
                    }
                }
            }
            "probe" if self.trigger_visible() && !self.live => {
                // A probe returns an observation and a nested offline snapshot.
                // Preserve unrelated state supplied by the initial editor snapshot.
                if let (Some(state), Some(snapshot)) =
                    (self.tools.state.as_object_mut(), data["state"].as_object())
                {
                    state.extend(snapshot.clone());
                } else if data["state"].is_object() {
                    self.tools.state = data["state"].clone();
                }
            }
            "firmwareInfo"
                if self.trigger_visible()
                    && self.panel() == Some(Panel::Diagnostics)
                    && p.page == self.page
                    && self.tools.firmware_review =>
            {
                self.tools.firmware_verified = Some(data["verified"] == true);
            }
            "state" if self.trigger_visible() => {
                self.tools.state = data;
                self.tools.poll = self.now + 500;
            }
            "pause" | "trigger" | "resumeSession" | "pixelStart" | "pixelCancel" | "reconnect"
            | "sound" => self.request(json!({"action":"state"})),
            "autostart" => self.initial["autostart"] = data["enabled"].clone(),
            "labLoad" => {
                if self.tools.report.is_null() {
                    self.tools.report = data[0].clone();
                }
                self.tools.history = data;
            }
            "labSave" => {
                self.tools.history = p.request["reports"].clone();
                self.note(self.t("lab.saved").to_string(), false);
            }
            "labExport" => {
                self.tools.exported = s(&data["path"]).into();
                self.note(self.t("lab.saved").to_string(), false);
            }
            "labDisplay" => {
                if p.page == self.page {
                    self.tools.display = data["active"] == true;
                } else {
                    self.request(json!({"action":"labRestore"}));
                }
            }
            "labRestore" => self.tools.cancel_display(),
            "monitors" | "devices" => {
                self.tools.monitors = data["monitors"].clone();
                if data["mice"].is_array() {
                    self.tools.devices = data["mice"].clone();
                }
            }
            "profiles" | "presetSave" | "presetRename" | "presetDuplicate" | "presetDelete"
            | "presetImport" => {
                self.tools.profiles = data;
                if p.action != "profiles" && self.panel() == Some(Panel::Custom("profile")) {
                    self.leave_panel();
                }
            }
            "revisionRead" | "presetRead" => {
                self.tools.preview = data;
                if p.page == self.page {
                    self.show(Panel::Custom("profile"));
                }
            }
            "presetExport" => {
                self.effects
                    .push_back(Effect::Clipboard(s(&data["content"]).to_string()));
            }
            "sessions" | "sessionPin" | "retentionApply" => self.tools.sessions = data,
            "doctor" => self.tools.doctor = data,
            "performanceSample" => {
                self.tools.performance = data;
                self.tools.performance_at = self.now + 1200;
            }
            "vault" => match s(&p.request["operation"]) {
                "restore" => {
                    self.tools.preview = data;
                    self.show(Panel::Custom("profile"));
                }
                "export" => self
                    .effects
                    .push_back(Effect::Clipboard(s(&data["content"]).into())),
                "preview" => {
                    self.tools.info = data;
                    self.show(Panel::Custom("archive"));
                }
                "import" => self.request(json!({"action":"profiles"})),
                _ => self.tools.vault = data,
            },
            "distribution" => {
                self.tools.distribution = data;
                self.tools.next_update = self.now;
            }
            "checkLocal" | "updates" => {
                self.note(
                    format!(
                        "Silune {}",
                        data["version"]
                            .as_str()
                            .unwrap_or(s(&self.initial["version"]))
                    ),
                    false,
                );
            }
            "sessionCompare" | "retentionPreview" | "bundlePreview" | "bundleSave" => {
                self.tools.info = data;
                self.show(Panel::Custom("info"));
            }
            _ => {}
        }
    }
    pub(super) fn tool_tick(&mut self) {
        if self.tools.draft_at.is_some_and(|t| t <= self.now) {
            self.save_draft();
        }
        if self
            .tools
            .lab
            .as_ref()
            .is_some_and(|r| r.elapsed(self.now) >= r.limit)
        {
            self.finish_lab("timeout");
        }
        if !self.visible {
            return;
        }
        if self.animating_pattern()
            || self.tools.lab.is_some() && self.now >= self.tools.last_draw + 33
        {
            self.tools.last_draw = self.now;
            self.dirty = true;
        }
        if self.live && self.tools.poll <= self.now && !self.pending("state", "") {
            self.tools.poll = self.now + 500;
            self.request(json!({"action":"state"}));
        }
        if self.panel() == Some(Panel::Diagnostics)
            && self.now >= self.tools.performance_at
            && !self.pending("performanceSample", "")
        {
            self.tools.performance_at = self.now + 1500;
            self.request(json!({"action":"performanceSample"}));
        }
    }
    fn animating_pattern(&self) -> bool {
        self.tools.display && !self.tools.map_zone && matches!(self.tools.pattern, 1 | 10 | 11)
    }
    pub(super) fn tool_delay(&self) -> Option<u32> {
        let delay = |t: u64| t.saturating_sub(self.now).clamp(1, 3000) as u32;
        let draft = self.tools.draft_at.map(delay);
        if !self.visible {
            return draft;
        }
        [
            draft,
            (self.live && !self.pending("state", "")).then(|| delay(self.tools.poll)),
            self.tools.lab.is_some().then_some(33),
            self.animating_pattern()
                .then_some(if self.tools.pattern == 10 { 500 } else { 16 }),
            (self.panel() == Some(Panel::Diagnostics) && !self.pending("performanceSample", ""))
                .then(|| delay(self.tools.performance_at)),
        ]
        .into_iter()
        .flatten()
        .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools(live: bool) -> App {
        let mut a = App::new(live, "ru");
        a.initial = json!({"desktopOnly":true,"schema":[]});
        a.prefs["showTrigger"] = json!(true);
        a.tools.state = json!({"sound":true,"standalone":!live});
        a.command(Command::Page(Tab::Extra));
        a.effects.clear();
        a
    }

    fn press(a: &mut App, id: &str) {
        let f = a.layout(888, 576, 96);
        let control = f.find(id).unwrap_or_else(|| panic!("Missing {id}"));
        assert!(control.enabled, "{id}");
        a.activate(control);
    }

    fn single_request(a: &mut App, action: &str) -> (u64, Value) {
        let Some(Effect::Request { seq, data }) = a.effect() else {
            panic!("Expected {action}");
        };
        assert_eq!(data["action"], action);
        assert!(a.effect().is_none());
        (seq, data)
    }

    #[test]
    fn offline_pixel_entry_is_explicit_and_never_arms_a_session() {
        let mut a = tools(false);
        press(&mut a, "extra.Pixel");
        assert_eq!(a.panel(), Some(Panel::Pixel));
        assert!(!a.layout(888, 576, 96).find("pixel.run").unwrap().enabled);
        assert!(a.effect().is_none());
        press(&mut a, "pixel.optIn");
        let (_, save) = single_request(&mut a, "preferences");
        assert_eq!(save["prefs"]["startTrigger"], true);
        assert!(!a.live);
    }

    #[test]
    fn probe_updates_the_offline_snapshot_in_place_even_after_a_failed_retry() {
        let mut a = tools(false);
        for ok in [true, false] {
            press(&mut a, "extra.probe");
            let (seq, _) = single_request(&mut a, "probe");
            a.reply(
                seq,
                Ok(json!({
                    "ok":ok,
                    "state":{"checked":true,"lastProbe":{"ok":ok},"connected":false}
                })),
            );
            assert_eq!(a.tools.state["lastProbe"]["ok"], ok);
            assert_eq!(a.tools.state["checked"], true);
            assert_eq!(a.tools.state["sound"], true);
            assert_eq!(a.tools.state["connected"], false);
        }
    }

    #[test]
    fn diagnostics_only_checks_the_package_after_review() {
        let mut a = tools(false);
        press(&mut a, "extra.Diagnostics");
        a.effects.clear();
        press(&mut a, "board.flash");
        press(&mut a, "board.cancel");
        assert!(a.effect().is_none());
        press(&mut a, "board.flash");
        press(&mut a, "board.check");
        let (seq, _) = single_request(&mut a, "firmwareInfo");
        a.reply(seq, Ok(json!({"verified":false})));
        assert_eq!(a.tools.firmware_verified, Some(false));
        assert!(a.effect().is_none());
    }

    #[test]
    fn pixel_test_uses_the_current_live_session_and_supports_cancellation() {
        let mut a = tools(true);
        a.tools.state = json!({"connection":7,"pixel":{"blocked":"inactive"}});
        press(&mut a, "extra.Pixel");
        assert!(!a.layout(710, 460, 96).find("pixel.run").unwrap().enabled);
        a.tools.state["pixel"]["blocked"] = Value::Null;
        press(&mut a, "pixel.run");
        let (seq, start) = single_request(&mut a, "pixelStart");
        assert_eq!(start["connection"], 7);
        a.reply(seq, Ok(Value::Null));
        a.effects.clear();
        a.tools.state["pixel"]["active"] = json!(25);
        press(&mut a, "pixel.run");
        let (_, cancel) = single_request(&mut a, "pixelCancel");
        assert_eq!(cancel["run"], 25);
    }
}
