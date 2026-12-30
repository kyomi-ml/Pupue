//! Opt-in local OBS WebSocket subset. The network handler can never submit
//! arbitrary media JSON, choose a source, enable audio or publish a stream.
mod wire;
use super::{model::Model, Menu};
use crate::worker::Event;
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Config {
    port: u16,
    password: String,
    #[serde(default)]
    record: bool,
    #[serde(default)]
    scenes: bool,
}
#[derive(Clone, Copy, Default)]
struct Permissions {
    record: bool,
    scenes: bool,
}
struct Call {
    command: String,
    args: Value,
    complete: SyncSender<Reply>,
    deadline: Instant,
}
struct Reply {
    code: u16,
    comment: &'static str,
    data: Value,
}
impl Reply {
    fn ok(data: Value) -> Self {
        Self {
            code: 100,
            comment: "",
            data,
        }
    }
    fn error(code: u16, comment: &'static str) -> Self {
        Self {
            code,
            comment,
            data: Value::Null,
        }
    }
    fn denied() -> Self {
        Self::error(703, "Not allowed by local permissions")
    }
    fn busy() -> Self {
        Self::error(207, "Finish the current operation")
    }
}

#[derive(Clone, Copy)]
enum Receipt {
    State,
    Clip,
}
enum Expect {
    Start,
    Stop,
    Paused(bool),
    Worker {
        capture: u64,
        seq: u64,
        receipt: Receipt,
    },
}
struct InFlight {
    call: Call,
    expected: Expect,
    success: Value,
}
impl InFlight {
    fn response(&self, m: &Model) -> Option<Reply> {
        let ready = match self.expected {
            Expect::Start => m.active() && m.started && !m.pending,
            Expect::Stop => !m.busy(),
            Expect::Paused(v) => m.active() && !m.pending && m.stats.paused == v,
            Expect::Worker { capture, .. } => {
                // Local operations may update counters or fail independently.
                // Only the matching worker event can complete this request.
                return (!m.active()
                    || m.capture_id != capture
                    || Instant::now() >= self.call.deadline)
                    .then(|| Reply::error(701, "Check the output in Silune"));
            }
        };
        if ready && !(m.error && matches!(self.expected, Expect::Stop)) {
            Some(Reply::ok(self.success.clone()))
        } else if (!m.pending && m.error) || Instant::now() >= self.call.deadline || !m.active() {
            Some(Reply::error(701, "Check the output in Silune"))
        } else {
            None
        }
    }
}
#[derive(Default)]
pub(super) struct Hub {
    server: Option<wire::Server>,
    operation: Option<InFlight>,
    connected: bool,
}
impl Hub {
    pub(super) fn observe(&mut self, capture: u64, seq: u64, event: &Event) {
        let Some(op) = &self.operation else {
            return;
        };
        let Expect::Worker {
            capture: id,
            seq: expected,
            receipt,
        } = op.expected
        else {
            return;
        };
        if (capture, seq) != (id, expected) {
            return;
        }
        let ok = matches!(
            (receipt, event),
            (Receipt::State, Event::State { .. }) | (Receipt::Clip, Event::ClipSaved { .. })
        );
        let reply = if ok && Instant::now() < op.call.deadline {
            Reply::ok(op.success.clone())
        } else {
            Reply::error(701, "Check the output in Silune")
        };
        let _ = op.call.complete.try_send(reply);
        self.operation = None;
    }
    pub fn set(&mut self, cfg: Option<Config>) -> Result<()> {
        if let Some(config) = cfg {
            ensure!(
                self.server.is_none(),
                "Turn off local control before editing permissions"
            );
            self.server = Some(wire::Server::start(config)?);
        } else {
            self.server = None;
            self.operation = None;
            self.connected = false;
        }
        Ok(())
    }
    pub fn view(&self) -> Value {
        self.server.as_ref().map_or(Value::Null,|s|json!({
            "connected":s.connected(),"port":s.port,"record":s.permissions.record,"scenes":s.permissions.scenes
        }))
    }
    pub fn delay(&self) -> Option<Duration> {
        self.server
            .as_ref()
            .map(|s| Duration::from_millis(if s.connected() { 24 } else { 150 }))
    }
}

