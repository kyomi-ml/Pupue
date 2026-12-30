use super::*;
#[test]
fn stamps_roll_past_midnight() {
    assert_eq!(stamp(86_430_101), "24:00:30.101");
}

use super::super::{stage, Request};
use crate::scenes::{Edit, Media};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use sha2::{Digest, Sha256};
use std::net::{Ipv4Addr, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use tungstenite::{client::IntoClientRequest, Message, WebSocket};

type Peer = WebSocket<TcpStream>;
const SECRET: &str = "test local client 00000001";

fn connect(port: u16, origin: bool) -> Result<Peer> {
    let s = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    s.set_read_timeout(Some(Duration::from_secs(17)))?;
    s.set_write_timeout(Some(Duration::from_secs(3)))?;
    let mut request = format!("ws://127.0.0.1:{port}/").into_client_request()?;
    if origin {
        request
            .headers_mut()
            .insert("Origin", "https://example.invalid".parse()?);
    }
    request
        .headers_mut()
        .insert("Sec-WebSocket-Protocol", "obswebsocket.json".parse()?);
    let (ws, response) = tungstenite::client::client(request, s)?;
    assert_eq!(
        response.headers()["Sec-WebSocket-Protocol"],
        "obswebsocket.json"
    );
    Ok(ws)
}
fn input(peer: &mut Peer) -> Result<Value> {
    let response: Value = serde_json::from_slice(&peer.read()?.into_data())?;
    assert!(!response.to_string().contains(SECRET));
    Ok(response)
}
fn auth(port: u16, password: &str) -> Result<Peer> {
    let mut peer = connect(port, false)?;
    let hello = input(&mut peer)?;
    ensure!(hello["op"] == 0 && hello["d"]["rpcVersion"] == 1);
    let data = &hello["d"]["authentication"];
    let salt = data["salt"].as_str().unwrap();
    let challenge = data["challenge"].as_str().unwrap();
    let first = B64.encode(Sha256::digest(format!("{password}{salt}")));
    let response = B64.encode(Sha256::digest(format!("{first}{challenge}")));
    peer.send(Message::text(
        json!({"op":1,"d":{"authentication":response,"rpcVersion":1,"eventSubscriptions":0}})
            .to_string(),
    ))?;
    Ok(peer)
}
fn rpc(peer: &mut Peer, id: usize, name: &str, args: Value, expect: u16) -> Result<Value> {
    let key = format!("test-{id}");
    peer.send(Message::text(
        json!({"op":6,"d":{"requestId":key,"requestType":name,"requestData":args}}).to_string(),
    ))?;
    let v = input(peer)?;
    ensure!(v["op"] == 7 && v["d"]["requestId"] == key && v["d"]["requestType"] == name);
    assert_eq!(v["d"]["requestStatus"]["code"], expect, "{v}");
    assert_eq!(v["d"]["requestStatus"]["result"], expect == 100);
    Ok(v["d"]["responseData"].clone())
}
fn profile(dir: &std::path::Path, allow: bool) -> Result<Menu> {
    let mut m = Menu::new(dir)?;
    assert!(m.view()["remote"].is_null());
    let start = Request::Remote {
        config: Some(Config {
            port: 0,
            password: SECRET.into(),
            record: allow,
            scenes: allow,
        }),
    };
    let status = m.request(start)?;
    assert!(!status.to_string().contains(SECRET));
    Ok(m)
}
fn port(m: &Menu) -> u16 {
    m.remote.server.as_ref().unwrap().port
}
fn exercise(m: &mut Menu, client: impl FnOnce(u16) -> Result<()> + Send + 'static) -> Result<()> {
    let p = port(m);
    let task = thread::spawn(move || client(p));
    let now = Instant::now();
    while !task.is_finished() {
        ensure!(
            now.elapsed() < Duration::from_secs(55),
            "Timed out serving loopback controller"
        );
        m.tick()?;
        thread::sleep(Duration::from_millis(6));
    }
    task.join().unwrap()
}

fn worker_request(m: &mut Menu, command: &str) -> Result<(u64, mpsc::Receiver<Reply>)> {
    let scope = Permissions {
        record: true,
        scenes: true,
    };
    let Action::Await(expected, success) = m.remote_action(scope, command, &Value::Null)? else {
        bail!("Expected asynchronous request")
    };
    let Expect::Worker { seq, .. } = expected else {
        bail!("Expected worker confirmation")
    };
    let (complete, answer) = mpsc::sync_channel(1);
    m.remote.operation = Some(InFlight {
        call: Call {
            command: command.to_owned(),
            args: Value::Null,
            complete,
            deadline: Instant::now() + Duration::from_secs(12),
        },
        expected,
        success,
    });
    Ok((seq, answer))
}

fn message(seq: u64, body: Event) -> crate::worker::Message<Event> {
    crate::worker::Message {
        version: 1,
        seq,
        body,
    }
}

#[test]
fn remote_stop_can_interrupt_a_take_but_cannot_end_camera_output() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut m = Menu::new(dir.path())?;
    let _writer = m.model.simulated_capture();
    let mut book = crate::scenes::Book::default();
    book.change(Edit::Add {
        name: "Card".into(),
        media: Media::Color { rgb: 0x112233 },
    })?;
    m.model.transfer = Some((1, Box::new(book.program()?)));
    m.model.pending = true;
    m.model.ack = Some(1);
    let scope = Permissions {
        record: true,
        scenes: true,
    };
    let command = |m: &mut Menu| m.remote_action(scope, "StopRecord", &Value::Null);
    m.model.stats.virtual_camera = Some(crate::virtual_camera::Status::Ready);
    assert!(matches!(
        command(&mut m)?,
        Action::Immediate(Reply { code: 703, .. })
    ));
    m.model.stats.virtual_camera = None;
    assert!(matches!(command(&mut m)?, Action::Await(Expect::Stop, _)));
    assert_eq!(m.model.ack, Some(2));
    assert!(matches!(
        command(&mut m)?,
        Action::Immediate(Reply { code: 207, .. })
    ));
    Ok(())
}

