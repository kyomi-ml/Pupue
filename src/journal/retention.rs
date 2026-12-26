//! Manual, byte-bounded retention for local session summaries. No cleanup
//! runs during startup, journal writes or preview. Only verified session files
//! in this exact journal are eligible, never a user-provided directory.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{folder, json_files, read_session, safeio};
use crate::config::ProfileLock;

const PIN: &[u8] = b"pupue-session-pin-1\n";

/// Only names minted by save_summary may be pinned or removed.
pub(super) fn session_name(name: &str) -> bool {
    name.strip_prefix("session-")
        .and_then(|s| s.strip_suffix(".json"))
        .is_some_and(|s| {
            s.len() == 22
                && s.bytes().enumerate().all(|(i, b)| {
                    if matches!(i, 8 | 15) {
                        b == b'-'
                    } else {
                        b.is_ascii_digit()
                    }
                })
        })
}

fn pin_file(path: &Path) -> PathBuf {
    path.with_extension("json.pinned")
}

pub(super) fn pinned(path: &Path) -> bool {
    // Access errors and malformed markers must never opt a session into removal.
    !matches!(fs::symlink_metadata(pin_file(path)), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

fn lock(dir: &Path) -> Result<ProfileLock, String> {
    if safeio::has_reparse_component(dir) {
        return Err("Session folder redirects to another location".into());
    }
    ProfileLock::acquire(&dir.join("retention")).map_err(|e| e.to_string())
}

pub fn set_pinned(name: &str, value: bool) -> Result<(), String> {
    set_in(&folder(), name, value)
}

fn set_in(dir: &Path, name: &str, value: bool) -> Result<(), String> {
    if !session_name(name) {
        return Err("Invalid session name".into());
    }
    let _guard = lock(dir)?;
    let path = dir.join(name);
    read_session(&path)?;
    let marker = pin_file(&path);
    if pinned(&path) {
        if safeio::read_limited(&marker, PIN.len() as u64, false)? != PIN {
            return Err("Unknown session marker".into());
        }
        if !value {
            fs::remove_file(marker).map_err(|e| e.to_string())?;
        }
    } else if value {
        let mut file = fs::File::create_new(marker).map_err(|e| e.to_string())?;
        file.write_all(PIN)
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(Debug, PartialEq, Serialize)]
pub struct RetentionPlan {
    pub max_bytes: u64,
    pub total_bytes: u64,
    pub reclaimable_bytes: u64,
    pub protected: usize,
    pub files: Vec<String>,
    #[serde(skip)]
    dir: PathBuf,
    #[serde(skip)]
    fingerprints: Vec<[u8; 32]>,
}

pub fn retention_preview(max_bytes: u64) -> Result<RetentionPlan, String> {
    preview_in(&folder(), max_bytes)
}

fn fingerprint(path: &Path) -> Result<[u8; 32], String> {
    Ok(Sha256::digest(safeio::read_small(path)?).into())
}

fn preview_in(dir: &Path, limit: u64) -> Result<RetentionPlan, String> {
    let mut plan = RetentionPlan {
        max_bytes: limit,
        total_bytes: 0,
        reclaimable_bytes: 0,
        protected: 0,
        files: Vec::new(),
        dir: dir.to_owned(),
        fingerprints: Vec::new(),
    };
    let mut candidates = Vec::new();
    let mut newest = true;
    for path in json_files(dir)? {
        let Some(name) = path
            .file_name()
            .and_then(|f| f.to_str())
            .filter(|n| session_name(n))
        else {
            continue;
        };
        let Ok(meta) = safeio::regular_file(&path, false) else {
            plan.protected += 1;
            continue;
        };
        plan.total_bytes = plan.total_bytes.saturating_add(meta.len());
        // Keep the most recent record, even when the budget is zero.
        if newest && read_session(&path).is_err() {
            plan.protected += 1;
            continue;
        }
        if newest || pinned(&path) {
            newest = false;
            plan.protected += 1;
            continue;
        }
        candidates.push((name.to_owned(), path, meta.len()));
    }
    for (name, path, size) in candidates.into_iter().rev() {
        if plan.total_bytes.saturating_sub(plan.reclaimable_bytes) <= limit {
            break;
        }
        if read_session(&path).is_err() {
            plan.protected += 1;
            continue;
        }
        plan.fingerprints.push(fingerprint(&path)?);
        plan.files.push(name);
        plan.reclaimable_bytes = plan.reclaimable_bytes.saturating_add(size);
    }
    Ok(plan)
}

impl RetentionPlan {
    /// Apply only this exact, previously reviewed selection. A new session,
    /// pin or external edit requires a fresh preview and user decision.
    pub fn apply(self) -> Result<usize, String> {
        self.apply_in(&folder())
    }

    fn apply_in(self, dir: &Path) -> Result<usize, String> {
        let _guard = lock(dir)?;
        if self != preview_in(dir, self.max_bytes)? {
            return Err("Session list changed. Review the cleanup again.".into());
        }
        for (name, expected) in self.files.iter().zip(&self.fingerprints) {
            let path = dir.join(name);
            if pinned(&path) || fingerprint(&path)? != *expected {
                return Err("Session changed during cleanup. Review again.".into());
            }
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        Ok(self.files.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_preserves_newest_pins_unknown_and_changed_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let fresh = "session-20261226-130000-000000.json";
        let old = "session-20261224-130000-000000.json";
        let pinned = "session-20261225-130000-000000.json";
        let raw = br#"{"kind":"pupue-session-1","frames":0}"#;
        for name in [fresh, old, pinned] {
            fs::write(dir.join(name), raw).unwrap();
        }
        let unknown = "session-other.json";
        let invalid = "session-20261227-130000-000000.json";
        for name in [unknown, invalid] {
            fs::write(dir.join(name), "control").unwrap();
        }
        let preview = preview_in(dir, 0).unwrap();
        assert_eq!(preview.files, [old, pinned]);
        assert!(dir.join(old).exists());
        set_in(dir, pinned, true).unwrap();
        assert!(preview.apply_in(dir).is_err());
        assert!(dir.join(old).exists());
        let second = preview_in(dir, 0).unwrap();
        assert_eq!(second.files, [old]);
        assert_eq!(second.reclaimable_bytes, raw.len() as u64);
        fs::write(dir.join(old), br#"{"kind":"pupue-session-1","frames":1}"#).unwrap();
        assert!(second.apply_in(dir).is_err());
        assert!(dir.join(old).exists());
        assert_eq!(preview_in(dir, 0).unwrap().apply_in(dir).unwrap(), 1);
        for name in [fresh, pinned, unknown, invalid] {
            assert!(dir.join(name).exists());
        }
        assert!(!dir.join(old).exists());
        assert!(set_in(dir, "../session-other.json", true).is_err());
        assert!(preview_in(dir, u64::MAX).unwrap().files.is_empty());
        set_in(dir, pinned, false).unwrap();
        assert_eq!(preview_in(dir, 0).unwrap().files, [pinned]);
    }
}
