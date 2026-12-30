//! Explicit opt-in for the two fixed RTMPS providers. The app never sends
//! a decrypted saved key back to the UI or accepts a custom destination for it.
use anyhow::{ensure, Context, Result};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    },
};

#[path = "stream_profiles.rs"]
mod profiles;
use profiles::ADDRESSES;
#[derive(Clone, Copy, serde::Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub(super) enum Mode {
    #[default]
    Session,
    Save,
    Saved,
}
pub(super) struct Keys {
    paths: [PathBuf; 2],
    pub present: [bool; 2],
}
impl Keys {
    pub fn new(dir: &Path) -> Self {
        let paths = ["twitch-v1.dpapi", "youtube-v1.dpapi"].map(|s| dir.join(s));
        let present = paths.each_ref().map(|p| p.is_file());
        Self { paths, present }
    }
    pub fn clear(&mut self, index: usize) -> Result<()> {
        let path = self.paths.get(index).context("Choose a provider")?;
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => anyhow::bail!("Cannot remove the saved key"),
        }
        self.present[index] = false;
        Ok(())
    }
    pub fn prepare(&mut self, target: &mut crate::live::Destination, mode: Mode) -> Result<()> {
        if matches!(mode, Mode::Session) {
            return Ok(());
        }
        let i = ADDRESSES
            .iter()
            .position(|a| *a == target.address)
            .context("Use a built-in RTMPS profile")?;
        let path = &self.paths[i];
        if matches!(mode, Mode::Save) {
            target.validate()?;
            ensure!(
                !target.key.is_empty() && target.key.len() <= 512,
                "Invalid stream key"
            );
            let mut plain = target.key.as_bytes().to_vec();
            let cipher = transform(&mut plain, i, true)?;
            let dir = path.parent().context("Missing settings folder")?;
            std::fs::create_dir_all(dir)?;
            let mut f = tempfile::NamedTempFile::new_in(dir)?;
            f.write_all(&cipher)?;
            f.as_file().sync_all()?;
            f.persist(path)
                .map_err(|_| anyhow::anyhow!("Could not store stream key"))?;
            self.present[i] = true;
        } else {
            ensure!(target.key.is_empty(), "Choose saved or typed key");
            let mut cipher = Vec::new();
            std::fs::File::open(path)
                .context("Saved stream key missing")?
                .take(4097)
                .read_to_end(&mut cipher)?;
            let bytes = transform(&mut cipher, i, false)?;
            ensure!((1..=512).contains(&bytes.len()), "Saved key unavailable");
            target.key =
                String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("Saved key unavailable"))?;
            target.validate()?;
        }
        Ok(())
    }
}

fn wipe(bytes: &mut [u8]) {
    for b in bytes {
        // SAFETY: each byte is exclusively borrowed for the overwrite.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
}
fn transform(bytes: &mut [u8], provider: usize, save: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    ensure!((1..=4096).contains(&bytes.len()), "Invalid saved key");
    let mut scope = format!("Silune.Live.v1/{}", ADDRESSES[provider]).into_bytes();
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: scope.len() as u32,
        pbData: scope.as_mut_ptr(),
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: input and provider context live until this synchronous call
    // returns. No interactive or machine-wide DPAPI policy is requested.
    let ok = unsafe {
        if save {
            CryptProtectData(
                &input,
                null(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    wipe(bytes);
    ensure!(
        ok != 0 && !output.pbData.is_null(),
        "Windows could not open this stream key"
    );
    // SAFETY: the blob is allocated by DPAPI and freed once with LocalFree.
    unsafe {
        let data = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let copy = data.to_vec();
        wipe(data);
        LocalFree(output.pbData.cast());
        Ok(copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protected_key_requires_opt_in_and_matching_server() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut keys = Keys::new(tmp.path());
        let mut target: crate::live::Destination = serde_json::from_value(
            serde_json::json!({"address":ADDRESSES[0],"key":"synthetic-stream-value"}),
        )?;
        keys.prepare(&mut target, Mode::Session)?;
        assert_eq!(tmp.path().read_dir()?.count(), 0);
        keys.prepare(&mut target, Mode::Save)?;
        let bytes = std::fs::read(&keys.paths[0])?;
        assert!(!bytes
            .windows(target.key.len())
            .any(|s| s == target.key.as_bytes()));
        target.key.clear();
        let mut keys = Keys::new(tmp.path());
        assert_eq!(keys.present, [true, false]);
        target.address = "rtmps://example.invalid:443/app".into();
        assert!(keys.prepare(&mut target, Mode::Saved).is_err());
        assert!(target.key.is_empty());
        std::fs::copy(&keys.paths[0], &keys.paths[1])?;
        target.address = ADDRESSES[1].into();
        assert!(keys.prepare(&mut target, Mode::Saved).is_err());
        target.address = ADDRESSES[0].into();
        keys.prepare(&mut target, Mode::Saved)?;
        assert_eq!(target.key, "synthetic-stream-value");
        keys.clear(0)?;
        assert!(!keys.paths[0].exists());
        Ok(())
    }
}