const READ: &[&str] = &[
    "GetVersion",
    "GetRecordStatus",
    "GetStreamStatus",
    "GetReplayBufferStatus",
];
const SCENES: &[&str] = &[
    "GetSceneList",
    "GetCurrentProgramScene",
    "GetCurrentPreviewScene",
    "SetCurrentProgramScene",
];
const RECORD: &[&str] = &[
    "StartRecord",
    "StopRecord",
    "ToggleRecord",
    "PauseRecord",
    "ResumeRecord",
    "ToggleRecordPause",
    "SaveReplayBuffer",
    "CreateRecordChapter",
];
fn stamp(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}
fn uuid(id: u32) -> String {
    format!("52a2e3b2-eaa5-45ca-936b-{id:012x}")
}
fn version(permissions: Permissions) -> Reply {
    let mut list = READ.to_vec();
    if permissions.record {
        list.extend_from_slice(RECORD);
    }
    if permissions.scenes {
        list.extend_from_slice(SCENES);
    }
    Reply::ok(json!({
        "obsVersion":env!("CARGO_PKG_VERSION"),"obsWebSocketVersion":"5.0.0","rpcVersion":1,
        "availableRequests":list,"supportedImageFormats":[],"platform":"windows",
        "platformDescription":"Silune for Windows · local controls"
    }))
}
impl Menu {
    pub(super) fn remote_step(&mut self) -> bool {
        let Some(server) = &self.remote.server else {
            return false;
        };
        if server.finished() {
            let _ = self.remote.set(None);
            return true;
        }
        let connected = server.connected();
        let change = connected != self.remote.connected;
        self.remote.connected = connected;
        if let Some(w) = &self.remote.operation {
            if let Some(reply) = w.response(&self.model) {
                let _ = w.call.complete.try_send(reply);
                self.remote.operation = None;
            } else {
                return change;
            }
        }
        let Ok(call) = server.rx.try_recv() else {
            return change;
        };
        let scope = server.permissions;
        if !connected || Instant::now() + Duration::from_secs(10) >= call.deadline {
            let _ = call.complete.try_send(Reply::busy());
            return change;
        }
        match self.remote_action(scope, &call.command, &call.args) {
            Ok(Action::Immediate(answer)) => {
                let _ = call.complete.try_send(answer);
            }
            Ok(Action::Await(expected, success)) => {
                self.remote.operation = Some(InFlight {
                    call,
                    expected,
                    success,
                });
                return true;
            }
            Err(_) => {
                let _ = call
                    .complete
                    .try_send(Reply::error(701, "Request could not be applied"));
            }
        }
        change
    }
    fn scene_report(&self, kind: &str) -> Reply {
        let Some(active) = self.stage.scenes() else {
            return Reply::error(600, "Open the scene collection first");
        };
        let current = self
            .model
            .scene
            .as_ref()
            .filter(|_| self.model.game.is_none());
        let program = current.and_then(|p| p.scenes.iter().find(|s| s.id == p.root));
        let preview = active.scenes.iter().find(|s| s.id == active.selected);
        let mut data = json!({
            "currentProgramSceneName":program.map(|p|&p.name),"currentProgramSceneUuid":program.map(|p|uuid(p.id)),
            "currentPreviewSceneName":preview.map(|p|&p.name),"currentPreviewSceneUuid":preview.map(|p|uuid(p.id)),
        });
        if kind == "GetSceneList" {
            data["scenes"] = Value::Array(
                active
                    .scenes
                    .iter()
                    .enumerate()
                    .map(|(i, s)| json!({"sceneIndex":i,"sceneName":s.name,"sceneUuid":uuid(s.id)}))
                    .collect(),
            );
        } else {
            let chosen = if kind == "GetCurrentProgramScene" {
                program
            } else {
                preview
            };
            let Some(chosen) = chosen else {
                return Reply::error(600, "No current scene");
            };
            data["sceneName"] = json!(chosen.name);
            data["sceneUuid"] = json!(uuid(chosen.id));
        }
        Reply::ok(data)
    }

