//! Window and game rules share the same consent form. The controller owns
//! executable paths. Desktop state contains only labels and transient IDs.
use super::recording::DEFAULT_REPLAY_SECONDS;
use super::*;

#[derive(Default)]
pub(crate) struct RuleForm {
    pub id: Option<u64>,
    pub game: Option<u64>,
    pub source: Value,
    pub name: String,
    pub auto: bool,
    pub audio: bool,
    pub until_close: bool,
    pub fullscreen: bool,
    pub excluded: bool,
    pub history: bool,
    pub full: bool,
    pub ram: bool,
    pub preset: u64,
    pub video: Value,
    replay: Value,
}

impl RuleForm {
    pub(crate) fn quality(&self) -> Option<Value> {
        let (width, height, fps, kbps) = match self.preset {
            1 => (1280, 720, 30, 6000),
            2 => (1920, 1080, 60, 20000),
            _ => return None,
        };
        Some(json!({"width":width,"height":height,"fps":fps,"kbps":kbps,
            "encoder":self.video["encoder"].as_str().unwrap_or("hardware")}))
    }
}

impl App {
    pub(crate) fn rule_ram_overflow(&self) -> bool {
        let form = &self.media.rule;
        if form.excluded || !form.history || !form.ram {
            return false;
        }
        let preset = form.quality();
        let rate = n(&preset.as_ref().unwrap_or(&form.video)["kbps"]);
        let budget = &self.media.state["replayBudget"];
        let seconds = n(&self.number("rule.seconds")).saturating_add(n(&budget["padding_seconds"]));
        rate.saturating_add(u64::from(form.audio) * 160)
            .saturating_mul(125)
            .saturating_mul(seconds)
            > n(&budget["ram_bytes"])
    }

