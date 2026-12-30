use super::super::{files, store::Catalog};
use super::{decode, project::*};
use crate::{
    mf::MediaRuntime,
    mux::Movie,
    session,
    video::{Acceleration, Video},
};
use anyhow::Result;

pub(super) fn fixture(dir: &std::path::Path) -> Result<(Catalog, Source)> {
    let path = dir.join("Test.mp4");
    let v = Video {
        width: 640,
        height: 360,
        kbps: 3000,
        fps: 30,
        encoder: Acceleration::Software,
    };
    session::reference(
        session::Pipeline::create(v, None)?,
        3,
        3,
        Movie::create(&path)?,
    )?;
    let mut db = Catalog::open(dir)?;
    let id = db.ingest(files::single(&path)?, "import")?;
    let source = decode::describe(&db, id)?;
    Ok((db, source))
}

fn read_counter(p: &decode::Picture) -> u32 {
    (0..21)
        .map(|i| {
            let v = p.bgra[((p.h / 18) * p.w + (p.w / 32) * i + p.w / 64) * 4];
            if v > 128 {
                1 << i
            } else {
                0
            }
        })
        .sum()
}

#[test]
#[ignore = "Uses the Windows H.264 and AAC software codecs"]
fn source_reader_decodes_exact_frames_and_independent_tracks() -> Result<()> {
    let _runtime = MediaRuntime::start()?;
    let dir = tempfile::tempdir()?;
    let (db, info) = fixture(dir.path())?;
    println!("Duration {} ms, tracks {}", info.duration, info.tracks);
    assert_eq!(info.tracks, 4);
    let input = decode::Input::file(db.read(info.id)?)?;
    let mut frames = decode::Pictures::open(&input, 1050 * MS, 640)?;
    let mut audio = decode::Sound::open(&input, 1000 * MS, 2, 100)?;
    for (time, expected) in [(1050, 31), (1101, 33), (1504, 45), (2190, 65), (2980, 89)] {
        let p = frames.at(time * MS)?;
        println!("{time} ms: {}", read_counter(p));
        assert_eq!(read_counter(p), expected);
    }
    let mut peak = 0f32;
    for i in 48_000..52_800 {
        let mut pair = [0.; 2];
        audio.add(i, 0., 1., &mut pair)?;
        peak = peak.max(pair[0].abs());
    }
    assert!(peak > 0.025 && peak < 0.2, "peak {peak}");
    Ok(())
}

#[test]
#[ignore = "Uses a local test movie and isolated SQLite database"]
fn saving_is_atomic_stale_writes_are_rejected_and_fallback_restores() {
    use super::document::{Change, Document};
    let _runtime = MediaRuntime::start().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (db, info) = fixture(dir.path()).unwrap();
    let original = std::fs::read(dir.path().join("Test.mp4")).unwrap();
    let mut doc = Document::open(&db, info.id).unwrap();
    let mut stale = Document::open(&db, info.id).unwrap();
    doc.change(&db, Change::Split { index: 0, at: 777 })
        .unwrap();
    assert!(stale.change(&db, Change::Duplicate { index: 0 }).is_err());
    assert_eq!(stale.revision, 0);
    assert_eq!(doc.layout.starts_ms(), [0, 777]);
    doc.change(&db, Change::Undo).unwrap();
    assert_eq!(doc.project.parts.len(), 1);
    doc.change(&db, Change::Redo).unwrap();
    assert_eq!(doc.project.parts.len(), 2);
    doc.change(&db, Change::Move { index: 0, to: 1 }).unwrap();
    let durable = doc.project.clone();
    assert!(doc.change(&db, Change::Split { index: 0, at: 0 }).is_err());
    assert_eq!(doc.project, durable);
    doc.change(&db, Change::Remove { index: 0 }).unwrap();
    let reopened = Document::open(&db, info.id).unwrap();
    assert_eq!(reopened.project, doc.project);
    db.db
        .execute(
            "UPDATE edit_projects_v1 SET payload=x'00' WHERE anchor=?1",
            [info.id],
        )
        .unwrap();
    let mut recovered = Document::open(&db, info.id).unwrap();
    assert_eq!(recovered.view()["recovered"], true);
    assert_eq!(recovered.project, durable);
    recovered
        .change(&db, Change::Duplicate { index: 0 })
        .unwrap();
    assert_eq!(Document::open(&db, info.id).unwrap().project.parts.len(), 3);
    db.db
        .execute(
            "UPDATE edit_projects_v1 SET payload=x'00',previous=x'00' WHERE anchor=?1",
            [info.id],
        )
        .unwrap();
    assert!(Document::open(&db, info.id).is_err());
    assert_eq!(
        std::fs::read(dir.path().join("Test.mp4")).unwrap(),
        original
    );
}

