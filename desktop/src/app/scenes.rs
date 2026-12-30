//! Scene selection and temporary form state. The recording thread owns the
//! book and accepts mutations only against the revision this view has seen.
use super::*;
use std::sync::Arc;
#[derive(Clone, Copy, PartialEq, Eq)]
struct PreviewKey {
    canvas: (u64, u64),
    source: Option<u64>,
}
impl Recorder {
    fn preview_key(&self) -> PreviewKey {
        let video = &self.state["video"];
        let canvas = match (n(&video["width"]), n(&video["height"])) {
            (w, h) if w > 0 && h > 0 && !self.camera_only() => (w, h),
            _ => (1280, 720),
        };
        PreviewKey {
            canvas,
            source: self.state["previewKey"].as_u64(),
        }
    }
    pub fn scene_ratio(&self) -> f32 {
        let (w, h) = self.preview_key().canvas;
        w as f32 / h as f32
    }
}
pub(crate) struct SceneFrame {
    id: u64,
    revision: u64,
    key: PreviewKey,
    pixels: Arc<str>,
}
#[derive(Default)]
pub(crate) struct Scenes {
    pub doc: Value,
    pub selected: u64,
    pub draft: Value,
    pub image: Option<SceneFrame>,
    pub fx: Value,
    pub import: Value,
    pub grid: Vec<(u64, Option<Arc<str>>)>,
    grid_key: Option<PreviewKey>,
    pub group_page: usize,
    pub error: String,
    pub section: u8,
}
impl Scenes {
    pub fn draft_image(&self, media: &Recorder) -> Option<&Arc<str>> {
        let frame = self.image.as_ref()?;
        (frame.key == media.preview_key()
            && frame.id == n(&self.scene()["id"])
            && self.doc["revision"] == frame.revision)
            .then_some(&frame.pixels)
    }
    pub fn output_image(&self, media: &Recorder) -> Option<&Arc<str>> {
        let frame = self.image.as_ref()?;
        (frame.key.source.is_some()
            && frame.key == media.preview_key()
            && media.state["liveId"] == frame.id
            && media.state["liveRevision"] == frame.revision)
            .then_some(&frame.pixels)
    }
    pub fn thumbnail(&self, media: &Recorder, id: u64) -> Option<&Arc<str>> {
        if self.grid_key != Some(media.preview_key()) {
            return None;
        }
        self.grid.iter().find(|(k, _)| *k == id)?.1.as_ref()
    }
    pub fn scene(&self) -> &Value {
        let active = &self.doc["active"];
        rows(&active["scenes"])
            .iter()
            .find(|r| r["id"] == active["selected"])
            .unwrap_or(&Value::Null)
    }
    pub fn layers(&self) -> &[Value] {
        rows(&self.scene()["layers"])
    }
    pub fn layer(&self) -> &Value {
        self.layers()
            .iter()
            .find(|l| l["id"] == self.selected)
            .unwrap_or(&Value::Null)
    }
    pub fn item(&self, l: &Value) -> &Value {
        let kind = if l["item"]["kind"] == "scene" {
            "scenes"
        } else {
            "sources"
        };
        rows(&self.doc["active"][kind])
            .iter()
            .find(|it| it["id"] == l["item"]["id"])
            .unwrap_or(&Value::Null)
    }
    pub fn bound(&self, id: &Value) -> Option<&str> {
        rows(&self.doc["bound"])
            .iter()
            .find(|b| b["id"] == *id)
            .and_then(|b| b["name"].as_str())
    }
    pub fn name<'a>(&'a self, l: &Value) -> &'a str {
        let it = self.item(l);
        self.bound(&it["id"]).unwrap_or_else(|| s(&it["name"]))
    }
    pub fn visible(&self) -> bool {
        self.layers()
            .iter()
            .any(|l| l["hidden"] != true && n(&l["pose"]["opacity"]) > 0)
    }
}
fn color(s: &str) -> Option<u32> {
    let s = s.trim().trim_start_matches('#');
    (s.len() == 6)
        .then(|| u32::from_str_radix(s, 16).ok())
        .flatten()
}
const GEOMETRY: [&str; 10] = [
    "x", "y", "width", "height", "left", "top", "right", "bottom", "opacity", "angle",
];
impl App {
    pub(super) fn load_scenes(&mut self) {
        if !self.stage_busy() {
            self.scene_request(json!({"kind":"inspect"}));
        }
    }
    pub(crate) fn stage_busy(&self) -> bool {
        self.pending("recording", "scenes")
            || self.pending("recording", "scene_preview")
            || self.pending("recording", "build_filter")
            || self.media.state["pending"] == true
            || (self.media.busy()
                && !(self.media.active()
                    && self.media.state["scene"].is_string()
                    && self.media.state["started"] == true))
    }
    fn scene_request(&mut self, mut command: Value) {
        if self.stage_busy() {
            return;
        }
        self.scenes.error.clear();
        if !matches!(s(&command["kind"]), "inspect" | "clear") {
            command["revision"] = self.scenes.doc["revision"].clone();
        }
        self.recording(json!({"op":"scenes","command":command}));
    }
    fn scene_change(&mut self, edit: Value) {
        self.scene_request(json!({"kind":"change","edit":edit}));
    }
    pub(super) fn scene_reply(&mut self, p: Pending, data: Value) {
        if p.op == "build_filter" {
            if p.page == self.page
                && self.panel() == Some(Panel::Custom("scene.effects"))
                && data["revision"] == self.scenes.doc["revision"]
                && data["grade"]["pixels"].is_string()
                && self.scene_file("scene.recipe") == p.request["path"].as_str()
            {
                self.scenes.draft["grade"] = data["grade"].clone();
                self.fields.remove("scene.lut");
                self.fields.remove("scene.recipe");
                self.scenes.error.clear();
            }
            return;
        }
        if p.op == "scene_preview" {
            let key = self.media.preview_key();
            if p.page == self.page
                && data["revision"] == self.scenes.doc["revision"]
                && self.tab == Tab::Scenes
                && data["key"].as_u64() == key.source
                && (data["canvas"] == json!(key.canvas)
                    || key.source.is_none() && data["canvas"].is_null())
            {
                if let Some(page) = p.request["page"].as_u64() {
                    if data["page"] == page
                        && page as usize == self.scenes.group_page
                        && self.panel() == Some(Panel::Custom("scene.grid"))
                    {
                        self.scenes.grid_key = Some(key);
                        self.scenes.grid = rows(&data["frames"])
                            .iter()
                            .take(8)
                            .map(|item| (n(&item["id"]), item["image"].as_str().map(Arc::from)))
                            .collect();
                    }
                } else if data["id"] == self.scenes.scene()["id"]
                    || key.source.is_none() && data["id"].is_null()
                {
                    self.scenes.image = data["image"].as_str().map(|pixels| SceneFrame {
                        id: n(&self.scenes.scene()["id"]),
                        revision: n(&data["revision"]),
                        key,
                        pixels: Arc::from(pixels),
                    });
                }
            }
            return;
        }
        self.accept_media(data["recording"].clone());
        let next = &data["stage"];
        let kind = s(&p.request["command"]["kind"]);
        if next["revision"] != self.scenes.doc["revision"] || kind == "choose" {
            self.scenes.image = None;
            self.scenes.grid.clear();
        }
        let prior = n(&self.scenes.scene()["id"]);
        self.scenes.doc = next.clone();
        let switching = prior != n(&self.scenes.scene()["id"]);
        if switching
            || self.scenes.layer().is_null()
            || matches!(s(&p.request["command"]["edit"]["kind"]), "add" | "place")
            || matches!(kind, "device" | "choose")
        {
            self.scenes.selected = self.scenes.layers().last().map_or(0, |l| n(&l["id"]));
        }
        if p.page != self.page {
            return;
        }
        if kind == "read_obs" {
            if self.panel() == Some(Panel::Custom("scene.obs")) && data["import"]["token"].is_u64()
            {
                self.scenes.import = data["import"].clone();
                self.show(Panel::Custom("scene.obsReport"));
            }
            return;
        }
        if kind != "inspect" {
            self.dismiss();
            if switching {
                self.scroll = 0.;
            }
            if kind == "apply_obs" {
                self.note(self.t("scene.obsApplied").to_owned(), false);
            }
            if kind == "arm" {
                self.note(self.t("scene.ready").to_owned(), false);
            }
        }
    }
    fn scene_form(&mut self, v: Value) {
        self.fields.retain(|k, _| !k.starts_with("scene."));
        for (k, name, default) in [
            ("name", "name", ""),
            ("text", "text", ""),
            ("path", "path", ""),
            ("seconds", "seconds", "5"),
            ("size", "size", "86"),
        ] {
            let val = if v[name].is_string() {
                s(&v[name]).to_string()
            } else if v[name].is_number() {
                v[name].to_string()
            } else {
                default.to_string()
            };
            self.fields.insert(format!("scene.{k}"), val);
        }
        let rgb = v["rgb"].as_u64().unwrap_or(if v["kind"] == "text" {
            0xffffff
        } else {
            0x1b1b20
        });
        self.fields
            .insert("scene.rgb".into(), format!("#{rgb:06X}"));
        self.scenes.draft = v;
        if self.scenes.draft["kind"] == "video" && self.scenes.draft["repeat"].is_null() {
            self.scenes.draft["repeat"] = json!(true);
        }
        if self.scenes.draft["kind"] == "slideshow" && self.scenes.draft["paths"].is_null() {
            self.scenes.draft["paths"] = json!([]);
        }
        self.show(Panel::Custom("scene.form"));
    }
    fn build_scene_edit(&self) -> Option<Value> {
        let v = &self.scenes.draft;
        let kind = s(&v["kind"]);
        let name = self.field("scene.name").trim();
        if name.is_empty() || name.chars().count() > 80 {
            return None;
        }
        let mut media = json!({"kind":kind});
        match kind {
            "collection" | "scene" | "duplicate" => return Some(json!({"kind":kind,"name":name})),
            "rename" => return Some(json!({"kind":kind,"name":name,"id":v["id"]})),
            "color" | "text" => {
                media["rgb"] = json!(color(self.field("scene.rgb"))?);
                if kind == "text" {
                    media["text"] = json!(self.field("scene.text"));
                    media["size"] = json!(self.field("scene.size").parse::<u16>().ok()?);
                }
            }
            "image" | "video" => {
                media["path"] = json!(self.field("scene.path").trim().trim_matches('"'));
                if kind == "video" {
                    media["repeat"] = v["repeat"].clone();
                }
            }
            "slideshow" => {
                media["paths"] = v["paths"].clone();
                let path = self.field("scene.path").trim().trim_matches('"');
                if !path.is_empty() {
                    media["paths"].as_array_mut()?.push(json!(path));
                }
                if rows(&media["paths"]).is_empty() {
                    return None;
                }
                media["seconds"] = json!(self.field("scene.seconds").trim().parse::<u32>().ok()?);
            }
            "capture" => {}
            _ => return None,
        };
        Some(if v["id"].is_number() {
            json!({"kind":"replace","name":name,"media":media,"id":v["id"]})
        } else {
            json!({"kind":"add","name":name,"media":media})
        })
    }
    fn fill_pose(&mut self) {
        for key in GEOMETRY {
            let mut value = self.scenes.draft[key].as_f64().unwrap_or_default();
            if !matches!(key, "angle" | "opacity") {
                value /= 100.;
            }
            self.fields
                .insert(format!("scene.{key}"), value.to_string());
        }
    }
    fn read_pose(&self) -> Option<Value> {
        let mut pose = self.scenes.draft.clone();
        for key in GEOMETRY {
            let mut value = self
                .field(&format!("scene.{key}"))
                .replace(',', ".")
                .parse::<f64>()
                .ok()?;
            if !matches!(key, "angle" | "opacity") {
                value *= 100.;
            }
            if !value.is_finite() || value.abs() > 40000. {
                return None;
            }
            pose[key] = json!(value.round() as i32);
        }
        Some(pose)
    }