    fn remote_action(&mut self, scope: Permissions, kind: &str, args: &Value) -> Result<Action> {
        use Action::{Await, Immediate as Now};
        if !args.is_null() && !args.is_object() {
            return Ok(Now(Reply::error(401, "Expected request data object")));
        }
        if !args["canvasUuid"].is_null() {
            return Ok(Now(Reply::error(600, "Only the main canvas is supported")));
        }
        let m = &self.model;
        let active = m.active() && m.started;
        let recording =
            active && !m.camera_only && !m.uplink && m.prefs.replay.is_none_or(|o| o.also_record);
        let buffered = active && !m.camera_only && !m.uplink && m.prefs.replay.is_some();
        let stats = &m.stats;
        match kind {
            "GetVersion" => return Ok(Now(version(scope))),
            "GetRecordStatus" => {
                let ms = if recording { stats.elapsed_ms } else { 0 };
                return Ok(Now(Reply::ok(json!({
                    "outputActive":recording,"outputPaused":recording&&stats.paused,"outputTimecode":stamp(ms),
                    "outputDuration":ms,"outputBytes":if recording{stats.written_bytes}else{0}
                }))));
            }
            "GetReplayBufferStatus" => return Ok(Now(Reply::ok(json!({"outputActive":buffered})))),
            "GetStreamStatus" => {
                let v = stats.broadcast.clone().unwrap_or_default();
                return Ok(Now(Reply::ok(json!({
                    "outputActive":active&&matches!(v.state.as_str(),"live"|"retry"|"waiting"|"connecting"),
                    "outputReconnecting":matches!(v.state.as_str(),"retry"|"connecting")&&v.retries>0,
                    "outputTimecode":stamp(v.elapsed_ms),"outputDuration":v.elapsed_ms,
                    "outputCongestion":(v.backlog as f64/8_388_608.).min(1.0),"outputBytes":v.total_bytes,
                    "outputSkippedFrames":v.video_dropped,"outputTotalFrames":v.frames+v.video_dropped
                }))));
            }
            _ if SCENES.contains(&kind) && !scope.scenes
                || RECORD.contains(&kind) && !scope.record =>
            {
                return Ok(Now(Reply::denied()))
            }
            _ if !SCENES.contains(&kind) && !RECORD.contains(&kind) => {
                return Ok(Now(Reply::error(204, "Unsupported request")))
            }
            _ if kind.starts_with("Get") => return Ok(Now(self.scene_report(kind))),
            _ => {}
        }
        let stopping_take =
            recording && m.taking() && matches!(kind, "StopRecord" | "ToggleRecord");
        if self.learning.is_some()
            || m.game.is_some()
            || m.pending && !stopping_take
            || m.lab
            || m.photo.is_some()
            || self.holding.is_some()
        {
            return Ok(Now(Reply::busy()));
        }
        let capture = m.capture_id;
        let worker = |seq, receipt| {
            Await(
                Expect::Worker {
                    capture,
                    seq,
                    receipt,
                },
                Value::Null,
            )
        };
        if kind == "SetCurrentProgramScene" {
            if !active || m.stats.paused || m.scene.is_none() {
                return Ok(Now(Reply::error(501, "Start the scene output locally")));
            }
            let Some(book) = self.stage.scenes() else {
                return Ok(Now(Reply::error(600, "No scene collection")));
            };
            let name = args["sceneName"].as_str();
            let id = args["sceneUuid"].as_str();
            if name.is_none() && id.is_none() {
                return Ok(Now(Reply::error(300, "Missing scene identifier")));
            }
            let mut matches = book
                .scenes
                .iter()
                .filter(|s| name.is_none_or(|n| s.name == n) && id.is_none_or(|q| q == uuid(s.id)));
            let Some(s) = matches.next() else {
                return Ok(Now(Reply::error(600, "Unknown scene")));
            };
            if matches.next().is_some() {
                return Ok(Now(Reply::error(400, "Ambiguous scene name")));
            }
            let target = s.id;
            self.take_named_scene(target)?;
            let seq = self.model.ack.context("Missing scene command")?;
            return Ok(worker(seq, Receipt::State));
        }
        let m = &mut self.model;
        match kind {
            "SaveReplayBuffer" if buffered => {
                return Ok(worker(m.clip(None)?, Receipt::Clip));
            }
            "CreateRecordChapter" if recording => {
                if !args["chapterName"].is_null() {
                    return Ok(Now(Reply::error(400, "Only unnamed markers are supported")));
                }
                return Ok(worker(m.mark()?, Receipt::State));
            }
            _ => {}
        }
        // Neither the record scope nor an OBS toggle may stop an active stream.
        if m.uplink
            || m.camera_only
            || m.stats.virtual_camera.is_some()
            || m.stats.broadcast.is_some()
        {
            return Ok(Now(Reply::denied()));
        }
        let toggle = |key: &str, v: bool| {
            if key == "ToggleRecord" {
                json!({"outputActive":v})
            } else {
                Value::Null
            }
        };
        match kind {
            "StartRecord" | "ToggleRecord" if !recording => {
                if m.busy()
                    || m.prefs.replay.is_some_and(|o| !o.also_record)
                    || m.source.is_none() && m.scene.is_none()
                {
                    return Ok(Now(Reply::error(
                        604,
                        "Select a local source and full recording first",
                    )));
                }
                m.start(false)?;
                Ok(Await(Expect::Start, toggle(kind, true)))
            }
            "StopRecord" | "ToggleRecord" if recording => {
                m.stop()?;
                Ok(Await(
                    Expect::Stop,
                    if kind == "StopRecord" {
                        json!({"outputPath":""})
                    } else {
                        toggle(kind, false)
                    },
                ))
            }
            "ResumeRecord" | "PauseRecord" | "ToggleRecordPause" if recording => {
                let paused = m.stats.paused;
                if kind == "ResumeRecord" && !paused || kind == "PauseRecord" && paused {
                    return Ok(Now(Reply::error(
                        if paused { 502 } else { 503 },
                        "Already in that state",
                    )));
                }
                m.pause()?;
                Ok(Await(Expect::Paused(!paused), Value::Null))
            }
            "StartRecord" => Ok(Now(Reply::error(500, "Already recording"))),
            _ if RECORD.contains(&kind) => Ok(Now(Reply::error(501, "Output is not running"))),
            _ => bail!("Unknown remote request"),
        }
    }
}

enum Action {
    Immediate(Reply),
    Await(Expect, Value),
}
#[cfg(test)]
mod tests;
