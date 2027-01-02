//! Per-user presentation settings. Never written into the sealed controller profile.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;

const FILE: &str = "silune-ui.json";
const MAX_BYTES: u64 = 8192;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Language {
    Auto,
    En,
    Ru,
    De,
    Es,
    Fr,
    Pt,
    It,
    Zh,
    Ko,
    Ja,
    Tr,
}

// Accepted only from existing preference files, for rollback to older builds.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum LegacyMouseTheme {
    Auto,
    Generic,
    Ulx,
    Superlight,
    Viper,
    Zowie,
    Pulsar,
    Lamzu,
    Rival,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum CompactSize {
    Nano,
    Mini,
    Compact,
}

/// Optional keys are absent on upgrade, keeping old installations in their
/// original language. Only the welcome flow opts into the Windows locale.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Preferences {
    still: bool,
    pub(super) opaque: bool,
    #[serde(default)]
    pause_wave: bool,
    #[serde(default = "default_scale")]
    scale: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    lang: Option<Language>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) onboarded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) show_trigger: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) start_trigger: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    compact_size: Option<CompactSize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mouse_theme: Option<LegacyMouseTheme>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ui_sounds: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sound_volume: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    replay_volume: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    save_notices: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    minimize_to_tray: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    high_contrast: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transparency: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recent_commands: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scene_layers_left: Option<bool>,
}

fn default_scale() -> u8 {
    100
}

impl Preferences {
    fn for_editor(&self) -> Value {
        let mut data = json!(self);
        if let Some(fields) = data.as_object_mut() {
            fields.remove("mouseTheme");
        }
        data
    }

    pub(super) fn initial(&self) -> Value {
        let mut data = self.for_editor();
        data["soundVolume"] = json!(self.sound_volume.unwrap_or(50));
        data
    }

    pub(super) fn valid(&self) -> bool {
        (self.start_trigger != Some(true) || self.show_trigger == Some(true))
            && matches!(self.scale, 90 | 100 | 110)
            && self.sound_volume.is_none_or(|v| v <= 100)
            && self.replay_volume.is_none_or(|v| v <= 100)
            && self.transparency.is_none_or(|v| v <= 100)
            && self.recent_commands.as_ref().is_none_or(|list| {
                list.len() <= 8
                    && list
                        .iter()
                        .all(|key| key.chars().count() <= 64 && !key.chars().any(char::is_control))
            })
    }

    fn read(path: &Path) -> Option<Self> {
        let bytes = crate::safeio::read_limited(path, MAX_BYTES, false).ok()?;
        serde_json::from_slice(&bytes).ok().filter(Self::valid)
    }

    pub(super) fn load(dir: &Path) -> Self {
        Self::read(&dir.join(FILE)).unwrap_or(Self {
            still: false,
            opaque: false,
            pause_wave: false,
            scale: default_scale(),
            lang: None,
            onboarded: None,
            show_trigger: None,
            start_trigger: None,
            compact_size: None,
            mouse_theme: None,
            ui_sounds: None,
            sound_volume: None,
            replay_volume: None,
            save_notices: None,
            minimize_to_tray: None,
            high_contrast: None,
            transparency: None,
            recent_commands: None,
            scene_layers_left: None,
        })
    }

