//! Windows USB identity / driver-binding diagnostics (read-only, no admin needed).
//!
//! Port of core/winusb.py. The module inspects INF files and the registry to
//! answer which vendor drivers or filters claim a VID/PID and which PIDs are
//! unused, so an impersonated HID identity can avoid Code 10 failures.

use regex::Regex;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const INF_DIRS: [&str; 1] = [r"C:\Windows\INF"];
pub const DRIVERSTORE: &str = r"C:\Windows\System32\DriverStore\FileRepository";
pub const ENUM_USB: &str = r"SYSTEM\CurrentControlSet\Enum\USB";
pub const ENUM_HID: &str = r"SYSTEM\CurrentControlSet\Enum\HID";

fn dev_id_re() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"VID_([0-9A-Fa-f]{4})&PID_([0-9A-Fa-f]{4})(?:&MI_([0-9A-Fa-f]{2}))?").unwrap()
    })
}

fn inf_entry_re() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?m)^\s*[^;\[\r\n]*=\s*([\w.]+)\s*,\s*(USB\\[0-9A-Za-z&_\\]+)").unwrap()
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InfClaim {
    pub inf: String,
    pub section: String,
    pub device_id: String,
    pub pid: u16,
    pub mi: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceInstance {
    pub model: String,
    pub pid: Option<u16>,
    pub mi: Option<u8>,
    pub service: Option<String>,
    pub class: Option<String>,
    pub driver: Option<String>,
    pub device_desc: Option<String>,
    pub config_flags: Option<u32>,
    pub lower_filters: Vec<String>,
    pub upper_filters: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IdentityReport {
    pub vid: u16,
    pub pid: u16,
    pub inf_claims: Vec<InfClaim>,
    pub instances: Vec<DeviceInstance>,
    pub history_pids: Vec<u16>,
    pub filters: BTreeMap<String, Vec<Option<u8>>>,
    pub warnings: Vec<String>,
    pub safe: bool,
}

fn list_inf_dir(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_inf = path
            .extension()
            .map(|e| e.to_string_lossy().eq_ignore_ascii_case("inf"))
            .unwrap_or(false);
        if is_inf && path.is_file() {
            out.push(path);
        }
    }
}

/// All INF files: *.inf in each directory and optionally DriverStore/*/*.inf.
pub fn inf_files(dirs: Option<&[PathBuf]>, include_driverstore: bool) -> Vec<PathBuf> {
    let default_dirs: Vec<PathBuf> = INF_DIRS.iter().map(PathBuf::from).collect();
    let dirs = dirs.unwrap_or(&default_dirs);
    let mut out = Vec::new();
    for dir in dirs {
        if dir.is_dir() {
            list_inf_dir(dir, &mut out);
        }
    }
    if include_driverstore {
        let store = Path::new(DRIVERSTORE);
        if let Ok(entries) = fs::read_dir(store) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    list_inf_dir(&path, &mut out);
                }
            }
        }
    }
    out
}

