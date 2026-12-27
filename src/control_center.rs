//! Native Win32 Control Center for Silune settings.
//!
//! A compact top-level window edits the trigger and aim values that used to
//! require hand-editing config.json. The window owns no HID or capture state:
//! it validates a draft, merges edits into the latest disk revision and
//! returns ControlOutcome::Saved so the runtime can refresh its own state.
//!
//! Form <-> config conversion lives in pure functions (FormValues), so the
//! important logic is unit-testable without a display. The Win32 layer below
//! only creates controls, reads them, shows message boxes and pumps messages.

use serde_json::{json, Map, Value};

use crate::config::{self, Config};

mod editor;
mod presets;
pub use editor::{
    editor_schema, editor_values, save_edits, EditConflict, EditOutcome, EditResolution,
};
pub use presets::profile_command;

/// Runtime state shown in the status strip; supplied by the runner.
///
/// aim_capable is true only when the connected board advertises the aim-move
/// capability. It is advisory: a saved profile may be intended for another
/// board, so a mismatch is reported as a warning and never blocks saving.
#[derive(Debug, Clone, Default)]
pub struct ControlCenterContext {
    /// False for the autonomous editor, which has not polled the device.
    pub board_checked: bool,
    pub connected: bool,
    pub firmware: Option<u8>,
    pub protocol: Option<u8>,
    pub paused: bool,
    pub trigger_on: bool,
    pub aim_active: bool,
    pub aim_capable: bool,
}

/// Result of closing the Control Center.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlOutcome {
    Cancelled,
    Saved,
}

/// Open the modal Control Center, edit cfg in place and save on confirmation.
///
/// The window is modal only in the sense that it runs its own message loop on
/// the calling thread. It never opens HID handles or starts threads.
///
/// On success the caller's cfg is replaced with the saved copy. On Cancel,
/// Esc, WM_CLOSE or any error the original cfg is left untouched. A save
/// failure (for example a write error or an invalid profile seal) is shown to
/// the user and keeps the window open with the typed values intact.
#[cfg(windows)]
pub fn open(cfg: &mut Config, ctx: &ControlCenterContext) -> Result<ControlOutcome, String> {
    platform::open(cfg, ctx)
}

/// Non-Windows stub: the Control Center is a Win32 window.
#[cfg(not(windows))]
pub fn open(_cfg: &mut Config, _ctx: &ControlCenterContext) -> Result<ControlOutcome, String> {
    Err("Control Center доступен только в Windows".to_string())
}

// ---------------------------------------------------------------------------
// Field model
// ---------------------------------------------------------------------------

const MAX_WARNINGS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Trigger,
    Aim,
}

/// How a field is displayed and what JSON type it writes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Check,
    Int,
    Float,
    Text,
    /// "R,G,B" text -> JSON [r, g, b].
    Rgb,
    /// "H,S,V" text -> JSON [h, s, v].
    Hsv,
    /// One of a fixed set of strings (combo box).
    Choice(&'static [&'static str]),
    /// One of a fixed set of integers (combo box).
    IntChoice(&'static [i64]),
}

struct FieldSpec {
    key: &'static str,
    label: &'static str,
    /// Shown in the hint line while the field has focus: key + meaning + range.
    hint: &'static str,
    kind: Kind,
    section: Section,
    row: u8,
    col: u8,
}

const GATE_BUTTON_CHOICES: [&str; 15] = [
    "xbutton2", "xbutton1", "middle", "right", "left", "lalt", "lshift", "none", "ralt", "alt",
    "rshift", "shift", "lctrl", "rctrl", "ctrl",
];

/// Declarative field table, in tab / creation order (row-major per section).
/// A row with a single field stretches that field across the whole column.
const FIELDS: &[FieldSpec] = &[
    // ---- Trigger (left column) ------------------------------------------
    FieldSpec {
        key: "capture_fps",
        label: "FPS захвата",
        hint: "capture_fps · частота захвата: 30, 60, 75, 90, 120, 144, 240",
        kind: Kind::IntChoice(&config::CAPTURE_RATES),
        section: Section::Trigger,
        row: 0,
        col: 0,
    },
    FieldSpec {
        key: "trigger_mode",
        label: "Режим триггера",
        hint: "trigger_mode · edge — срабатывание по фронту; hold — удержание",
        kind: Kind::Choice(config::TRIGGER_MODES),
        section: Section::Trigger,
        row: 0,
        col: 1,
    },
    FieldSpec {
        key: "gate_button",
        label: "Кнопка-гейт",
        hint: "gate_button · кнопка мыши, Alt, Shift, Ctrl или none",
        kind: Kind::Choice(&GATE_BUTTON_CHOICES),
        section: Section::Trigger,
        row: 1,
        col: 0,
    },
    FieldSpec {
        key: "always_enabled",
        label: "Всегда включён",
        hint: "always_enabled · триггер всегда активен, без кнопки-гейта",
        kind: Kind::Check,
        section: Section::Trigger,
        row: 1,
        col: 1,
    },
    FieldSpec {
        key: "trigger_ttl_ms",
        label: "TTL триггера, мс",
        hint: "trigger_ttl_ms · 50…5000 мс; время жизни импульса триггера",
        kind: Kind::Int,
        section: Section::Trigger,
        row: 2,
        col: 0,
    },
    FieldSpec {
        key: "hold_click_interval_ms",
        label: "Интервал клика, мс",
        hint: "hold_click_interval_ms · 0…60000 мс; интервал кликов в режиме hold",
        kind: Kind::Int,
        section: Section::Trigger,
        row: 2,
        col: 1,
    },
    FieldSpec {
        key: "color",
        label: "Цвет цели (R,G,B)",
        hint: "color · цвет цели R,G,B (0–255), например 250,100,250",
        kind: Kind::Rgb,
        section: Section::Trigger,
        row: 3,
        col: 0,
    },
    FieldSpec {
        key: "color_tolerance",
        label: "Допуск цвета",
        hint: "color_tolerance · 0…255; допуск по каналу цвета",
        kind: Kind::Int,
        section: Section::Trigger,
        row: 4,
        col: 0,
    },
    FieldSpec {
        key: "monitor",
        label: "Монитор",
        hint: "monitor · 1…16; номер монитора для захвата",
        kind: Kind::Int,
        section: Section::Trigger,
        row: 4,
        col: 1,
    },
    FieldSpec {
        key: "zone_width",
        label: "Ширина зоны, px",
        hint: "zone_width · 0…4096 px, 0 — автоматическая ширина 5 px",
        kind: Kind::Int,
        section: Section::Trigger,
        row: 5,
        col: 0,
    },
    FieldSpec {
        key: "zone_height",
        label: "Высота зоны, px",
        hint: "zone_height · 0…4096 px, 0 — автоматическая высота 10 px",
        kind: Kind::Int,
        section: Section::Trigger,
        row: 5,
        col: 1,
    },
    FieldSpec {
        key: "zone_offset_x",
        label: "Смещение X, px",
        hint: "zone_offset_x · −10000…10000 px; сдвиг зоны от центра",
        kind: Kind::Int,
        section: Section::Trigger,
        row: 6,
        col: 0,
    },
    FieldSpec {
        key: "zone_offset_y",
        label: "Смещение Y, px",
        hint: "zone_offset_y · −10000…10000 px; сдвиг зоны от центра",
        kind: Kind::Int,
        section: Section::Trigger,
        row: 6,
        col: 1,
    },
    // ---- Aim (right column) ---------------------------------------------
    FieldSpec {
        key: "aim_enabled",
        label: "Aim включён",
        hint: "aim_enabled · включить aim; нужна плата с CAP_AIM_MOVE (прошивка v8+)",
        kind: Kind::Check,
        section: Section::Aim,
        row: 0,
        col: 0,
    },
    FieldSpec {
        key: "aim_recoil_enabled",
        label: "Recoil включён",
        hint: "aim_recoil_enabled · включить компенсацию отдачи",
        kind: Kind::Check,
        section: Section::Aim,
        row: 0,
        col: 1,
    },
    FieldSpec {
        key: "aim_recoil_mode",
        label: "Режим recoil",
        hint: "aim_recoil_mode · move — отдача двигает прицел; offset — смещает захват",
        kind: Kind::Choice(config::RECOIL_MODES),
        section: Section::Aim,
        row: 1,
        col: 0,
    },
    FieldSpec {
        key: "aim_max_fps",
        label: "Макс. FPS",
        hint: "aim_max_fps · 1…240; максимум aim-циклов в секунду",
        kind: Kind::Int,
        section: Section::Aim,
        row: 1,
        col: 1,
    },
    FieldSpec {
        key: "aim_speed",
        label: "Скорость aim",
        hint: "aim_speed · 0.05…10.0; скорость наведения",
        kind: Kind::Float,
        section: Section::Aim,
        row: 2,
        col: 0,
    },
    FieldSpec {
        key: "aim_smoothing_factor",
        label: "Сглаживание",
        hint: "aim_smoothing_factor · 0.0…1.0; сглаживание движения",
        kind: Kind::Float,
        section: Section::Aim,
        row: 2,
        col: 1,
    },
    FieldSpec {
        key: "aim_y_speed_multiplier",
        label: "Множитель Y",
        hint: "aim_y_speed_multiplier · 0.05…10.0; множитель скорости по Y",
        kind: Kind::Float,
        section: Section::Aim,
        row: 3,
        col: 0,
    },
    FieldSpec {
        key: "aim_height",
        label: "Высота цели",
        hint: "aim_height · 0.0…1.0; 1.0 — верх цели, 0.0 — низ",
        kind: Kind::Float,
        section: Section::Aim,
        row: 3,
        col: 1,
    },
    FieldSpec {
        key: "aim_capture_fov_x",
        label: "FOV захвата X",
        hint: "aim_capture_fov_x · 32…1024 px; ширина области захвата",
        kind: Kind::Int,
        section: Section::Aim,
        row: 4,
        col: 0,
    },
    FieldSpec {
        key: "aim_capture_fov_y",
        label: "FOV захвата Y",
        hint: "aim_capture_fov_y · 32…1024 px; высота области захвата",
        kind: Kind::Int,
        section: Section::Aim,
        row: 4,
        col: 1,
    },
    FieldSpec {
        key: "aim_fov_x",
        label: "FOV прицела X",
        hint: "aim_fov_x · 0…2048 px; ширина зоны прицеливания",
        kind: Kind::Int,
        section: Section::Aim,
        row: 5,
        col: 0,
    },
    FieldSpec {
        key: "aim_fov_y",
        label: "FOV прицела Y",
        hint: "aim_fov_y · 0…2048 px; высота зоны прицеливания",
        kind: Kind::Int,
        section: Section::Aim,
        row: 5,
        col: 1,
    },
    FieldSpec {
        key: "aim_screen_center_offset",
        label: "Смещение центра",
        hint:
            "aim_screen_center_offset · −10000…10000; положительное значение сдвигает захват вверх",
        kind: Kind::Int,
        section: Section::Aim,
        row: 6,
        col: 0,
    },
    FieldSpec {
        key: "aim_group_x",
        label: "Группировка X",
        hint: "aim_group_x · 1…15; порог группировки целей по X",
        kind: Kind::Int,
        section: Section::Aim,
        row: 6,
        col: 1,
    },
    FieldSpec {
        key: "aim_group_y",
        label: "Группировка Y",
        hint: "aim_group_y · 1…15; порог группировки целей по Y",
        kind: Kind::Int,
        section: Section::Aim,
        row: 7,
        col: 0,
    },
    FieldSpec {
        key: "aim_toggle_key",
        label: "Клавиша toggle",
        hint:
            "aim_toggle_key · клавиша переключения (f2, xbutton2, ctrl+key); off/пусто — выключено",
        kind: Kind::Text,
        section: Section::Aim,
        row: 7,
        col: 1,
    },
    FieldSpec {
        key: "aim_hold_keys",
        label: "Клавиши hold",
        hint:
            "aim_hold_keys · клавиши удержания через запятую (rmb, xbutton2, shift+a); off — всегда",
        kind: Kind::Text,
        section: Section::Aim,
        row: 8,
        col: 0,
    },
    FieldSpec {
        key: "aim_recoil_x",
        label: "Откат X",
        hint: "aim_recoil_x · −5000.0…5000.0; сила отдачи по X",
        kind: Kind::Float,
        section: Section::Aim,
        row: 8,
        col: 1,
    },
    FieldSpec {
        key: "aim_recoil_y",
        label: "Откат Y",
        hint: "aim_recoil_y · −5000.0…5000.0; сила отдачи по Y",
        kind: Kind::Float,
        section: Section::Aim,
        row: 9,
        col: 0,
    },
    FieldSpec {
        key: "aim_recoil_max_offset",
        label: "Макс. откат",
        hint: "aim_recoil_max_offset · 0…500; максимальное смещение отдачи",
        kind: Kind::Int,
        section: Section::Aim,
        row: 9,
        col: 1,
    },
    FieldSpec {
        key: "aim_recoil_recover",
        label: "Восстановление",
        hint: "aim_recoil_recover · 0.0…5000.0; скорость восстановления",
        kind: Kind::Float,
        section: Section::Aim,
        row: 10,
        col: 0,
    },
    FieldSpec {
        key: "aim_lower_color",
        label: "Нижний HSV (H,S,V)",
        hint: "aim_lower_color · нижний порог HSV: H 0–179, S 0–255, V 0–255",
        kind: Kind::Hsv,
        section: Section::Aim,
        row: 11,
        col: 0,
    },
    FieldSpec {
        key: "aim_upper_color",
        label: "Верхний HSV (H,S,V)",
        hint: "aim_upper_color · верхний порог HSV: H 0–179, S 0–255, V 0–255",
        kind: Kind::Hsv,
        section: Section::Aim,
        row: 12,
        col: 0,
    },
];

