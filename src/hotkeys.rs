//! Global hotkeys via `GetAsyncKeyState` (port of `core/hotkeys.py`).
//!
//! Supports physical mouse buttons (XButton1/XButton2, left/right/middle),
//! named keys (F1..F24, a-z, 0-9, space, esc, modifiers) and combos such as
//! `"ctrl+shift+x"`. Raw numeric virtual-key codes (`"0x06"` or `"6"`) are
//! accepted too, so lists written for other tools can be pasted in.

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Diagnostics::Debug::Beep;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// `GetAsyncKeyState` bit set while the key is physically down.
pub const GET_KEY_DOWN: u16 = 0x8000;

/// Named virtual-key codes shared with the Python implementation.
pub const VK_NAMED: &[(&str, u8)] = &[
    ("lmb", 0x01),
    ("left", 0x01),
    ("rmb", 0x02),
    ("right", 0x02),
    ("mmb", 0x04),
    ("middle", 0x04),
    ("xbutton1", 0x05),
    ("xbutton2", 0x06),
    ("ctrl", 0x11),
    ("control", 0x11),
    ("shift", 0x10),
    ("alt", 0x12),
    ("lctrl", 0xA2),
    ("rctrl", 0xA3),
    ("lshift", 0xA0),
    ("rshift", 0xA1),
    ("lalt", 0xA4),
    ("ralt", 0xA5),
    ("leftalt", 0xA4),
    ("rightalt", 0xA5),
    ("space", 0x20),
    ("esc", 0x1B),
    ("escape", 0x1B),
];

/// Every named key in the VK table (aliases included), in lookup order.
/// F1..F24, a-z and 0-9 are appended by [`vk_entries`].
pub fn vk_entries() -> Vec<(&'static str, u8)> {
    let mut out: Vec<(&'static str, u8)> = VK_NAMED.to_vec();
    out.extend((1u8..=24).map(|i| (f_key_name(i), 0x6F + i)));
    out.extend((0u8..26).map(|i| (letter_name(b'a' + i), 0x41 + i)));
    out.extend((0u8..10).map(|i| (digit_name(b'0' + i), 0x30 + i)));
    out
}

fn f_key_name(i: u8) -> &'static str {
    const NAMES: [&str; 25] = [
        "", "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12", "f13",
        "f14", "f15", "f16", "f17", "f18", "f19", "f20", "f21", "f22", "f23", "f24",
    ];
    NAMES[i as usize]
}

fn letter_name(c: u8) -> &'static str {
    const NAMES: [&str; 26] = [
        "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r",
        "s", "t", "u", "v", "w", "x", "y", "z",
    ];
    NAMES[(c - b'a') as usize]
}

fn digit_name(c: u8) -> &'static str {
    const NAMES: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    NAMES[(c - b'0') as usize]
}

/// Resolve a key name (`"xbutton2"`, `"F10"`, `"ctrl"`) or raw code
/// (`"0x06"`, `"6"`) to a virtual-key code in `1..=255`.
///
/// Lookup is case-insensitive and trims surrounding whitespace. Unknown names
/// and out-of-range numeric codes return `None`.
pub fn vk_code(name: &str) -> Option<u8> {
    let s = name.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    if let Some(&(_, vk)) = VK_NAMED.iter().find(|(n, _)| *n == s) {
        return Some(vk);
    }
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b'f' && bytes[1..].iter().all(u8::is_ascii_digit) {
        if let Ok(n) = s[1..].parse::<u32>() {
            if (1..=24).contains(&n) {
                return Some(0x6F + n as u8);
            }
        }
        return None;
    }
    if bytes.len() == 1 {
        let c = bytes[0];
        if c.is_ascii_lowercase() {
            return Some(0x41 + (c - b'a'));
        }
        if c.is_ascii_digit() {
            return Some(0x30 + (c - b'0'));
        }
    }
    let parsed = if let Some(hex) = s.strip_prefix("0x") {
        u32::from_str_radix(hex, 16).ok()
    } else if s.bytes().all(|b| b.is_ascii_digit()) {
        s.parse::<u32>().ok()
    } else {
        None
    };
    parsed
        .filter(|vk| (1..0x100).contains(vk))
        .map(|vk| vk as u8)
}

/// Split a combo (`"ctrl+shift+x"`) into virtual-key codes. Returns `None` when
/// the spec is empty or any part is unknown.
pub fn combo_codes(spec: &str) -> Option<Vec<u8>> {
    let parts: Vec<String> = spec
        .to_ascii_lowercase()
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect();
    if parts.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(parts.len());
    for part in &parts {
        out.push(vk_code(part)?);
    }
    Some(out)
}

/// True while the named key is physically held. Unknown names are `false`.
pub fn is_down(name: &str) -> bool {
    let Some(vk) = vk_code(name) else {
        return false;
    };
    let state = unsafe { GetAsyncKeyState(vk as i32) };
    (state as u16 & GET_KEY_DOWN) != 0
}

/// True when every part of `spec` (for example `"ctrl+shift+x"`) is held
/// simultaneously. An empty spec, `"+"`, or a spec with an unknown part is
/// `false`.
pub fn combo_down(spec: &str) -> bool {
    let Some(codes) = combo_codes(spec) else {
        return false;
    };
    codes.into_iter().all(|vk| {
        let state = unsafe { GetAsyncKeyState(vk as i32) };
        (state as u16 & GET_KEY_DOWN) != 0
    })
}