    pub(super) fn close_rules(&mut self) {
        self.media.confirm_rule = None;
        self.fields.remove("rule.search");
        if self.media.state["rules"]["games"].is_object()
            || self.pending("recording", "discover_games")
        {
            self.recording(json!({"op":"discover_games","game":0}));
        }
    }
    pub(crate) fn rules_ready(&self) -> bool {
        !self.media.busy()
            && self.media.state["rules"]["valid"] == true
            && [
                "add_rule",
                "edit_rule",
                "delete_rule",
                "retry_rules",
                "discover_games",
                "add_game",
            ]
            .iter()
            .all(|op| !self.pending("recording", op))
    }
    pub(crate) fn rule_payload(&self) -> Option<Value> {
        if !self.rules_ready() || self.rule_ram_overflow() {
            return None;
        }
        let form = &self.media.rule;
        let name = self.field("rule.name").trim();
        let original = rows(&self.media.state["rules"]["items"])
            .iter()
            .find(|r| r["id"].as_u64() == form.id);
        let delay = if form.excluded {
            original
                .and_then(|r| r["choices"]["delay"].as_u64())
                .unwrap_or(2)
        } else {
            n(&self.number("rule.delay"))
        };
        let away = if form.excluded {
            original
                .and_then(|r| r["choices"]["away"].as_u64())
                .unwrap_or(10)
        } else if form.until_close {
            0
        } else {
            let seconds = n(&self.number("rule.away"));
            if !(2..=120).contains(&seconds) {
                return None;
            }
            seconds
        };
        if name.is_empty() || name.chars().count() > 80 || !(1..=15).contains(&delay) {
            return None;
        }
        let mut choices = json!({"name":name,"delay":delay,"away":away,"enabled":form.auto && !form.excluded,"audio":form.audio && !form.excluded});
        if form.fullscreen {
            choices["fullscreen"] = json!(true);
        }
        if form.excluded {
            choices["excluded"] = json!(true);
        }
        let replay = if form.excluded {
            form.replay.clone()
        } else if form.history {
            let seconds = n(&self.number("rule.seconds"));
            if !(15..=1200).contains(&seconds) {
                return None;
            }
            json!({"storage":if form.ram {"ram"} else {"ssd"},"seconds":seconds,"also_record":form.full})
        } else {
            Value::Null
        };
        let quality = form.quality().filter(|_| !form.excluded);
        if form.game.is_some() || form.replay != replay || quality.is_some() {
            choices["profile"] = json!({"replay":replay,"video":quality});
        }
        let d = &self.media.state;
        if let Some(id) = form.id {
            original.map(|_| json!({"op":"edit_rule","id":id,"choices":choices}))
        } else if let Some(token) = form.game {
            (d["video"] == form.video
                && rows(&d["rules"]["games"]["files"])
                    .iter()
                    .any(|f| f["token"] == token))
            .then(|| json!({"op":"add_game","token":token,"choices":choices}))
        } else {
            (d["source"]["window"] == true
                && form.source.is_u64()
                && d["source"]["key"] == form.source
                && d["replay"] == form.replay
                && d["video"] == form.video)
                .then(|| json!({"op":"add_rule","source":form.source,"choices":choices}))
        }
    }
    pub(super) fn rule_do(&mut self, k: &str, v: Value) {
        if k == "rule.cancelSearch" {
            self.close_rules();
            self.scroll = 0.;
            return;
        }
        if !self.rules_ready() {
            return;
        }
        let d = &self.media.state;
        match k {
            "rule.searchGames" => {
                if !v.is_null()
                    && !rows(&d["rules"]["games"]["items"])
                        .iter()
                        .any(|game| game["token"] == v)
                {
                    return;
                }
                self.fields.remove("rule.search");
                self.scroll = 0.;
                self.media.confirm_rule = None;
                self.recording(json!({"op":"discover_games","game":v}));
            }
            "rule.open" | "rule.game" => {
                let games = &d["rules"]["games"];
                let installed = k == "rule.game";
                let item = if installed {
                    let Some(file) = rows(&games["files"])
                        .iter()
                        .find(|f| f["token"] == v && v.is_u64())
                    else {
                        return;
                    };
                    file
                } else if v.is_null() {
                    if d["source"]["window"] != true {
                        return;
                    }
                    &Value::Null
                } else {
                    let Some(item) = rows(&d["rules"]["items"]).iter().find(|r| r["id"] == v)
                    else {
                        return;
                    };
                    item
                };
                let choices = &item["choices"];
                let away = if installed { 10 } else { n(&choices["away"]) };
                let editing = !installed && v.is_u64();
                let profile = if editing { item } else { d };
                let replay = if installed {
                    json!({"seconds":DEFAULT_REPLAY_SECONDS,"storage":"ssd","also_record":false})
                } else {
                    profile["replay"].clone()
                };
                self.fields.insert(
                    "rule.seconds".into(),
                    replay["seconds"]
                        .as_u64()
                        .unwrap_or(DEFAULT_REPLAY_SECONDS)
                        .to_string(),
                );
                self.media.rule = RuleForm {
                    id: v.as_u64().filter(|_| editing),
                    game: v.as_u64().filter(|_| installed),
                    name: item["app"]
                        .as_str()
                        .unwrap_or(s(&d["source"]["label"]))
                        .to_owned(),
                    source: d["source"]["key"].clone(),
                    auto: choices["enabled"] == true,
                    audio: choices["audio"] == true,
                    until_close: away == 0,
                    fullscreen: installed || choices["fullscreen"] == true,
                    excluded: choices["excluded"] == true,
                    history: replay.is_object(),
                    full: replay["also_record"] == true,
                    ram: replay["storage"] == "ram",
                    preset: 0,
                    video: profile["video"].clone(),
                    replay,
                };
                self.fields.insert(
                    "rule.name".into(),
                    s(if installed {
                        &games["name"]
                    } else {
                        &choices["name"]
                    })
                    .to_string(),
                );
                self.fields.insert(
                    "rule.delay".into(),
                    choices["delay"].as_u64().unwrap_or(2).to_string(),
                );
                self.fields.insert(
                    "rule.away".into(),
                    if away == 0 {
                        "10".into()
                    } else {
                        away.to_string()
                    },
                );
                self.show(Panel::Rule);
            }
            "rule.auto" if !self.media.rule.excluded => {
                self.media.rule.auto = !self.media.rule.auto
            }
            "rule.audio" if !self.media.rule.excluded => {
                self.media.rule.audio = !self.media.rule.audio
            }
            "rule.close" => self.media.rule.until_close = !self.media.rule.until_close,
            "rule.fullscreen" => self.media.rule.fullscreen = !self.media.rule.fullscreen,
            "rule.exclude" => {
                let form = &mut self.media.rule;
                form.excluded = !form.excluded;
                form.auto = false;
                form.audio = false;
            }
            "rule.mode" => {
                self.media.rule.history = v != "record";
                self.media.rule.full = v == "both";
            }
            "rule.ram" => self.media.rule.ram = v == true,
            "rule.quality" => self.media.rule.preset = n(&v),
            "rule.apply" => {
                if let Some(r) = self.rule_payload() {
                    self.recording(r)
                }
            }
            "rule.ask" => self.media.confirm_rule = v.as_u64(),
            "rule.delete" if v.is_u64() && v.as_u64() == self.media.confirm_rule => {
                self.recording(json!({"op":"delete_rule","id":v}));
            }
            _ => {}
        }
    }
}