/// One control value in the form model.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Input {
    Check(bool),
    Text(String),
}

impl Input {
    fn text(&self) -> &str {
        match self {
            Input::Text(text) => text,
            Input::Check(_) => "",
        }
    }

    fn checked(&self) -> bool {
        matches!(self, Input::Check(true))
    }
}

/// Values of every field in FIELDS order. This is what the controls show and
/// what the user confirms; nothing here touches Config until commit_candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FormValues {
    values: Vec<Input>,
}

impl FormValues {
    /// Read a form model from cfg using the public accessors. Missing or
    /// mistyped values fall back to config::DEFAULTS so the window always
    /// opens with usable, correctly typed text.
    fn from_config(cfg: &Config) -> Self {
        let values = FIELDS
            .iter()
            .map(|spec| {
                let key = spec.key;
                match spec.kind {
                    Kind::Check => {
                        Input::Check(cfg.get_bool(key).unwrap_or_else(|| default_bool(key)))
                    }
                    Kind::Int | Kind::IntChoice(_) => Input::Text(
                        cfg.get_i64(key)
                            .or_else(|| default_i64(key))
                            .unwrap_or(0)
                            .to_string(),
                    ),
                    Kind::Float => Input::Text(format_float(
                        cfg.get_f64(key).or_else(|| default_f64(key)).unwrap_or(0.0),
                    )),
                    Kind::Text | Kind::Choice(_) => Input::Text(
                        cfg.get_str(key)
                            .map(str::to_string)
                            .unwrap_or_else(|| default_str(key)),
                    ),
                    Kind::Rgb => {
                        let rgb = config::parse_color(cfg.get(key), default_triplet(key));
                        Input::Text(format!("{}, {}, {}", rgb[0], rgb[1], rgb[2]))
                    }
                    Kind::Hsv => Input::Text(format_triplet(cfg.get(key), default_triplet(key))),
                }
            })
            .collect();
        Self { values }
    }

    /// Build a new data map from base, writing every field in the JSON type
    /// its config key expects. Fields whose text cannot be parsed are NOT
    /// overwritten (the previous value from base is kept) and a warning is
    /// added instead. validate() is called by the caller on the returned map.
    fn to_data(&self, base: &Map<String, Value>) -> (Map<String, Value>, Vec<String>) {
        let mut data = base.clone();
        let mut warnings: Vec<String> = Vec::new();
        for (spec, input) in FIELDS.iter().zip(&self.values) {
            let key = spec.key;
            if spec.kind == Kind::Check {
                if let Input::Check(checked) = input {
                    data.insert(key.to_string(), Value::Bool(*checked));
                }
                continue;
            }
            let Input::Text(text) = input else {
                continue;
            };
            match spec.kind {
                Kind::Check => {}
                Kind::Int => match parse_int(text) {
                    Ok(value) => {
                        data.insert(key.to_string(), Value::from(value));
                    }
                    Err(message) => {
                        warnings.push(format!("{key}: {message} — оставлено прежнее значение"))
                    }
                },
                Kind::Float => match parse_float(text) {
                    Ok(value) => {
                        data.insert(key.to_string(), Value::from(value));
                    }
                    Err(message) => {
                        warnings.push(format!("{key}: {message} — оставлено прежнее значение"))
                    }
                },
                Kind::Text => {
                    data.insert(key.to_string(), Value::String(text.trim().to_string()));
                }
                Kind::Choice(allowed) => {
                    let value = text.trim();
                    if allowed.contains(&value)
                        || (key == "gate_button"
                            && crate::profiles::gate_info(value)
                                != crate::profiles::GateInfo::Invalid)
                    {
                        data.insert(key.to_string(), Value::String(value.to_string()));
                    } else {
                        warnings.push(format!(
                            "{key}: «{value}» не из списка {} — оставлено прежнее значение",
                            allowed.join(", ")
                        ));
                    }
                }
                Kind::IntChoice(allowed) => match parse_int(text) {
                    Ok(value) if allowed.contains(&value) => {
                        data.insert(key.to_string(), Value::from(value));
                    }
                    Ok(value) => warnings.push(format!(
                        "{key}: {value} не из списка {} — оставлено прежнее значение",
                        join_i64(allowed)
                    )),
                    Err(message) => {
                        warnings.push(format!("{key}: {message} — оставлено прежнее значение"))
                    }
                },
                Kind::Rgb => match parse_triplet(text) {
                    Ok(raw) => {
                        let clamped = [
                            raw[0].clamp(0, 255),
                            raw[1].clamp(0, 255),
                            raw[2].clamp(0, 255),
                        ];
                        if clamped != raw {
                            warnings.push(format!(
                                "{key}: {} вне 0–255 — ограничено до {}",
                                triplet_text(raw),
                                triplet_text(clamped)
                            ));
                        }
                        data.insert(key.to_string(), json!(clamped));
                    }
                    Err(message) => {
                        warnings.push(format!("{key}: {message} — оставлено прежнее значение"))
                    }
                },
                Kind::Hsv => match parse_triplet(text) {
                    Ok(raw) => {
                        let clamped = [
                            raw[0].clamp(0, 179),
                            raw[1].clamp(0, 255),
                            raw[2].clamp(0, 255),
                        ];
                        if clamped != raw {
                            warnings.push(format!(
                                "{key}: {} вне диапазона H 0–179, S/V 0–255 — ограничено до {}",
                                triplet_text(raw),
                                triplet_text(clamped)
                            ));
                        }
                        data.insert(key.to_string(), json!(clamped));
                    }
                    Err(message) => {
                        warnings.push(format!("{key}: {message} — оставлено прежнее значение"))
                    }
                },
            }
        }
        (data, warnings)
    }
}

#[cfg(test)]
impl FormValues {
    fn index_of(key: &str) -> usize {
        FIELDS
            .iter()
            .position(|field| field.key == key)
            .unwrap_or_else(|| panic!("unknown field {key}"))
    }

    fn text_of(&self, key: &str) -> &str {
        self.values[Self::index_of(key)].text()
    }

    fn checked_of(&self, key: &str) -> bool {
        self.values[Self::index_of(key)].checked()
    }

    fn set_text(&mut self, key: &str, text: &str) {
        let index = Self::index_of(key);
        self.values[index] = Input::Text(text.to_string());
    }

    fn set_check(&mut self, key: &str, checked: bool) {
        let index = Self::index_of(key);
        self.values[index] = Input::Check(checked);
    }
}

fn default_bool(key: &str) -> bool {
    config::DEFAULTS
        .get(key)
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn default_i64(key: &str) -> Option<i64> {
    config::DEFAULTS.get(key).and_then(Value::as_i64)
}

fn default_f64(key: &str) -> Option<f64> {
    config::DEFAULTS.get(key).and_then(Value::as_f64)
}

fn default_str(key: &str) -> String {
    config::DEFAULTS
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn default_triplet(key: &str) -> [i64; 3] {
    let mut out = [0i64; 3];
    if let Some(Value::Array(items)) = config::DEFAULTS.get(key) {
        for (slot, item) in out.iter_mut().zip(items.iter()) {
            if let Some(value) = item.as_i64() {
                *slot = value;
            }
        }
    }
    out
}

fn format_float(value: f64) -> String {
    // f64 Display gives the shortest text that parses back to the same value.
    format!("{value}")
}

fn format_triplet(value: Option<&Value>, fallback: [i64; 3]) -> String {
    match value {
        Some(Value::Array(items)) if items.len() >= 3 => {
            let mut out = [0i64; 3];
            let mut all_ints = true;
            for (slot, item) in out.iter_mut().zip(items.iter()) {
                match item.as_i64() {
                    Some(number) => *slot = number,
                    None => {
                        all_ints = false;
                        break;
                    }
                }
            }
            if all_ints {
                triplet_text(out)
            } else {
                triplet_text(fallback)
            }
        }
        Some(Value::String(text)) => text.clone(),
        _ => triplet_text(fallback),
    }
}

fn triplet_text(values: [i64; 3]) -> String {
    format!("{}, {}, {}", values[0], values[1], values[2])
}

fn join_i64(values: &[i64]) -> String {
    values
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn parse_int(text: &str) -> Result<i64, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("пустое значение; нужно целое число".to_string());
    }
    trimmed
        .parse::<i64>()
        .map_err(|_| format!("«{trimmed}» — не целое число"))
}

fn parse_float(text: &str) -> Result<f64, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("пустое значение; нужно число".to_string());
    }
    match trimmed.parse::<f64>() {
        Ok(value) if value.is_finite() => Ok(value),
        _ => Err(format!(
            "«{trimmed}» — не число (дробную часть отделяйте точкой)"
        )),
    }
}

fn parse_triplet(text: &str) -> Result<[i64; 3], String> {
    let trimmed = text.trim();
    let parts: Vec<&str> = trimmed.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return Err(format!("«{trimmed}» — нужно три числа через запятую"));
    }
    let mut out = [0i64; 3];
    for (slot, part) in out.iter_mut().zip(parts.iter()) {
        if part.is_empty() {
            return Err(format!("«{trimmed}» — пустое число в тройке"));
        }
        *slot = part
            .parse::<i64>()
            .map_err(|_| format!("«{trimmed}» — не три целых числа через запятую"))?;
    }
    Ok(out)
}

/// Body of a warning list: at most limit bullets plus a tail counter, so a
/// huge validation report cannot turn the confirm box into a wall of text.
fn warnings_body(warnings: &[String], limit: usize) -> String {
    let shown = warnings.len().min(limit);
    let mut body = String::new();
    for warning in &warnings[..shown] {
        body.push_str("• ");
        body.push_str(warning);
        body.push_str("\r\n");
    }
    if warnings.len() > shown {
        body.push_str(&format!(
            "…и ещё {} предупреждений.\r\n",
            warnings.len() - shown
        ));
    }
    body
}

