//! Opt-in Counter-Strike 2 GSI receiver. Only a selected CS2 recording
//! may open the loopback port. No player names, identifiers or raw payloads
//! leave this module, and a notification can only create a local highlight.
use anyhow::{bail, ensure, Context, Result};
use rand::RngCore;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
const PORT: u16 = 38974;
const NAME: &str = "gamestate_integration_silune.cfg";
const MAX: usize = 32768;
pub(super) type Fingerprint = [u8; 32];

pub(super) struct Export {
    pub key: Fingerprint,
    path: PathBuf,
    identity: Vec<u8>,
    digest: Fingerprint,
}

impl Export {
    pub fn rollback(self) -> Result<()> {
        // Hold the original file against writes and renames from verification
        // through deletion. Even a byte-identical replacement belongs to its owner.
        let file = crate::library::open_file(&self.path, true)?;
        let (identity, links) = crate::library::file_info(&file)?;
        let mut bytes = Vec::new();
        (&file).take(4097).read_to_end(&mut bytes)?;
        ensure!(
            links == 1
                && identity == self.identity
                && Fingerprint::from(Sha256::digest(&bytes)) == self.digest,
            "The CS2 configuration changed and was left untouched"
        );
        crate::library::unlink(&file)
    }
}

pub(super) fn export(directory: &Path) -> Result<Export> {
    ensure!(
        directory.is_absolute()
            && matches!(directory.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
            && directory.is_dir(),
        "Choose a local configuration folder"
    );
    let dir = directory.canonicalize()?;
    ensure!(
        matches!(dir.components().next().map(|x|x.as_os_str().to_string_lossy()),Some(prefix) if prefix.starts_with(r"\\?\") && prefix.len()==6 && prefix.ends_with(':')),
        "Choose a local configuration folder"
    );
    let mut random = [0u8; 32];
    rand::rngs::OsRng
        .try_fill_bytes(&mut random)
        .map_err(|_| anyhow::anyhow!("Could not generate local credentials"))?;
    let token: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let mut bytes = Vec::new();
    writeln!(
        bytes,
        r#""Silune"
{{
    "uri" "http://127.0.0.1:{PORT}/silune"
    "timeout" "1.0"
    "buffer" "0.1"
    "throttle" "0.1"
    "heartbeat" "5.0"
    "auth"
    {{
        "token" "{token}"
    }}
    "data"
    {{
        "provider" "1"
        "map" "1"
        "round" "1"
        "player_id" "1"
        "player_state" "1"
    }}
}}"#
    )?;
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    // Close the writer before sampling the Windows last-write timestamp.
    let tmp = tmp.into_temp_path();
    let (identity, _) = crate::library::file_info(&crate::library::open_file(&tmp, false)?)?;
    let path = dir.join(NAME);
    tmp.persist_noclobber(&path)
        .context("Could not export a new configuration. Existing files are never replaced")?;
    Ok(Export {
        key: Sha256::digest(token.as_bytes()).into(),
        path,
        identity,
        digest: Sha256::digest(bytes).into(),
    })
}

#[derive(Default)]
struct Counter {
    stamp: u64,
    round: Option<u32>,
    count: u32,
}
impl Counter {
    fn observe(&mut self, data: &Value, now: u64) -> Result<bool> {
        let provider = &data["provider"];
        let stamp = provider["timestamp"].as_u64().context("Missing time")?;
        ensure!(
            provider["appid"] == 730 && stamp.abs_diff(now) <= 10,
            "Invalid source"
        );
        if stamp < self.stamp {
            return Ok(false);
        }
        self.stamp = stamp;
        let player = &data["player"];
        if data["map"]["phase"] != "live"
            || data["round"]["phase"] != "live"
            || player["activity"] != "playing"
            || !player["steamid"]
                .as_str()
                .is_some_and(|id| !id.is_empty() && id == provider["steamid"])
        {
            self.round = None;
            return Ok(false);
        }
        let round = data["map"]["round"]
            .as_u64()
            .filter(|n| *n <= 9999)
            .context("No round")? as u32;
        let count = player["state"]["round_kills"]
            .as_u64()
            .filter(|n| *n < 256)
            .context("No count")? as u32;
        if self.round != Some(round) {
            self.round = Some(round);
            self.count = count;
            return Ok(false);
        }
        if count <= self.count {
            return Ok(false);
        }
        self.count = count;
        Ok(true)
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn packet(input: &mut impl Read, expect: &Fingerprint) -> Result<Value> {
    let deadline = Instant::now() + Duration::from_millis(450);
    let mut bytes = Vec::with_capacity(4096);
    let mut block = [0; 4096];
    let mut len = None;
    loop {
        ensure!(Instant::now() < deadline, "Timeout");
        let read = input.read(&mut block)?;
        ensure!(
            read > 0 && bytes.len() + read <= MAX + 4096,
            "Invalid notification"
        );
        bytes.extend_from_slice(&block[..read]);
        if len.is_none() {
            if let Some(i) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
                ensure!(i <= 4092, "Excessive headers");
                let mut lines = std::str::from_utf8(&bytes[..i])?.split("\r\n");
                ensure!(
                    matches!(
                        lines.next(),
                        Some("POST /silune HTTP/1.1" | "POST /silune HTTP/1.0")
                    ),
                    "Incorrect endpoint"
                );
                for line in lines {
                    let (key, value) = line.split_once(':').context("Missing header")?;
                    let key = key.trim();
                    if key.eq_ignore_ascii_case("Content-Length") {
                        ensure!(len.is_none(), "Duplicate size");
                        let size = value.trim().parse::<usize>()?;
                        ensure!((2..=MAX).contains(&size), "Excessive size");
                        len = Some((i + 4, size));
                    }
                    if key.eq_ignore_ascii_case("Content-Type") {
                        ensure!(
                            value
                                .split(';')
                                .next()
                                .unwrap_or_default()
                                .trim()
                                .eq_ignore_ascii_case("application/json"),
                            "Invalid document"
                        );
                    }
                    ensure!(
                        !key.eq_ignore_ascii_case("Transfer-Encoding")
                            && !key.eq_ignore_ascii_case("Origin"),
                        "Unsupported transfer"
                    );
                }
                ensure!(len.is_some(), "No size");
            } else if bytes.len() >= 4096 {
                bail!("Excessive headers")
            }
        }
        if let Some((i, size)) = len {
            if bytes.len() < i + size {
                continue;
            }
            ensure!(bytes.len() == i + size, "Excess content");
            let data: Value = serde_json::from_slice(&bytes[i..])?;
            let auth = data["auth"]["token"]
                .as_str()
                .filter(|x| x.len() == 64)
                .context("No credentials")?;
            let digest: Fingerprint = Sha256::digest(auth.as_bytes()).into();
            ensure!(digest == *expect, "Not authorized");
            return Ok(data);
        }
    }
}

pub(super) struct Server {
    signals: Receiver<()>,
    halt: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl Server {
    #[cfg(test)]
    pub fn simulated() -> (Self, Arc<AtomicBool>) {
        let halt = Arc::new(AtomicBool::new(false));
        (
            Self {
                signals: mpsc::sync_channel(1).1,
                halt: halt.clone(),
                worker: None,
            },
            halt,
        )
    }
    pub fn new(key: Fingerprint) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, PORT))
            .context("CS2 notifications port is busy")?;
        Self::spawn(key, listener)
    }
    fn spawn(key: Fingerprint, listener: TcpListener) -> Result<Self> {
        listener.set_nonblocking(true)?;
        let halt = Arc::new(AtomicBool::new(false));
        let stop = halt.clone();
        let (tx, signals) = mpsc::sync_channel(4);
        let worker = thread::Builder::new()
            .name("silune-gsi".into())
            .spawn(move || {
                let mut counter = Counter::default();
                while !stop.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((mut stream, peer)) if peer.ip().is_loopback() => {
                            let signal = handle(&mut stream, &key, &mut counter);
                            if signal {
                                let _ = tx.try_send(());
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::park_timeout(Duration::from_millis(24))
                        }
                        _ => break,
                    }
                }
            })?;
        Ok(Self {
            signals,
            halt,
            worker: Some(worker),
        })
    }
    pub fn take(&self) -> bool {
        self.signals.try_iter().count() > 0
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.halt.store(true, Ordering::Release);
        if let Some(h) = self.worker.take() {
            h.thread().unpark();
            let _ = h.join();
        }
    }
}
fn handle(stream: &mut TcpStream, key: &Fingerprint, counter: &mut Counter) -> bool {
    if stream.set_nonblocking(false).is_err()
        || stream
            .set_read_timeout(Some(Duration::from_millis(150)))
            .is_err()
        || stream
            .set_write_timeout(Some(Duration::from_millis(150)))
            .is_err()
    {
        return false;
    }
    let state = packet(stream, key).and_then(|d| counter.observe(&d, now()));
    let code = if state.is_ok() {
        "200 OK"
    } else {
        "400 Bad Request"
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {code}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    );
    state.unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn sample(kills: u32) -> Value {
        json!({"auth":{"token":"1".repeat(64)},"provider":{"appid":730,"timestamp":now(),"steamid":"fixture"},
             "player":{"steamid":"fixture","activity":"playing","state":{"round_kills":kills}},
             "map":{"round":7,"phase":"live"},"round":{"phase":"live"}})
    }
    fn post(data: &Value) -> String {
        let body = data.to_string();
        format!("POST /silune HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len())
    }
    #[test]
    fn only_a_new_local_live_event_is_a_highlight() {
        let mut c = Counter::default();
        let mut hits = 0;
        for n in [0, 1, 1, 0, 1, 2, 2, 3, 3] {
            if c.observe(&sample(n), now()).unwrap() {
                hits += 1
            }
        }
        assert_eq!(hits, 3);
        let mut v = sample(4);
        v["player"]["steamid"] = json!("spectator");
        assert!(!c.observe(&v, now()).unwrap());
        assert!(!c.observe(&sample(4), now()).unwrap());
        let mut v = sample(5);
        v["provider"]["timestamp"] = json!(now() - 22);
        assert!(c.observe(&v, now()).is_err());
    }
    #[test]
    fn local_json_only_bounded_and_authenticated() {
        let key: Fingerprint = Sha256::digest("1".repeat(64).as_bytes()).into();
        let ok = post(&sample(1));
        assert!(packet(&mut ok.as_bytes(), &[0; 32]).is_err());
        assert!(packet(&mut ok.as_bytes(), &key).is_ok());
        for v in [
            ok.replace("POST", "GET"),
            ok.replace("application/json", "text/plain"),
            ok.replace("/silune", "/other"),
            ok.replace(
                "Content-Type",
                "Origin: http://example.test\r\nContent-Type",
            ),
            ok.replace("Content-Type", "Transfer-Encoding: chunked\r\nContent-Type"),
            ok.replace("Content-Type", "Content-Length: 100\r\nContent-Type"),
            ok.replace("Content-Length: ", "Content-Length: 1234567"),
            "x".repeat(4100),
            format!("{ok}X"),
        ] {
            assert!(packet(&mut v.as_bytes(), &key).is_err());
        }
    }
    #[test]
    fn loopback_posts_coalesce_retries_and_server_releases_its_port() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let key = Sha256::digest("1".repeat(64).as_bytes()).into();
        let server = Server::spawn(key, listener).unwrap();
        for n in [0, 1, 1] {
            let mut socket = TcpStream::connect(addr).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            socket.write_all(post(&sample(n)).as_bytes()).unwrap();
            let mut reply = String::new();
            socket.read_to_string(&mut reply).unwrap();
            assert!(reply.starts_with("HTTP/1.1 200"));
        }
        assert_eq!(server.signals.try_iter().count(), 1);
        drop(server);
        assert!(TcpStream::connect_timeout(&addr, Duration::from_millis(100)).is_err());
    }
    #[test]
    fn rollback_never_erases_an_edited_or_replaced_config() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(NAME);
        let config = export(dir.path())?;
        std::fs::write(&path, "edited")?;
        assert!(config.rollback().is_err());
        assert_eq!(std::fs::read_to_string(&path)?, "edited");

        let dir = tempfile::tempdir()?;
        let path = dir.path().join(NAME);
        let config = export(dir.path())?;
        let backup = dir.path().join("moved.cfg");
        std::fs::rename(&path, &backup)?;
        std::fs::copy(&backup, &path)?;
        assert!(config.rollback().is_err());
        assert!(path.exists() && backup.exists());
        Ok(())
    }
    #[test]
    fn config_export_is_new_only_and_silune_only_keeps_the_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        let key = export(dir.path()).unwrap().key;
        let bytes = std::fs::read_to_string(dir.path().join(NAME)).unwrap();
        assert!(export(dir.path()).is_err());
        let sample = bytes
            .lines()
            .find(|l| l.contains("\"token\""))
            .unwrap()
            .split('"')
            .nth(3)
            .unwrap();
        assert_eq!(sample.len(), 64);
        assert!(<[u8; 32]>::from(Sha256::digest(sample.as_bytes())) == key);
        assert!(std::fs::read_to_string(dir.path().join(NAME)).unwrap() == bytes);
    }
}
