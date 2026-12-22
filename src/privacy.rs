//! Privacy helpers: report/log redaction, secret-buffer wiping and a
//! current-user-only DACL for files that may contain controller credentials.

use serde_json::Value;

/// Keys whose scalar values must never be written to logs/reports.
fn always_secret(key: &str) -> bool {
    let k = key.to_ascii_lowercase().replace(['_', '-'], "");
    matches!(
        k.as_str(),
        "authkey"
            | "authkeyprotected"
            | "boardid"
            | "hidserial"
            | "serial"
            | "serialnumber"
            | "instanceid"
            | "machineguid"
            | "username"
            | "hostname"
            | "token"
            | "password"
            | "secret"
    )
}

/// Path-shaped keys are redacted only when their value really looks like a
/// path. This keeps human labels such as profile="Loaded" readable.
fn path_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase().replace(['_', '-'], "");
    matches!(
        k.as_str(),
        "path"
            | "profile"
            | "profilepath"
            | "configpath"
            | "reportpath"
            | "reportfolder"
            | "file"
            | "filename"
            | "backup"
            | "backuppath"
            | "folder"
            | "directory"
            | "sourcepath"
    )
}

fn looks_like_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    (bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/'))
        || text.starts_with("\\\\")
        || text.starts_with("//")
}

/// Recursively redact sensitive fields from a JSON value. Original keys and
/// shape are preserved so reports remain machine-readable.
pub fn redact_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (key, item) in map {
                if always_secret(key) {
                    out.insert(key.clone(), Value::String("<redacted>".into()));
                } else if path_key(key) {
                    match item {
                        Value::String(text) if looks_like_path(text) => {
                            out.insert(key.clone(), Value::String("<redacted>".into()));
                        }
                        Value::Array(items)
                            if !items.is_empty()
                                && items
                                    .iter()
                                    .all(|v| v.as_str().is_some_and(looks_like_path)) =>
                        {
                            out.insert(
                                key.clone(),
                                Value::Array(
                                    items
                                        .iter()
                                        .map(|_| Value::String("<redacted>".into()))
                                        .collect(),
                                ),
                            );
                        }
                        _ => {
                            out.insert(key.clone(), redact_value(item));
                        }
                    }
                } else {
                    out.insert(key.clone(), redact_value(item));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(redact_value).collect()),
        Value::String(text) => {
            let masked = redact_text(text);
            if masked != *text {
                Value::String(masked)
            } else {
                value.clone()
            }
        }
        other => other.clone(),
    }
}

fn replace_windows_paths(text: &str) -> String {
    // Hand-written scanner: mask drive paths (C:\...) and UNC paths.
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let bytes = rest.as_bytes();
        let mut cut = None;
        let mut i = 0;
        while i < bytes.len() {
            let drive = i + 2 < bytes.len()
                && bytes[i].is_ascii_alphabetic()
                && bytes[i + 1] == b':'
                && (bytes[i + 2] == b'\\' || bytes[i + 2] == b'/');
            let unc = i + 1 < bytes.len() && bytes[i] == b'\\' && bytes[i + 1] == b'\\';
            if drive || unc {
                // Do not start inside a longer token (e.g. a URL path).
                if i == 0
                    || bytes[i - 1].is_ascii_whitespace()
                    || b"([{\"'=,:;".contains(&bytes[i - 1])
                {
                    cut = Some(i);
                    break;
                }
            }
            i += 1;
        }
        let Some(start) = cut else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let end = tail
            .find(|c: char| c.is_whitespace() || [',', ';', ')', ']', '}', '"', '\''].contains(&c))
            .unwrap_or(tail.len());
        out.push_str("<path>");
        rest = &tail[end..];
    }
    out
}

/// Mask absolute Windows paths in free-form log/event text.
pub fn redact_text(text: &str) -> String {
    replace_windows_paths(text)
}