/// Context-dependent advice for the current form values. It is shown next to
/// config::validate warnings and never blocks saving: the profile may be meant
/// for a different board than the one currently connected.
fn advisory_warnings(data: &Map<String, Value>, ctx: &ControlCenterContext) -> Vec<String> {
    let mut warnings = Vec::new();
    let aim_enabled = data
        .get("aim_enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if aim_enabled && ctx.connected && !ctx.aim_capable {
        warnings.push(
            "aim_enabled включён, но подключённая плата не поддерживает aim-move (CAP_AIM_MOVE): runtime не сможет отправлять CMD_AIM_MOVE — перепрошейте плату или выключите aim. Сохранение не блокируется: профиль может быть предназначен для другой платы."
                .to_string(),
        );
    }
    warnings
}

/// Keep the draft and its original revision intact until all choices are
/// confirmed. The callback runs outside ProfileLock and may cancel the save.
fn commit_candidate(
    base: &Config,
    data: Map<String, Value>,
    mut choose_draft: impl FnMut(&EditConflict) -> Option<bool>,
) -> Result<Option<Config>, String> {
    let edits = FIELDS
        .iter()
        .filter_map(|spec| {
            let value = data.get(spec.key)?;
            (base.get(spec.key) != Some(value)).then(|| (spec.key.to_string(), value.clone()))
        })
        .collect();
    let mut resolutions: Vec<EditResolution> = Vec::new();
    loop {
        match save_edits(base, &edits, &resolutions)? {
            EditOutcome::Saved(cfg) => return Ok(Some(cfg)),
            EditOutcome::Conflicts(conflicts) => {
                for conflict in conflicts {
                    let Some(use_draft) = choose_draft(&conflict) else {
                        return Ok(None);
                    };
                    resolutions.retain(|r| r.key != conflict.key);
                    resolutions.push(EditResolution {
                        key: conflict.key,
                        disk: conflict.disk,
                        use_draft,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn cfg_at(path: impl Into<PathBuf>) -> Config {
        Config::new(path, config::defaults())
    }

    #[test]
    fn editor_preserves_external_name_and_unknown_fields() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = cfg_at(dir.path().join("config.json"));
        cfg.save().unwrap();
        let mut external = cfg.clone();
        external.set("profile_name", json!("Внешний профиль"));
        external.set("custom_future", json!({"a": 42}));
        external.save().unwrap();
        let mut data = cfg.data.clone();
        data.insert("color_tolerance".into(), json!(75));
        let updated = commit_candidate(&cfg, data, |_| panic!("unexpected conflict"))
            .unwrap()
            .unwrap();
        assert_eq!(updated.data["profile_name"], json!("Внешний профиль"));
        assert_eq!(updated.data["custom_future"], json!({"a": 42}));
        let disk = config::load(&cfg.path, &mut |_| {});
        assert_eq!(disk.data["color_tolerance"], 75);
        assert_eq!(disk.data["profile_name"], json!("Внешний профиль"));
    }

    #[test]
    fn editor_rechecks_conflicts_after_a_third_write_and_keeps_draft() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = cfg_at(dir.path().join("config.json"));
        cfg.save().unwrap();
        let mut external = cfg.clone();
        external.set("color_tolerance", json!(68));
        external.save().unwrap();
        let mut data = cfg.data.clone();
        data.insert("color_tolerance".into(), json!(75));
        data.insert("zone_width".into(), json!(8));
        let mut seen = Vec::new();
        let updated = commit_candidate(&cfg, data, |conflict| {
            assert_eq!(conflict.key, "color_tolerance");
            assert_eq!(conflict.base, 60);
            assert_eq!(conflict.draft, 75);
            seen.push(conflict.disk.clone());
            if seen.len() == 1 {
                external.set("color_tolerance", json!(69));
                external.set("profile_name", json!("Фоновая правка"));
                external.save().unwrap();
                Some(true)
            } else {
                Some(false)
            }
        })
        .unwrap()
        .unwrap();
        assert_eq!(seen, [json!(68), json!(69)]);
        assert_eq!(updated.data["color_tolerance"], 69);
        assert_eq!(updated.data["zone_width"], 8);
        assert_eq!(updated.data["profile_name"], "Фоновая правка");
        assert_eq!(config::load(&cfg.path, &mut |_| {}).data, updated.data);
    }

    #[test]
    fn cancel_does_not_save_even_non_conflicting_edits() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = cfg_at(dir.path().join("config.json"));
        cfg.save().unwrap();
        config::update_profile_field(&cfg.path, "monitor", json!(3)).unwrap();
        let before = fs::read(&cfg.path).unwrap();
        let backup = fs::read(cfg.backup_path()).unwrap();
        let mut draft = cfg.data.clone();
        draft.insert("monitor".into(), json!(2));
        draft.insert("color_tolerance".into(), json!(32));
        assert!(commit_candidate(&cfg, draft.clone(), |_| None)
            .unwrap()
            .is_none());
        assert_eq!(fs::read(&cfg.path).unwrap(), before);
        assert_eq!(fs::read(cfg.backup_path()).unwrap(), backup);
        let updated = commit_candidate(&cfg, draft, |_| Some(true))
            .unwrap()
            .unwrap();
        assert_eq!(updated.data["monitor"], 2);
        assert_eq!(updated.data["color_tolerance"], 32);
        assert_eq!(fs::read(cfg.backup_path()).unwrap(), before);
    }

    #[test]
    fn form_roundtrips_all_defaults() {
        let cfg = cfg_at("control-center-defaults.json");
        let form = FormValues::from_config(&cfg);
        assert_eq!(form.values.len(), FIELDS.len());
        assert_eq!(form.text_of("capture_fps"), "60");
        assert_eq!(form.text_of("trigger_mode"), "edge");
        assert_eq!(form.text_of("gate_button"), "xbutton2");
        assert_eq!(form.text_of("color"), "250, 100, 250");
        assert_eq!(form.text_of("color_tolerance"), "60");
        assert_eq!(form.text_of("aim_speed"), "1");
        assert_eq!(form.text_of("aim_height"), "0.5");
        assert_eq!(form.text_of("aim_lower_color"), "58, 210, 80");
        assert_eq!(form.text_of("aim_upper_color"), "63, 255, 255");
        assert_eq!(form.text_of("aim_hold_keys"), "rmb");
        assert_eq!(form.text_of("aim_toggle_key"), "f2");
        assert!(!form.checked_of("aim_enabled"));
        assert!(!form.checked_of("aim_recoil_enabled"));

        let (mut data, local) = form.to_data(&cfg.data);
        assert!(local.is_empty(), "form warnings: {local:?}");
        let warnings = config::validate(&mut data);
        assert!(warnings.is_empty(), "validate warnings: {warnings:?}");
        assert_eq!(data, cfg.data, "defaults must round-trip exactly");
    }

    #[test]
    fn parses_colour_triplets_and_typed_fields() {
        let cfg = cfg_at("unused.json");
        let mut form = FormValues::from_config(&cfg);
        form.set_text("color", "58,210,80");
        form.set_text("aim_lower_color", " 12 , 34 , 56 ");
        form.set_text("aim_upper_color", "63,255,255");
        form.set_check("aim_enabled", true);
        form.set_text("aim_hold_keys", "rmb, xbutton2");
        form.set_text("aim_toggle_key", "off");
        form.set_text("aim_speed", "2.5");
        form.set_text("capture_fps", "144");
        form.set_text("aim_recoil_mode", "offset");

        let (mut data, local) = form.to_data(&cfg.data);
        assert!(local.is_empty(), "form warnings: {local:?}");
        let warnings = config::validate(&mut data);
        assert!(warnings.is_empty(), "validate warnings: {warnings:?}");
        assert_eq!(data["color"], json!([58, 210, 80]));
        assert_eq!(data["aim_lower_color"], json!([12, 34, 56]));
        assert_eq!(data["aim_upper_color"], json!([63, 255, 255]));
        assert_eq!(data["aim_enabled"], json!(true));
        assert_eq!(data["aim_hold_keys"], json!("rmb, xbutton2"));
        assert_eq!(data["aim_toggle_key"], json!("off"));
        assert_eq!(data["aim_speed"], json!(2.5));
        assert_eq!(data["capture_fps"], json!(144));
        assert_eq!(data["aim_recoil_mode"], json!("offset"));
    }

    #[test]
    fn invalid_values_produce_warnings_and_keep_old_values() {
        let cfg = cfg_at("unused.json");
        let mut form = FormValues::from_config(&cfg);
        form.set_text("aim_speed", "not-a-number");
        form.set_text("aim_lower_color", "200, 300, -1");
        form.set_text("trigger_mode", "sideways");
        form.set_text("capture_fps", "45");
        form.set_text("trigger_ttl_ms", "99999");

        let (mut data, local) = form.to_data(&cfg.data);
        // Parse/shape errors are reported locally and never overwrite base.
        assert!(local.iter().any(|w| w.contains("aim_speed")), "{local:?}");
        assert!(
            local.iter().any(|w| w.contains("aim_lower_color")),
            "{local:?}"
        );
        assert!(
            local.iter().any(|w| w.contains("trigger_mode")),
            "{local:?}"
        );
        assert!(local.iter().any(|w| w.contains("capture_fps")), "{local:?}");
        assert_eq!(data["aim_speed"], cfg.data["aim_speed"]);
        assert_eq!(data["trigger_mode"], cfg.data["trigger_mode"]);
        assert_eq!(data["capture_fps"], cfg.data["capture_fps"]);
        // Out-of-range triplets are clamped with an explicit warning.
        assert_eq!(data["aim_lower_color"], json!([179, 255, 0]));

        // Range normalisation from config::validate still applies.
        let validation = config::validate(&mut data);
        assert!(
            validation.iter().any(|w| w.contains("trigger_ttl_ms")),
            "{validation:?}"
        );
        assert_eq!(data["trigger_ttl_ms"], json!(5000));
    }

    #[test]
    fn aim_capability_warning_is_advisory() {
        let mut data = config::defaults();
        data.insert("aim_enabled".into(), json!(true));
        let connected_without_move = ControlCenterContext {
            connected: true,
            aim_capable: false,
            ..Default::default()
        };
        let warnings = advisory_warnings(&data, &connected_without_move);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("aim-move"));

        let capable = ControlCenterContext {
            connected: true,
            aim_capable: true,
            ..Default::default()
        };
        assert!(advisory_warnings(&data, &capable).is_empty());
        let offline = ControlCenterContext {
            connected: false,
            aim_capable: false,
            ..Default::default()
        };
        assert!(advisory_warnings(&data, &offline).is_empty());

        data.insert("aim_enabled".into(), json!(false));
        assert!(advisory_warnings(&data, &connected_without_move).is_empty());
    }

    #[test]
    fn save_refusal_leaves_original_config_untouched() {
        // A directory as the target path makes Config::save fail reliably.
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("config-is-a-directory");
        fs::create_dir(&target).unwrap();
        let cfg = Config::new(&target, config::defaults());
        let original = cfg.data.clone();
        let mut form = FormValues::from_config(&cfg);
        form.set_text("aim_speed", "2.5");
        form.set_check("aim_enabled", true);
        let (mut data, local) = form.to_data(&cfg.data);
        assert!(local.is_empty(), "form warnings: {local:?}");
        let _ = config::validate(&mut data);

        let result = commit_candidate(&cfg, data, |_| panic!("unexpected conflict"));
        assert!(result.is_err(), "saving over a directory must fail");
        assert_eq!(cfg.data, original);
        assert_eq!(cfg.data["aim_speed"], json!(1.0));
        assert_eq!(cfg.data["aim_enabled"], json!(false));
    }

    #[test]
    fn successful_commit_returns_updated_config_and_persists() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let cfg = Config::new(&path, config::defaults());
        let original = cfg.data.clone();
        let mut form = FormValues::from_config(&cfg);
        form.set_text("aim_speed", "2.5");
        form.set_check("aim_enabled", true);
        let (mut data, local) = form.to_data(&cfg.data);
        assert!(local.is_empty(), "form warnings: {local:?}");
        let warnings = config::validate(&mut data);
        assert!(warnings.is_empty(), "validate warnings: {warnings:?}");

        let updated = commit_candidate(&cfg, data, |_| panic!("unexpected conflict"))
            .expect("save should succeed")
            .expect("save should not cancel");
        assert_eq!(updated.data["aim_speed"], json!(2.5));
        assert_eq!(updated.data["aim_enabled"], json!(true));
        assert_eq!(updated.data["schema_version"], json!(1));
        assert_eq!(cfg.data, original, "caller's cfg must stay untouched");
        let stored = config::decode_config(&fs::read(&path).unwrap(), false).unwrap();
        assert_eq!(stored["aim_speed"], json!(2.5));
        assert_eq!(stored["aim_enabled"], json!(true));
    }

    #[test]
    fn warning_body_is_capped_and_reports_the_remainder() {
        let warnings: Vec<String> = (0..12).map(|i| format!("warning-{i}")).collect();
        let body = warnings_body(&warnings, 10);
        assert!(body.contains("warning-9"));
        assert!(!body.contains("warning-10"));
        assert!(body.contains("ещё 2"), "{body:?}");
        let short = warnings_body(&warnings[..2], 10);
        assert!(short.contains("warning-0"));
        assert!(!short.contains("ещё"));
    }

    #[test]
    fn every_field_is_unique_and_in_a_usable_row() {
        let mut keys = std::collections::BTreeSet::new();
        for field in FIELDS {
            assert!(keys.insert(field.key), "duplicate key {}", field.key);
            assert!(field.col <= 1);
            let same_row = FIELDS
                .iter()
                .filter(|other| other.section == field.section && other.row == field.row)
                .count();
            assert!(same_row <= 2, "row {} has too many fields", field.key);
            assert!(config::DEFAULTS.contains_key(field.key), "{}", field.key);
        }
        assert_eq!(keys.len(), FIELDS.len());
    }
}

#[cfg(windows)]
mod platform {
    use super::*;

    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use serde_json::{Map, Value};
    use windows_sys::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS;
    use windows_sys::Win32::Foundation::{
        GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        CreateFontW, DeleteObject, GetSysColor, GetSysColorBrush, SetBkColor, SetBkMode,
        SetTextColor, UpdateWindow, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLOR_BTNFACE,
        COLOR_BTNTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, DEFAULT_CHARSET, FF_DONTCARE, FW_BOLD,
        FW_NORMAL, HDC, HFONT, OUT_DEFAULT_PRECIS, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GetDlgCtrlID, GetDlgItem, GetMessageW, GetSystemMetrics, GetWindowLongPtrW,
        GetWindowTextLengthW, GetWindowTextW, IsDialogMessageW, IsWindow, LoadCursorW, LoadIconW,
        MessageBoxW, PeekMessageW, PostQuitMessage, RegisterClassW, SendMessageW,
        SetForegroundWindow, SetWindowLongPtrW, SetWindowTextW, ShowWindow, SystemParametersInfoW,
        TranslateMessage, UnregisterClassW, BM_GETCHECK, BM_SETCHECK, BN_CLICKED, BN_SETFOCUS,
        BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CBN_SETFOCUS, CBS_DROPDOWNLIST,
        CB_ADDSTRING, CB_GETCURSEL, CB_GETLBTEXT, CB_SETCURSEL, EN_SETFOCUS, ES_AUTOHSCROLL,
        GWLP_USERDATA, IDCANCEL, IDC_ARROW, IDI_APPLICATION, IDNO, IDOK, IDYES, MB_DEFBUTTON1,
        MB_DEFBUTTON3, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_OKCANCEL,
        MB_YESNOCANCEL, MSG, PM_REMOVE, SM_CXSCREEN, SM_CYSCREEN, SPI_GETWORKAREA, SW_SHOWNORMAL,
        WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY,
        WM_KEYDOWN, WM_QUIT, WM_SETFONT, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN,
        WS_CLIPSIBLINGS, WS_EX_APPWINDOW, WS_EX_CLIENTEDGE, WS_EX_CONTROLPARENT, WS_MINIMIZEBOX,
        WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
    };

    // Layout is expressed in logical pixels (96 dpi) and scaled through
    // Geometry::px using the system DPI and the available work area.
    pub(super) const CLASS_NAME: &str = "PupueControlCenterWindow";
    pub(super) const CAPTION: &str = "Silune — Control Center";
    const BASE_W: i32 = 1024;
    const BASE_H: i32 = 672;
    const MARGIN: i32 = 18;
    const COL_GAP: i32 = 24;
    const COL_W: i32 = (BASE_W - 2 * MARGIN - COL_GAP) / 2;
    const ROW_START: i32 = 136;
    const ROW_STEP: i32 = 31;
    const HALF_LABEL_W: i32 = 146;
    const HALF_CTL_X: i32 = 150;
    const HALF_CTL_W: i32 = 86;
    const HALF_STEP: i32 = 246;
    const FULL_LABEL_W: i32 = 266;
    const FULL_CTL_W: i32 = 200;
    const COMBO_DROP_H: i32 = 176;

    const BUTTON_H: i32 = 30;
    const BUTTON_Y: i32 = BASE_H - 48;
    const CANCEL_W: i32 = 92;
    const SAVE_W: i32 = 112;
    const CHECK_W: i32 = 158;
    const CANCEL_X: i32 = BASE_W - MARGIN - CANCEL_W;
    const SAVE_X: i32 = CANCEL_X - 10 - SAVE_W;
    const CHECK_X: i32 = SAVE_X - 10 - CHECK_W;
    const HINT_Y: i32 = BUTTON_Y + 3;
    const HINT_W: i32 = CHECK_X - MARGIN - 6;
    const FOOTER_Y: i32 = BUTTON_Y - 28;

    // Static / edit styles missing from windows-sys 0.60 without enabling the
    // Win32_UI_Controls feature.
    const SS_LEFT: u32 = 0x0000;
    const SS_NOPREFIX: u32 = 0x0080;
    const SS_NOTIFY: u32 = 0x0100;
    const SS_ETCHEDHORZ: u32 = 0x0010;
    const EM_SETLIMITTEXT: u32 = 0x00C5;

    pub(super) const CMD_SAVE: i32 = IDOK;
    const CMD_CANCEL: i32 = IDCANCEL;
    const CMD_CHECK: i32 = 3;

    const ID_TITLE: i32 = 10;
    pub(super) const ID_STATUS_BOARD: i32 = 11;
    const ID_STATUS_RUNTIME: i32 = 12;
    pub(super) const ID_STATUS_CAP: i32 = 13;
    const ID_HINT: i32 = 14;
    const ID_HELP_FOOTER: i32 = 15;
    const ID_HELP_HEADING: i32 = 16;
    const ID_HELP_FIRST: i32 = 17;
    const HELP_LINE_COUNT: i32 = 6;
    pub(super) const FIELD_ID_BASE: i32 = 100;
    pub(super) const LABEL_ID_BASE: i32 = 200;

    const DROP_HINT: &str =
        "Фокус на поле — здесь появится ключ config.json и допустимые значения.";
    const FOOTER_TEXT: &str =
        "Enter — сохранить · Esc — отмена · изменения вступят в силу после сохранения";
    const HELP_TEXTS: [&str; 6] = [
        "• Цвет цели: R,G,B — три целых числа 0–255 через запятую.",
        "• HSV-порог: H,S,V; H — 0–179, S и V — 0–255.",
        "• Нечисловое значение не попадёт в конфиг: окно предупредит и оставит прежнее.",
        "• Диапазоны нормализует config::validate; предупреждения показываются до записи.",
        "• aim_enabled требует плату с CAP_AIM_MOVE (прошивка v8+).",
        "• Настройки применит runtime после успешного сохранения профиля.",
    ];

    const fn rgb(r: u8, g: u8, b: u8) -> u32 {
        r as u32 | ((g as u32) << 8) | ((b as u32) << 16)
    }

    const COLOR_MUTED: u32 = rgb(96, 96, 96);
    const COLOR_GOOD: u32 = rgb(22, 120, 60);
    const COLOR_WARN: u32 = rgb(170, 90, 0);
    const COLOR_ERROR: u32 = rgb(180, 35, 35);

    #[derive(Clone, Copy)]
    struct Bounds {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    }

    impl Bounds {
        fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
            Self { x, y, w, h }
        }
    }

    struct Geometry {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        scale: f32,
    }

    impl Geometry {
        fn px(&self, value: i32) -> i32 {
            (value as f32 * self.scale).round() as i32
        }
    }

    struct UiFonts {
        normal: HFONT,
        bold: HFONT,
        title: HFONT,
        small: HFONT,
    }

    struct UiState {
        cfg: Config,
        ctx: ControlCenterContext,
        outcome: ControlOutcome,
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn last_error_text() -> String {
        let code = unsafe { GetLastError() };
        std::io::Error::from_raw_os_error(code as i32).to_string()
    }

    fn set_font(control: HWND, font: HFONT) {
        unsafe { SendMessageW(control, WM_SETFONT, font as usize, 1) };
    }

    fn field_id(index: usize) -> i32 {
        FIELD_ID_BASE + index as i32
    }

    fn field_index(id: i32) -> Option<usize> {
        let offset = id.checked_sub(FIELD_ID_BASE)?;
        let index = usize::try_from(offset).ok()?;
        (index < FIELDS.len()).then_some(index)
    }

    // -----------------------------------------------------------------------
    // Fonts
    // -----------------------------------------------------------------------

    impl UiFonts {
        fn create(scale: f32) -> Result<Self, String> {
            let face = wide("Segoe UI");
            let height =
                |logical: i32| -> i32 { -(logical as f32 * scale).round().max(8.0) as i32 };
            let specs = [
                (height(12), FW_NORMAL),
                (height(15), FW_BOLD),
                (height(21), FW_BOLD),
                (height(11), FW_NORMAL),
            ];
            let mut handles: [HFONT; 4] = [null_mut(); 4];
            for (index, (font_height, weight)) in specs.into_iter().enumerate() {
                let font = unsafe {
                    CreateFontW(
                        font_height,
                        0,
                        0,
                        0,
                        weight as i32,
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET as u32,
                        OUT_DEFAULT_PRECIS as u32,
                        CLIP_DEFAULT_PRECIS as u32,
                        CLEARTYPE_QUALITY as u32,
                        FF_DONTCARE as u32,
                        face.as_ptr(),
                    )
                };
                if font.is_null() {
                    let error = last_error_text();
                    for handle in handles {
                        if !handle.is_null() {
                            unsafe { DeleteObject(handle) };
                        }
                    }
                    return Err(format!("CreateFontW failed: {error}"));
                }
                handles[index] = font;
            }
            Ok(Self {
                normal: handles[0],
                bold: handles[1],
                title: handles[2],
                small: handles[3],
            })
        }

        fn delete(&self) {
            for font in [self.normal, self.bold, self.title, self.small] {
                if !font.is_null() {
                    unsafe { DeleteObject(font) };
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Window placement (DPI + work area aware)
    // -----------------------------------------------------------------------

    fn work_area() -> RECT {
        let mut rect: RECT = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                (&mut rect as *mut RECT).cast::<c_void>(),
                0,
            )
        };
        if ok != 0 && rect.right > rect.left && rect.bottom > rect.top {
            return rect;
        }
        // SPI_GETWORKAREA failed: fall back to the primary screen metrics.
        let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        RECT {
            left: 0,
            top: 0,
            right: width.max(BASE_W),
            bottom: height.max(BASE_H),
        }
    }

    fn outer_size(client_w: i32, client_h: i32, style: u32, ex_style: u32) -> (i32, i32) {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: client_w,
            bottom: client_h,
        };
        unsafe { AdjustWindowRectEx(&mut rect, style, 0, ex_style) };
        (rect.right - rect.left, rect.bottom - rect.top)
    }

    /// Fit the 1024x672 logical client area into the primary work area.
    /// Starts at the system DPI scale and shrinks only when the window would
    /// not fit, so every field stays visible on 1366x768 at 100% as well as on
    /// high-DPI displays. The window is non-resizable, so no WM_SIZE handling.
    fn compute_geometry(style: u32, ex_style: u32) -> Geometry {
        let work = work_area();
        let available_w = (work.right - work.left).max(1);
        let available_h = (work.bottom - work.top).max(1);
        let dpi = unsafe { GetDpiForSystem() };
        let mut scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
        let mut result = Geometry {
            x: work.left,
            y: work.top,
            w: BASE_W,
            h: BASE_H,
            scale,
        };
        for _ in 0..16 {
            let client_w = ((BASE_W as f32) * scale).round().max(320.0) as i32;
            let client_h = ((BASE_H as f32) * scale).round().max(240.0) as i32;
            let (outer_w, outer_h) = outer_size(client_w, client_h, style, ex_style);
            result = Geometry {
                x: work.left + (available_w - outer_w) / 2,
                y: work.top + (available_h - outer_h) / 2,
                w: outer_w,
                h: outer_h,
                scale,
            };
            let fit =
                (available_w as f32 / outer_w as f32).min(available_h as f32 / outer_h as f32);
            if fit >= 1.0 || scale < 0.5 {
                break;
            }
            scale *= fit * 0.995;
        }
        result
    }

    // -----------------------------------------------------------------------
    // Control creation helpers
    // -----------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn create_control(
        parent: HWND,
        module: HINSTANCE,
        class: &str,
        text: &str,
        style: u32,
        ex_style: u32,
        bounds: Bounds,
        id: i32,
    ) -> Result<HWND, String> {
        let class_w = wide(class);
        let text_w = wide(text);
        let control = unsafe {
            CreateWindowExW(
                ex_style,
                class_w.as_ptr(),
                text_w.as_ptr(),
                style,
                bounds.x,
                bounds.y,
                bounds.w,
                bounds.h,
                parent,
                id as usize as *mut c_void,
                module,
                null(),
            )
        };
        if control.is_null() {
            Err(format!(
                "не удалось создать контрол {class} (id {id}): {}",
                last_error_text()
            ))
        } else {
            Ok(control)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add_static(
        parent: HWND,
        module: HINSTANCE,
        geometry: &Geometry,
        text: &str,
        logical: (i32, i32, i32, i32),
        font: HFONT,
        id: i32,
    ) -> Result<HWND, String> {
        let (x, y, w, h) = logical;
        let control = create_control(
            parent,
            module,
            "STATIC",
            text,
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | SS_LEFT | SS_NOPREFIX | SS_NOTIFY,
            0,
            Bounds::new(
                geometry.px(x),
                geometry.px(y),
                geometry.px(w),
                geometry.px(h),
            ),
            id,
        )?;
        set_font(control, font);
        Ok(control)
    }

    fn choice_items(kind: Kind) -> Vec<String> {
        match kind {
            Kind::Choice(items) => items.iter().map(|item| (*item).to_string()).collect(),
            Kind::IntChoice(items) => items.iter().map(i64::to_string).collect(),
            _ => Vec::new(),
        }
    }

    /// Fill a combo box with the allowed choices (or the legacy current value
    /// when it is not in the list) and select the current one.
    fn fill_combo(combo: HWND, mut items: Vec<String>, current: &str) {
        let current = current.trim();
        if !current.is_empty() && !items.iter().any(|item| item == current) {
            items.push(current.to_string());
        }
        let mut selected = None;
        for (index, item) in items.iter().enumerate() {
            let text = wide(item);
            let result = unsafe { SendMessageW(combo, CB_ADDSTRING, 0, text.as_ptr() as LPARAM) };
            if result >= 0 && item == current {
                selected = Some(index);
            }
        }
        if let Some(index) = selected {
            unsafe { SendMessageW(combo, CB_SETCURSEL, index, 0) };
        }
    }

    fn status_texts(cfg: &Config, ctx: &ControlCenterContext) -> (String, String, String) {
        if !ctx.connected && !ctx.board_checked {
            return (
                "Плата не проверялась".into(),
                "Автономный редактор · соединение с платой не открывалось".into(),
                "Доступность функций будет проверена при подключении.".into(),
            );
        }
        let firmware = ctx
            .firmware
            .map(|value| format!("v{value}"))
            .unwrap_or_else(|| "—".to_string());
        let protocol = ctx
            .protocol
            .map(|value| format!("v{value}"))
            .unwrap_or_else(|| "—".to_string());
        let connection = if ctx.connected {
            "подключена"
        } else {
            "не подключена"
        };
        let board =
            format!("Плата: {connection}   ·   прошивка: {firmware}   ·   протокол: {protocol}");

        let trigger = if ctx.trigger_on {
            "включён"
        } else {
            "выключен"
        };
        let pause = if ctx.paused { "да" } else { "нет" };
        let aim_enabled = cfg.get_bool("aim_enabled").unwrap_or(false);
        let aim = if ctx.aim_active {
            "активен"
        } else if aim_enabled {
            "ожидает"
        } else {
            "выключен"
        };
        let runtime = format!("Триггер: {trigger}   ·   пауза: {pause}   ·   aim: {aim}");

        let capability = if !ctx.connected {
            "Aim-move (CAP_AIM_MOVE): плата не подключена — поддержка неизвестна".to_string()
        } else if ctx.aim_capable {
            "Aim-move (CAP_AIM_MOVE): доступен — плата умеет CMD_AIM_MOVE".to_string()
        } else if aim_enabled {
            "Aim-move (CAP_AIM_MOVE): НЕДОСТУПЕН — aim_enabled включён, но плата не сможет двигать прицел; перепрошейте её".to_string()
        } else {
            "Aim-move (CAP_AIM_MOVE): недоступен — для aim_enabled нужна плата с поддержкой aim-move".to_string()
        };
        (board, runtime, capability)
    }

    #[test]
    fn autonomous_status_is_neutral_but_a_failed_probe_is_visible() {
        let mut state = UiState {
            cfg: Config::from_defaults("unused.json"),
            ctx: ControlCenterContext::default(),
            outcome: ControlOutcome::Cancelled,
        };
        assert_eq!(
            status_texts(&state.cfg, &state.ctx).0,
            "Плата не проверялась"
        );
        assert_eq!(static_color(ID_STATUS_BOARD, &state), Some(COLOR_MUTED));
        state.ctx.board_checked = true;
        assert!(status_texts(&state.cfg, &state.ctx)
            .0
            .contains("не подключена"));
        assert_eq!(static_color(ID_STATUS_BOARD, &state), Some(COLOR_ERROR));
    }

    fn build_controls(
        hwnd: HWND,
        module: HINSTANCE,
        geometry: &Geometry,
        fonts: &UiFonts,
        cfg: &Config,
        ctx: &ControlCenterContext,
    ) -> Result<(), String> {
        let left_x = MARGIN;
        let right_x = MARGIN + COL_W + COL_GAP;
        let full_w = BASE_W - 2 * MARGIN;

        let (board, runtime, capability) = status_texts(cfg, ctx);
        add_static(
            hwnd,
            module,
            geometry,
            CAPTION,
            (MARGIN, 9, full_w, 28),
            fonts.title,
            ID_TITLE,
        )?;
        add_static(
            hwnd,
            module,
            geometry,
            &board,
            (MARGIN, 40, full_w, 18),
            fonts.normal,
            ID_STATUS_BOARD,
        )?;
        add_static(
            hwnd,
            module,
            geometry,
            &runtime,
            (MARGIN, 59, full_w, 18),
            fonts.normal,
            ID_STATUS_RUNTIME,
        )?;
        add_static(
            hwnd,
            module,
            geometry,
            &capability,
            (MARGIN, 78, full_w, 18),
            fonts.normal,
            ID_STATUS_CAP,
        )?;
        create_control(
            hwnd,
            module,
            "STATIC",
            "",
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | SS_ETCHEDHORZ,
            0,
            Bounds::new(
                geometry.px(MARGIN),
                geometry.px(102),
                geometry.px(full_w),
                geometry.px(2),
            ),
            0,
        )?;
        add_static(
            hwnd,
            module,
            geometry,
            "Триггер (Trigger)",
            (left_x, 110, COL_W, 20),
            fonts.bold,
            0,
        )?;
        add_static(
            hwnd,
            module,
            geometry,
            "Прицел (Aim)",
            (right_x, 110, COL_W, 20),
            fonts.bold,
            0,
        )?;

        let initial = FormValues::from_config(cfg);
        for (index, spec) in FIELDS.iter().enumerate() {
            let is_aim = spec.section == Section::Aim;
            let col_x = if is_aim { right_x } else { left_x };
            let single = FIELDS
                .iter()
                .filter(|other| other.section == spec.section && other.row == spec.row)
                .count()
                == 1;
            let cell_x = col_x + if spec.col == 1 { HALF_STEP } else { 0 };
            let (label_x, label_w, ctl_x, ctl_w) = if single {
                (col_x, FULL_LABEL_W, col_x + FULL_LABEL_W, FULL_CTL_W)
            } else {
                (cell_x, HALF_LABEL_W, cell_x + HALF_CTL_X, HALF_CTL_W)
            };
            let row_y = ROW_START + i32::from(spec.row) * ROW_STEP;
            let value = &initial.values[index];
            let id = field_id(index);

            if spec.kind != Kind::Check {
                add_static(
                    hwnd,
                    module,
                    geometry,
                    spec.label,
                    (label_x, row_y + 4, label_w, 20),
                    fonts.normal,
                    LABEL_ID_BASE + index as i32,
                )?;
            }
            match spec.kind {
                Kind::Check => {
                    let width = if single {
                        geometry.px(COL_W)
                    } else {
                        geometry.px(ctl_x + ctl_w - cell_x)
                    };
                    let control = create_control(
                        hwnd,
                        module,
                        "BUTTON",
                        spec.label,
                        WS_CHILD
                            | WS_VISIBLE
                            | WS_TABSTOP
                            | WS_CLIPSIBLINGS
                            | (BS_AUTOCHECKBOX as u32),
                        0,
                        Bounds::new(
                            geometry.px(cell_x),
                            geometry.px(row_y + 2),
                            width,
                            geometry.px(22),
                        ),
                        id,
                    )?;
                    set_font(control, fonts.normal);
                    let state = if value.checked() { 1 } else { 0 };
                    unsafe { SendMessageW(control, BM_SETCHECK, state, 0) };
                }
                Kind::Choice(_) | Kind::IntChoice(_) => {
                    let combo = create_control(
                        hwnd,
                        module,
                        "COMBOBOX",
                        "",
                        WS_CHILD
                            | WS_VISIBLE
                            | WS_TABSTOP
                            | WS_CLIPSIBLINGS
                            | WS_VSCROLL
                            | (CBS_DROPDOWNLIST as u32),
                        0,
                        Bounds::new(
                            geometry.px(ctl_x),
                            geometry.px(row_y),
                            geometry.px(ctl_w),
                            geometry.px(COMBO_DROP_H),
                        ),
                        id,
                    )?;
                    set_font(combo, fonts.normal);
                    fill_combo(combo, choice_items(spec.kind), value.text());
                }
                _ => {
                    let edit = create_control(
                        hwnd,
                        module,
                        "EDIT",
                        value.text(),
                        WS_CHILD
                            | WS_VISIBLE
                            | WS_TABSTOP
                            | WS_CLIPSIBLINGS
                            | (ES_AUTOHSCROLL as u32),
                        WS_EX_CLIENTEDGE,
                        Bounds::new(
                            geometry.px(ctl_x),
                            geometry.px(row_y + 1),
                            geometry.px(ctl_w),
                            geometry.px(24),
                        ),
                        id,
                    )?;
                    set_font(edit, fonts.normal);
                    unsafe { SendMessageW(edit, EM_SETLIMITTEXT, 128, 0) };
                }
            }
        }

        // Left column: help block under the shorter Trigger section.
        create_control(
            hwnd,
            module,
            "STATIC",
            "",
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | SS_ETCHEDHORZ,
            0,
            Bounds::new(
                geometry.px(left_x),
                geometry.px(366),
                geometry.px(COL_W),
                geometry.px(2),
            ),
            0,
        )?;
        add_static(
            hwnd,
            module,
            geometry,
            "Подсказка",
            (left_x, 376, 260, 20),
            fonts.bold,
            ID_HELP_HEADING,
        )?;
        for (line_index, line) in HELP_TEXTS.iter().enumerate() {
            add_static(
                hwnd,
                module,
                geometry,
                line,
                (left_x, 400 + line_index as i32 * 21, COL_W, 18),
                fonts.small,
                ID_HELP_FIRST + line_index as i32,
            )?;
        }
        add_static(
            hwnd,
            module,
            geometry,
            DROP_HINT,
            (MARGIN, HINT_Y, HINT_W, 20),
            fonts.small,
            ID_HINT,
        )?;
        add_static(
            hwnd,
            module,
            geometry,
            FOOTER_TEXT,
            (MARGIN, FOOTER_Y, HINT_W, 18),
            fonts.small,
            ID_HELP_FOOTER,
        )?;

        // Buttons: check / save (default, IDOK) / cancel (IDCANCEL so that
        // IsDialogMessage turns Esc into a cancel command).
        let check = create_control(
            hwnd,
            module,
            "BUTTON",
            "Проверить значения",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | (BS_PUSHBUTTON as u32),
            0,
            Bounds::new(
                geometry.px(CHECK_X),
                geometry.px(BUTTON_Y),
                geometry.px(CHECK_W),
                geometry.px(BUTTON_H),
            ),
            CMD_CHECK,
        )?;
        set_font(check, fonts.normal);
        let save = create_control(
            hwnd,
            module,
            "BUTTON",
            "Сохранить",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | (BS_DEFPUSHBUTTON as u32),
            0,
            Bounds::new(
                geometry.px(SAVE_X),
                geometry.px(BUTTON_Y),
                geometry.px(SAVE_W),
                geometry.px(BUTTON_H),
            ),
            CMD_SAVE,
        )?;
        set_font(save, fonts.normal);
        let cancel = create_control(
            hwnd,
            module,
            "BUTTON",
            "Отмена",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | (BS_PUSHBUTTON as u32),
            0,
            Bounds::new(
                geometry.px(CANCEL_X),
                geometry.px(BUTTON_Y),
                geometry.px(CANCEL_W),
                geometry.px(BUTTON_H),
            ),
            CMD_CANCEL,
        )?;
        set_font(cancel, fonts.normal);
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Reading controls and showing messages
    // -----------------------------------------------------------------------

    fn edit_text(control: HWND) -> String {
        let length = unsafe { GetWindowTextLengthW(control) };
        if length <= 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; length as usize + 1];
        let copied = unsafe { GetWindowTextW(control, buffer.as_mut_ptr(), buffer.len() as i32) };
        String::from_utf16_lossy(&buffer[..copied.max(0) as usize])
    }

    fn combo_text(combo: HWND) -> String {
        let selected = unsafe { SendMessageW(combo, CB_GETCURSEL, 0, 0) };
        if selected < 0 {
            return String::new();
        }
        let mut buffer = [0u16; 256];
        let copied = unsafe {
            SendMessageW(
                combo,
                CB_GETLBTEXT,
                selected as usize,
                buffer.as_mut_ptr() as LPARAM,
            )
        };
        if copied < 0 {
            return String::new();
        }
        let length = (copied as usize).min(buffer.len());
        String::from_utf16_lossy(&buffer[..length])
    }

    fn read_form(hwnd: HWND) -> FormValues {
        let values = FIELDS
            .iter()
            .enumerate()
            .map(|(index, spec)| {
                let control = unsafe { GetDlgItem(hwnd, field_id(index)) };
                if control.is_null() {
                    return match spec.kind {
                        Kind::Check => Input::Check(false),
                        _ => Input::Text(String::new()),
                    };
                }
                match spec.kind {
                    Kind::Check => {
                        let checked = unsafe { SendMessageW(control, BM_GETCHECK, 0, 0) };
                        Input::Check(checked != 0)
                    }
                    Kind::Choice(_) | Kind::IntChoice(_) => Input::Text(combo_text(control)),
                    _ => Input::Text(edit_text(control)),
                }
            })
            .collect();
        FormValues { values }
    }

    fn show_message(hwnd: HWND, text: &str, flags: u32) -> i32 {
        let text_w = wide(text);
        let caption_w = wide(CAPTION);
        unsafe { MessageBoxW(hwnd, text_w.as_ptr(), caption_w.as_ptr(), flags) }
    }

    /// Collect the form, compute the candidate map and run config::validate.
    /// Returns the data plus every warning (parse, validation, advisory).
    fn build_candidate(
        cell: &RefCell<UiState>,
        form: &FormValues,
    ) -> (Map<String, Value>, Vec<String>) {
        let (base, ctx) = {
            let state = cell.borrow();
            (state.cfg.data.clone(), state.ctx.clone())
        };
        let (mut data, mut warnings) = form.to_data(&base);
        warnings.extend(config::validate(&mut data));
        warnings.extend(advisory_warnings(&data, &ctx));
        (data, warnings)
    }

    fn show_field_hint(hwnd: HWND, index: usize) {
        let Some(spec) = FIELDS.get(index) else {
            return;
        };
        let target = unsafe { GetDlgItem(hwnd, ID_HINT) };
        if target.is_null() {
            return;
        }
        let hint = wide(spec.hint);
        unsafe { SetWindowTextW(target, hint.as_ptr()) };
    }

    // -----------------------------------------------------------------------
    // Cmd handlers
    // -----------------------------------------------------------------------

    fn cancel(hwnd: HWND, cell: &RefCell<UiState>) {
        {
            let mut state = cell.borrow_mut();
            state.outcome = ControlOutcome::Cancelled;
        }
        unsafe { DestroyWindow(hwnd) };
    }

    fn try_save(hwnd: HWND, cell: &RefCell<UiState>) {
        let form = read_form(hwnd);
        let (data, warnings) = build_candidate(cell, &form);
        if !warnings.is_empty() {
            let text = format!(
                "Некоторые значения исправлены или требуют внимания:\r\n\r\n{}\r\nНажмите «ОК», чтобы сохранить исправленные значения, или «Отмена», чтобы вернуться к редактированию.\r\n",
                warnings_body(&warnings, MAX_WARNINGS)
            );
            let answer = show_message(hwnd, &text, MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON1);
            if answer != IDOK {
                return;
            }
        }

        let base_cfg = { cell.borrow().cfg.clone() };
        let saved = commit_candidate(&base_cfg, data, |conflict| {
            let label = FIELDS
                .iter()
                .find(|f| f.key == conflict.key)
                .map_or(conflict.key.as_str(), |f| f.label);
            let text = format!(
                "Параметр «{label}» изменён в другом окне.\r\n\r\nБыло — {}\r\nНа диске — {}\r\nВ окне — {}\r\n\r\n«Да» — использовать значение из окна.\r\n«Нет» — оставить значение с диска.\r\n«Отмена» — вернуться к редактированию без записи.",
                conflict.base, conflict.disk, conflict.draft,
            );
            match show_message(hwnd, &text, MB_YESNOCANCEL | MB_ICONWARNING | MB_DEFBUTTON3) {
                IDYES => Some(true),
                IDNO => Some(false),
                _ => None,
            }
        });
        match saved {
            Ok(None) => {}
            Ok(Some(updated)) => {
                {
                    let mut state = cell.borrow_mut();
                    state.cfg = updated;
                    state.outcome = ControlOutcome::Saved;
                }
                unsafe { DestroyWindow(hwnd) };
            }
            Err(error) => {
                let text = format!(
                    "Не удалось сохранить config.json:\r\n\r\n{error}\r\n\r\nВведённые значения остались в окне — исправьте причину и попробуйте снова.\r\n"
                );
                show_message(hwnd, &text, MB_OK | MB_ICONERROR);
            }
        }
    }

    fn check_values(hwnd: HWND, cell: &RefCell<UiState>) {
        let form = read_form(hwnd);
        let (_, warnings) = build_candidate(cell, &form);
        if warnings.is_empty() {
            show_message(
                hwnd,
                "Проверка пройдена: значения корректны и готовы к сохранению.\r\n",
                MB_OK | MB_ICONINFORMATION,
            );
        } else {
            let text = format!(
                "Проверка значений: найдены замечания (при сохранении значения будут исправлены или оставлены прежними):\r\n\r\n{}\r\n",
                warnings_body(&warnings, MAX_WARNINGS)
            );
            show_message(hwnd, &text, MB_OK | MB_ICONWARNING);
        }
    }

    fn handle_command(hwnd: HWND, cell: &RefCell<UiState>, id: i32, code: u32) -> bool {
        if id == CMD_SAVE {
            if code == BN_CLICKED {
                try_save(hwnd, cell);
            }
            return true;
        }
        if id == CMD_CANCEL {
            if code == BN_CLICKED {
                cancel(hwnd, cell);
            }
            return true;
        }
        if id == CMD_CHECK {
            if code == BN_CLICKED {
                check_values(hwnd, cell);
            }
            return true;
        }
        if let Some(index) = field_index(id) {
            if matches!(code, EN_SETFOCUS | CBN_SETFOCUS | BN_SETFOCUS) {
                show_field_hint(hwnd, index);
            }
            return true;
        }
        false
    }

    // -----------------------------------------------------------------------
    // Window procedure helpers
    // -----------------------------------------------------------------------

    fn state_cell(hwnd: HWND) -> Option<&'static RefCell<UiState>> {
        let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const RefCell<UiState>;
        if pointer.is_null() {
            None
        } else {
            // SAFETY: GWLP_USERDATA holds a pointer to the Box<RefCell<UiState>>
            // owned by open() for the whole lifetime of this window. It is
            // cleared before the Box is dropped and no message is dispatched
            // after DestroyWindow returns.
            Some(unsafe { &*pointer })
        }
    }

    fn static_color(id: i32, state: &UiState) -> Option<u32> {
        match id {
            ID_STATUS_BOARD => Some(if state.ctx.connected {
                COLOR_GOOD
            } else if !state.ctx.board_checked {
                COLOR_MUTED
            } else {
                COLOR_ERROR
            }),
            ID_STATUS_RUNTIME => {
                if state.ctx.paused {
                    Some(COLOR_WARN)
                } else {
                    None
                }
            }
            ID_STATUS_CAP => {
                if !state.ctx.connected {
                    Some(COLOR_MUTED)
                } else if state.ctx.aim_capable {
                    Some(COLOR_GOOD)
                } else if state.cfg.get_bool("aim_enabled").unwrap_or(false) {
                    Some(COLOR_ERROR)
                } else {
                    Some(COLOR_WARN)
                }
            }
            ID_HELP_FOOTER | ID_HINT => Some(COLOR_MUTED),
            _ if (ID_HELP_FIRST..ID_HELP_FIRST + HELP_LINE_COUNT).contains(&id) => {
                Some(COLOR_MUTED)
            }
            _ => None,
        }
    }

    fn on_ctlcolor(
        cell: &RefCell<UiState>,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let hdc = wparam as HDC;
        let control = lparam as HWND;
        let id = unsafe { GetDlgCtrlID(control) };
        match message {
            WM_CTLCOLORSTATIC => {
                let color = match cell.try_borrow() {
                    Ok(state) => static_color(id, &state),
                    Err(_) => None,
                }
                .unwrap_or_else(|| unsafe { GetSysColor(COLOR_BTNTEXT) });
                unsafe {
                    SetBkMode(hdc, TRANSPARENT as i32);
                    SetTextColor(hdc, color);
                    GetSysColorBrush(COLOR_BTNFACE) as LRESULT
                }
            }
            WM_CTLCOLOREDIT => unsafe {
                SetBkColor(hdc, GetSysColor(COLOR_WINDOW));
                SetTextColor(hdc, GetSysColor(COLOR_WINDOWTEXT));
                GetSysColorBrush(COLOR_WINDOW) as LRESULT
            },
            _ => unsafe { GetSysColorBrush(COLOR_BTNFACE) as LRESULT },
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let cell = state_cell(hwnd);
        match message {
            WM_CLOSE => {
                if let Some(cell) = cell {
                    cancel(hwnd, cell);
                } else {
                    unsafe { DestroyWindow(hwnd) };
                }
                0
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                0
            }
            WM_COMMAND => {
                if let Some(cell) = cell {
                    let id = (wparam & 0xFFFF) as i32;
                    let code = ((wparam >> 16) & 0xFFFF) as u32;
                    if handle_command(hwnd, cell, id, code) {
                        return 0;
                    }
                }
                unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
            }
            WM_KEYDOWN => {
                if wparam == VK_ESCAPE as usize {
                    if let Some(cell) = cell {
                        cancel(hwnd, cell);
                        return 0;
                    }
                }
                unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
                if let Some(cell) = cell {
                    on_ctlcolor(cell, message, wparam, lparam)
                } else {
                    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
                }
            }
            _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
    }

    /// Remove a stray WM_QUIT posted by WM_DESTROY on an error cleanup path so
    /// the next GetMessageW in this thread does not return 0 immediately.
    fn drain_quit() {
        let mut message: MSG = unsafe { std::mem::zeroed() };
        unsafe { PeekMessageW(&mut message, null_mut(), WM_QUIT, WM_QUIT, PM_REMOVE) };
    }

    // -----------------------------------------------------------------------
    // Entry point
    // -----------------------------------------------------------------------

    pub(super) fn open(
        cfg: &mut Config,
        ctx: &ControlCenterContext,
    ) -> Result<ControlOutcome, String> {
        let _ = crate::screen::set_dpi_aware();
        let module = unsafe { GetModuleHandleW(null()) };
        if module.is_null() {
            return Err(format!("GetModuleHandleW failed: {}", last_error_text()));
        }

        // Non-resizable window with a close button: all layout is fixed, so
        // there is no WM_SIZE handling to get wrong.
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let ex_style = WS_EX_APPWINDOW | WS_EX_CONTROLPARENT;
        let geometry = compute_geometry(style, ex_style);

        let class_name = wide(CLASS_NAME);
        let icon = {
            // Our own icon resource (ID 1) compiled into the exe by build.rs;
            // fall back to the stock icon when the resource is unavailable.
            let mut icon = unsafe { LoadIconW(module, std::ptr::without_provenance::<u16>(1)) };
            if icon.is_null() {
                icon = unsafe { LoadIconW(null_mut(), IDI_APPLICATION) };
            }
            icon
        };
        let window_class = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: module,
            hIcon: icon,
            hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
            hbrBackground: unsafe { GetSysColorBrush(COLOR_BTNFACE) },
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        let atom = unsafe { RegisterClassW(&window_class) };
        let registered = atom != 0;
        if !registered {
            let code = unsafe { GetLastError() };
            if code != ERROR_CLASS_ALREADY_EXISTS {
                return Err(format!(
                    "RegisterClassW failed: {}",
                    std::io::Error::from_raw_os_error(code as i32)
                ));
            }
        }

        let title = wide(CAPTION);
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                class_name.as_ptr(),
                title.as_ptr(),
                style,
                geometry.x,
                geometry.y,
                geometry.w,
                geometry.h,
                null_mut(),
                null_mut(),
                module,
                null(),
            )
        };
        if hwnd.is_null() {
            let error = last_error_text();
            if registered {
                unsafe { UnregisterClassW(class_name.as_ptr(), module) };
            }
            return Err(format!("CreateWindowExW failed: {error}"));
        }

        let fonts = match UiFonts::create(geometry.scale) {
            Ok(fonts) => fonts,
            Err(error) => {
                unsafe { DestroyWindow(hwnd) };
                drain_quit();
                if registered {
                    unsafe { UnregisterClassW(class_name.as_ptr(), module) };
                }
                return Err(error);
            }
        };

        let state = Box::new(RefCell::new(UiState {
            cfg: cfg.clone(),
            ctx: ctx.clone(),
            outcome: ControlOutcome::Cancelled,
        }));
        let state_ptr: *const RefCell<UiState> = &*state;
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize) };

        if let Err(error) = build_controls(hwnd, module, &geometry, &fonts, cfg, ctx) {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                DestroyWindow(hwnd);
            }
            drain_quit();
            if registered {
                unsafe { UnregisterClassW(class_name.as_ptr(), module) };
            }
            fonts.delete();
            drop(state);
            return Err(error);
        }

        unsafe {
            ShowWindow(hwnd, SW_SHOWNORMAL);
            UpdateWindow(hwnd);
            SetForegroundWindow(hwnd);
        }
        // Keep initial focus off the FPS combo. A wheel or arrow event as
        // the window appears must not change the user's capture rate. Tab
        // enters the field list through normal dialog navigation.
        unsafe { SetFocus(hwnd) };

        let mut message: MSG = unsafe { std::mem::zeroed() };
        let mut loop_error: Option<String> = None;
        loop {
            let result = unsafe { GetMessageW(&mut message, null_mut(), 0, 0) };
            if result == 0 {
                break;
            }
            if result == -1 {
                loop_error = Some(format!("GetMessageW failed: {}", last_error_text()));
                break;
            }
            if unsafe { IsDialogMessageW(hwnd, &message) } == 0 {
                unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }

        // A normal close destroys the window and posts WM_QUIT, which the loop
        // consumed above. If the loop stopped for another reason (message
        // error or an external WM_QUIT), make sure the window is gone too.
        if unsafe { IsWindow(hwnd) } != 0 {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                DestroyWindow(hwnd);
            }
            drain_quit();
        }

        let (outcome, updated_cfg) = {
            let state = state.borrow();
            (state.outcome, state.cfg.clone())
        };
        if registered {
            unsafe { UnregisterClassW(class_name.as_ptr(), module) };
        }
        fonts.delete();
        drop(state);

        if let Some(error) = loop_error {
            return Err(error);
        }
        if outcome == ControlOutcome::Saved {
            *cfg = updated_cfg;
        }
        Ok(outcome)
    }
}

