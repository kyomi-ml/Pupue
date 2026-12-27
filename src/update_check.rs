//! Explicit, user-initiated GitHub release check.
//!
//! There is no background polling and nothing is downloaded or installed here:
//! the tray menu or --check-release sends one HTTPS GET to the public GitHub
//! Releases API (through curl.exe, shipped with Windows 10 1803+) and reports
//! whether a newer stable tag exists.

use std::cmp::Ordering;
use std::process::Command;

use serde_json::Value;

pub const RELEASES_PAGE: &str = "https://github.com/kyomi-ml/Silune/releases/latest";
const LATEST_RELEASE_API: &str = "https://api.github.com/repos/kyomi-ml/Silune/releases/latest";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub url: String,
}

fn version_parts(version: &str) -> Option<[u64; 3]> {
    let trimmed = version.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some([major, minor, patch])
}

/// Numeric major.minor.patch comparison. Prerelease suffixes sort as their
/// numeric core only; GitHub's latest endpoint excludes prereleases.
pub fn is_newer(remote: &str, current: &str) -> Option<bool> {
    let remote = version_parts(remote)?;
    let current = version_parts(current)?;
    Some(remote.cmp(&current) == Ordering::Greater)
}

pub fn parse_latest_release(
    body: &str,
    current_version: &str,
) -> Result<Option<ReleaseInfo>, String> {
    let value: Value =
        serde_json::from_str(body).map_err(|error| format!("invalid GitHub response: {error}"))?;
    if value.get("draft").and_then(Value::as_bool).unwrap_or(false)
        || value
            .get("prerelease")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        return Ok(None);
    }
    let tag = value
        .get("tag_name")
        .and_then(Value::as_str)
        .ok_or_else(|| "GitHub response has no tag_name".to_string())?;
    let url = value
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or(RELEASES_PAGE)
        .to_string();
    match is_newer(tag, current_version) {
        Some(true) => Ok(Some(ReleaseInfo {
            version: tag.trim_start_matches(['v', 'V']).to_string(),
            url,
        })),
        Some(false) => Ok(None),
        None => Err(format!(
            "GitHub returned an unrecognised version tag: {tag}"
        )),
    }
}

pub fn check_latest() -> Result<Option<ReleaseInfo>, String> {
    let mut command = Command::new("curl.exe");
    command
        .arg("--silent")
        .arg("--show-error")
        .arg("--fail")
        .arg("--location")
        .arg("--max-time")
        .arg("8")
        .arg("--max-filesize")
        .arg("262144")
        .arg("--header")
        .arg(format!("User-Agent: Silune/{}", crate::VERSION))
        .arg("--header")
        .arg("Accept: application/vnd.github+json")
        .arg(LATEST_RELEASE_API)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = command
        .output()
        .map_err(|error| format!("cannot start curl.exe: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail: String = stderr.trim().chars().take(180).collect();
        return Err(if detail.is_empty() {
            format!(
                "GitHub request failed (curl exit {:?})",
                output.status.code()
            )
        } else {
            detail
        });
    }
    parse_latest_release(&String::from_utf8_lossy(&output.stdout), crate::VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_numerically() {
        assert_eq!(is_newer("4.1.0", "4.0.0"), Some(true));
        assert_eq!(is_newer("v4.0.10", "4.0.2"), Some(true));
        assert_eq!(is_newer("4.0.0", "4.0.0"), Some(false));
        assert_eq!(is_newer("3.9.9", "4.0.0"), Some(false));
        assert_eq!(is_newer("not-a-version", "4.0.0"), None);
    }

    #[test]
    fn parses_latest_release_and_ignores_drafts() {
        let body = r#"{"tag_name":"v4.1.0","html_url":"https://example.test/r","draft":false,"prerelease":false}"#;
        let latest = parse_latest_release(body, "4.0.0").unwrap().unwrap();
        assert_eq!(latest.version, "4.1.0");
        assert_eq!(latest.url, "https://example.test/r");
        assert!(parse_latest_release(body, "4.1.0").unwrap().is_none());
        assert!(
            parse_latest_release(r#"{"tag_name":"v9.0.0","draft":true}"#, "4.0.0")
                .unwrap()
                .is_none()
        );
    }
}