#[test]
#[ignore = "Software encoding into isolated test files"]
fn exact_trim_and_export_in_both_orientations_with_transitions_and_cancel() -> Result<()> {
    use super::render::Plan;
    let _runtime = MediaRuntime::start()?;
    let dir = tempfile::tempdir()?;
    let (db, info) = fixture(dir.path())?;
    let mut p = Project::new(info);
    p.output.side = 360;
    let settings = &mut p.parts[0].settings;
    settings.start = 500;
    settings.end = 2500;
    settings.gain = [0, 0, 85, 0, 0, 0];
    let plan = Plan::prepare(&db, &p)?;
    let path = dir.path().join("Landscape.mp4");
    assert_eq!(plan.export(&path, |_, _| Ok(()))?, 60);
    assert!(plan.export(&path, |_, _| Ok(())).is_err());
    let clip = decode::Input::file(std::fs::File::open(&path)?)?;
    for at in [500, 1500] {
        let [lo, mid, hi] = frequency_levels(&clip, 0, at)?;
        assert!(
            mid > 10. && mid > 5. * lo && mid > 5. * hi,
            "Unexpected exported track at {at}: {lo:.2} / {mid:.2} / {hi:.2}"
        );
    }
    let mut frames = decode::Pictures::open(&clip, 0, 640)?;
    for (time, expected) in [(0, 15), (1050, 46), (1988, 74)] {
        let frame = frames.at(time * MS)?;
        assert_eq!((frame.w, frame.h), (640, 360));
        println!("Trim at {time} ms: {}", read_counter(frame));
        assert_eq!(read_counter(frame), expected);
    }
    let mut continuous = decode::Pictures::open(&clip, 0, 640)?;
    for frame in 0..60 {
        let decoded = continuous.at(crate::video::ticks(frame, 30) as u64)?;
        assert_eq!(
            read_counter(decoded),
            frame as u32 + 15,
            "Output frame {frame}"
        );
    }
    let cancel = dir.path().join("Cancel.mp4");
    let err = plan
        .export(&cancel, |done, _| {
            anyhow::ensure!(done < 42, "User canceled");
            Ok(())
        })
        .unwrap_err();
    assert!(err.to_string().contains("canceled") && !cancel.exists());
    assert!(!std::fs::read_dir(dir.path())?
        .filter_map(Result::ok)
        .any(|e| e.file_name().to_string_lossy().contains(".silune-render-")));
    p.split(0, 1500)?;
    p.output.shape = Shape::Portrait;
    p.parts[1].settings.join = Join::Fade;
    p.parts[1].settings.blend = 200;
    p.parts[1].settings.speed = 125;
    p.parts[1].settings.fit = false;
    p.parts[1].settings.title = "Silune".into();
    p.parts[1].settings.look = Look::Cool;
    p.captions.push(Caption {
        start: 500,
        end: 1500,
        text: "Мой первый клип".into(),
    });
    let plan = Plan::prepare(&db, &p)?;
    let path = dir.path().join("Portrait.mp4");
    assert!(plan.preview(900)?.len() > 1024);
    assert_eq!(plan.export(&path, |_, _| Ok(()))?, 48);
    let clip = decode::Input::file(std::fs::File::open(&path)?)?;
    let mut player = decode::Pictures::open(&clip, 0, 640)?;
    let picture = player.at(1100 * MS)?;
    assert_eq!((picture.w, picture.h), (360, 640));
    let white = |r: usize| {
        picture.bgra[r * 360 * 4..(r + 150) * 360 * 4]
            .chunks_exact(4)
            .any(|rgb| rgb[..3].iter().all(|v| *v > 224))
    };
    assert!(white(30) && white(456));
    println!("Portrait 360x640 with crossfade, speed, title and caption");
    if std::env::var_os("SILUNE_KEEP_FIXTURE_OUTPUT").is_some() {
        println!("Editor QA {}", dir.keep().display());
    }
    Ok(())
}