#[test]
fn paused_chapters_share_a_marker_but_receive_individual_replies() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut m = Menu::new(dir.path())?;
    let writer = m.model.simulated_capture();
    m.model.stats.paused = true;
    for next in [2, 3] {
        let (seq, answer) = worker_request(&mut m, "CreateRecordChapter")?;
        assert_eq!(seq, next);
        let state = || Event::State {
            stats: crate::recorder::Stats {
                paused: true,
                markers: 1,
                ..Default::default()
            },
        };
        writer.send(message(0, state()))?;
        m.tick()?;
        assert!(m
            .remote
            .operation
            .as_ref()
            .unwrap()
            .response(&m.model)
            .is_none());
        assert!(matches!(answer.try_recv(), Err(mpsc::TryRecvError::Empty)));
        writer.send(message(seq, state()))?;
        m.tick()?;
        assert_eq!(answer.try_recv()?.code, 100);
    }
    assert_eq!(m.model.stats.markers, 1);
    Ok(())
}

#[test]
fn local_clip_and_stale_session_cannot_confirm_remote_save() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut m = Menu::new(dir.path())?;
    m.model.prefs.directory = Some(dir.path().to_owned());
    m.model.prefs.replay = Some(Default::default());
    let writer = m.model.simulated_capture();
    let saved = || Event::ClipSaved {
        clip: crate::replay::Clip {
            path: dir.path().join("clip.mp4"),
            start_ms: 0,
            end_ms: 1000,
            frames: 30,
            markers: 0,
            warning: None,
        },
    };
    let local = m.model.clip(None)?;
    let (seq, answer) = worker_request(&mut m, "SaveReplayBuffer")?;
    assert_ne!(local, seq);
    m.remote.observe(m.model.capture_id - 1, seq, &saved());
    writer.send(message(local, saved()))?;
    m.tick()?;
    assert_eq!(m.model.saved_clips, 1);
    assert!(m
        .remote
        .operation
        .as_ref()
        .unwrap()
        .response(&m.model)
        .is_none());
    assert!(matches!(answer.try_recv(), Err(mpsc::TryRecvError::Empty)));
    writer.send(message(
        seq,
        Event::Rejected {
            reason: "Export failed".into(),
        },
    ))?;
    assert!(m.tick().is_err());
    assert_eq!(answer.try_recv()?.code, 701);

    let (seq, answer) = worker_request(&mut m, "SaveReplayBuffer")?;
    m.model.fail("Unrelated operation");
    assert!(m
        .remote
        .operation
        .as_ref()
        .unwrap()
        .response(&m.model)
        .is_none());
    writer.send(message(seq, saved()))?;
    writer.send(message(
        0,
        Event::State {
            stats: Default::default(),
        },
    ))?;
    m.tick()?;
    assert_eq!(answer.try_recv()?.code, 100);
    Ok(())
}

