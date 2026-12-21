//! Gate setting helpers shared by the terminal settings screen.

use crate::codec::{self, GateKind};

/// Validate a user-entered gate and return its canonical Config form.
/// Unknown values are rejected; an empty or "none"/"off" value disables gating.
pub fn canonical_gate(name: &str) -> Result<String, String> {
    let trimmed = name.trim().to_lowercase();
    if trimmed.is_empty() {
        return Err("Укажите кнопку или клавишу, либо none.".to_string());
    }
    let canonical = match codec::gate_kind(&trimmed, GateKind::Mouse(4)) {
        GateKind::Key(key) => key.to_string(),
        GateKind::None => "none".to_string(),
        GateKind::Mouse(bit) => {
            if [
                "left", "lmb", "right", "rmb", "middle", "mmb", "wheel", "xbutton1", "m4", "back",
                "xbutton2", "m5", "forward",
            ]
            .contains(&trimmed.as_str())
            {
                trimmed.clone()
            } else if trimmed.chars().all(|c| c.is_ascii_digit()) || trimmed.starts_with("0x") {
                match bit {
                    0 => "0x01",
                    1 => "0x02",
                    2 => "0x04",
                    3 => "0x05",
                    4 => "0x06",
                    _ => "xbutton2",
                }
                .to_string()
            } else {
                return Err(format!("Неизвестная кнопка-гейт: {name}"));
            }
        }
    };
    // A numeric code that did not resolve is rejected instead of silently
    // falling back to XButton2.
    if (trimmed.chars().all(|c| c.is_ascii_digit()) || trimmed.starts_with("0x"))
        && canonical == "xbutton2"
        && trimmed != "6"
    {
        return Err(format!("Неизвестная кнопка-гейт: {name}"));
    }
    Ok(canonical)
}