    /// Only the first ordinary launch opts in to following Windows. Persist
    /// before the tour so closing it without editing a preference is enough.
    pub(super) fn initialize_language(dir: &Path) -> std::io::Result<bool> {
        let path = dir.join(FILE);
        if path.try_exists()? {
            return Ok(false);
        }
        let mut prefs = Self::load(dir);
        prefs.lang = Some(Language::Auto);
        std::fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut temp, &prefs)?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(path).map_err(|e| e.error)?;
        Ok(true)
    }

    pub(super) fn save(dir: &Path, value: &Value) -> Result<Value, String> {
        let mut prefs: Self =
            serde_json::from_value(value.clone()).map_err(|_| "Проверьте параметры окна.")?;
        if value.get("mouseTheme").is_some() {
            return Err("Проверьте параметры окна.".into());
        }
        if !prefs.valid() {
            return Err("Проверьте масштаб и громкость.".into());
        }
        // The retired preference stays on disk only when it was already there.
        prefs.mouse_theme = Self::read(&dir.join(FILE)).and_then(|saved| saved.mouse_theme);
        let bytes = serde_json::to_vec(&prefs).map_err(|_| "Проверьте параметры окна.")?;
        crate::config::replace_file(&dir.join(FILE), &bytes)
            .map_err(|_| "Не удалось записать параметры окна.")?;
        Ok(prefs.for_editor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welcome_persists_auto_before_the_tour_and_preserves_legacy_choices() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        assert!(Preferences::initialize_language(dir.path()).unwrap());
        let mut prefs = Preferences::load(dir.path()).initial();
        assert_eq!(prefs["lang"], "auto");
        prefs["onboarded"] = json!(true);
        Preferences::save(dir.path(), &prefs).unwrap();
        assert_eq!(Preferences::load(dir.path()).initial()["lang"], "auto");
        for existing in [
            r#"{"still":true,"opaque":true}"#,
            r#"{"still":false,"opaque":false,"lang":"fr"}"#,
            "{broken",
        ] {
            std::fs::write(&path, existing).unwrap();
            assert!(!Preferences::initialize_language(dir.path()).unwrap());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), existing);
        }
    }

    #[test]
    fn layer_panel_position_is_optional_and_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut prefs = json!({"still":false,"opaque":true,"scale":90,"lang":"de"});
        Preferences::save(dir.path(), &prefs).unwrap();
        assert!(Preferences::load(dir.path())
            .initial()
            .get("sceneLayersLeft")
            .is_none());
        for left in [true, false] {
            prefs["sceneLayersLeft"] = json!(left);
            Preferences::save(dir.path(), &prefs).unwrap();
            let reloaded = Preferences::load(dir.path()).initial();
            assert_eq!(reloaded["sceneLayersLeft"], left);
            assert_eq!(reloaded["lang"], "de");
            assert_eq!(reloaded["scale"], 90);
        }
    }

    #[test]
    fn showing_tools_never_arms_a_controller_session() {
        let dir = tempfile::tempdir().unwrap();
        let startup = || super::super::controller_on_launch(dir.path());
        assert!(!startup());
        let mut prefs = json!({"still":false,"opaque":false,"onboarded":true});
        Preferences::save(dir.path(), &prefs).unwrap();
        assert!(!startup());
        prefs["showTrigger"] = json!(true);
        Preferences::save(dir.path(), &prefs).unwrap();
        assert!(!startup());
        prefs["startTrigger"] = json!(true);
        Preferences::save(dir.path(), &prefs).unwrap();
        assert!(startup());
        prefs["showTrigger"] = json!(false);
        assert!(Preferences::save(dir.path(), &prefs).is_err());
        prefs["startTrigger"] = json!(false);
        Preferences::save(dir.path(), &prefs).unwrap();
        assert!(!startup());
        std::fs::write(dir.path().join(FILE), b"{").unwrap();
        assert!(!startup());
    }

    #[test]
    fn retired_viewer_setting_is_private_to_the_legacy_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(FILE);
        let legacy = br#"{"still":true,"opaque":true,"scale":90,"mouseTheme":"ulx","lang":"fr"}"#;
        std::fs::write(&file, legacy).unwrap();
        let mut ui = Preferences::load(tmp.path()).initial();
        assert_eq!(std::fs::read(&file).unwrap(), legacy);
        assert_eq!(ui["lang"], "fr");
        assert_eq!(ui["scale"], 90);
        assert!(ui.get("mouseTheme").is_none());
        ui["soundVolume"] = json!(32);
        assert_eq!(Preferences::save(tmp.path(), &ui).unwrap(), ui);
        ui["mouseTheme"] = json!("viper");
        assert!(Preferences::save(tmp.path(), &ui).is_err());
        let saved = json!(Preferences::load(tmp.path()));
        assert_eq!(saved["mouseTheme"], "ulx");
        assert_eq!(saved["soundVolume"], 32);
    }

    #[test]
    fn keeps_legacy_values_and_round_trips_new_preferences() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(FILE);
        std::fs::write(&file, br#"{"still":true,"opaque":true,"scale":90}"#).unwrap();
        let legacy = json!(Preferences::load(tmp.path()));
        assert_eq!(Preferences::load(tmp.path()).initial()["soundVolume"], 50);
        assert!(legacy.get("minimizeToTray").is_none());
        assert!(legacy.get("replayVolume").is_none());
        assert!(legacy.get("saveNotices").is_none());
        assert!(legacy.get("lang").is_none());
        assert_eq!(legacy["still"], true);
        assert_eq!(legacy["scale"], 90);
        let mut prefs = legacy;
        for language in [
            "auto", "en", "ru", "de", "es", "fr", "pt", "it", "zh", "ko", "ja", "tr",
        ] {
            prefs["lang"] = json!(language);
            Preferences::save(tmp.path(), &prefs).unwrap();
            assert_eq!(json!(Preferences::load(tmp.path())), prefs);
        }
        prefs["lang"] = json!("en");
        prefs["onboarded"] = json!(true);
        prefs["uiSounds"] = json!(false);
        prefs["soundVolume"] = json!(65);
        prefs["replayVolume"] = json!(15);
        prefs["saveNotices"] = json!(false);
        prefs["minimizeToTray"] = json!(true);
        prefs["compactSize"] = json!("nano");
        Preferences::save(tmp.path(), &prefs).unwrap();
        for (key, bad) in [
            ("lang", json!("unknown")),
            ("replayVolume", json!(101)),
            ("replayVolume", json!(-1)),
            ("saveNotices", json!(1)),
            ("minimizeToTray", json!(1)),
            ("soundVolume", json!(101)),
            ("soundVolume", json!(-1)),
            ("compactSize", json!("unknown")),
            ("mouseTheme", json!("file:///local")),
            ("uiSounds", json!(1)),
        ] {
            let mut candidate = prefs.clone();
            candidate[key] = bad;
            assert!(Preferences::save(tmp.path(), &candidate).is_err());
        }
        assert_eq!(json!(Preferences::load(tmp.path())), prefs);
        std::fs::write(file, vec![b' '; (MAX_BYTES + 1) as usize]).unwrap();
        assert_eq!(Preferences::load(tmp.path()).scale, 100);
    }
}
