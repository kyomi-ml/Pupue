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
    pub lease: Option<String>,
    pub posters: HashMap<u64, Arc<str>>,
    pub last_request: Value,
    pub filter: Value,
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
    }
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
    pub(super) fn library(&mut self, req: Value) {
        let copy = self.pending("clips", "copy");
        if (req["op"] == "copy" && copy)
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
        match p.op.as_str() {
            "copy" => {
                let text = if data["canceled"] == true {
                    self.t("clip.mkvCanceled").to_owned()
                } else {
                    format!("{} · {}", self.t("clip.mkvSaved"), s(&data["path"]))
                };
                self.note(text, false);
            }
            "cancel_copy" => {}
            "editor" | "edit_preview" | "edit_sources" => self.edit_reply(p, data),
            "list" => {
                if p.request["query"] != self.clips.last_request {
                    return;
                }
                self.clips.failure.clear();
                self.clips.progress = data["progress"].take();
                self.clips.check = self.clips.progress().then_some(self.now + 300);
                let old = &self.clips.data;
                self.clips.queue.clear();
                let limit = if self.tab == Tab::Home { 3 } else { 24 };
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
                for i in items.iter().take(limit) {
                    let id = n(&i["id"]);
                    if i["available"] == true
                        && i["trash"] != true
                        && !self.clips.posters.contains_key(&id)
                    {
                        self.clips.queue.push_back(id);
                    }
                }
                self.clips.data = data;
                self.next_thumbnail();
            }
            "thumbnail" => {
                let id = n(&p.request["id"]);
                if let Some(i) = self.clips.data["items"]
                    .as_array_mut()
                    .and_then(|list| list.iter_mut().find(|i| i["id"] == id))
                {
                    if i["available"] == true && i["trash"] != true {
                        if let Some(bytes) = data["image"].as_str() {
                            self.clips.posters.insert(id, Arc::from(bytes));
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
                if self.panel() == Some(Panel::Player) && p.page == self.page {
                    self.clips.lease = Some(token.clone());
                    self.effects
                        .push_back(Effect::Player(PlayerAction::Open(token)));
                } else {
                    self.library(json!({"op":"close","token":token}));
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
                c.playback = Playback {
                    muted: true,
                    ..Default::default()
                };
                self.library(json!({"op":"play","id":self.clips.item["id"]}));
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
    pub(super) fn close_player(&mut self) {
        if let Some(original) = self.editor.original_item.take() {
            self.clips.item = original;
        }
        self.effects.push_back(Effect::Player(PlayerAction::Close));
        if let Some(token) = self.clips.lease.take() {
            self.library(json!({"op":"close","token":token}));
        }
        self.clips.playback = Playback::default();
    }
    pub fn playback(&mut self, state: Playback) {
        if self.panel() == Some(Panel::Player) {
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
      "clip.section"=>{
         c.query["favorites"]=json!(v=="stars");c.query["trash"]=json!(v=="trash");
         c.query["offset"]=json!(0);self.scroll=0.;self.refresh_clips();
      }
      "clip.page"=>{c.query["offset"]=v;self.scroll=0.;self.refresh_clips();}
      "clip.filterFolder"=>c.filter["folder"]=v,
      "clip.pick"=>{self.fields.insert(format!("filter.{}",s(&v[0])),s(&v[1]).to_string());}
      "clip.applyFilters"|"clip.reset"=>{
         if k=="clip.reset"{c.query=json!({});self.fields.remove("clips.text");}
         else{
           c.query["folder"]=c.filter["folder"].take();
           for key in ["game","tag","album","day"]{
              c.query[key]=json!(self.fields.get(&format!("filter.{key}")).map_or("",|t|t.trim()));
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
            "clip.trash"=>self.library(json!({"op":"trash","id":item["id"],"revision":item["revision"],"removed":item["trash"]!=true})),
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