/// Wipe a byte buffer with volatile writes + compiler fence, suitable for
/// temporary plaintext/key material after conversion.
pub fn wipe_bytes(buf: &mut [u8]) {
    for byte in buf.iter_mut() {
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Restrict a file to the current user with a protected DACL (no inherited
/// ACEs). Best effort: callers decide whether a failure is report-worthy.
#[cfg(windows)]
pub fn restrict_acl(path: &std::path::Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        SetEntriesInAclW, SetNamedSecurityInfoW, EXPLICIT_ACCESS_W, GRANT_ACCESS,
        NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT, TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::{
        GetLengthSid, GetTokenInformation, TokenUser, DACL_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err("OpenProcessToken failed".into());
        }
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut needed);
        if needed == 0 {
            CloseHandle(token);
            return Err("GetTokenInformation size failed".into());
        }
        let mut buffer = vec![0u8; needed as usize];
        if GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr() as *mut _,
            needed,
            &mut needed,
        ) == 0
        {
            CloseHandle(token);
            return Err("GetTokenInformation failed".into());
        }
        let sid = (*(buffer.as_ptr() as *const TOKEN_USER)).User.Sid;
        if GetLengthSid(sid) == 0 {
            CloseHandle(token);
            return Err("invalid user SID".into());
        }
        let mut access: EXPLICIT_ACCESS_W = std::mem::zeroed();
        access.grfAccessPermissions = 0x001F_01FF; // FILE_ALL_ACCESS
        access.grfAccessMode = GRANT_ACCESS;
        access.grfInheritance = 0;
        let mut trustee: TRUSTEE_W = std::mem::zeroed();
        trustee.pMultipleTrustee = ptr::null_mut();
        trustee.MultipleTrusteeOperation = NO_MULTIPLE_TRUSTEE;
        trustee.TrusteeForm = TRUSTEE_IS_SID;
        trustee.TrusteeType = TRUSTEE_IS_USER;
        trustee.ptstrName = sid as *mut u16;
        access.Trustee = trustee;
        let mut acl = ptr::null_mut();
        if SetEntriesInAclW(1, &access, ptr::null(), &mut acl) != 0 || acl.is_null() {
            CloseHandle(token);
            return Err("SetEntriesInAclW failed".into());
        }
        let mut wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let rc = SetNamedSecurityInfoW(
            wide.as_mut_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            acl as *const _,
            ptr::null(),
        );
        LocalFree(acl as *mut _);
        CloseHandle(token);
        if rc != 0 {
            Err(format!("SetNamedSecurityInfoW failed: {rc}"))
        } else {
            Ok(())
        }
    }
}

#[cfg(not(windows))]
pub fn restrict_acl(_path: &std::path::Path) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redaction_hides_secrets_and_paths_but_keeps_status_labels() {
        let input = json!({
            "auth_key": "0x12345678",
            "board_id": [1, 2, 3],
            "hid_serial": "ABC",
            "profile": "Loaded",
            "report_path": "C:\\Users\\alice\\report.txt",
            "conditions": {"usb_path": "\\\\?\\HID#VID_1038", "serial": "XYZ", "safe": true},
            "events": ["Saved C:\\Users\\alice\\report.txt", "normal text"],
            "measurements": {"capture": {"p50_ms": 1.0}}
        });
        let redacted = redact_value(&input);
        assert_eq!(redacted["auth_key"], "<redacted>");
        assert_eq!(redacted["board_id"], "<redacted>");
        assert_eq!(redacted["profile"], "Loaded");
        assert_eq!(redacted["report_path"], "<redacted>");
        assert_eq!(redacted["conditions"]["serial"], "<redacted>");
        assert_eq!(redacted["conditions"]["safe"], true);
        assert_eq!(redacted["measurements"]["capture"]["p50_ms"], 1.0);
    }

    #[test]
    fn text_redaction_masks_windows_and_unc_paths() {
        let text = "saved C:\\Users\\alice\\Pupue\\report.txt ok; unc \\\\srv\\share\\file";
        let out = redact_text(text);
        assert!(out.contains("<path>"));
        assert!(!out.contains("alice"));
        assert!(!out.contains("share"));
        assert!(out.contains("ok;"));
        assert_eq!(redact_text("plain text, no paths"), "plain text, no paths");
    }

    #[test]
    fn wipe_clears_secret_bytes() {
        let mut buf = b"0123456789".to_vec();
        wipe_bytes(&mut buf);
        assert!(buf.iter().all(|b| *b == 0));
    }

    #[cfg(windows)]
    #[test]
    fn acl_restriction_succeeds_on_a_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.json");
        std::fs::write(&path, b"{}").unwrap();
        restrict_acl(&path).unwrap();
        let missing = dir.path().join("missing.json");
        assert!(restrict_acl(&missing).is_err());
    }
}
