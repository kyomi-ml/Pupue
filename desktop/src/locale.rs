use serde_json::Value;
use std::collections::HashMap;

pub const LANGUAGES: [(&str, &str); 11] = [
    ("auto", "Windows"),
    ("ru", "Русский"),
    ("en", "English"),
    ("de", "Deutsch"),
    ("fr", "Français"),
    ("es", "Español"),
    ("pt", "Português"),
    ("tr", "Türkçe"),
    ("zh", "简体中文"),
    ("ko", "한국어"),
    ("ja", "日本語"),
];

fn catalogue(code: &str) -> HashMap<String, Value> {
    macro_rules! strings {
        ($code:literal) => {
            include_str!(concat!("../locales/", $code, ".json"))
        };
    }
    let data = match code {
        "ru" => strings!("ru"),
        "de" => strings!("de"),
        "fr" => strings!("fr"),
        "es" => strings!("es"),
        "pt" => strings!("pt"),
        "tr" => strings!("tr"),
        "zh" => strings!("zh"),
        "ko" => strings!("ko"),
        "ja" => strings!("ja"),
        _ => strings!("en"),
    };
    serde_json::from_str(data).unwrap_or_default()
}
pub fn system() -> String {
    let mut name = [0u16; 85];
    // SAFETY: the generated binding passes the output slice length.
    let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut name) } as usize;
    String::from_utf16_lossy(&name[..n.saturating_sub(1)])
        .split('-')
        .next()
        .unwrap_or("en")
        .to_ascii_lowercase()
}
pub struct Locale {
    pub code: String,
    system: String,
    labels: HashMap<String, Value>,
}
impl Locale {
    pub fn new(system: &str) -> Self {
        Self {
            code: "ru".into(),
            system: system.to_string(),
            labels: catalogue("ru"),
        }
    }
    pub fn update(&mut self, prefs: &Value, first: bool) {
        let choice = prefs["lang"]
            .as_str()
            .unwrap_or(if first { "auto" } else { "ru" });
        let code = if choice == "auto" {
            &self.system
        } else {
            choice
        };
        let code = LANGUAGES[1..]
            .iter()
            .find(|(k, _)| *k == code)
            .map_or("en", |x| x.0);
        if code != self.code {
            self.labels = catalogue(code);
            self.code = code.into();
        }
    }
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.labels.get(key).and_then(Value::as_str).unwrap_or(key)
    }
    pub fn list<'a>(&'a self, key: &str, i: usize) -> &'a str {
        self.labels
            .get(key)
            .and_then(|v| v[i].as_str())
            .unwrap_or_default()
    }
    pub fn name(&self) -> &str {
        LANGUAGES
            .iter()
            .find(|(k, _)| *k == self.code)
            .map_or("English", |x| x.1)
    }
    pub fn ru(&self) -> bool {
        self.code == "ru"
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn complete_catalogues() {
        let standard = catalogue("ru");
        assert!(standard.len() > 190);
        for &(key, _) in &LANGUAGES[1..] {
            let labels = catalogue(key);
            for id in standard.keys() {
                assert!(labels.contains_key(id), "{key} missing {id}");
            }
        }
    }
    #[test]
    fn preserve_existing_language() {
        let mut l = Locale::new("de");
        l.update(&Value::Null, false);
        assert!(l.ru());
        l.update(&Value::Null, true);
        assert_eq!(l.code, "de");
        l.update(&serde_json::json!({"lang":"it"}), false);
        assert_eq!(l.code, "en");
    }
}
