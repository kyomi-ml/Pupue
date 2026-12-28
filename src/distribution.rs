//! Explicit release checks and local, side-by-side update preparation.
//! No URLs or paths come from the page. Only the metadata check needs network
//! access. A release must pass the pinned verifier before and after staging.
use crate::{paths, privacy, release, safeio};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

const STABLE: &str = "https://api.github.com/repos/kyomi-ml/Silune/releases/latest";
const PREVIEW: &str = "https://api.github.com/repos/kyomi-ml/Silune/releases?per_page=20";
const MAX_RESPONSE: usize = 2 * 1024 * 1024;
const MANIFEST: &str = "pupue.release.json";
const INVALID: &str = "invalid";
const STORAGE: &str = "storage";
const NETWORK: &str = "network";
type Result<T> = std::result::Result<T, &'static str>;

fn version(input: &str) -> Option<[u32; 3]> {
    let parts: [&str; 3] = input.split('.').collect::<Vec<_>>().try_into().ok()?;
    if parts.iter().any(|part| {
        part.is_empty()
            || part.len() > 5
            || (part.starts_with('0') && part.len() > 1)
            || !part.bytes().all(|n| n.is_ascii_digit())
    }) {
        return None;
    }
    Some([
        parts[0].parse().ok()?,
        parts[1].parse().ok()?,
        parts[2].parse().ok()?,
    ])
}

fn tag(entry: &Value, preview: bool) -> Option<([u32; 3], &str)> {
    if entry["draft"] != false || entry["prerelease"] != preview {
        return None;
    }
    let raw = entry["tag_name"].as_str()?;
    let name = raw.strip_prefix(['v', 'V']).unwrap_or(raw);
    if name.len() > 64 {
        return None;
    }
    let core = match name.split_once('-') {
        Some((core, suffix))
            if preview
                && !suffix.is_empty()
                && suffix.split('.').all(|s| {
                    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                }) =>
        {
            core
        }
        Some(_) => return None,
        None => name,
    };
    Some((version(core)?, name))
}

// Preview is informational. A suffixed tag is never converted into a trusted
// local manifest version or used to select a URL, file or directory.
fn parse_metadata(bytes: &[u8], preview: bool, current: &str) -> Result<Value> {
    if bytes.len() > MAX_RESPONSE {
        return Err(NETWORK);
    }
    let body: Value = serde_json::from_slice(bytes).map_err(|_| NETWORK)?;
    let studio = crate::product_version::windows_version(current).is_some();
    let compatible = |name: &str| {
        let core = name.split('-').next().unwrap_or(name);
        !studio
            || (crate::product_version::windows_version(core).is_some()
                && (preview || !core.starts_with("0.")))
    };
    let found = if preview {
        let releases = body.as_array().ok_or(NETWORK)?;
        releases
            .iter()
            .take(20)
            .rev()
            .filter_map(|v| tag(v, true))
            .filter(|(_, name)| compatible(name))
            .max_by_key(|t| t.0)
    } else {
        Some(tag(&body, false).ok_or(NETWORK)?).filter(|(_, name)| compatible(name))
    };
    let Some((number, name)) = found else {
        return Ok(json!({"status":"none"}));
    };
    let status = if number > version(current).ok_or(INVALID)? {
        "newer"
    } else {
        "current"
    };
    Ok(json!({"status":status,"version":name}))
}

#[cfg(windows)]
fn client() -> Result<Command> {
    use std::{
        ffi::OsString,
        os::windows::{ffi::OsStringExt, process::CommandExt},
        path::PathBuf,
    };
    let mut buffer = [0u16; 512];
    // SAFETY: the length passed to Win32 matches this writable stack buffer.
    let len = unsafe {
        windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(
            buffer.as_mut_ptr(),
            buffer.len() as u32,
        )
    } as usize;
    if len == 0 || len >= buffer.len() {
        return Err(NETWORK);
    }
    let dir = PathBuf::from(OsString::from_wide(&buffer[..len]));
    let mut command = Command::new(dir.join("curl.exe"));
    command.creation_flags(0x0800_0000);
    Ok(command)
}
#[cfg(not(windows))]
fn client() -> Result<Command> {
    Err(NETWORK)
}