#[test]
fn native_authentication_status_only_and_revocation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut m = profile(dir.path(), false)?;
    let p = port(&m);
    exercise(&mut m, |p| {
        assert!(
            connect(p, true).is_err(),
            "Browser origin should be rejected"
        );
        let mut bad = auth(p, "incorrect")?;
        assert!(matches!(bad.read()?,Message::Close(Some(frame)) if u16::from(frame.code)==4009));
        let mut peer = auth(p, SECRET)?;
        assert_eq!(input(&mut peer)?["op"], 2);
        let version = rpc(&mut peer, 1, "GetVersion", Value::Null, 100)?;
        assert_eq!(version["availableRequests"], json!(READ));
        let status = rpc(&mut peer, 2, "GetRecordStatus", Value::Null, 100)?;
        assert_eq!(status["outputActive"], false);
        for (i, key) in RECORD.iter().chain(SCENES).enumerate() {
            rpc(&mut peer, i + 3, key, Value::Null, 703)?;
        }
        for (i, key) in [
            "StartStream",
            "StopStream",
            "SetStreamServiceSettings",
            "SetInputSettings",
            "OpenSourceProjector",
        ]
        .iter()
        .enumerate()
        {
            rpc(&mut peer, i + 50, key, Value::Null, 204)?;
        }
        Ok(())
    })?;
    assert!(!m.model.active());
    let mut peer = auth(p, SECRET)?;
    assert_eq!(input(&mut peer)?["op"], 2);
    m.request(Request::Remote { config: None })?;
    assert!(peer.read().is_err());
    assert!(m.view()["remote"].is_null());
    assert!(TcpStream::connect_timeout(
        &(Ipv4Addr::LOCALHOST, p).into(),
        Duration::from_millis(250)
    )
    .is_err());
    let m = Menu::new(dir.path())?;
    assert!(m.remote.server.is_none());
    Ok(())
}