#[cfg(all(test, windows))]
mod live_tests {
    use super::platform::{
        CAPTION, CLASS_NAME, CMD_SAVE, FIELD_ID_BASE, ID_STATUS_BOARD, ID_STATUS_CAP, LABEL_ID_BASE,
    };
    use super::*;
    use std::fs;
    use std::ptr::{null, null_mut};
    use std::thread;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetClientRect, GetDlgItem, GetSystemMetrics, GetWindowRect,
        GetWindowTextLengthW, GetWindowTextW, IsWindow, IsWindowVisible, PostMessageW,
        SendMessageW, BM_GETCHECK, BM_SETCHECK, CB_GETCURSEL, CB_GETLBTEXT, CB_SETCURSEL, IDOK,
        SM_CXSCREEN, SM_CYSCREEN, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WM_SETTEXT,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn rect_desc(rect: &RECT) -> String {
        format!(
            "({},{})-({},{})",
            rect.left, rect.top, rect.right, rect.bottom
        )
    }

    fn window_text(hwnd: HWND) -> String {
        let length = unsafe { GetWindowTextLengthW(hwnd) };
        if length <= 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; length as usize + 1];
        let copied = unsafe { GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
        String::from_utf16_lossy(&buffer[..copied.max(0) as usize])
    }

    fn field_control(hwnd: HWND, key: &str) -> HWND {
        let index = FIELDS
            .iter()
            .position(|field| field.key == key)
            .unwrap_or_else(|| panic!("unknown field {key}"));
        unsafe { GetDlgItem(hwnd, FIELD_ID_BASE + index as i32) }
    }