/// Lower-cased executable file name of the foreground window, or an empty
/// string on failure. The foreground window is re-checked after reading the
/// image path so a focus change mid-query cannot attribute the wrong process.
pub fn foreground_process() -> String {
    unsafe {
        let window = GetForegroundWindow();
        if window.is_null() {
            return String::new();
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(window, &mut pid);
        if pid == 0 {
            return String::new();
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return String::new();
        }
        let mut buffer = [0u16; 1024];
        let mut size = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size);
        CloseHandle(process);
        if ok == 0 || GetForegroundWindow() != window {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buffer[..(size as usize).min(buffer.len())]);
        path.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase()
    }
}

/// Non-blocking beep: `Beep()` sleeps for the duration, so it runs on a named
/// daemon thread and never stalls the trigger loop.
pub fn beep(freq: u32, duration_ms: u32) {
    if cfg!(test) {
        return;
    }
    queue_beep(move || {
        // SAFETY: Beep takes only integer values and borrows no memory.
        unsafe { Beep(freq, duration_ms) };
    });
}

fn queue_beep(play: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("pupue-beep".into())
        .spawn(play);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vk_table_matches_the_python_reference() {
        for (name, vk) in [
            ("f1", 0x70u8),
            ("f10", 0x79),
            ("f24", 0x87),
            ("a", 0x41),
            ("z", 0x5A),
            ("0", 0x30),
            ("9", 0x39),
            ("ctrl", 0x11),
            ("control", 0x11),
            ("shift", 0x10),
            ("alt", 0x12),
            ("space", 0x20),
            ("esc", 0x1B),
            ("escape", 0x1B),
            ("xbutton1", 0x05),
            ("xbutton2", 0x06),
            ("lctrl", 0xA2),
            ("rctrl", 0xA3),
            ("lshift", 0xA0),
            ("rshift", 0xA1),
            ("lalt", 0xA4),
            ("ralt", 0xA5),
            ("leftalt", 0xA4),
            ("rightalt", 0xA5),
            ("lmb", 0x01),
            ("left", 0x01),
            ("rmb", 0x02),
            ("right", 0x02),
            ("mmb", 0x04),
            ("middle", 0x04),
        ] {
            assert_eq!(vk_code(name), Some(vk), "named key {name}");
        }
        for i in 1..=24u8 {
            assert_eq!(vk_code(&format!("f{i}")), Some(0x6F + i), "F{i}");
        }
        for i in 0..26u8 {
            let name = (b'a' + i) as char;
            assert_eq!(vk_code(&name.to_string()), Some(0x41 + i), "letter {name}");
        }
        for i in 0..10u8 {
            let name = (b'0' + i) as char;
            assert_eq!(vk_code(&name.to_string()), Some(0x30 + i), "digit {name}");
        }
        assert_eq!(vk_entries().len(), VK_NAMED.len() + 24 + 26 + 10);
    }

    #[test]
    fn vk_parsing_is_case_insensitive_trimmed_and_numeric() {
        assert_eq!(vk_code(" F10 "), Some(0x79));
        assert_eq!(vk_code("XBUTTON2"), Some(0x06));
        assert_eq!(vk_code("0x06"), Some(0x06));
        assert_eq!(vk_code("6"), Some(0x36));
        assert_eq!(vk_code("0x87"), Some(0x87));
        assert_eq!(vk_code("0xa2"), Some(0xA2));
        assert_eq!(vk_code("0X41"), Some(0x41));
        assert_eq!(vk_code("0"), Some(0x30));
        for bad in [
            "",
            "   ",
            "not-a-key",
            "f0",
            "f25",
            "f100",
            "0x00",
            "0x100",
            "-1",
            "256",
        ] {
            assert_eq!(vk_code(bad), None, "{bad:?} must not resolve");
        }
        assert!(!is_down("not-a-key"));
        assert!(!is_down(""));
        assert!(!is_down("  "));
    }

    #[test]
    fn combos_require_every_known_part() {
        assert_eq!(combo_codes("ctrl+shift+x"), Some(vec![0x11, 0x10, 0x58]));
        assert_eq!(combo_codes("ctrl+alt+q"), Some(vec![0x11, 0x12, 0x51]));
        assert_eq!(combo_codes(" ctrl + F24 "), Some(vec![0x11, 0x87]));
        assert_eq!(combo_codes(""), None);
        assert_eq!(combo_codes("+"), None);
        assert_eq!(combo_codes("ctrl+nope"), None);
        assert_eq!(combo_codes("ctrl+"), Some(vec![0x11]));
        assert!(!combo_down(""));
        assert!(!combo_down("+"));
        assert!(!combo_down("ctrl+nope"));
        // deterministic: unknown part makes the whole combo false
        assert!(!combo_down("ctrl+not-a-key+shift"));
    }

    #[test]
    fn beep_does_not_block_and_foreground_is_a_string() {
        // Exercise the real queue without playing a tone on the user's PC.
        let (tx, rx) = std::sync::mpsc::channel();
        let start = std::time::Instant::now();
        queue_beep(move || {
            std::thread::sleep(std::time::Duration::from_millis(120));
            let _ = tx.send(());
        });
        assert!(
            start.elapsed().as_millis() < 60,
            "beep must return immediately"
        );
        rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        let _ = foreground_process(); // must never panic; contents depend on focus
    }
}
