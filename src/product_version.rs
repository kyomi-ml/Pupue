//! Public product versions restarted at 0.8. Windows compares the first
//! three numeric fields of the installer and the file version of an EXE.
//! Keep the UpgradeCode and use a monotonic Windows version across the reset.
pub fn windows_version(product: &str) -> Option<String> {
    let (line, patch) = product.rsplit_once('.')?;
    let n = patch.parse::<u16>().ok()?;
    if n.to_string() != patch {
        return None;
    }
    include_str!("../packaging/version-map.txt")
        .lines()
        .find_map(|mapping| {
            let (key, value) = mapping.split_once('=')?;
            (key == line).then(|| format!("{value}.{n}"))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn version_progresses_across_archive_preview_and_stable() {
        for (public, package) in [
            ("0.8.0", "8.0.0"),
            ("0.8.6", "8.0.6"),
            ("0.9.9", "8.1.9"),
            ("1.0.0", "8.2.0"),
            ("1.0.1", "8.2.1"),
            ("1.0.2", "8.2.2"),
            ("1.0.3", "8.2.3"),
            ("1.0.4", "8.2.4"),
            ("1.0.5", "8.2.5"),
        ] {
            assert_eq!(windows_version(public).as_deref(), Some(package));
        }
        for invalid in [
            "7.1.0",
            "0.7.3",
            "0.8.00",
            "0.8.-1",
            "0.8.65536",
            "1.0.1.0",
            "1.0.0-alpha",
        ] {
            assert!(windows_version(invalid).is_none());
        }
    }
}
