use super::*;
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct Clips {
    pub data: Value,
    pub failure: String,
    pub query: Value,
    pub progress: Value,
    pub item: Value,
    pub folder: Value,
    pub confirm: Value,
    pub playback: Playback,
    start_on_ready: bool,
    resume: Option<Playback>,
    pub lease: Option<String>,
    pub posters: HashMap<u64, Arc<str>>,
    pub last_request: Value,
    pub filter: Value,
    pub compact: Value,
    pub mode: String,
    pub saved_copy: Value,
    queue: VecDeque<u64>,
    due: Option<u64>,
    check: Option<u64>,
}
impl Clips {
    pub fn item(&self, id: u64) -> Option<&Value> {
        rows(&self.data["items"]).iter().find(|i| i["id"] == id)
    }
    pub fn progress(&self) -> bool {
        self.progress["running"] == true
    }
    pub fn has_query(&self) -> bool {
        ["game", "tag", "album", "day", "text"]
            .iter()
            .any(|k| !s(&self.query[*k]).is_empty())
            || !self.query["folder"].is_null()
            || self.query["replays"] == true
            || self.query["largest"] == true
    }
}
// A successful export never exceeds the decimal MB limit. Round down so
// the preview guarantees only what can be known before encoding.
pub(crate) fn minimum_reduction(source: u64, mb: u64) -> Option<u64> {
    let remaining = source.checked_sub(mb.checked_mul(1_000_000)?)?;
    let percent = (u128::from(remaining) * 100).checked_div(u128::from(source))?;
    (percent > 0).then_some(percent as u64)
}
pub(crate) fn size(bytes: u64) -> String {
    if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024. * 1024.))
    } else {
        format!("{:.2} GiB", bytes as f64 / (1024. * 1024. * 1024.))
    }
}
pub(crate) fn day(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%d.%m.%Y")
                .to_string()
        })
        .unwrap_or_default()
}
fn tags(list: &str) -> Vec<&str> {
    list.split(',')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .collect()
}
fn edit(item: &Value) -> Value {
    json!({"op":"edit","id":item["id"],"revision":item["revision"],
 "changes":{"title":item["title"],"game":item["game"],"tags":item["tags"],"albums":item["albums"],
 "favorite":item["favorite"],"protected":item["protected"]}})
}
impl App {
    pub(crate) fn copying(&self) -> bool {
        self.pending("clips", "copy")
            || self.pending("clips", "compact")
            || self.clips.compact["running"] == true
    }

    pub(super) fn compact_reply(&mut self, data: Value) {
        if data["running"] == true {
            self.clips.compact = data;
            return;
        }
        if data["rejected"] != true {
            self.clips.compact = Value::Null;
        }
        if let Some(error) = data["error"].as_str() {
            self.note(self.t(error).to_owned(), true);
        } else if data["canceled"] == true {
            self.note(self.t("clip.mkvCanceled").to_owned(), false);
        } else {
            let result = if data["copied"] == true {
                "rec.compactCopied"
            } else {
                "clip.mkvSaved"
            };
            let video = &data["video"];
            let mut text = format!(
                "{} · {:.2} MB · {}×{} · {} FPS",
                self.t(result),
                n(&data["bytes"]) as f64 / 1_000_000.,
                n(&video["width"]),
                n(&video["height"]),
                n(&video["fps"])
            );
            if let Some(path) = data["path"].as_str() {
                text.push_str(" · ");
                text.push_str(path);
            }
            self.note(text, false);
        }
    }