pub(crate) fn metadata(preview: bool) -> Result<Value> {
    let mut child = client()?
        // The first argument suppresses user curl configuration.
        .args([
            "--disable",
            "--silent",
            "--write-out",
            "%{http_code}",
            "--proto",
            "=https",
            "--max-time",
            "8",
            "--max-filesize",
            &MAX_RESPONSE.to_string(),
            "--header",
            "Accept: application/vnd.github+json",
            "--user-agent",
            concat!("Silune/", env!("CARGO_PKG_VERSION")),
            if preview { PREVIEW } else { STABLE },
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| NETWORK)?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or(NETWORK)?
        .take(MAX_RESPONSE as u64 + 4)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() > MAX_RESPONSE + 3 {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|_| NETWORK)?;
    if read.is_err() || !status.success() {
        return Err(NETWORK);
    }
    parse_http(&bytes, preview, crate::VERSION)
}

fn parse_http(bytes: &[u8], preview: bool, current: &str) -> Result<Value> {
    let (body, status) = bytes
        .split_at_checked(bytes.len().checked_sub(3).ok_or(NETWORK)?)
        .ok_or(NETWORK)?;
    match status {
        b"200" => parse_metadata(body, preview, current),
        b"404" if !preview => Ok(json!({"status":"none"})),
        _ => Err(NETWORK),
    }
}

type Verify = fn(&Path, Option<&str>, Option<&str>) -> std::result::Result<Value, String>;

struct Checked {
    summary: Value,
    manifest: Value,
}

fn inspect(source: &Path, current: &str, verify: Verify) -> Result<Checked> {
    if safeio::has_reparse_component(source) {
        return Err(INVALID);
    }
    if !source.join(MANIFEST).try_exists().map_err(|_| STORAGE)? {
        return Err("missing");
    }
    let info = verify(source, None, Some("pupue")).map_err(|_| INVALID)?;
    let name = info["version"].as_str().ok_or(INVALID)?;
    if crate::product_version::windows_version(current).is_some()
        && (info["schema_version"] != 3 || crate::product_version::windows_version(name).is_none())
    {
        return Err(INVALID);
    }
    let newer = version(name).ok_or(INVALID)? > version(current).ok_or(INVALID)?;
    let token = hex::encode(Sha256::digest(crate::integrity::canonical_json(&info)));
    Ok(Checked {
        summary: json!({"status":if newer {"verified"}else{"old"},"version":name,"token":token}),
        manifest: info,
    })
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut output = fs::File::create_new(path).map_err(|_| STORAGE)?;
    output
        .write_all(bytes)
        .and_then(|_| output.sync_all())
        .map_err(|_| STORAGE)
}

fn copy_checked(source: &Path, to: &Path, metadata: &Value) -> Result<()> {
    let files = metadata["files"].as_object().ok_or(INVALID)?;
    fs::create_dir(to).map_err(|_| STORAGE)?;
    privacy::restrict_acl(to).map_err(|_| STORAGE)?;
    // The local package can sit next to arbitrary user files. Only copy the
    // manifest and signed entries, never the surrounding directory or profile.
    for (key, expected) in files {
        if !safeio::simple_name(key) {
            return Err(INVALID);
        }
        let from = source.join(key);
        if !from.try_exists().map_err(|_| STORAGE)? {
            continue;
        }
        let bytes = safeio::read_limited(&from, 256 * 1024 * 1024, false).map_err(|_| INVALID)?;
        if expected.as_str() != Some(hex::encode(Sha256::digest(&bytes)).as_str()) {
            return Err(INVALID);
        }
        write_new(&to.join(key), &bytes)?;
    }
    write_new(
        &to.join(MANIFEST),
        &serde_json::to_vec(metadata).map_err(|_| INVALID)?,
    )?;
    Ok(())
}

fn prepare(
    root: &Path,
    current: &str,
    request: &Value,
    rollback: bool,
    verify: Verify,
) -> Result<Value> {
    let name = request["version"].as_str().ok_or(INVALID)?;
    let number = version(name).ok_or(INVALID)?;
    let installed = version(current).ok_or(INVALID)?;
    if crate::product_version::windows_version(current).is_some()
        && crate::product_version::windows_version(name).is_none()
    {
        return Err(INVALID);
    }
    if request["confirmed"] != true
        || (rollback && number >= installed)
        || (!rollback && number <= installed)
    {
        return Err(INVALID);
    }
    let parent = root.join(if rollback { "rollback" } else { "ready" });
    let dest = parent.join(name);
    if safeio::has_reparse_component(&dest) {
        return Err(INVALID);
    }
    if dest.try_exists().map_err(|_| STORAGE)? {
        return Err("exists");
    }
    let source = root.join("incoming");
    let update = if rollback {
        if !release::archived_versions().iter().any(|v| v == name) {
            return Err(INVALID);
        }
        None
    } else {
        let checked = inspect(&source, current, verify)?;
        if checked.summary["version"] != name || checked.summary["token"] != request["token"] {
            return Err("changed");
        }
        Some(checked)
    };
    fs::create_dir_all(&parent).map_err(|_| STORAGE)?;
    safeio::canonical_under(&parent, root).map_err(|_| STORAGE)?;
    let stage = tempfile::Builder::new()
        .prefix(".partial-")
        .tempdir_in(&parent)
        .map_err(|_| STORAGE)?;
    privacy::restrict_acl(stage.path()).map_err(|_| STORAGE)?;
    let payload = stage.path().join("payload");
    if let Some(checked) = update {
        copy_checked(&source, &payload, &checked.manifest)?;
        verify(&payload, Some(name), Some("pupue")).map_err(|_| INVALID)?;
    } else {
        // The existing restore path validates source and destination, never
        // launches the app and refuses an existing destination.
        release::restore_app(name, &payload).map_err(|_| INVALID)?;
    }
    let has_msi = ["Silune", "pupue"].iter().any(|prefix| {
        payload
            .join(format!("{prefix}-{name}-windows-x64.msi"))
            .is_file()
    });
    if safeio::has_reparse_component(&dest) || dest.try_exists().map_err(|_| STORAGE)? {
        return Err("exists");
    }
    fs::rename(&payload, &dest).map_err(|_| STORAGE)?;
    Ok(json!({"status":"ready","version":name,"msi":has_msi,"rollback":rollback}))
}

fn local(root: &Path, current: &str, request: &Value) -> Result<Value> {
    match request["op"].as_str() {
        Some("check") => {
            let mut result = inspect(&root.join("incoming"), current, release::verify_release)
                .map(|checked| checked.summary)
                .unwrap_or_else(|status| json!({"status":status}));
            let installed = version(current).ok_or(INVALID)?;
            let archives: Vec<_> = release::archived_versions()
                .into_iter()
                .filter(|s| {
                    version(s).is_some_and(|v| {
                        v < installed
                            && if crate::product_version::windows_version(current).is_some() {
                                crate::product_version::windows_version(s).is_some()
                            } else {
                                v[0] >= 3
                            }
                    })
                })
                .take(20)
                .collect();
            result["archives"] = json!(archives);
            Ok(result)
        }
        Some("stage") => prepare(root, current, request, false, release::verify_release),
        Some("rollback") => prepare(root, current, request, true, release::verify_release),
        _ => Err(INVALID),
    }
}

/// Invoked solely on the dedicated single-flight release thread.
pub(crate) fn execute(request: &Value) -> Value {
    let result = match (request["channel"].as_str(), request["op"].as_str()) {
        (Some("stable"), Some("check")) => metadata(false),
        (Some("preview"), Some("check")) => metadata(true),
        (Some("offline"), _) => local(
            &paths::app_data_dir().join("updates"),
            crate::VERSION,
            request,
        ),
        _ => Err(INVALID),
    };
    result.unwrap_or_else(|status| json!({"status":status}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use std::path::PathBuf;

    const CURRENT: &str = "5.1.0";
    const NEXT: &str = "5.1.1";
    fn verifier(
        dir: &Path,
        v: Option<&str>,
        kind: Option<&str>,
    ) -> std::result::Result<Value, String> {
        let signing = SigningKey::from_bytes(&[19; 32]);
        release::verify_release_with_key(
            dir,
            v,
            kind,
            &hex::encode(signing.verifying_key().to_bytes()),
            "distribution-fixture",
        )
    }
    fn fixture(root: &Path, content: &[u8]) -> PathBuf {
        let dir = root.join("incoming");
        fs::create_dir_all(&dir).unwrap();
        let mut files = json!({});
        for (name, bytes) in [
            ("pupue.exe", content),
            ("pupue-5.1.1-windows-x64.msi", b"fixture package"),
        ] {
            let sha = hex::encode(Sha256::digest(bytes));
            files[name] = json!(sha);
            fs::write(dir.join(name), bytes).unwrap();
            let checksum = format!("{sha}  {name}\n");
            let filename = format!("{name}.sha256");
            files[&filename] = json!(hex::encode(Sha256::digest(&checksum)));
            fs::write(dir.join(filename), checksum).unwrap();
        }
        let mut manifest = json!({"schema_version":2,"product":"Pupue","platform":"windows-x64",
            "version":NEXT,"variant":"pupue","files":files});
        let signing = SigningKey::from_bytes(&[19; 32]);
        let signature = signing.sign(crate::integrity::canonical_json(&manifest).as_bytes());
        manifest["signature"] = json!({"scheme":"ed25519","key_id":"distribution-fixture",
            "value":hex::encode(signature.to_bytes())});
        fs::write(dir.join(MANIFEST), manifest.to_string()).unwrap();
        fs::write(dir.join("private.json"), b"private configuration").unwrap();
        dir
    }
    fn stage_request(root: &Path) -> Value {
        let mut request = inspect(&root.join("incoming"), CURRENT, verifier)
            .unwrap()
            .summary;
        assert_eq!(request["status"], "verified");
        request["confirmed"] = json!(true);
        request
    }
    #[test]
    fn studio_generation_and_absent_latest_are_explicit() {
        let old = br#"{"tag_name":"v7.1.0","draft":false,"prerelease":false}200"#;
        assert_eq!(parse_http(old, false, "0.8.0").unwrap()["status"], "none");
        assert_eq!(
            parse_http(b"{}404", false, "0.8.0").unwrap()["status"],
            "none"
        );
        assert!(parse_http(b"{}404", true, "0.8.0").is_err());
        assert!(parse_http(b"{}403", false, "0.8.0").is_err());
        let new = br#"{"tag_name":"v1.0.0","draft":false,"prerelease":false}200"#;
        assert_eq!(parse_http(new, false, "0.9.9").unwrap()["status"], "newer");
        let releases = br#"[{"tag_name":"v0.7.3","draft":false,"prerelease":true},
            {"tag_name":"v7.0.0","draft":false,"prerelease":true},
            {"tag_name":"v0.8.1","draft":false,"prerelease":true}]200"#;
        assert_eq!(
            parse_http(releases, true, "0.8.0").unwrap()["version"],
            "0.8.1"
        );
    }
    #[test]
    fn release_channels_filter_drafts_and_do_not_return_remote_urls() {
        let stable =
            br#"{"tag_name":"v5.1.12","draft":false,"prerelease":false,"html_url":"ignored"}"#;
        assert_eq!(
            parse_metadata(stable, false, CURRENT).unwrap(),
            json!({"status":"newer","version":"5.1.12"})
        );
        assert_eq!(
            parse_metadata(stable, false, "5.1.13").unwrap()["status"],
            "current"
        );
        let preview = br#"[
            {"tag_name":"v8.0.0","draft":true,"prerelease":true},
            {"tag_name":"v7.0.0","draft":false,"prerelease":false},
            {"tag_name":"v6.0.0-rc.2","draft":false,"prerelease":true},
            {"tag_name":"v6.0.0-rc.1","draft":false,"prerelease":true},
            {"tag_name":"v8.0.0-../other","draft":false,"prerelease":true}
        ]"#;
        assert_eq!(
            parse_metadata(preview, true, CURRENT).unwrap()["version"],
            "6.0.0-rc.2"
        );
        assert_eq!(
            parse_metadata(b"[]", true, CURRENT).unwrap()["status"],
            "none"
        );
        assert!(parse_metadata(b"{}", false, CURRENT).is_err());
        assert!(parse_metadata(
            br#"{"tag_name":"v6.0.0-rc.1","draft":false,"prerelease":false}"#,
            false,
            CURRENT
        )
        .is_err());
        assert!(parse_metadata(&vec![0; MAX_RESPONSE + 1], true, CURRENT).is_err());
    }
    #[test]
    fn signed_stage_verifies_twice_preserves_existing_files_and_ignores_neighbors() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let source = fixture(root, b"example only");
        let request = stage_request(root);
        assert!(inspect(&source, CURRENT, release::verify_release).is_err());
        let reply = prepare(root, CURRENT, &request, false, verifier).unwrap();
        assert_eq!(
            reply,
            json!({"status":"ready","version":NEXT,"rollback":false,"msi":true})
        );
        let dest = root.join("ready").join(NEXT);
        verifier(&dest, Some(NEXT), Some("pupue")).unwrap();
        assert!(!dest.join("private.json").exists());
        assert!(source.join("private.json").exists());
        assert_eq!(
            prepare(root, CURRENT, &request, false, verifier),
            Err("exists")
        );
        assert_eq!(fs::read(dest.join("pupue.exe")).unwrap(), b"example only");
    }
    #[test]
    fn changed_and_corrupt_packages_remain_unstaged() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let source = fixture(root, b"original");
        let request = stage_request(root);
        fixture(root, b"different signed build");
        assert_eq!(
            prepare(root, CURRENT, &request, false, verifier),
            Err("changed")
        );
        fs::write(source.join("pupue.exe"), b"not signed").unwrap();
        assert_eq!(
            prepare(root, CURRENT, &request, false, verifier),
            Err(INVALID)
        );
        assert!(!root.join("ready").exists());
    }
    #[test]
    fn strict_version_choice_and_confirmation_precede_filesystem_changes() {
        let temp = tempfile::tempdir().unwrap();
        for bad in [
            "",
            "../1.0.0",
            "1.2",
            "0.1.2",
            "5.1.0",
            "05.2.0",
            "5.1.1-beta",
            "6.0.0/msi",
            "../6.0.0",
        ] {
            let req = json!({"version":bad,"confirmed":true});
            assert_eq!(
                prepare(temp.path(), CURRENT, &req, false, verifier),
                Err(INVALID)
            );
        }
        assert_eq!(
            prepare(
                temp.path(),
                CURRENT,
                &json!({"version":NEXT}),
                false,
                verifier
            ),
            Err(INVALID)
        );
        assert_eq!(
            prepare(
                temp.path(),
                CURRENT,
                &json!({"version":NEXT,"confirmed":true}),
                true,
                verifier
            ),
            Err(INVALID)
        );
        assert_eq!(
            execute(&json!({"channel":"preview","op":"stage"}))["status"],
            "invalid"
        );
        assert_eq!(
            execute(&json!({"channel":"https://example.test","op":"check"}))["status"],
            "invalid"
        );
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
    }
}