#[test]
#[ignore = "Checks actual Media Foundation multi-track ordering"]
fn pcm_tracks_follow_mp4_track_order_even_when_the_reader_reorders_streams() -> Result<()> {
    let _runtime = MediaRuntime::start()?;
    let dir = tempfile::tempdir()?;
    let (db, source) = fixture(dir.path())?;
    let input = decode::Input::file(db.read(source.id)?)?;
    let mut peaks = Vec::new();
    for index in 0..4 {
        let tones = frequency_levels(&input, index, 0)?;
        println!("Track {index} levels {tones:.2?}");
        peaks.push(tones.map(|v| v > 10.));
    }
    assert_eq!(
        peaks,
        [
            [true, true, true],
            [true, false, false],
            [false, true, false],
            [false, false, true]
        ]
    );
    Ok(())
}

fn frequency_levels(input: &decode::Input, index: usize, start: u64) -> Result<[f64; 3]> {
    let mut track = decode::Sound::open(input, start * MS, index, 100)?;
    let mut pcm = Vec::new();
    for p in 0..4800 {
        let mut pair = [0.; 2];
        track.add(start as i64 * 48 + p, 0., 1., &mut pair)?;
        pcm.push(pair[0]);
    }
    let tones = [400., 600., 800.].map(|hz| {
        let (mut x, mut y) = (0f64, 0f64);
        for (i, s) in pcm.iter().enumerate() {
            let phase = std::f64::consts::TAU * hz * i as f64 / 48000.;
            x += phase.cos() * f64::from(*s);
            y += phase.sin() * f64::from(*s);
        }
        x.hypot(y)
    });

    Ok(tones)
}

#[test]
#[ignore = "Runs an editor session against Windows codecs and a private library"]
fn library_roundtrip_reopens_cancels_and_indexes_an_export() -> Result<()> {
    use crate::library::{serve, Job, MediaGate};
    use serde_json::{json, Value};
    use std::{sync::mpsc::channel, time::Duration};
    let temp = tempfile::tempdir()?;
    let profile = temp.path().to_owned();
    let dir = profile.join("renders");
    // The chosen spelling may differ from the directory entry on Windows.
    std::fs::create_dir(profile.join("Renders"))?;
    std::fs::write(
        profile.join("capture-v1.json"),
        serde_json::to_vec(&json!({"directory":dir}))?,
    )?;
    assert_eq!(crate::ui::recording_dir(&profile)?, dir);
    let id = {
        let _runtime = MediaRuntime::start()?;
        let (db, item) = fixture(&profile)?;
        drop(db);
        item.id
    };
    let original = std::fs::read(profile.join("Test.mp4"))?;
    let (to, rx) = channel();
    let (tx, from) = channel();
    let worker = std::thread::spawn(move || {
        serve(&profile, MediaGate::default(), rx, move |n, data| {
            let _ = tx.send((n, data));
        })
    });
    let recv = |wanted: u64| -> Result<Value> {
        for _ in 0..400 {
            let (n, d) = from.recv_timeout(Duration::from_secs(30))?;
            let d = d.map_err(anyhow::Error::msg)?;
            if n == wanted {
                if n > 0 || !matches!(d["render"]["state"].as_str(), Some("running" | "canceling"))
                {
                    return Ok(d);
                }
            } else {
                assert_eq!(n, 0);
            }
        }
        anyhow::bail!("Timed out")
    };
    let editor = |n: u64, c: Value| {
        to.send(Job::Request(n, json!({"op":"editor","command":c})))
            .unwrap();
        recv(n)
    };
    let view = editor(1, json!({"kind":"open","id":id}))?;
    assert_eq!(view["revision"], 0);
    let modify =
        json!({"kind":"modify","id":id,"revision":0,"change":{"kind":"split","index":0,"at":1300}});
    let split = editor(2, modify.clone())?;
    assert_eq!(split["starts"], json!([0, 1300]));
    assert!(editor(3, modify).is_err());
    editor(4, json!({"kind":"close","id":id}))?;
    let restored = editor(5, json!({"kind":"open","id":id}))?;
    assert_eq!(restored["project"], split["project"]);
    to.send(Job::Request(
        6,
        json!({"op":"edit_preview","id":id,"revision":1,"at":1390}),
    ))?;
    let photo = recv(6)?;
    assert!(photo["image"]
        .as_str()
        .is_some_and(|s| s.starts_with("data:image/jpeg;base64,")));
    let cmd = json!({"kind":"export","id":id,"revision":1});
    let token = editor(7, cmd.clone())?["render"]["token"].as_u64().unwrap();
    assert!(editor(8, json!({"kind":"cancel","token":token^1})).is_err());
    editor(9, json!({"kind":"cancel","token":token}))?;
    assert_eq!(recv(0)?["render"]["state"], "canceled");
    assert_eq!(std::fs::read_dir(&dir)?.count(), 0);
    let changed = editor(
        10,
        json!({"kind":"modify","id":id,"revision":1,"change":{"kind":"output","output":{"shape":"square","side":360,"fps":30,"encoder":"software"}}}),
    )?;
    assert_eq!(changed["revision"], 2);
    assert!(editor(11, cmd).is_err());
    editor(12, json!({"kind":"export","id":id,"revision":2}))?;
    let result = recv(0)?;
    assert_eq!(result["render"]["state"], "saved", "{result}");
    assert!(result["render"]["id"].as_i64().is_some());
    assert_eq!(result["library"]["saved"], true);
    let files = std::fs::read_dir(&dir)?.collect::<std::io::Result<Vec<_>>>()?;
    assert_eq!(files.len(), 1);
    let output = std::path::Path::new(result["render"]["path"].as_str().unwrap());
    assert_eq!(
        output.parent().unwrap().canonicalize()?,
        dir.canonicalize()?
    );
    assert_eq!(output.canonicalize()?, files[0].path().canonicalize()?);
    assert!(output.is_file() && output.extension().is_some_and(|ext| ext == "mp4"));
    to.send(Job::Request(13, json!({"op":"list","query":{}})))?;
    assert_eq!(recv(13)?["total"], 2);
    to.send(Job::Shutdown)?;
    worker.join().unwrap();
    assert_eq!(std::fs::read(temp.path().join("Test.mp4"))?, original);
    Ok(())
}

