//! JSON RPC 1 transport for native clients on this machine. Only one
//! authenticated peer can submit work. Network code never owns the recorder.
use super::{Call, Config, Permissions, Reply};
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use rand::{rngs::OsRng, RngCore};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    io::ErrorKind,
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    sync::{
        atomic::{
            AtomicBool,
            Ordering::{Acquire, Release},
        },
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tungstenite::{
    accept_hdr_with_config,
    handshake::server::{ErrorResponse, Request, Response},
    http::{header, StatusCode},
    protocol::{frame::coding::CloseCode, CloseFrame, WebSocketConfig},
    Message, WebSocket,
};
const MAX_REQUEST: usize = 16 * 1024;
type Socket = WebSocket<TcpStream>;

fn nonce() -> Result<String> {
    let mut bytes = [0u8; 32];
    OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|_| anyhow::anyhow!("Secure random unavailable"))?;
    Ok(B64.encode(bytes))
}
fn digest(left: &str, right: &str) -> String {
    B64.encode(
        Sha256::new()
            .chain_update(left)
            .chain_update(right)
            .finalize(),
    )
}
struct Auth {
    salt: String,
    secret: String,
}
impl Auth {
    fn new(password: &str) -> Result<Self> {
        let salt = nonce()?;
        Ok(Self {
            secret: digest(password, &salt),
            salt,
        })
    }
}
#[derive(Default)]
struct State {
    quit: AtomicBool,
    connected: AtomicBool,
    peer: Mutex<Option<TcpStream>>,
}
impl State {
    fn stopped(&self) -> bool {
        self.quit.load(Acquire)
    }
}
pub(super) struct Server {
    pub port: u16,
    pub permissions: Permissions,
    pub rx: Receiver<Call>,
    state: Arc<State>,
    thread: Option<JoinHandle<()>>,
}
impl Server {
    pub fn start(config: Config) -> Result<Self> {
        ensure!(
            (12..=128).contains(&config.password.len())
                && config.password.trim() == config.password
                && !config.password.chars().any(char::is_control),
            "Choose a password with 12–128 bytes"
        );
        ensure!(
            config.port >= 1024 || cfg!(test) && config.port == 0,
            "Choose a port from 1024 to 65535"
        );
        let auth = Auth::new(&config.password)?;
        let permissions = Permissions {
            record: config.record,
            scenes: config.scenes,
        };
        drop(config.password);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, config.port))
            .context("Local control port in use")?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let state = Arc::<State>::default();
        let shared = state.clone();
        let (tx, rx) = mpsc::sync_channel(2);
        let t = thread::Builder::new()
            .name("silune-local-remote".into())
            .spawn(move || {
                while !shared.stopped() {
                    match listener.accept() {
                        Ok((socket, peer)) if peer.ip().is_loopback() => {
                            let Ok(wake) = socket.try_clone() else {
                                continue;
                            };
                            if let Ok(mut slot) = shared.peer.lock() {
                                *slot = Some(wake);
                            }
                            if !shared.stopped() {
                                let _ = serve(socket, port, &auth, &shared, &tx);
                            }
                            shared.connected.store(false, Release);
                            if let Ok(mut slot) = shared.peer.lock() {
                                slot.take();
                            }
                            // Limit unsuccessful handshake attempts without blocking UI.
                            if !shared.stopped() {
                                thread::park_timeout(Duration::from_millis(220));
                            }
                        }
                        Ok(_) => continue,
                        Err(e) if e.kind() == ErrorKind::WouldBlock => {
                            thread::park_timeout(Duration::from_millis(75))
                        }
                        Err(_) => break,
                    }
                }
            })?;
        Ok(Self {
            port,
            permissions,
            rx,
            state,
            thread: Some(t),
        })
    }
    pub fn connected(&self) -> bool {
        self.state.connected.load(Acquire)
    }
    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.state.quit.store(true, Release);
        if let Ok(mut peer) = self.state.peer.lock() {
            if let Some(stream) = peer.take() {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

fn send(ws: &mut Socket, op: u8, data: Value) -> Result<()> {
    let encoded = serde_json::to_string(&json!({"op":op,"d":data}))?;
    ensure!(encoded.len() <= 64 * 1024, "Remote message too large");
    ws.send(Message::Text(encoded.into()))?;
    Ok(())
}
fn close<T>(ws: &mut Socket, code: u16) -> Result<T> {
    let _ = ws.close(Some(CloseFrame {
        code: CloseCode::Library(code),
        reason: "Request rejected".into(),
    }));
    bail!("Closed client session")
}
fn read(ws: &mut Socket, state: &State, until: Option<Instant>) -> Result<Value> {
    while !state.stopped() && until.is_none_or(|d| Instant::now() < d) {
        match ws.read() {
            Ok(Message::Text(text)) => {
                return match serde_json::from_slice::<Value>(text.as_bytes()) {
                    Ok(v) if v.is_object() => Ok(v),
                    _ => close(ws, 4002),
                }
            }
            Ok(Message::Ping(_) | Message::Pong(_)) => {
                ws.flush()?;
            }
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                continue
            }
            Ok(Message::Binary(_)) => return close(ws, 4002),
            _ => break,
        }
    }
    bail!("Peer closed")
}

// The callback type is defined by tungstenite.
#[allow(clippy::result_large_err)]
fn handshake(
    req: &Request,
    mut resp: Response,
    port: u16,
) -> std::result::Result<Response, ErrorResponse> {
    let denied = || {
        let mut r = ErrorResponse::new(None);
        *r.status_mut() = StatusCode::FORBIDDEN;
        r
    };
    let headers = req.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default();
    if !(host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}"))
        || req.uri() != "/"
        // Native clients such as obsws-python synthesize their same-host
        // origin. Never accept a browser connection from another origin.
        || headers.get_all(header::ORIGIN).iter().count() > 1
        || headers.get(header::ORIGIN).is_some_and(|origin|origin.as_bytes()!=format!("http://{host}").as_bytes())
        || headers.get_all(header::HOST).iter().count() != 1
    {
        return Err(denied());
    }
    if let Some(proto) = headers.get(header::SEC_WEBSOCKET_PROTOCOL) {
        if !proto
            .to_str()
            .unwrap_or("")
            .split(',')
            .any(|p| p.trim() == "obswebsocket.json")
        {
            return Err(denied());
        }
        resp.headers_mut().insert(
            header::SEC_WEBSOCKET_PROTOCOL,
            "obswebsocket.json".parse().map_err(|_| denied())?,
        );
    }
    Ok(resp)
}

fn serve(
    socket: TcpStream,
    port: u16,
    auth: &Auth,
    state: &State,
    tx: &SyncSender<Call>,
) -> Result<()> {
    socket.set_nonblocking(false)?;
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;
    socket.set_write_timeout(Some(Duration::from_secs(1)))?;
    let limits = WebSocketConfig::default()
        .read_buffer_size(4096)
        .write_buffer_size(0)
        .max_write_buffer_size(128 * 1024)
        .max_message_size(Some(MAX_REQUEST))
        .max_frame_size(Some(MAX_REQUEST));
    #[allow(clippy::result_large_err)]
    let callback = |req: &Request, resp: Response| handshake(req, resp, port);
    let mut ws = accept_hdr_with_config(socket, callback, Some(limits))
        .map_err(|_| anyhow::anyhow!("WebSocket upgrade refused"))?;
    ws.get_ref()
        .set_read_timeout(Some(Duration::from_millis(330)))?;
    let challenge = nonce()?;
    send(
        &mut ws,
        0,
        json!({"obsWebSocketVersion":"5.0.0","rpcVersion":1,
        "authentication":{"challenge":challenge,"salt":auth.salt}}),
    )?;
    let first = read(
        &mut ws,
        state,
        Some(Instant::now() + Duration::from_secs(5)),
    )?;
    if first["op"] != 1 {
        return close(&mut ws, 4007);
    }
    if first["d"]["rpcVersion"] != 1 {
        return close(&mut ws, 4010);
    }
    let proof = first["d"]["authentication"].as_str().unwrap_or_default();
    if !bool::from(
        digest(&auth.secret, &challenge)
            .as_bytes()
            .ct_eq(proof.as_bytes()),
    ) {
        return close(&mut ws, 4009);
    }
    send(&mut ws, 2, json!({"negotiatedRpcVersion":1}))?;
    state.connected.store(true, Release);
    let mut recent = VecDeque::<(String, [u8; 32], Value)>::new();
    let mut limit = (Instant::now(), 0);
    loop {
        let request = read(&mut ws, state, None)?;
        if limit.0.elapsed() >= Duration::from_secs(1) {
            limit = (Instant::now(), 0);
        }
        limit.1 += 1;
        if limit.1 > 64 {
            return close(&mut ws, 4005);
        }
        if request["op"] == 3 {
            send(&mut ws, 2, json!({"negotiatedRpcVersion":1}))?;
            continue;
        }
        if request["op"] != 6 {
            return close(&mut ws, 4006);
        }
        let data = &request["d"];
        let (Some(kind), Some(id)) = (data["requestType"].as_str(), data["requestId"].as_str())
        else {
            return close(&mut ws, 4003);
        };
        if kind.len() > 96 || id.is_empty() || id.len() > 128 {
            return close(&mut ws, 4005);
        }
        let args = &data["requestData"];
        let write = !kind.starts_with("Get");
        let fingerprint: [u8; 32] = Sha256::digest(serde_json::to_vec(data)?).into();
        if let Some((_, previous, reply)) = recent.iter().find(|(rid, _, _)| rid == id) {
            if previous != &fingerprint {
                return close(&mut ws, 4005);
            }
            send(&mut ws, 7, reply.clone())?;
            continue;
        }
        let (complete, answer) = mpsc::sync_channel(1);
        let deadline = Instant::now() + Duration::from_secs(12);
        tx.try_send(Call {
            command: kind.into(),
            args: args.clone(),
            complete,
            deadline,
        })
        .map_err(|_| anyhow::anyhow!("Command queue full"))?;
        let reply = loop {
            if state.stopped() {
                bail!("Server stopped");
            }
            if Instant::now() >= deadline {
                break Reply::error(207, "Control busy");
            }
            match answer.recv_timeout(Duration::from_millis(40)) {
                Ok(reply) => break reply,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => bail!("Server stopped"),
            }
        };
        let mut envelope = json!({"requestType":kind,"requestId":id,
            "requestStatus":{"result":reply.code==100,"code":reply.code}});
        if reply.code != 100 {
            envelope["requestStatus"]["comment"] = json!(reply.comment);
        }
        if !reply.data.is_null() {
            envelope["responseData"] = reply.data;
        }
        if write {
            if recent.len() == 64 {
                recent.pop_front();
            }
            recent.push_back((id.to_string(), fingerprint, envelope.clone()));
        }
        send(&mut ws, 7, envelope)?;
    }
}