#[test]
#[ignore = "Packaged Windows media worker. Synthetic cards, no capture or audio"]
fn remote_record_scene_pause_and_stop_are_acknowledged() -> Result<()> {
    let worker = PathBuf::from(std::env::var_os("SILUNE_STAGE_FIXTURE").unwrap());
    ensure!(worker.is_file() && worker.is_absolute());
    let dir = tempfile::tempdir()?;
    let mut m = profile(dir.path(), true)?;
    let folder = dir.path().join("media");
    m.model.prefs.directory = Some(folder.clone());
    m.model.fixture_worker = Some(worker);
    m.model.prefs.video = crate::video::Video {
        width: 640,
        height: 360,
        kbps: 3000,
        fps: 30,
        encoder: crate::video::Acceleration::Software,
    };
    m.request(Request::Scenes {
        command: stage::Command::Inspect,
    })?;
    for (revision, edit) in [
        Edit::Add {
            name: "Red".into(),
            media: Media::Color { rgb: 0xff0000 },
        },
        Edit::Scene {
            name: "Second".into(),
        },
        Edit::Add {
            name: "Blue".into(),
            media: Media::Color { rgb: 0x0000ff },
        },
    ]
    .into_iter()
    .enumerate()
    {
        m.request(Request::Scenes {
            command: stage::Command::Change {
                revision: revision as u64,
                edit,
            },
        })?;
    }
    m.request(Request::Scenes {
        command: stage::Command::Arm { revision: 3 },
    })?;
    exercise(&mut m, |p| {
        let mut c = auth(p, SECRET)?;
        assert_eq!(input(&mut c)?["op"], 2);
        let empty = Value::Null;
        let scenes = rpc(&mut c, 0, "GetSceneList", empty.clone(), 100)?;
        assert_eq!(scenes["currentProgramSceneName"], "Second");
        let first = scenes["scenes"][0].clone();
        let select = json!({"sceneUuid":first["sceneUuid"]});
        rpc(&mut c, 1, "SetCurrentProgramScene", select.clone(), 501)?;
        for _ in 0..2 {
            assert_eq!(
                rpc(&mut c, 2, "ToggleRecord", empty.clone(), 100)?["outputActive"],
                true
            );
        }
        thread::sleep(Duration::from_millis(720));
        assert_eq!(
            rpc(&mut c, 3, "GetRecordStatus", empty.clone(), 100)?["outputActive"],
            true
        );
        rpc(&mut c, 4, "SetCurrentProgramScene", select, 100)?;
        assert_eq!(
            rpc(&mut c, 5, "GetCurrentProgramScene", empty.clone(), 100)?["sceneName"],
            first["sceneName"]
        );
        assert_eq!(
            rpc(&mut c, 6, "GetCurrentPreviewScene", empty.clone(), 100)?["sceneName"],
            "Second"
        );
        rpc(&mut c, 7, "PauseRecord", empty.clone(), 100)?;
        assert_eq!(
            rpc(&mut c, 8, "GetRecordStatus", empty.clone(), 100)?["outputPaused"],
            true
        );
        rpc(&mut c, 13, "CreateRecordChapter", empty.clone(), 100)?;
        rpc(&mut c, 14, "CreateRecordChapter", empty.clone(), 100)?;
        rpc(&mut c, 9, "ResumeRecord", empty.clone(), 100)?;
        thread::sleep(Duration::from_millis(850));
        rpc(&mut c, 10, "CreateRecordChapter", empty.clone(), 100)?;
        rpc(&mut c, 11, "StopRecord", empty.clone(), 100)?;
        assert_eq!(
            rpc(&mut c, 12, "GetRecordStatus", empty, 100)?["outputActive"],
            false
        );
        Ok(())
    })?;
    assert!(!m.model.active());
    assert_eq!(m.model.stats.markers, 2);
    let list = std::fs::read_dir(&folder)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "mp4"))
        .collect::<Vec<_>>();
    assert_eq!(list.len(), 1);
    assert!(list[0].metadata()?.len() > 1024);
    assert!(!std::fs::read_to_string(dir.path().join("capture-v1.json"))
        .unwrap_or_default()
        .contains(SECRET));
    if std::env::var_os("SILUNE_KEEP_FIXTURE_OUTPUT").is_some() {
        println!("Remote QA {}", dir.keep().display());
    }
    Ok(())
}

#[test]
#[ignore = "Requires the optional obsws-python test client, imported from an isolated Python environment"]
fn third_party_obs_client() -> Result<()> {
    use std::{os::windows::process::CommandExt, process::Command};
    let dir = tempfile::tempdir()?;
    let mut m = profile(dir.path(), false)?;
    let folder = dir.path().to_owned();
    exercise(&mut m, move |port| {
        let python = std::env::var_os("SILUNE_TEST_PYTHON").unwrap_or_else(|| "python".into());
        let client=Command::new(python)
            .current_dir(&folder)
            .env("USERPROFILE",&folder).env("HOME",&folder)
            .env("SILUNE_TEST_AUTH",SECRET)
            .creation_flags(0x0800_0000)
            .arg("-c")
            .arg(r#"
import obsws_python as obs, sys, os
c = obs.ReqClient(host="127.0.0.1", port=int(sys.argv[1]), password=os.environ.pop("SILUNE_TEST_AUTH"), timeout=5)
try:
    assert c.get_version().rpc_version == 1
    assert not c.get_record_status().output_active
    assert not c.get_stream_status().output_active
    assert not c.get_replay_buffer_status().output_active
finally:
    c.disconnect()
"#)
            .arg(port.to_string()).output()?;
        ensure!(
            client.status.success(),
            "Third-party local controller could not read status"
        );
        Ok(())
    })?;
    Ok(())
}