    fn set_control_text(control: HWND, text: &str) {
        let text_w = wide(text);
        unsafe { SendMessageW(control, WM_SETTEXT, 0, text_w.as_ptr() as LPARAM) };
    }

    fn combo_value(combo: HWND) -> String {
        let selected = unsafe { SendMessageW(combo, CB_GETCURSEL, 0, 0) };
        if selected < 0 {
            return String::new();
        }
        let mut buffer = [0u16; 128];
        let copied = unsafe {
            SendMessageW(
                combo,
                CB_GETLBTEXT,
                selected as usize,
                buffer.as_mut_ptr() as LPARAM,
            )
        };
        if copied < 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buffer[..(copied as usize).min(buffer.len())])
    }

    fn wait_until_gone(hwnd: HWND, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if unsafe { IsWindow(hwnd) } == 0 {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        unsafe { IsWindow(hwnd) == 0 }
    }

    fn wait_ready(timeout: Duration) -> HWND {
        let class_w = wide(CLASS_NAME);
        let last_id = FIELD_ID_BASE + FIELDS.len() as i32 - 1;
        let deadline = Instant::now() + timeout;
        loop {
            let hwnd = unsafe { FindWindowW(class_w.as_ptr(), null()) };
            if !hwnd.is_null()
                && unsafe { IsWindowVisible(hwnd) } != 0
                && !unsafe { GetDlgItem(hwnd, last_id) }.is_null()
            {
                return hwnd;
            }
            if Instant::now() >= deadline {
                return null_mut();
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn force_close(hwnd: HWND) {
        if !hwnd.is_null() && unsafe { IsWindow(hwnd) } != 0 {
            unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
        }
    }

    fn check_layout(hwnd: HWND, errors: &mut Vec<String>) {
        let mut window_rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let mut client = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            GetWindowRect(hwnd, &mut window_rect);
            GetClientRect(hwnd, &mut client);
        }
        let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        eprintln!(
            "[live] window={} client={}x{} screen={screen_w}x{screen_h}",
            rect_desc(&window_rect),
            client.right,
            client.bottom
        );
        if window_rect.left < 0
            || window_rect.top < 0
            || window_rect.right > screen_w
            || window_rect.bottom > screen_h
        {
            errors.push(format!(
                "window {} does not fit screen {screen_w}x{screen_h}",
                rect_desc(&window_rect)
            ));
        }
        for (index, spec) in FIELDS.iter().enumerate() {
            let control = unsafe { GetDlgItem(hwnd, FIELD_ID_BASE + index as i32) };
            if control.is_null() {
                errors.push(format!("missing control {}", spec.key));
                continue;
            }
            if unsafe { IsWindowVisible(control) } == 0 {
                errors.push(format!("hidden control {}", spec.key));
            }
            if spec.kind != Kind::Check {
                let label = unsafe { GetDlgItem(hwnd, LABEL_ID_BASE + index as i32) };
                if label.is_null()
                    || unsafe { IsWindowVisible(label) } == 0
                    || window_text(label) != spec.label
                {
                    errors.push(format!("missing or incorrect label for {}", spec.key));
                }
            }
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            unsafe { GetWindowRect(control, &mut rect) };
            if rect.left < window_rect.left
                || rect.top < window_rect.top
                || rect.right > window_rect.right
                || rect.bottom > window_rect.bottom
            {
                errors.push(format!("{} outside window: {}", spec.key, rect_desc(&rect)));
            }
        }
    }

    fn drive_save() -> Result<(), String> {
        let hwnd = wait_ready(Duration::from_secs(10));
        if hwnd.is_null() {
            return Err("окно не появилось".into());
        }
        thread::sleep(Duration::from_millis(180));
        let mut errors: Vec<String> = Vec::new();

        let title = window_text(hwnd);
        if title != CAPTION {
            errors.push(format!("title={title:?}"));
        }
        check_layout(hwnd, &mut errors);

        let board = window_text(unsafe { GetDlgItem(hwnd, ID_STATUS_BOARD) });
        if !board.contains("подключена") || !board.contains("v8") {
            errors.push(format!("board status={board:?}"));
        }
        let capability = window_text(unsafe { GetDlgItem(hwnd, ID_STATUS_CAP) });
        if !capability.contains("доступен") {
            errors.push(format!("capability status={capability:?}"));
        }

        for (key, expected) in [
            ("capture_fps", "60"),
            ("trigger_mode", "edge"),
            ("gate_button", "xbutton2"),
        ] {
            let actual = combo_value(field_control(hwnd, key));
            if actual != expected {
                errors.push(format!("{key}={actual:?}, expected {expected:?}"));
            }
        }
        for (key, expected) in [
            ("aim_speed", "1"),
            ("aim_height", "0.5"),
            ("aim_lower_color", "58, 210, 80"),
            ("aim_toggle_key", "f2"),
        ] {
            let actual = window_text(field_control(hwnd, key));
            if actual != expected {
                errors.push(format!("{key}={actual:?}, expected {expected:?}"));
            }
        }
        let aim_enabled = field_control(hwnd, "aim_enabled");
        if unsafe { SendMessageW(aim_enabled, BM_GETCHECK, 0, 0) } != 0 {
            errors.push("aim_enabled must start unchecked".into());
        }

        // Type new values through the controls, then press Save.
        set_control_text(field_control(hwnd, "aim_speed"), "2.5");
        set_control_text(field_control(hwnd, "color"), "12,34,56");
        set_control_text(field_control(hwnd, "aim_lower_color"), "10,20,30");
        set_control_text(field_control(hwnd, "aim_toggle_key"), "off");
        unsafe { SendMessageW(aim_enabled, BM_SETCHECK, 1, 0) };
        let fps_index = config::CAPTURE_RATES
            .iter()
            .position(|rate| *rate == 120)
            .unwrap_or(4);
        unsafe {
            SendMessageW(
                field_control(hwnd, "capture_fps"),
                CB_SETCURSEL,
                fps_index,
                0,
            )
        };

        if unsafe { PostMessageW(hwnd, WM_COMMAND, CMD_SAVE as usize, 0) } == 0 {
            errors.push("PostMessage(WM_COMMAND save) failed".into());
        }
        if !wait_until_gone(hwnd, Duration::from_secs(6)) {
            errors.push("window stayed open after a clean save".into());
            let dialog_class = wide("#32770");
            let caption = wide(CAPTION);
            let dialog = unsafe { FindWindowW(dialog_class.as_ptr(), caption.as_ptr()) };
            force_close(dialog);
            force_close(hwnd);
            let _ = wait_until_gone(hwnd, Duration::from_secs(2));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    fn drive_escape() -> Result<(), String> {
        let hwnd = wait_ready(Duration::from_secs(10));
        if hwnd.is_null() {
            return Err("окно не появилось".into());
        }
        thread::sleep(Duration::from_millis(150));
        unsafe { PostMessageW(hwnd, WM_KEYDOWN, VK_ESCAPE as usize, 0) };
        if wait_until_gone(hwnd, Duration::from_secs(5)) {
            Ok(())
        } else {
            force_close(hwnd);
            let _ = wait_until_gone(hwnd, Duration::from_secs(2));
            Err("Esc did not close the window".into())
        }
    }

    fn drive_close() -> Result<(), String> {
        let hwnd = wait_ready(Duration::from_secs(10));
        if hwnd.is_null() {
            return Err("окно не появилось".into());
        }
        thread::sleep(Duration::from_millis(150));
        unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
        if wait_until_gone(hwnd, Duration::from_secs(5)) {
            Ok(())
        } else {
            force_close(hwnd);
            let _ = wait_until_gone(hwnd, Duration::from_secs(2));
            Err("WM_CLOSE did not close the window".into())
        }
    }

    fn drive_refusal() -> Result<(), String> {
        let hwnd = wait_ready(Duration::from_secs(10));
        if hwnd.is_null() {
            return Err("окно не появилось".into());
        }
        thread::sleep(Duration::from_millis(150));
        let mut errors: Vec<String> = Vec::new();
        set_control_text(field_control(hwnd, "aim_speed"), "3.25");
        unsafe { PostMessageW(hwnd, WM_COMMAND, CMD_SAVE as usize, 0) };

        // Config::save fails because the target path is a directory; the window
        // must show an error box (class #32770 with our caption) and stay open.
        let dialog_class = wide("#32770");
        let caption = wide(CAPTION);
        let deadline = Instant::now() + Duration::from_secs(6);
        let mut dialog = null_mut();
        while Instant::now() < deadline {
            let candidate = unsafe { FindWindowW(dialog_class.as_ptr(), caption.as_ptr()) };
            if !candidate.is_null() && unsafe { IsWindowVisible(candidate) } != 0 {
                dialog = candidate;
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        if dialog.is_null() {
            errors.push("save failure did not show a message box".into());
        } else {
            let body = window_text(unsafe { GetDlgItem(dialog, 0xFFFF) });
            if !body.is_empty() && !body.contains("Не удалось сохранить") {
                errors.push(format!("unexpected error box text: {body:?}"));
            }
            if unsafe { IsWindow(hwnd) } == 0 {
                errors.push("main window closed after a failed save".into());
            } else {
                let kept = window_text(field_control(hwnd, "aim_speed"));
                if kept != "3.25" {
                    errors.push(format!(
                        "typed value changed while the error box was open: {kept:?}"
                    ));
                }
            }
            unsafe { PostMessageW(dialog, WM_CLOSE, 0, 0) };
            if !wait_until_gone(dialog, Duration::from_secs(3)) {
                unsafe { PostMessageW(dialog, WM_COMMAND, IDOK as usize, 0) };
                let _ = wait_until_gone(dialog, Duration::from_secs(2));
            }
            thread::sleep(Duration::from_millis(100));
            if unsafe { IsWindow(hwnd) } != 0 {
                let kept = window_text(field_control(hwnd, "aim_speed"));
                if kept != "3.25" {
                    errors.push(format!("typed value lost after the error box: {kept:?}"));
                }
                if unsafe { IsWindowVisible(hwnd) } == 0 {
                    errors.push("main window hidden after the error box".into());
                }
            } else {
                errors.push("main window closed after the error box was dismissed".into());
            }
        }
        if !hwnd.is_null() && unsafe { IsWindow(hwnd) } != 0 {
            unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
            if !wait_until_gone(hwnd, Duration::from_secs(3)) {
                errors.push("window did not close after the refusal phase".into());
                force_close(hwnd);
                let _ = wait_until_gone(hwnd, Duration::from_secs(2));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    /// Self-driving desktop smoke test. Run manually with:
    ///   cargo test --lib live_control_center_roundtrip -- --ignored --nocapture
    /// It opens the real window, drives the controls from a helper thread and
    /// checks save, Esc, WM_CLOSE and failed-save handling. The window is
    /// closed at the end of every phase, even when an assertion fails.
    #[test]
    #[ignore = "opens real desktop windows; run with --ignored --nocapture"]
    fn live_control_center_roundtrip() {
        let temp = tempfile::tempdir().expect("create isolated Control Center test directory");
        let dir = temp.path();
        let path = dir.join("config.json");
        let ctx = ControlCenterContext {
            connected: true,
            firmware: Some(8),
            protocol: Some(2),
            trigger_on: true,
            aim_capable: true,
            ..Default::default()
        };

        // 1. Save: controls -> validate -> Config::save -> *cfg updated.
        let mut cfg = Config::new(&path, config::defaults());
        let before = cfg.data.clone();
        let driver = thread::spawn(drive_save);
        let outcome = open(&mut cfg, &ctx).expect("open (save phase) failed");
        driver
            .join()
            .expect("save driver panicked")
            .expect("save phase assertions failed");
        assert_eq!(outcome, ControlOutcome::Saved);
        assert_eq!(cfg.data["aim_speed"], json!(2.5));
        assert_eq!(cfg.data["color"], json!([12, 34, 56]));
        assert_eq!(cfg.data["aim_lower_color"], json!([10, 20, 30]));
        assert_eq!(cfg.data["aim_toggle_key"], json!("off"));
        assert_eq!(cfg.data["aim_enabled"], json!(true));
        assert_eq!(cfg.data["capture_fps"], json!(120));
        assert_ne!(cfg.data, before);
        let stored = config::decode_config(&fs::read(&path).expect("saved config missing"), false)
            .expect("saved config must decode");
        assert_eq!(stored["aim_speed"], json!(2.5));
        assert_eq!(stored["aim_enabled"], json!(true));
        assert_eq!(stored["capture_fps"], json!(120));
        eprintln!(
            "[live] phase 1 (save) ok: aim_speed={} aim_enabled={}",
            stored["aim_speed"], stored["aim_enabled"]
        );

        // 2. Esc = Cancelled; cfg untouched.
        let before = cfg.data.clone();
        let driver = thread::spawn(drive_escape);
        let outcome = open(&mut cfg, &ctx).expect("open (Esc phase) failed");
        driver
            .join()
            .expect("Esc driver panicked")
            .expect("Esc phase assertions failed");
        assert_eq!(outcome, ControlOutcome::Cancelled);
        assert_eq!(cfg.data, before, "Esc must not modify cfg");
        eprintln!("[live] phase 2 (Esc -> Cancelled) ok");

        // 3. WM_CLOSE = Cancelled; cfg untouched.
        let before = cfg.data.clone();
        let driver = thread::spawn(drive_close);
        let outcome = open(&mut cfg, &ctx).expect("open (WM_CLOSE phase) failed");
        driver
            .join()
            .expect("WM_CLOSE driver panicked")
            .expect("WM_CLOSE phase assertions failed");
        assert_eq!(outcome, ControlOutcome::Cancelled);
        assert_eq!(cfg.data, before, "WM_CLOSE must not modify cfg");
        eprintln!("[live] phase 3 (WM_CLOSE -> Cancelled) ok");

        // 4. A failed Config::save shows an error box, keeps the window open
        //    with the typed value, and leaves cfg untouched.
        let blocked = dir.join("config-is-a-directory");
        fs::create_dir_all(&blocked).expect("create blocked path");
        let mut blocked_cfg = Config::new(&blocked, config::defaults());
        let blocked_before = blocked_cfg.data.clone();
        let driver = thread::spawn(drive_refusal);
        let outcome = open(&mut blocked_cfg, &ctx).expect("open (refusal phase) failed");
        driver
            .join()
            .expect("refusal driver panicked")
            .expect("refusal phase assertions failed");
        assert_eq!(outcome, ControlOutcome::Cancelled);
        assert_eq!(
            blocked_cfg.data, blocked_before,
            "failed save must not modify cfg"
        );
        eprintln!("[live] phase 4 (save refusal keeps window open, cfg untouched) ok");
    }
}