/// Read an INF accepting UTF-16 (usual) and ANSI/UTF-8 encodings.
pub fn read_inf(path: &Path) -> String {
    let Ok(raw) = fs::read(path) else {
        return String::new();
    };
    if raw.starts_with(&[0xff, 0xfe]) || raw.starts_with(&[0xfe, 0xff]) {
        let data = &raw[2..];
        let units: Vec<u16> = data
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    let head = &raw[..raw.len().min(200)];
    if head.contains(&0) {
        let units: Vec<u16> = raw
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(&raw).into_owned()
}

/// List of {inf, section, device_id, mi, pid} for INFs claiming this VID (or VID+PID).
pub fn inf_claims(
    vid: u16,
    pid: Option<u16>,
    dirs: Option<&[PathBuf]>,
    include_driverstore: bool,
) -> Vec<InfClaim> {
    let mut hits = Vec::new();
    let needle = format!("VID_{vid:04X}");
    for path in inf_files(dirs, include_driverstore) {
        let text = read_inf(&path);
        if text.is_empty() || !text.to_uppercase().contains(&needle) {
            continue;
        }
        for cap in inf_entry_re().captures_iter(&text) {
            let section = cap[1].to_string();
            let device_id = cap[2].to_string();
            let Some(dm) = dev_id_re().captures(&device_id) else {
                continue;
            };
            let this_vid = u16::from_str_radix(&dm[1], 16).unwrap_or(0);
            if this_vid != vid {
                continue;
            }
            let this_pid = u16::from_str_radix(&dm[2], 16).unwrap_or(0);
            if let Some(want) = pid {
                if this_pid != want {
                    continue;
                }
            }
            let mi = dm
                .get(3)
                .and_then(|m| u8::from_str_radix(m.as_str(), 16).ok());
            hits.push(InfClaim {
                inf: path.to_string_lossy().into_owned(),
                section,
                device_id,
                pid: this_pid,
                mi,
            });
        }
    }
    hits
}

/// All PIDs of vid claimed by any INF (sorted ints).
pub fn inf_pids(vid: u16, dirs: Option<&[PathBuf]>, include_driverstore: bool) -> Vec<u16> {
    let mut pids: Vec<u16> = inf_claims(vid, None, dirs, include_driverstore)
        .into_iter()
        .map(|c| c.pid)
        .collect();
    pids.sort_unstable();
    pids.dedup();
    pids
}

/// Installed USB instances for this VID/PID with their driver binding.
pub fn device_instances(vid: u16, pid: Option<u16>) -> Vec<DeviceInstance> {
    let pattern = match pid {
        Some(pid) => format!(r"^VID_{vid:04X}&PID_{pid:04X}"),
        None => format!(r"^VID_{vid:04X}&PID_[0-9A-Fa-f]{{4}}"),
    };
    let Ok(re) = Regex::new(&pattern) else {
        return Vec::new();
    };
    let models = enum_subkeys(ENUM_USB, &re);
    let mut out = Vec::new();
    for model in models {
        let m = dev_id_re().captures(&model);
        let this_pid = m.as_ref().and_then(|c| u16::from_str_radix(&c[2], 16).ok());
        let mi = m
            .as_ref()
            .and_then(|c| c.get(3))
            .and_then(|x| u8::from_str_radix(x.as_str(), 16).ok());
        let vals = instance_values(ENUM_USB, &model);
        let get_str = |name: &str| -> Option<String> {
            vals.get(name)
                .and_then(|(bytes, vtype)| decode_string_value(bytes, *vtype))
        };
        let lower = vals
            .get("LowerFilters")
            .map(|(b, t)| decode_filter_list(b, *t))
            .unwrap_or_default();
        let upper = vals
            .get("UpperFilters")
            .map(|(b, t)| decode_filter_list(b, *t))
            .unwrap_or_default();
        let config_flags = vals.get("ConfigFlags").and_then(|(b, _)| {
            if b.len() >= 4 {
                Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            } else {
                None
            }
        });
        out.push(DeviceInstance {
            model,
            pid: this_pid,
            mi,
            service: get_str("Service"),
            class: get_str("Class"),
            driver: get_str("Driver"),
            device_desc: get_str("DeviceDesc"),
            config_flags,
            lower_filters: lower,
            upper_filters: upper,
        });
    }
    out.sort_by_key(|d| d.mi.map(i32::from).unwrap_or(-1));
    out
}

/// PIDs of vid that Windows has ever seen as a HID device.
pub fn hid_history(vid: u16, pid: Option<u16>) -> Vec<u16> {
    let pattern = match pid {
        Some(pid) => format!(r"^VID_{vid:04X}&PID_{pid:04X}"),
        None => format!(r"^VID_{vid:04X}&PID_[0-9A-Fa-f]{{4}}"),
    };
    let Ok(re) = Regex::new(&pattern) else {
        return Vec::new();
    };
    let mut pids: Vec<u16> = Vec::new();
    for model in enum_subkeys(ENUM_HID, &re) {
        if let Some(m) = dev_id_re().captures(&model) {
            if let Ok(p) = u16::from_str_radix(&m[2], 16) {
                pids.push(p);
            }
        }
    }
    pids.sort_unstable();
    pids.dedup();
    pids
}

/// Full diagnosis for a VID/PID the firmware is about to impersonate.
pub fn check_identity(
    vid: u16,
    pid: u16,
    dirs: Option<&[PathBuf]>,
    include_driverstore: bool,
) -> IdentityReport {
    let claims = inf_claims(vid, Some(pid), dirs, include_driverstore);
    let instances = device_instances(vid, Some(pid));
    let mut filters: BTreeMap<String, Vec<Option<u8>>> = BTreeMap::new();
    for inst in &instances {
        for f in inst.lower_filters.iter().chain(inst.upper_filters.iter()) {
            filters.entry(f.clone()).or_default().push(inst.mi);
        }
    }
    let mut warnings = Vec::new();
    if !claims.is_empty() {
        let mut ids: Vec<String> = claims
            .iter()
            .map(|c| match c.mi {
                Some(mi) => format!("MI_{mi:02}"),
                None => "whole device".to_string(),
            })
            .collect();
        ids.sort();
        ids.dedup();
        let word = if claims.len() == 1 {
            "entry"
        } else {
            "entries"
        };
        warnings.push(format!(
            "{} INF {word} claim this VID/PID ({})",
            claims.len(),
            ids.join(", ")
        ));
    }
    for (name, mis) in &filters {
        let where_: Vec<String> = mis
            .iter()
            .map(|mi| match mi {
                Some(m) => format!("MI_{m:02}"),
                None => "?".to_string(),
            })
            .collect();
        warnings.push(format!(
            "driver/filter '{name}' is attached to {} - a vendor driver on the HID command interface makes it unstartable (Device Manager: Code 10)",
            where_.join(", ")
        ));
    }
    if claims.is_empty() && filters.is_empty() {
        warnings.push(
            "no vendor INF or filter claims this VID/PID - the generic HID driver will own every interface (good)"
                .to_string(),
        );
    }
    let safe = claims.is_empty() && filters.is_empty();
    IdentityReport {
        vid,
        pid,
        inf_claims: claims,
        instances,
        history_pids: hid_history(vid, None),
        filters,
        warnings,
        safe,
    }
}

/// PIDs of vid no INF claims and Windows has never seen. Nearby values first.
pub fn suggest_pids(vid: u16, count: usize) -> Vec<u16> {
    suggest_pids_in(vid, count, &[(0x1800, 0x18FF), (0x1000, 0x1FFF)])
}

pub fn suggest_pids_in(vid: u16, count: usize, ranges: &[(u16, u16)]) -> Vec<u16> {
    let mut used: std::collections::BTreeSet<u16> = inf_pids(vid, None, true).into_iter().collect();
    used.extend(hid_history(vid, None));
    for d in device_instances(vid, None) {
        if let Some(p) = d.pid {
            used.insert(p);
        }
    }
    let mut out = Vec::new();
    for &(lo, hi) in ranges {
        for n in lo..=hi {
            if !used.contains(&n) {
                out.push(n);
                if out.len() >= count {
                    return out;
                }
            }
        }
    }
    out
}

/// Human-readable multi-line report for the CLI.
pub fn format_report(vid: u16, pid: u16, info: Option<&IdentityReport>) -> String {
    let fallback;
    let info = match info {
        Some(i) => i,
        None => {
            fallback = check_identity(vid, pid, None, true);
            &fallback
        }
    };
    let mut lines = vec![format!("USB identity check for {vid:#06x}:{pid:#06x}")];
    lines.push(format!(
        "  INF entries claiming it : {}",
        info.inf_claims.len()
    ));
    for c in info.inf_claims.iter().take(8) {
        let mi = match c.mi {
            Some(m) => format!("MI_{m:02}"),
            None => "device".to_string(),
        };
        let base = Path::new(&c.inf)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| c.inf.clone());
        lines.push(format!("      {base} -> {} ({mi})", c.device_id));
    }
    if info.inf_claims.len() > 8 {
        lines.push(format!("      ... and {} more", info.inf_claims.len() - 8));
    }
    lines.push(format!(
        "  installed instances     : {}",
        info.instances.len()
    ));
    for d in &info.instances {
        let mi = match d.mi {
            Some(m) => format!("MI_{m:02}"),
            None => "device".to_string(),
        };
        let mut extra = Vec::new();
        if let Some(s) = &d.service {
            if !s.is_empty() {
                extra.push(format!("service={s}"));
            }
        }
        if !d.lower_filters.is_empty() {
            extra.push(format!("lower={}", d.lower_filters.join(",")));
        }
        if !d.upper_filters.is_empty() {
            extra.push(format!("upper={}", d.upper_filters.join(",")));
        }
        let tail = if extra.is_empty() {
            "(none)".to_string()
        } else {
            extra.join(" ")
        };
        lines.push(format!("      {mi}: {tail}"));
    }
    if !info.history_pids.is_empty() {
        lines.push(format!(
            "  seen before (other PIDs): {}",
            info.history_pids
                .iter()
                .map(|p| format!("{p:#06x}"))
                .collect::<Vec<_>>()
                .join(" ")
        ));
    }
    for w in &info.warnings {
        lines.push(format!("  ! {w}"));
    }
    if !info.safe {
        let free = suggest_pids(vid, 4);
        if !free.is_empty() {
            lines.push(format!(
                "  free PIDs of this VID: {}",
                free.iter()
                    .map(|p| format!("{p:#06x}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            ));
        }
    }
    lines.join("\n")
}

// ---- registry helpers --------------------------------------------------------

#[cfg(windows)]
mod registry {
    use regex::Regex;
    use std::collections::BTreeMap;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    fn open_enum(root: &str) -> Option<RegKey> {
        RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(root).ok()
    }

    pub fn enum_subkeys(root: &str, pattern: &Regex) -> Vec<String> {
        let Some(key) = open_enum(root) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for name in key.enum_keys().flatten() {
            if pattern.is_match(&name) {
                out.push(name);
            }
        }
        out
    }

    type RawValue = (Vec<u8>, u32);

    fn collect_values(key: &RegKey, out: &mut BTreeMap<String, RawValue>) {
        for (name, value) in key.enum_values().flatten() {
            out.entry(name)
                .or_insert((value.bytes.to_vec(), value.vtype as u32));
        }
    }

    /// Merge values of the model key and its instance subkeys (model wins).
    pub fn instance_values(root: &str, model_name: &str) -> BTreeMap<String, RawValue> {
        let mut values: BTreeMap<String, RawValue> = BTreeMap::new();
        let full = format!(r"{root}\{model_name}");
        let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(&full) else {
            return values;
        };
        for (name, value) in key.enum_values().flatten() {
            values
                .entry(name)
                .or_insert((value.bytes.to_vec(), value.vtype as u32));
        }
        for sub in key.enum_keys().flatten() {
            if let Ok(skey) = key.open_subkey(&sub) {
                collect_values(&skey, &mut values);
            }
        }
        values
    }

    fn decode_utf16(bytes: &[u8]) -> Option<String> {
        if bytes.is_empty() {
            return None;
        }
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|u| *u != 0)
            .collect();
        if units.is_empty() {
            return None;
        }
        Some(String::from_utf16_lossy(&units))
    }

    /// REG_SZ/REG_EXPAND_SZ/REG_MULTI_SZ text value as a list of nonempty strings.
    pub fn decode_filter_list(bytes: &[u8], _vtype: u32) -> Vec<String> {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let mut out = Vec::new();
        let mut cur = String::new();
        for unit in units {
            if unit == 0 {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            } else if let Some(ch) = char::from_u32(unit as u32) {
                cur.push(ch);
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        out
    }

    pub fn decode_string_value(bytes: &[u8], vtype: u32) -> Option<String> {
        if vtype == 1 || vtype == 2 {
            return decode_utf16(bytes);
        }
        if vtype == 7 {
            return decode_filter_list(bytes, vtype).into_iter().next();
        }
        None
    }
}

#[cfg(windows)]
use registry::{decode_filter_list, decode_string_value, enum_subkeys, instance_values};

#[cfg(not(windows))]
fn enum_subkeys(_root: &str, _pattern: &Regex) -> Vec<String> {
    Vec::new()
}

#[cfg(not(windows))]
type RawValue = (Vec<u8>, u32);

#[cfg(not(windows))]
fn instance_values(_root: &str, _model_name: &str) -> BTreeMap<String, RawValue> {
    BTreeMap::new()
}

#[cfg(not(windows))]
fn decode_string_value(_bytes: &[u8], _vtype: u32) -> Option<String> {
    None
}

#[cfg(not(windows))]
fn decode_filter_list(_bytes: &[u8], _vtype: u32) -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    const UTF8_INF: &str = "[Version]\nClass=HIDClass\n\n[Manufacturer]\n%Mfr%=Vendor, NTamd64\n\n[Vendor.NTamd64]\n%Dev.A% = vendor.Device, USB\\VID_1234&PID_5678&MI_00\n%Dev.B% = vendor.Device, USB\\VID_1234&PID_5678&MI_01\n%Dev.C% = other.Device,  USB\\VID_1234&PID_9999&MI_02\n%Dev.D% = vendor.Device, USB\\VID_4321&PID_5678&MI_00\n%Dev.E% = vendor.Device, USB\\VID_1234&PID_5678\n";

    fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("oem11.inf"), UTF8_INF).unwrap();
        dir
    }

    #[test]
    fn reads_utf8_and_utf16_inf() {
        let dir = fixture();
        assert!(read_inf(&dir.path().join("oem11.inf")).contains("VID_1234"));
        let text = "[Version]\nClass=HIDClass\n[Other]\n%Dev.F%=other.Device, USB\\VID_1234&PID_5678&MI_03\n";
        let mut raw = vec![0xff, 0xfe];
        for u in text.encode_utf16() {
            raw.extend_from_slice(&u.to_le_bytes());
        }
        fs::write(dir.path().join("oem12.inf"), raw).unwrap();
        assert!(read_inf(&dir.path().join("oem12.inf")).contains("VID_1234"));
        assert_eq!(read_inf(&dir.path().join("nope.inf")), "");
    }

    #[test]
    fn inf_claims_and_pids() {
        let dir = fixture();
        let dirs = vec![dir.path().to_path_buf()];
        let claims = inf_claims(0x1234, Some(0x5678), Some(&dirs), false);
        let mut ids: Vec<String> = claims.iter().map(|c| c.device_id.clone()).collect();
        ids.sort();
        assert_eq!(
            ids,
            vec![
                "USB\\VID_1234&PID_5678",
                "USB\\VID_1234&PID_5678&MI_00",
                "USB\\VID_1234&PID_5678&MI_01"
            ]
        );
        let mut mis: Vec<u8> = claims.iter().filter_map(|c| c.mi).collect();
        mis.sort_unstable();
        assert_eq!(mis, vec![0, 1]);
        assert!(claims.iter().any(|c| c.mi.is_none()));
        assert!(claims.iter().all(|c| c.pid == 0x5678));
        assert_eq!(inf_claims(0xaaaa, Some(0x5678), Some(&dirs), false), vec![]);
        assert_eq!(inf_pids(0x1234, Some(&dirs), false), vec![0x5678, 0x9999]);
        let sections: std::collections::BTreeSet<&str> =
            claims.iter().map(|c| c.section.as_str()).collect();
        assert_eq!(
            sections.into_iter().collect::<Vec<_>>(),
            vec!["vendor.Device"]
        );
        assert_eq!(
            inf_claims(0x4321, Some(0x5678), Some(&dirs), false).len(),
            1
        );
    }

    #[test]
    fn identity_report_and_format() {
        let dir = fixture();
        let dirs = vec![dir.path().to_path_buf()];
        let info = check_identity(0x1234, 0x5678, Some(&dirs), false);
        assert!(!info.safe);
        assert_eq!(info.inf_claims.len(), 3);
        assert!(info.warnings.iter().any(|w| w.contains("claim")));
        let clean = check_identity(0x1234, 0xaaaa, Some(&dirs), false);
        assert!(clean.safe);
        assert!(clean
            .warnings
            .iter()
            .any(|w| w.contains("generic HID driver")));
        assert!(format_report(0x1234, 0x5678, Some(&info)).contains("0x1234:0x5678"));
        assert!(format_report(0x1234, 0x5678, Some(&info)).contains("oem11.inf"));
        assert!(format_report(0x1234, 0x5678, Some(&info)).contains("MI_00"));
        assert!(format_report(0x1234, 0x5678, Some(&info)).contains("free PIDs"));
        assert!(format_report(0x1234, 0xaaaa, Some(&clean)).contains("generic HID driver"));
        assert!(!format_report(0x1234, 0xaaaa, Some(&clean)).contains("free PIDs"));
    }
}