#[test]
#[ignore = "Local Windows Media Foundation, isolated database and synthetic film"]
fn export_queue_restarts_the_same_snapshot_once_and_honours_cancel() -> Result<()> {
    use super::{Command, Editor};
    let _runtime = MediaRuntime::start()?;
    let dir = tempfile::tempdir()?;
    let profile = dir.path();
    let dest = profile.join("movies");
    std::fs::create_dir(&dest)?;
    std::fs::write(
        profile.join("capture-v1.json"),
        serde_json::to_vec(&serde_json::json!({"directory":dest}))?,
    )?;
    let (mut db, item) = fixture(profile)?;
    let id = item.id;
    let original = std::fs::read(profile.join("Test.mp4"))?;
    let mut editor = Editor::default();
    editor.request(&mut db, profile, Command::Open { id })?;
    assert!(!Editor::pending(profile));
    editor.request(&mut db, profile, Command::Export { id, revision: 0 })?;
    assert!(Editor::pending(profile));
    drop(editor);
    drop(db);
    let source_file = profile.join("Test.mp4");
    let offline = profile.join("Offline.mp4");
    std::fs::rename(&source_file, &offline)?;
    let mut db = Catalog::open(profile)?;
    let waiting = Editor::reopen(&mut db, profile);
    assert_eq!(waiting.status()["pending"], true);
    assert!(Editor::pending(profile));
    drop(waiting);
    drop(db);
    std::fs::rename(&offline, &source_file)?;
    let mut db = Catalog::open(profile)?;
    let mut reopened = Editor::reopen(&mut db, profile);
    for _ in 0..1000 {
        if !reopened.active() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
        reopened.finish(&mut db);
    }
    assert_eq!(reopened.status()["state"], "saved", "{}", reopened.status());
    assert!(!Editor::pending(profile));
    assert!(!Editor::reopen(&mut db, profile).active());
    assert_eq!(std::fs::read_dir(&dest)?.count(), 1);
    reopened.request(&mut db, profile, Command::Open { id })?;
    let start = reopened.request(&mut db, profile, Command::Export { id, revision: 0 })?;
    let token = start["render"]["token"].as_u64().unwrap();
    reopened.request(&mut db, profile, Command::Cancel { token })?;
    drop(reopened);
    assert!(!Editor::pending(profile));
    assert_eq!(std::fs::read_dir(&dest)?.count(), 1);
    assert_eq!(original, std::fs::read(profile.join("Test.mp4"))?);
    Ok(())
}