#[test]
fn game_picker_keeps_both_grants_off_and_rejects_stale_file_choices() {
    let mut a = App::new(false, "ru");
    a.media.state = json!({"revision":1,"video":{"width":1920,"height":1080,"fps":60,"kbps":20000,"encoder":"hardware"},
        "replayBudget":{"ram_bytes":100663296,"padding_seconds":2},
        "rules":{"valid":true,"items":[],"games":{"name":"Sample","files":[{"token":88,"app":"bin\\sample.exe"}]}}});
    a.show(Panel::Rules);
    let activate = |a: &mut App, id: &str| {
        let frame = a.layout(832, 520, 96);
        let action = frame.find(id).unwrap_or_else(|| panic!("Missing {id}"));
        assert!(action.enabled);
        a.activate(action);
    };
    activate(&mut a, "rule.game.88");
    let r = a.rule_payload().unwrap();
    assert_eq!(r["op"], "add_game");
    assert_eq!(r["token"], 88);
    assert_eq!(r["choices"]["name"], "Sample");
    assert_eq!(r["choices"]["audio"], false);
    assert_eq!(r["choices"]["enabled"], false);
    assert_eq!(r["choices"]["fullscreen"], true);
    assert_eq!(
        r["choices"]["profile"]["replay"],
        json!({"storage":"ssd","seconds":120,"also_record":false})
    );
    activate(&mut a, "rule.auto");
    activate(&mut a, "rule.audio");
    activate(&mut a, "rule.mode.2");
    activate(&mut a, "rule.storage.1");
    a.fields.insert("rule.seconds".into(), "60".into());
    assert!(a.rule_payload().is_none());
    activate(&mut a, "rule.quality.1");
    let r = a.rule_payload().unwrap();
    assert_eq!(r["choices"]["profile"]["video"]["height"], 720);
    assert_eq!(r["choices"]["profile"]["replay"]["also_record"], true);
    activate(&mut a, "rule.mode.1");
    assert!(a.rule_payload().unwrap()["choices"]["profile"]["replay"].is_null());
    activate(&mut a, "rule.exclude");
    let excluded = a.rule_payload().unwrap();
    assert_eq!(excluded["choices"]["excluded"], true);
    assert_eq!(excluded["choices"]["audio"], false);
    assert_eq!(excluded["choices"]["enabled"], false);
    activate(&mut a, "rule.exclude");
    assert!(!a.media.rule.auto && !a.media.rule.audio);
    a.media.state["rules"]["games"]["files"][0]["token"] = json!(89);
    assert!(a.rule_payload().is_none());
}