    pub(super) fn scene_do(&mut self, op: &str, v: Value) {
        let id = self.scenes.selected;
        match op{
            "scene.reload"=>self.load_scenes(),
            "scene.readObs" if !self.media.busy()=> {
                let path=self.field("scene.obsFile").trim().trim_matches('"').to_owned();
                if !path.is_empty(){self.scene_request(json!({"kind":"read_obs","path":path}));}
            }
            "scene.applyObs" if !self.media.busy() && self.panel()==Some(Panel::Custom("scene.obsReport"))=>{
                if let Some(token)=self.scenes.import["token"].as_u64(){
                    self.scene_request(json!({"kind":"apply_obs","token":token}));
                }
            }
            "scene.grid"=>{
                let page=n(&v) as usize;
                if self.stage_busy()||page>=4{return;}
                self.scenes.grid.clear();
                self.scenes.group_page=page;
                if self.panel()!=Some(Panel::Custom("scene.grid")){self.show(Panel::Custom("scene.grid"));}
                self.recording(json!({"op":"scene_preview","revision":self.scenes.doc["revision"],"page":page}));
            }
            "scene.effects"=>{
                let fx=self.scenes.layer()["pose"]["effects"].clone();
                self.fill_effects(fx);
                self.scenes.section=0;
                self.show(Panel::Custom("scene.effects"));
            }
            "scene.compile" if !self.stage_busy()=>{
                if let Some(path)=self.scene_file("scene.recipe").map(str::to_owned){
                    self.scenes.error.clear();
                    self.recording(json!({"op":"build_filter","revision":self.scenes.doc["revision"],"path":path}));
                }
            }
            "scene.clearGrade" if !self.stage_busy()=>self.scenes.draft["grade"]=Value::Null,
            "scene.defaults" if !self.stage_busy()=>self.fill_effects(Value::Null),
            "scene.mask"=>self.scenes.draft["mask"]=v,
            "scene.applyFx"=>if let Some(fx)=self.read_effects(){
                let mut pose=self.scenes.layer()["pose"].clone();
                pose["effects"]=fx;
                self.scene_change(json!({"kind":"transform","id":id,"pose":pose}));
            }else{self.invalid()},
            "scene.mix"=>{
                let fx=&self.scenes.fx;
                self.fields.insert("scene.duration".into(),fx["ms"].as_u64().unwrap_or(350).to_string());
                self.fields.insert("scene.cue".into(),(fx["cue"].as_u64().unwrap_or(500)/10).to_string());
                self.fields.insert("scene.movie".into(),s(&fx["path"]).to_owned());
                self.scenes.draft=json!({"kind":fx["kind"].as_str().unwrap_or("fade")});
                self.show(Panel::Custom("scene.mix"));
            }
            "scene.kind"=>self.scenes.draft["kind"]=v,
            "scene.take"=>{
                if let Some(fx)=self.transition_form(){
                    self.scenes.fx=fx.clone();
                    self.scene_request(json!({"kind":"take","fx":fx}));
                }else{self.invalid()}
            }
            "scene.arm"=>self.scene_request(json!({"kind":"arm"})),
            "scene.clear"=>self.scene_request(json!({"kind":"clear"})),
            "scene.preview"=>{
                if !self.stage_busy(){
                    self.scenes.error.clear(); self.scenes.image=None;
                    self.recording(json!({"op":"scene_preview","revision":self.scenes.doc["revision"]}));
                }
            }
            "scene.form"=>self.scene_form(v),
            "scene.replace"=>{
                let mut form=self.scenes.item(self.scenes.layer())["media"].clone();
                let item=self.scenes.item(self.scenes.layer());
                form["name"]=item["name"].clone();
                form["id"]=item["id"].clone();
                self.scene_form(form);
            }
            "scene.confirm"=>{
                self.scenes.draft=v;
                self.show(Panel::Custom("scene.remove"));
            }
            "scene.apply"=>if let Some(edit)=self.build_scene_edit(){self.scene_change(edit)}else{self.invalid()},
            "scene.append"=>{
                let path=self.field("scene.path").trim().trim_matches('"').to_owned();
                if path.is_empty(){return}
                if let Some(paths)=self.scenes.draft["paths"].as_array_mut(){
                    if paths.len()<64{paths.push(json!(path));self.fields.remove("scene.path");}
                }
            }
            "scene.unlist"=>if let Some(paths)=self.scenes.draft["paths"].as_array_mut(){
                if (n(&v) as usize)<paths.len(){paths.remove(n(&v)as usize);}
            }
            "scene.edit"=>self.scene_change(v),
            "scene.pick"=>{
                self.scenes.draft=v;
                self.media.sources=Value::Null;
                self.show(Panel::Custom("scene.choose"));
                self.recording(json!({"op":"sources"}));
            }
            "scene.bind"=>self.scene_request(json!({"kind":"choose","id":self.scenes.draft["id"],"browser":self.scenes.draft["browser"],"token":v})),
            "scene.cameras"=>{
                self.media.cameras=Value::Null;
                self.show(Panel::Custom("scene.device"));
                self.recording(json!({"op":"cameras"}));
            }
            "scene.device"=>self.scene_request(json!({"kind":"device","token":v})),
            "scene.layer"=>{
                self.scenes.selected=n(&v);
                self.show(Panel::Custom("scene.layer"));
            }
            "scene.pose"=>{
                self.scenes.draft=self.scenes.layer()["pose"].clone();
                self.scenes.section=0;
                self.fill_pose();
                self.show(Panel::Custom("scene.pose"));
            }
            "scene.section"=>{self.scenes.section=n(&v) as u8;self.scroll=0.;}
            "scene.snap"=>{
                let Some(mut pose)=self.read_pose()else{self.invalid();return;};
                if s(&v)=="full"{
                    let effects=pose.get("effects").cloned();
                    pose=json!({"x":0,"y":0,"width":10000,"height":10000,"angle":0,"opacity":100,
                    "top":0,"left":0,"right":0,"bottom":0,"fit":"contain","flip_x":false,"flip_y":false});
                    if let Some(fx)=effects{pose["effects"]=fx;}
                }else{
                    let span=|key:&str|10000-pose[key].as_i64().unwrap_or_default();
                    let(w,h)=(span("width"),span("height"));
                    match s(&v) {
                        "left"=>pose["x"]=json!(0),
                        "right"=>pose["x"]=json!(w),
                        "top"=>pose["y"]=json!(0),
                        "bottom"=>pose["y"]=json!(h),
                        "center"=>{pose["x"]=json!(w/2);pose["y"]=json!(h/2);}
                        _=>{}
                    }
                }
                self.scenes.draft=pose;
                self.fill_pose();
            }
            "scene.poseSave"=>if let Some(pose)=self.read_pose(){
                self.scene_change(json!({"kind":"transform","id":id,"pose":pose}));
            }else{self.invalid()},
            "scene.fit"=>self.scenes.draft["fit"]=v,
            "scene.toggle"=>{let key=s(&v); self.scenes.draft[key]=json!(self.scenes.draft[key]!=true);}
            "scene.group"=>{
                self.scenes.draft=json!([id]);
                self.show(Panel::Custom("scene.group"));
            }
            "scene.member"=>if let Some(items)=self.scenes.draft.as_array_mut(){
                if let Some(i)=items.iter().position(|u|u==&v){items.remove(i);}else{items.push(v);}
            }
            _=>{}
        }
    }
}

