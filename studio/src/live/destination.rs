//! Credentials reach the media worker only through the private worker pipe.
//! No URLs, stream keys, passphrases or protocol diagnostics are returned by Stats.
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::fmt;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Destination {
    pub address: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub passphrase: String,
    #[serde(default = "latency")]
    pub latency_ms: u16,
    /// Absent reuses the recording bitstream. An explicit rate asks for a
    /// second H.264 transform with independent bandwidth control.
    #[serde(default)]
    pub kbps: Option<u32>,
    #[serde(default)]
    pub adaptive: bool,
    #[serde(default = "yes")]
    pub reconnect: bool,
    #[serde(default = "yes")]
    pub sound: bool,
}
fn latency() -> u16 {
    180
}
fn yes() -> bool {
    true
}
impl fmt::Debug for Destination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Destination [private]")
    }
}
pub(super) struct Endpoint {
    pub host: String,
    pub port: u16,
    pub tls: bool,
    pub srt: bool,
    pub address: String,
    pub key: String,
    pub app: String,
    pub passphrase: String,
    pub latency_ms: u16,
}
impl Destination {
    pub fn validate(&self) -> Result<()> {
        self.endpoint().map(|_| ())
    }
    pub(super) fn endpoint(&self) -> Result<Endpoint> {
        ensure!(
            (8..=2048).contains(&self.address.len())
                && self.address.is_ascii()
                && !self
                    .address
                    .chars()
                    .any(|c| c.is_ascii_control() || c.is_whitespace() || "@?#\\".contains(c)),
            "Enter the server URL without credentials or a query"
        );
        let u = self
            .address
            .parse::<http::Uri>()
            .ok()
            .context("Invalid streaming address")?;
        let scheme = u.scheme_str().unwrap_or_default();
        let host = u
            .host()
            .context("Server name required")?
            .trim_start_matches('[')
            .trim_end_matches(']');
        let srt = scheme == "srt";
        let tls = scheme == "rtmps";
        ensure!(
            matches!(scheme, "srt" | "rtmp" | "rtmps")
                && !host.is_empty()
                && host.len() <= 253
                && host
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b".-:".contains(&c)),
            "Use RTMP, RTMPS or SRT"
        );
        let authority = u.authority().context("No server")?.as_str();
        let explicit = if authority.starts_with('[') {
            authority.contains("]:")
        } else {
            authority.contains(':')
        };
        let port = if explicit || srt {
            u.port_u16()
                .filter(|v| *v != 0)
                .context("Port must be 1–65535")?
        } else if tls {
            443
        } else {
            1935
        };
        let app = u.path().trim_matches('/');
        ensure!(
            self.key.len() <= 512
                && !self.key.chars().any(char::is_control)
                && self.key.trim() == self.key,
            "Invalid key or stream ID"
        );
        if srt {
            ensure!(
                app.is_empty() && (20..=8000).contains(&self.latency_ms),
                "Use srt://host:port and 20–8000 ms latency"
            );
            ensure!(
                self.passphrase.is_empty()
                    || ((10..=79).contains(&self.passphrase.len())
                        && !self.passphrase.chars().any(char::is_control)),
                "SRT passphrase must be empty or 10–79 bytes"
            );
        } else {
            ensure!(
                !app.is_empty() && !self.key.is_empty() && self.passphrase.is_empty(),
                "Enter the RTMP app and stream key separately"
            );
        }
        ensure!(
            self.kbps.is_none_or(|k| (256..=100_000).contains(&k))
                && (!self.adaptive || self.kbps.is_some()),
            "Choose a separate bitrate from 256 to 100000 kbit/s"
        );
        Ok(Endpoint {
            host: host.to_string(),
            port,
            srt,
            tls,
            address: self.address.trim_end_matches('/').to_owned(),
            key: self.key.clone(),
            app: app.to_owned(),
            passphrase: self.passphrase.clone(),
            latency_ms: self.latency_ms,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credentials_and_invalid_ports_are_checked_before_connecting() {
        let mut d: Destination = serde_json::from_str(
            r#"{"address":"rtmps://server.example/live","key":"test-private-value"}"#,
        )
        .unwrap();
        assert_eq!(d.endpoint().unwrap().port, 443);
        assert_eq!(format!("{d:?}"), "Destination [private]");
        for url in [
            "rtmp://a:0/app",
            "rtmp://a:x/app",
            "rtmp://a:99999/app",
            "rtmp://name:key@a/live",
            "srt://localhost",
            "file:///tmp/foo",
            "rtmps://test/abc?key",
            "https://a.com/live",
            "rtmp://test/",
        ] {
            d.address = url.into();
            assert!(d.validate().is_err(), "{url}");
        }
        d.address = "srt://127.0.0.1:9000".into();
        d.passphrase = "tiny".into();
        assert!(d.validate().is_err());
        d.passphrase = "a".repeat(79);
        assert!(d.validate().is_ok());
        d.passphrase.push('a');
        assert!(d.validate().is_err());
    }
}
