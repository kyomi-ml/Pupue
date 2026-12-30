//! Rules only ever copy a specific selected window. Recording audio and
//! automatic starts are two independent opt-ins.
use super::*;

#[derive(Default)]
pub(crate) struct RuleForm {
    pub id: Option<u64>,
    pub source: Value,
    pub name: String,
    pub auto: bool,
    pub audio: bool,
    pub until_close: bool,
}

impl App {
    pub(crate) fn rules_ready(&self) -> bool {
        !self.media.busy()
            && self.media.state["rules"]["valid"] == true
            && ["add_rule", "edit_rule", "delete_rule", "retry_rules"]
                .iter()
                .all(|op| !self.pending("recording", op))
    }
    pub(crate) fn rule_payload(&self) -> Option<Value> {
        if !self.rules_ready() {
            return None;
        }
        let form = &self.media.rule;
        let name = self.field("rule.name").trim();
        let delay = n(&self.number("rule.delay"));
        let away = if form.until_close {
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
        let choices =
            json!({"name":name,"delay":delay,"away":away,"enabled":form.auto,"audio":form.audio});
        let d = &self.media.state;
        if let Some(id) = form.id {
            rows(&d["rules"]["items"])
                .iter()
                .any(|r| r["id"] == id)
                .then(|| json!({"op":"edit_rule","id":id,"choices":choices}))
        } else {
            (d["source"]["window"] == true
                && form.source.is_u64()
                && d["source"]["key"] == form.source)
                .then(|| json!({"op":"add_rule","source":form.source,"choices":choices}))
        }
    }
    pub(super) fn rule_do(&mut self, k: &str, v: Value) {
        if !self.rules_ready() {
            return;
        }
        let d = &self.media.state;
        match k {
            "rule.open" => {
                let item = if v.is_null() {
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
                let away = n(&choices["away"]);
                self.media.rule = RuleForm {
                    id: v.as_u64(),
                    name: item["app"]
                        .as_str()
                        .unwrap_or(s(&d["source"]["label"]))
                        .to_owned(),
                    source: d["source"]["key"].clone(),
                    auto: choices["enabled"] == true,
                    audio: choices["audio"] == true,
                    until_close: away == 0,
                };
                self.fields
                    .insert("rule.name".into(), s(&choices["name"]).to_string());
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
            "rule.auto" => self.media.rule.auto = !self.media.rule.auto,
            "rule.audio" => self.media.rule.audio = !self.media.rule.audio,
            "rule.close" => self.media.rule.until_close = !self.media.rule.until_close,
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
