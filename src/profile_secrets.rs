//! Protect the controller key for the current Windows user with DPAPI.
//!
//! No UI is shown: CRYPTPROTECT_UI_FORBIDDEN is set, standard base64 wraps the
//! DPAPI blob. The token is account-bound and cannot be decrypted by another
//! Windows user or machine.

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use regex::Regex;
use thiserror::Error;

pub const FIELD: &str = "auth_key_protected";

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("Invalid controller key data.")]
    InvalidData,
    #[error("Windows could not process the protected controller key.")]
    Dpapi,
    #[error("Invalid controller key.")]
    InvalidKey,
    #[error("Invalid protected profile.")]
    InvalidToken,
}

#[cfg(windows)]
fn transform(source: &[u8], protect: bool) -> Result<Vec<u8>, SecretError> {
    use std::ptr;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    if source.is_empty() || source.len() > 8192 {
        return Err(SecretError::InvalidData);
    }
    let mut input_buffer = source.to_vec();
    let input = CRYPT_INTEGER_BLOB {
        cbData: input_buffer.len() as u32,
        pbData: input_buffer.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &input,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    // Wipe the plaintext input buffer before returning on any path.
    crate::privacy::wipe_bytes(&mut input_buffer);
    if ok == 0 || output.pbData.is_null() {
        return Err(SecretError::Dpapi);
    }
    let result =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe {
        crate::privacy::wipe_bytes(std::slice::from_raw_parts_mut(
            output.pbData,
            output.cbData as usize,
        ));
        LocalFree(output.pbData as *mut core::ffi::c_void);
    }
    Ok(result)
}

#[cfg(not(windows))]
fn transform(_source: &[u8], _protect: bool) -> Result<Vec<u8>, SecretError> {
    Err(SecretError::Dpapi)
}

/// Encrypt arbitrary small bytes for the current Windows account (used by
/// restore-point indexes as well as the controller key).
pub fn protect_bytes(source: &[u8]) -> Result<String, SecretError> {
    if source.is_empty() || source.len() > 8192 {
        return Err(SecretError::InvalidData);
    }
    Ok(BASE64.encode(transform(source, true)?))
}

/// Decrypt a DPAPI base64 blob produced by protect_bytes.
pub fn unprotect_bytes(token: &str) -> Result<Vec<u8>, SecretError> {
    if token.is_empty() || token.len() > 12000 {
        return Err(SecretError::InvalidToken);
    }
    let raw = BASE64
        .decode(token)
        .map_err(|_| SecretError::InvalidToken)?;
    transform(&raw, false)
}

/// Encrypt an auth_key such as 0xE21D217E for the current Windows account.
pub fn protect(key: &str) -> Result<String, SecretError> {
    let re = Regex::new(r"^0x[0-9A-Fa-f]{8}$").expect("static regex");
    if !re.is_match(key) {
        return Err(SecretError::InvalidKey);
    }
    let raw = transform(key.as_bytes(), true)?;
    Ok(BASE64.encode(raw))
}

/// Decrypt a DPAPI token and verify the recovered value is an auth_key.
pub fn unprotect(token: &str) -> Result<String, SecretError> {
    if token.is_empty() || token.len() > 12000 {
        return Err(SecretError::InvalidToken);
    }
    let raw = BASE64
        .decode(token)
        .map_err(|_| SecretError::InvalidToken)?;
    let plain = transform(&raw, false).map_err(|_| SecretError::InvalidToken)?;
    let text = String::from_utf8(plain).map_err(|_| SecretError::InvalidToken)?;
    let re = Regex::new(r"^0x[0-9A-Fa-f]{8}$").expect("static regex");
    if !re.is_match(&text) {
        return Err(SecretError::InvalidToken);
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_malformed_keys() {
        assert!(matches!(protect("nope"), Err(SecretError::InvalidKey)));
        assert!(matches!(protect("0x1234"), Err(SecretError::InvalidKey)));
        assert!(matches!(unprotect(""), Err(SecretError::InvalidToken)));
        assert!(matches!(unprotect("!!!!"), Err(SecretError::InvalidToken)));
        assert!(matches!(unprotect("AAAA"), Err(SecretError::InvalidToken)));
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_round_trip() {
        let key = "0xE21D217E";
        let token = protect(key).expect("DPAPI protect");
        assert_ne!(token, key);
        assert_eq!(unprotect(&token).expect("DPAPI unprotect"), key);
        let other = unprotect(&token).unwrap();
        assert_eq!(other, key);
    }
}