const EFFECTS: [(&str, i64, i64, i64); 8] = [
    ("brightness", 0, -100, 100),
    ("contrast", 0, -100, 100),
    ("saturation", 0, -100, 100),
    ("warmth", 0, -100, 100),
    ("tolerance", 220, 0, 1000),
    ("softness", 100, 1, 1000),
    ("spill", 50, 0, 100),
    ("strength", 100, 0, 100),
];
impl App {
    fn scene_file(&self, k: &str) -> Option<&str> {
        let file = self.field(k).trim().trim_matches('"');
        (!file.is_empty()).then_some(file)
    }
    fn transition_form(&self) -> Option<Value> {
        let kind = s(&self.scenes.draft["kind"]);
        let ms = if kind == "cut" {
            350
        } else {
            self.field("scene.duration")
                .parse::<u32>()
                .ok()
                .filter(|v| (80..=5000).contains(v))?
        };
        let cue = if kind == "stinger" {
            self.field("scene.cue")
                .parse::<u16>()
                .ok()
                .filter(|v| (10..=90).contains(v))?
                * 10
        } else {
            500
        };
        let path = if kind == "stinger" {
            self.scene_file("scene.movie")
        } else {
            None
        };
        Some(json!({"kind":kind,"ms":ms,"cue":cue,"path":path}))
    }
    fn fill_effects(&mut self, values: Value) {
        self.fields.remove("scene.recipe");
        self.scenes.draft = json!({"grade":values["grade"],"mask":values["mask"].as_str().unwrap_or("none"),"key":values["key"].is_number()});
        self.fields.insert(
            "scene.keyColor".into(),
            format!("#{:06X}", values["key"].as_u64().unwrap_or(0x00ff00)),
        );
        for (k, v, _, _) in EFFECTS {
            self.fields.insert(
                format!("scene.{k}"),
                values[k].as_i64().unwrap_or(v).to_string(),
            );
        }
        for k in ["lut", "matte"] {
            self.fields
                .insert(format!("scene.{k}"), s(&values[k]).to_string());
        }
    }
    fn read_effects(&self) -> Option<Value> {
        let item = &self.scenes.draft;
        let key = if item["key"] == true {
            Some(color(self.field("scene.keyColor"))?)
        } else {
            None
        };
        let mut fx = json!({"grade":item["grade"],"mask":item["mask"],"key":key,"lut":self.scene_file("scene.lut"),"matte":self.scene_file("scene.matte")});
        for (k, _, lo, hi) in EFFECTS {
            let v = self.field(&format!("scene.{k}")).parse::<i64>().ok()?;
            if !(lo..=hi).contains(&v) {
                return None;
            }
            fx[k] = json!(v);
        }
        Some(fx)
    }
}