    pub(super) fn library(&mut self, req: Value) {
        let copy = self.copying();
        if ((req["op"] == "copy" || req["op"] == "compact") && copy)
            || (req["op"] == "cancel_copy" && (!copy || self.pending("clips", "cancel_copy")))
        {
            return;
        }
        self.request(json!({"action":"clips","request":req}))
    }
    pub(super) fn refresh_clips(&mut self) {
        if self.tab != Tab::Home && self.tab != Tab::Clips && self.panel() != Some(Panel::Library) {
            return;
        }
        let q = if self.tab == Tab::Clips && self.clips.query.is_object() {
            self.clips.query.clone()
        } else {
            json!({})
        };
        self.clips.due = None;
        self.clips.last_request = q.clone();
        self.library(json!({"op":"list","query":q}));
    }
    fn poster_limit(&self) -> usize {
        match self.tab {
            Tab::Home => 3,
            Tab::Clips => 24,
            _ => 0,
        }
    }
    fn queue_posters(&mut self) {
        self.clips.queue.clear();
        if !self.visible {
            return;
        }
        for item in rows(&self.clips.data["items"])
            .iter()
            .take(self.poster_limit())
        {
            let id = n(&item["id"]);
            if item["available"] == true
                && item["trash"] != true
                && !self.clips.posters.contains_key(&id)
            {
                self.clips.queue.push_back(id);
            }
        }
        self.next_thumbnail();
    }
    pub(super) fn next_thumbnail(&mut self) {
        if !self.visible
            || self.in_editor()
            || self.pending("clips", "thumbnail")
            || !matches!(self.tab, Tab::Home | Tab::Clips)
        {
            return;
        }
        if let Some(id) = self.clips.queue.pop_front() {
            self.library(json!({"op":"thumbnail","id":id}));
        }
    }
    pub(super) fn clip_reply(&mut self, p: Pending, mut data: Value) {
        if matches!(p.op.as_str(), "compact" | "copy") && data["path"].is_string() {
            self.clips.saved_copy = json!({"id":p.request["id"],"path":data["path"],"video":data["video"],"bytes":data["bytes"]});
        }
        match p.op.as_str() {
            "compact" => self.compact_reply(data),
            "copy" => {
                if let Some(error) = data["error"].as_str() {
                    self.note(self.t(error).to_owned(), true);
                    return;
                }
                let text = if data["canceled"] == true {
                    self.t("clip.mkvCanceled").to_owned()
                } else {
                    format!("{} · {}", self.t("clip.mkvSaved"), s(&data["path"]))
                };
                self.note(text, false);
            }
            "cancel_copy" => {}
            "edit_preview" if !self.visible => {}
            "editor" | "edit_preview" | "edit_sources" => self.edit_reply(p, data),
            "list" => {
                if p.request["query"] != self.clips.last_request {
                    return;
                }
                self.clips.failure.clear();
                self.clips.progress = data["progress"].take();
                self.clips.check = self.clips.progress().then_some(self.now + 300);
                let old = &self.clips.data;
                let limit = self.poster_limit();
                let items = rows(&data["items"]);
                self.clips.posters.retain(|key, _| {
                    let prev = rows(&old["items"]).iter().find(|i| i["id"] == *key);
                    prev.is_some_and(|prev| {
                        items.iter().take(limit).any(|x| {
                            x["id"] == *key
                                && x["changed"] == prev["changed"]
                                && x["available"] == true
                                && x["trash"] != true
                        })
                    })
                });
                self.clips.data = data;
                self.queue_posters();
            }
            "thumbnail" if !self.visible => {}
            "thumbnail" => {
                let id = n(&p.request["id"]);
                let limit = self.poster_limit();
                if let Some(i) = self.clips.data["items"]
                    .as_array_mut()
                    .and_then(|list| list.iter_mut().take(limit).find(|i| i["id"] == id))
                {
                    if i["available"] == true && i["trash"] != true {
                        if let Some(bytes) = data["image"].as_str() {
                            self.clips.posters.insert(id, Arc::from(bytes));
                            self.clips.queue.retain(|queued| *queued != id);
                        }
                        if n(&i["duration"]) == 0 {
                            i["duration"] = data["duration"].take();
                        }
                    }
                }
                self.next_thumbnail();
            }
            "play" => {
                let token = s(&data["token"]).to_string();
                if self.visible
                    && self.player_open()
                    && p.page == self.page
                    && p.request["id"] == self.clips.item["id"]
                {
                    self.clips.lease = Some(token.clone());
                    self.effects
                        .push_back(Effect::Player(PlayerAction::Open(token)));
                } else {
                    self.library(json!({"op":"close","token":token}));
                    self.open_player();
                }
            }
            "close" => {}
            "progress" | "cancel" => {
                self.clips.progress = data;
                self.clips.check = self.clips.progress().then_some(self.now + 300);
                if self.clips.check.is_none() {
                    self.refresh_clips();
                }
            }
            "prepare_erase" => {
                if p.page == self.page {
                    self.clips.confirm = data;
                    self.show(Panel::Erase);
                }
            }
            _ => {
                if self.page == p.page {
                    if p.op == "confirm_erase" {
                        self.leave_panel();
                    }
                    if matches!(
                        self.panel(),
                        Some(Panel::Detail | Panel::Budget | Panel::Import)
                    ) {
                        self.leave_panel();
                    }
                    if matches!(
                        p.op.as_str(),
                        "import" | "recordings" | "relocate" | "rescan"
                    ) {
                        self.clips.query = json!({});
                        self.fields.remove("clips.text");
                        self.scroll = 0.;
                        if self.tab == Tab::Home {
                            self.navigate(Tab::Clips);
                        }
                    }
                }
                self.refresh_clips();
            }
        }
    }
    pub(super) fn clip_panel(&mut self, panel: Panel) {
        let c = &mut self.clips;
        match panel {
            Panel::Filters => {
                c.filter = c.query.clone();
                for k in ["game", "tag", "album", "day"] {
                    self.fields
                        .insert(format!("filter.{k}"), s(&c.query[k]).to_string());
                }
            }
            Panel::Detail => {
                let defaults = &c.data["compact"];
                self.fields
                    .entry("compact.mb".into())
                    .or_insert_with(|| defaults["mb"].as_u64().unwrap_or(10).to_string());
                if c.mode.is_empty() {
                    c.mode = defaults["mode"].as_str().unwrap_or("balanced").into();
                }
                for k in ["title", "game"] {
                    self.fields
                        .insert(format!("meta.{k}"), s(&c.item[k]).into());
                }
                for k in ["tags", "albums"] {
                    self.fields.insert(
                        format!("meta.{k}"),
                        rows(&c.item[k])
                            .iter()
                            .map(s)
                            .collect::<Vec<_>>()
                            .join(", "),
                    );
                }
            }
            Panel::Player => {
                c.start_on_ready = true;
                c.playback = Playback {
                    muted: true,
                    ..Default::default()
                };
                self.open_player();
            }
            Panel::Budget => {
                self.fields
                    .insert("budget".into(), strval(&c.folder["quota"]));
                self.fields
                    .insert("new.folder".into(), s(&c.folder["root"]).to_owned());
            }
            Panel::Import => {
                self.fields.remove("import");
            }
            Panel::Library => self.refresh_clips(),
            _ => {}
        }
    }
    fn player_open(&self) -> bool {
        self.layers.iter().any(|layer| layer.panel == Panel::Player)
    }
    fn open_player(&mut self) {
        if self.visible
            && self.player_open()
            && self.clips.lease.is_none()
            && !self.pending("clips", "play")
        {
            self.library(json!({"op":"play","id":self.clips.item["id"]}));
        }
    }
    pub(super) fn suspend_clips(&mut self) {
        self.editor.playing = None;
        self.editor.image = None;
        self.clips.posters = HashMap::new();
        self.clips.queue.clear();
        if self.clips.playback.ready {
            self.clips.resume = Some(self.clips.playback.clone());
        }
        self.release_player();
    }
    pub(super) fn restore_clips(&mut self) {
        self.open_player();
        if self.in_editor() && self.editor.doc.is_object() {
            self.seek_edit(self.editor.position, false);
        }
        self.queue_posters();
    }
    fn release_player(&mut self) {
        self.clips.start_on_ready = false;
        if let Some(token) = self.clips.lease.take() {
            self.effects.push_back(Effect::Player(PlayerAction::Close));
            self.library(json!({"op":"close","token":token}));
        }
        self.clips.playback = Playback::default();
    }
    pub(super) fn close_player(&mut self) {
        if let Some(original) = self.editor.original_item.take() {
            self.clips.item = original;
        }
        self.clips.resume = None;
        self.release_player();
    }
    pub fn playback(&mut self, state: Playback) {
        if self.visible && self.player_open() && self.clips.lease.is_some() {
            // Media Foundation can seek only after the new stream is ready.
            // Restore the playhead and mute choice, leaving playback paused.
            if state.ready && !state.failed {
                if let Some(previous) = self.clips.resume.take() {
                    if previous.current > 0. {
                        self.effects
                            .push_back(Effect::Player(PlayerAction::Seek(previous.current)));
                    }
                    if previous.muted != state.muted {
                        self.effects
                            .push_back(Effect::Player(PlayerAction::Mute(previous.muted)));
                    }
                } else if std::mem::take(&mut self.clips.start_on_ready) && !state.playing {
                    self.effects.push_back(Effect::Player(PlayerAction::Play));
                }
            }
            self.clips.playback = state;
            self.dirty = true;
        }
    }
    pub(super) fn clip_delay(&self) -> Option<u32> {
        [self.clips.due, self.clips.check]
            .into_iter()
            .flatten()
            .map(|t| t.saturating_sub(self.now).clamp(1, 1000) as u32)
            .min()
    }
    pub(super) fn clip_tick(&mut self) {
        if self.clips.due.is_some_and(|t| t <= self.now) {
            self.clips.due = None;
            self.refresh_clips();
        }
        if self.clips.check.is_some_and(|t| t <= self.now) {
            self.clips.check = None;
            self.library(json!({"op":"progress"}));
        }
    }
    pub(super) fn clip_search(&mut self, value: &str) {
        self.clips.query["text"] = json!(value);
        self.clips.query["offset"] = json!(0);
        self.scroll = 0.;
        self.clips.due = Some(self.now + 180);
    }
    pub(super) fn clip_do(&mut self, k: &str, v: Value) {
        let c = &mut self.clips;
        match k{
      "clip.mode"=>c.mode=s(&v).to_string(),
      "clip.compact"=>{
         let mb=self.number("compact.mb");
         if !(1..=2000).contains(&n(&mb)){self.invalid();return;}
         self.library(json!({"op":"compact","id":self.clips.item["id"],"revision":self.clips.item["revision"],
            "settings":{"mb":mb,"mode":self.clips.mode},"clipboard":v==true}));
      }
      "clip.section"=>{
         c.query["favorites"]=json!(v=="stars");c.query["trash"]=json!(v=="trash");
         c.query["offset"]=json!(0);self.scroll=0.;self.refresh_clips();
      }
      "clip.quick" if matches!(s(&v), "replays" | "largest") => {
          let key = s(&v);
          c.filter[key] = json!(c.filter[key] != true);
      }
      "clip.page"=>{c.query["offset"]=v;self.scroll=0.;self.refresh_clips();}
      "clip.filterFolder"=>c.filter["folder"]=v,
      "clip.pick"=>{self.fields.insert(format!("filter.{}",s(&v[0])),s(&v[1]).to_string());}
      "clip.applyFilters"|"clip.reset"=>{
         if k=="clip.reset"{c.query=json!({});self.fields.remove("clips.text");}
         else{
           for key in ["folder","replays","largest"] {
              if let Some(value) = c.filter.get(key) { c.query[key] = value.clone(); }
           }
           for key in ["game","tag","album","day"]{
              let value=self.fields.get(&format!("filter.{key}")).map_or("",|t|t.trim());
              if value.is_empty() {
                  if let Some(obj)=c.query.as_object_mut() {obj.remove(key);}
              } else {c.query[key]=json!(value);}
           }
           c.query["offset"]=json!(0);
         }
         if self.panel()==Some(Panel::Filters){self.leave_panel();}
         self.scroll=0.;self.refresh_clips();
      }
      "clip.detail"|"clip.play"|"clip.heart"|"clip.trash"=>{
         let Some(item)=c.item(n(&v)).cloned()else{return};
         match k{
            "clip.heart"=>{
               let mut req=edit(&item);req["changes"]["favorite"]=json!(item["favorite"]!=true);self.library(req);
            }
            "clip.trash"=>{
               if !self.pending("clips","trash") && !self.pending("clips","edit") {
                  self.library(json!({"op":"trash","id":item["id"],"revision":item["revision"],"removed":item["trash"]!=true}));
               }
            }
            _=>{c.item=item;self.show(if k=="clip.play"{Panel::Player}else{Panel::Detail});}
         }
      }
      "clip.save"=>{
         let mut req=edit(&c.item);
         for name in ["title","game"]{req["changes"][name]=json!(self.field(&format!("meta.{name}")).trim());}
         for name in ["tags","albums"]{req["changes"][name]=json!(tags(self.field(&format!("meta.{name}"))));}
         self.library(req);
      }
      "clip.toggle"=>{let key=s(&v);c.item[key]=json!(c.item[key]!=true);}
      "clip.import"=>self.library(json!({"op":"import","path":self.field("import").trim()})),
      "clip.budget"=>{
        if let Some(folder)=rows(&c.data["folders"]).iter().find(|i|i["id"]==v){
           c.folder=folder.clone();self.show(Panel::Budget);
        }
      }
      "clip.saveBudget"=>self.library(json!({"op":"budget","folder":self.clips.folder["id"],"mib":self.number("budget")})),
      "clip.relocate"=>self.library(json!({"op":"relocate","folder":self.clips.folder["id"],"path":self.field("new.folder").trim()})),
      "clip.transport"=>self.effects.push_back(Effect::Player(if c.playback.playing{PlayerAction::Pause}else{PlayerAction::Play})),
      "clip.mute"=>self.effects.push_back(Effect::Player(PlayerAction::Mute(!c.playback.muted))),
      "clip.seek"=>self.effects.push_back(Effect::Player(PlayerAction::Seek(v.as_f64().unwrap_or_default().clamp(0.,c.playback.duration.max(0.))))),
      _=>{}
   }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app() -> App {
        let mut a = App::new(false, "en");
        a.effects.clear();
        a.waiting.clear();
        a
    }

    #[test]
    fn restoring_rebuilds_an_exhausted_queue_and_ignores_hidden_posters() {
        let mut a = app();
        a.clips.data = json!({"items":[
            {"id":7,"available":true},
            {"id":8,"available":false},
            {"id":9,"available":true,"trash":true},
            {"id":10,"available":true}
        ]});
        a.clips.posters.insert(7, Arc::from("old"));
        a.set_visible(false);
        assert!(a.clips.posters.is_empty());
        a.set_visible(true);
        assert_eq!(a.waiting[&a.seq].request, json!({"op":"thumbnail","id":7}));
        a.set_visible(false);
        a.reply(a.seq, Ok(json!({"image":"hidden"})));
        assert!(a.clips.posters.is_empty());
        a.set_visible(true);
        let seq = a.seq;
        // A resize is not a second restore, even during decoding.
        a.set_visible(true);
        a.reply(seq, Ok(json!({"image":"restored","duration":503})));
        assert_eq!(a.clips.posters[&7].as_ref(), "restored");
        assert_eq!(a.clips.item(7).unwrap()["duration"], 503);
        assert_eq!(a.seq, seq);
        assert!(a.waiting.is_empty());
        a.tab = Tab::Clips;
        a.set_visible(false);
        a.set_visible(true);
        a.reply(a.seq, Ok(json!({"image":"first"})));
        assert_eq!(a.waiting[&a.seq].request, json!({"op":"thumbnail","id":10}));
        a.set_visible(false);
        a.set_visible(true);
        a.reply(a.seq, Ok(json!({"image":"late"})));
        assert_eq!(a.waiting[&a.seq].request, json!({"op":"thumbnail","id":7}));
        a.reply(a.seq, Ok(json!({"image":"first"})));
        assert!(a.waiting.is_empty());
        assert_eq!(a.clips.posters.len(), 2);
    }

    #[test]
    fn hiding_revokes_the_player_and_restores_a_paused_playhead_only_when_ready() {
        let mut a = app();
        a.clips.item = json!({"id":8});
        a.command(Command::Show(Panel::Player));
        a.set_visible(false);
        a.reply(a.seq, Ok(json!({"token":"late"})));
        assert_eq!(
            a.waiting[&a.seq].request,
            json!({"op":"close","token":"late"})
        );
        assert!(a.effects.iter().all(|e| !matches!(e, Effect::Player(_))));
        a.set_visible(true);
        assert_eq!(a.waiting[&a.seq].request, json!({"op":"play","id":8}));
        a.reply(a.seq, Ok(json!({"token":"active"})));
        a.playback(Playback {
            current: 4.5,
            ready: true,
            muted: true,
            playing: true,
            ..Default::default()
        });
        a.effects.clear();
        a.set_visible(false);
        assert!(matches!(
            a.effect(),
            Some(Effect::Player(PlayerAction::Close))
        ));
        assert_eq!(
            a.waiting[&a.seq].request,
            json!({"op":"close","token":"active"})
        );
        assert!(a.clips.lease.is_none());
        a.set_visible(true);
        a.reply(a.seq, Ok(json!({"token":"new"})));
        a.effects.clear();
        a.playback(Playback::default());
        assert!(a.effects.is_empty());
        for _ in 0..2 {
            a.playback(Playback {
                ready: true,
                muted: true,
                ..Default::default()
            });
        }
        assert!(matches!(
            a.effect(),
            Some(Effect::Player(PlayerAction::Seek(4.5)))
        ));
        assert!(a.effects.is_empty());
        assert_eq!(a.panel(), Some(Panel::Player));
        assert!(!a.clips.playback.playing);
    }

    #[test]
    fn quick_filters_keep_other_filters_reset_the_page_and_expose_switches() {
        for &(lang, _) in &crate::locale::LANGUAGES[1..] {
            let mut a = App::with_appearance(false, lang, json!({"lang":lang}), false);
            a.tab = Tab::Clips;
            a.clips.query = json!({"favorites":true,"game":"Test","offset":24});
            let f = a.layout(710, 460, 96);
            assert!(f.find("clips.replays").is_none());
            assert!(f.find("clips.largest").is_none());
            a.activate(f.find("filter").unwrap());
            let f = a.layout(710, 460, 96);
            let replays = f.find("clips.replays").unwrap();
            let largest = f.find("clips.largest").unwrap();
            assert!(replays.rect.bottom() <= largest.rect.y);
            for c in [replays, largest] {
                assert!(matches!(c.kind, Kind::Switch(false)));
                assert!(!c.title.starts_with("rec."));
                a.activate(c);
            }
            assert!(a.clips.query.get("replays").is_none());
            a.activate(f.find("filter.apply").unwrap());
            assert_eq!(
                a.waiting[&a.seq].request["query"],
                json!({
                   "favorites":true,"game":"Test","replays":true,"largest":true,"offset":0
                })
            );
            a.command(Command::Show(Panel::Filters));
            let f = a.layout(710, 460, 96);
            assert!(matches!(
                f.find("clips.replays").unwrap().kind,
                Kind::Switch(true)
            ));
            assert!(matches!(
                f.find("clips.largest").unwrap().kind,
                Kind::Switch(true)
            ));
            a.clip_do("clip.reset", Value::Null);
            assert_eq!(a.waiting[&a.seq].request["query"], json!({}));
        }
    }

    #[test]
    fn reduction_is_rounded_down_and_skipped_for_unknown_or_smaller_sources() {
        assert_eq!(minimum_reduction(30_000_000, 10), Some(66));
        assert_eq!(minimum_reduction(10_000_000, 10), None);
        assert_eq!(minimum_reduction(9_000_000, 10), None);
        assert_eq!(minimum_reduction(0, 10), None);
        assert_eq!(minimum_reduction(u64::MAX, 1), Some(99));
    }

    #[test]
    fn compact_actions_respect_the_size_field_revision_and_one_active_request() {
        for &(lang, _) in &crate::locale::LANGUAGES[1..] {
            let mut a = App::with_appearance(false, lang, json!({"lang":lang}), false);
            a.effects.clear();
            a.clips.item =
                json!({"id":8,"revision":43,"file":"Native.mp4","title":"Clip","available":true});
            a.clips.data = json!({"compact":{"mb":25,"mode":"balanced"}});
            a.command(Command::Show(Panel::Detail));
            let f = a.layout(888, 576, 96);
            for id in [
                "clip.m4a",
                "compact.mode.0",
                "compact.mode.1",
                "compact.mode.2",
                "compact.copy",
                "compact.save",
            ] {
                let c = f.find(id).unwrap_or_else(|| panic!("Missing {id}"));
                assert!(c.enabled && !c.title.starts_with("rec."), "{id} {lang}");
            }
            assert_eq!(a.field("compact.mb"), "25");
            let limit = f.find("compact.mb").unwrap();
            a.field_set(limit, "2001");
            assert!(!a.layout(888, 576, 96).find("compact.save").unwrap().enabled);
            a.field_set(limit, "12");
            a.activate(f.find("compact.mode.2").unwrap());
            a.fields.insert("meta.title".into(), "Uncommitted".into());
            a.activate(f.find("compact.copy").unwrap());
            a.activate(f.find("compact.save").unwrap());
            let posted: Vec<_> = a
                .effects
                .drain(..)
                .filter_map(|e| {
                    if let Effect::Request { seq, data } = e {
                        Some((seq, data))
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(posted.len(), 1);
            assert_eq!(
                posted[0].1["request"],
                json!({"op":"compact","id":8,"revision":43,"clipboard":true,"settings":{"mb":12,"mode":"quality"}})
            );
            a.reply(
                0,
                Ok(json!({"compact":{"running":true,"attempt":2,"progress":37}})),
            );
            assert_eq!(a.clips.compact["progress"], 37);
            assert!(
                a.layout(888, 576, 96)
                    .find("clip.cancelCopy")
                    .unwrap()
                    .enabled
            );
            a.reply(posted[0].0,Ok(json!({"copied":true,"bytes":990000,"video":{"width":1280,"height":720,"fps":30}})));
            assert!(!a.copying());
            assert_eq!(a.field("meta.title"), "Uncommitted");
            assert!(a.notice.as_ref().unwrap().0.contains("0.99 MB"));
            a.reply(0, Ok(json!({"compact":{"error":"rec.compactNoReplay"}})));
            assert_eq!(a.notice.as_ref().unwrap().0, a.t("rec.compactNoReplay"));
            a.activate(f.find("clip.m4a").unwrap());
            let seq = a.seq;
            assert_eq!(a.waiting[&seq].request["format"], "m4a");
            let path = r"D:\Clips\Audio.m4a";
            a.reply(seq, Ok(json!({"path":path})));
            let f = a.layout(888, 576, 96);
            a.activate(f.find("clip.copyPath").unwrap());
            assert!(a
                .effects
                .iter()
                .any(|e| matches!(e,Effect::Clipboard(value) if value==path)));
        }
    }
}
