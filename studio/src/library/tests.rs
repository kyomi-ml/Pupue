use super::*;
use std::fs;

fn sample(root: &Path, name: &str, id: u64) -> PathBuf {
    let file = root.join(name);
    let mut bytes = vec![0u8; 72];
    bytes[..16].copy_from_slice(b"\0\0\0\x18ftypisom\0\0\0\x02");
    bytes[50..58].copy_from_slice(&id.to_le_bytes());
    fs::write(&file, bytes).unwrap();
    file
}
fn scan(lib: &mut Library, path: &Path) {
    lib.request(Request::Import {
        path: path.to_owned(),
    })
    .unwrap();
    while lib.scan.is_some() {
        lib.step();
    }
    assert!(!lib.progress.failed);
}
fn edit() -> Changes {
    Changes {
        title: "Последняя атака".into(),
        game: "Тест".into(),
        favorite: true,
        protected: false,
        tags: vec!["Финал".into(), "финал".into()],
        albums: vec!["Лучшие".into(), "2026".into()],
    }
}
#[test]
fn temporarily_locked_file_retains_available_state() {
    use std::os::windows::fs::OpenOptionsExt;
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join("media");
    fs::create_dir(&folder).unwrap();
    let path = sample(&folder, "visible.mp4", 1);
    let mut lib = Library::open(home.path(), MediaGate::default()).unwrap();
    scan(&mut lib, &folder);
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    scan(&mut lib, &folder);
    assert_eq!(lib.progress.skipped, 1);
    drop(lock);
    assert_eq!(
        lib.catalog.query(Query::default()).unwrap()["items"][0]["available"],
        true
    );
}
#[test]
fn import_edit_find_restore_and_relocate_without_losing_metadata() {
    let home = tempfile::tempdir().unwrap();
    let old = home.path().join("Видео");
    let new = home.path().join("Новый диск");
    fs::create_dir(&old).unwrap();
    let a = sample(&old, "Игра.mp4", 1);
    sample(&old, "Skip.mp4.partial", 2);
    fs::write(old.join("invalid.mp4"), "broken").unwrap();
    let mut lib = Library::open(home.path(), MediaGate::default()).unwrap();
    scan(&mut lib, &old);
    assert_eq!(lib.progress.indexed, 1);
    assert_eq!(lib.progress.skipped, 1);
    let entry = lib.catalog.query(Query::default()).unwrap();
    let clip = &entry["items"][0];
    let id = clip["id"].as_i64().unwrap();
    let folder = clip["folder"].as_i64().unwrap();
    lib.catalog.edit(id, 1, &edit()).unwrap();
    assert!(lib.catalog.edit(id, 1, &edit()).is_err());
    let saved = lib
        .catalog
        .query(Query {
            text: "атаКА".into(),
            game: "Тест".into(),
            tag: "ФИНАЛ".into(),
            album: "лучшие".into(),
            favorites: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(saved["total"], 1);
    assert_eq!(saved["items"][0]["tags"], json!(["Финал"]));
    assert_eq!(saved["items"][0]["protected"], true);
    let stamp = chrono::DateTime::from_timestamp_millis(clip["changed"].as_i64().unwrap()).unwrap();
    let day = stamp
        .with_timezone(&chrono::Local)
        .format("%Y-%m-%d")
        .to_string();
    assert_eq!(
        lib.catalog
            .query(Query {
                day,
                ..Default::default()
            })
            .unwrap()["total"],
        1
    );
    assert!(lib
        .catalog
        .query(Query {
            day: "2026-02-31".into(),
            ..Default::default()
        })
        .is_err());
    lib.catalog.trash(id, 2, true).unwrap();
    assert!(lib.catalog.read(id).is_err());
    assert!(lib.catalog.prepare(id, 3).is_err());
    assert!(a.exists());
    lib.catalog.trash(id, 3, false).unwrap();
    drop(lib);
    let mut lib = Library::open(home.path(), MediaGate::default()).unwrap();
    assert_eq!(
        lib.catalog.query(Query::default()).unwrap()["items"][0]["title"],
        "Последняя атака"
    );
    fs::rename(&old, &new).unwrap();
    assert!(lib.catalog.read(id).is_err());
    assert!(lib.catalog.relocate(folder, home.path()).is_err());
    lib.request(Request::Relocate {
        folder,
        path: new.clone(),
    })
    .unwrap();
    while lib.scan.is_some() {
        lib.step();
    }
    assert!(lib.catalog.read(id).is_ok());
    let changed = lib.catalog.query(Query::default()).unwrap();
    assert_eq!(changed["items"][0]["favorite"], true);
    assert_eq!(changed["items"][0]["id"], id);
    sample(&new, "Игра.mp4", 42);
    assert!(lib.catalog.read(id).is_err());
    scan(&mut lib, &new);
    let all = lib.catalog.query(Query::default()).unwrap();
    assert_eq!(all["total"], 2);
    assert_eq!(
        all["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["available"] == true)
            .count(),
        1
    );
}

#[test]
fn removing_a_recording_survives_rescan_and_restart_without_erasing_the_file() -> Result<()> {
    let home = tempfile::tempdir()?;
    let folder = home.path().join("media");
    fs::create_dir(&folder)?;
    let original = sample(&folder, "Recording.mp4", 1);
    let contents = fs::read(&original)?;
    let mut lib = Library::open(home.path(), MediaGate::default())?;
    lib.saved(&original, Kind::Recording, Some("Game"), 8000)?;
    let active = lib.catalog.query(Query::default())?;
    let clip = &active["items"][0];
    assert_eq!(clip["protected"], true);
    let id = clip["id"].as_i64().unwrap();
    let revision = clip["revision"].as_i64().unwrap();
    let request = |revision, removed| {
        serde_json::from_value(json!({"op":"trash","id":id,"revision":revision,"removed":removed}))
            .unwrap()
    };
    lib.request(request(revision, true))?;
    assert!(lib.request(request(revision, false)).is_err());
    assert_eq!(lib.catalog.query(Query::default())?["total"], 0);
    drop(lib);

    let mut lib = Library::open(home.path(), MediaGate::default())?;
    scan(&mut lib, &folder);
    assert_eq!(lib.progress.indexed, 1);
    let hidden = lib.catalog.query(Query::default())?;
    assert_eq!(hidden["total"], 0);
    assert_eq!(hidden["folders"][0]["bytes"], clip["bytes"]);
    assert_eq!(hidden["folders"][0]["trash"], clip["bytes"]);
    let trash = lib.catalog.query(Query {
        trash: true,
        ..Default::default()
    })?;
    assert_eq!(trash["total"], 1);
    assert_eq!(trash["items"][0]["id"], id);
    let revision = trash["items"][0]["revision"].as_i64().unwrap();
    assert!(lib.request(Request::PrepareErase { id, revision }).is_err());
    lib.request(request(revision, false))?;
    let restored = lib.catalog.query(Query::default())?;
    for key in ["id", "origin", "game", "duration", "protected", "available"] {
        assert_eq!(restored["items"][0][key], clip[key], "{key}");
    }
    assert_eq!(restored["folders"][0]["trash"], 0);
    assert_eq!(fs::read(original)?, contents);
    Ok(())
}

#[test]
fn removing_or_restoring_another_clip_does_not_interrupt_playback() -> Result<()> {
    let home = tempfile::tempdir()?;
    let mut lib = Library::open(home.path(), MediaGate::default())?;
    let mut import = |name, n| {
        lib.catalog
            .ingest(files::single(&sample(home.path(), name, n))?, "import")
    };
    let playing = import("Playing.mp4", 1)?;
    let other = import("Other.mp4", 2)?;
    let reply = lib.request(Request::Play { id: playing })?;
    let token = reply["token"].as_str().unwrap();
    for (revision, removed) in [(1, true), (2, false)] {
        lib.request(Request::Trash {
            id: other,
            revision,
            removed,
        })?;
        assert!(lib.media.stream(token).is_some());
    }
    lib.request(Request::Trash {
        id: playing,
        revision: 1,
        removed: true,
    })?;
    assert!(lib.media.stream(token).is_none());
    assert!(lib.request(Request::Play { id: playing }).is_err());
    Ok(())
}

#[test]
fn replay_filter_and_size_sort_apply_before_pagination() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut db = Catalog::open(dir.path())?;
    let root = db.folder(dir.path())?;
    let tx = db.db.transaction()?;
    for n in 0..28 {
        let entry = files::Entry {
            root: dir.path().to_owned(),
            file: format!("Replay {n}.mp4"),
            signature: [7; 32],
            identity: vec![],
            bytes: 1000 - n / 2,
            changed: 1_740_000_000_000 + n,
            duration: 15_000,
            markers: 0,
        };
        let origin = match n {
            2 => "import",
            3 => "recording",
            _ => "replay",
        };
        store::put(&tx, root, 1, &entry, origin)?;
    }
    tx.commit()?;
    let all = db.query(serde_json::from_value(json!({}))?)?;
    assert_eq!(all["total"], 28);
    assert_eq!(all["items"][0]["file"], "Replay 27.mp4");
    let page = |offset| {
        db.query(serde_json::from_value(json!({
            "largest":true, "replays":true, "offset":offset
        }))?)
    };
    let first = page(0)?;
    assert_eq!(first["total"], 26);
    assert_eq!(first["items"][0]["file"], "Replay 1.mp4");
    assert_eq!(first["items"][1]["file"], "Replay 0.mp4");
    assert_eq!(first["items"][2]["file"], "Replay 5.mp4");
    let second = page(24)?;
    assert_eq!(second["items"].as_array().unwrap().len(), 2);
    assert_eq!(second["items"][0]["file"], "Replay 27.mp4");
    assert_eq!(second["items"][1]["file"], "Replay 26.mp4");
    Ok(())
}

#[test]
fn ten_thousand_rows_are_indexed_and_paged_without_reading_media() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Catalog::open(dir.path()).unwrap();
    let root = db.folder(dir.path()).unwrap();
    let start = std::time::Instant::now();
    for batch in 0..100 {
        let tx = db.db.transaction().unwrap();
        for n in batch * 100..(batch + 1) * 100 {
            let entry = files::Entry {
                root: dir.path().to_owned(),
                file: format!("Replay {n:05}.mp4"),
                signature: [7; 32],
                identity: vec![],
                bytes: 12345,
                changed: 1_740_000_000_000 + n,
                duration: 15_000,
                markers: n % 5,
            };
            store::put(&tx, root, 1, &entry, "import").unwrap();
        }
        tx.commit().unwrap();
    }
    let written = start.elapsed();
    let first = db.query(Query::default()).unwrap();
    let last = db
        .query(Query {
            offset: 9999,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(first["total"], 10_000);
    assert_eq!(first["items"].as_array().unwrap().len(), 24);
    assert_eq!(first["items"][0]["file"], "Replay 09999.mp4");
    assert_eq!(last["offset"], 9984);
    assert_eq!(last["items"].as_array().unwrap().len(), 16);
    assert_eq!(last["items"][15]["file"], "Replay 00000.mp4");
    let filter = db
        .query(Query {
            text: "replay 06000".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(filter["total"], 1);
    assert_eq!(filter["items"][0]["file"], "Replay 06000.mp4");
    assert!(db
        .query(Query {
            offset: i64::MAX,
            ..Default::default()
        })
        .is_err());
    let bytes = serde_json::to_vec(&first).unwrap().len();
    assert!(bytes < 20 * 1024);
    eprintln!(
        "10000 records inserted in {written:?}, first/last/search in {:?}, {bytes} reply bytes",
        start.elapsed() - written
    );
}

#[test]
fn replay_budget_and_deletion_cannot_remove_imports_or_replaced_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Catalog::open(dir.path()).unwrap();
    let mut ids = Vec::new();
    for n in 0..5 {
        let path = sample(dir.path(), &format!("Part {n}.mp4"), n);
        let f = fs::OpenOptions::new().write(true).open(&path).unwrap();
        f.set_len(700_000).unwrap();
        drop(f);
        let e = files::single(&path).unwrap();
        ids.push(
            db.ingest(
                e,
                match n {
                    0 => "import",
                    1 => "recording",
                    _ => "replay",
                },
            )
            .unwrap(),
        );
    }
    db.edit(ids[2], 1, &edit()).unwrap();
    let folder = db.query(Query::default()).unwrap()["folders"][0]["id"]
        .as_i64()
        .unwrap();
    assert!(db.set_budget(folder, -1).is_err());
    assert_eq!(db.set_budget(folder, 1).unwrap(), 2);
    let list = db
        .query(Query {
            trash: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(list["total"], 2);
    for id in ids.iter().take(3) {
        assert!(db.prepare(*id, 2).is_err());
    }
    let (a, _) = db.prepare(ids[3], 2).unwrap();
    assert!(a.confirm(&mut db, "bad ticket").is_err());
    let path = dir.path().join("Part 3.mp4");
    assert!(path.exists());
    fs::write(&path, "a user replacement").unwrap();
    let (changed, proof) = db.prepare(ids[3], 2).unwrap();
    assert!(changed
        .confirm(&mut db, proof["ticket"].as_str().unwrap())
        .is_err());
    assert_eq!(fs::read(path).unwrap(), b"a user replacement");
    let (ok, t) = db.prepare(ids[4], 2).unwrap();
    ok.confirm(&mut db, t["ticket"].as_str().unwrap()).unwrap();
    assert!(!dir.path().join("Part 4.mp4").exists());
    for i in 0..3 {
        assert!(dir.path().join(format!("Part {i}.mp4")).exists());
    }
}
#[test]
fn cancellation_and_folder_errors_never_mark_incomplete_scans_as_missing() {
    let home = tempfile::tempdir().unwrap();
    let mut lib = Library::open(home.path(), MediaGate::default()).unwrap();
    let path = sample(home.path(), "Keep.mp4", 9);
    scan(&mut lib, home.path());
    fs::rename(&path, path.with_extension("tmp")).unwrap();
    lib.request(Request::Import {
        path: home.path().to_owned(),
    })
    .unwrap();
    lib.request(Request::Cancel).unwrap();
    assert!(lib.progress.stopped);
    assert_eq!(
        lib.catalog.query(Query::default()).unwrap()["items"][0]["available"],
        true
    );
    scan(&mut lib, home.path());
    assert_eq!(
        lib.catalog.query(Query::default()).unwrap()["items"][0]["available"],
        false
    );
    fs::rename(path.with_extension("tmp"), path).unwrap();
    scan(&mut lib, home.path());
    assert_eq!(
        lib.catalog.query(Query::default()).unwrap()["items"][0]["available"],
        true
    );
    assert!(!files::accepted("../escape.mp4"));
    assert!(!files::accepted("file.mp4:stream.mp4"));
    assert!(files::directory(Path::new(r"\\server\share\clips")).is_err());
}

#[test]
fn silent_clip_yields_one_small_frame_and_a_revocable_url() -> Result<()> {
    use crate::{
        mf::MediaRuntime,
        mux::Movie,
        session::{reference, Pipeline},
        video::{Acceleration, Video},
    };
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::{sync::mpsc, time::Duration};
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("Клип 01.mp4");
    {
        let _mf = MediaRuntime::start()?;
        let settings = Video {
            width: 640,
            height: 360,
            kbps: 2000,
            fps: 30,
            encoder: Acceleration::Software,
        };
        reference(
            Pipeline::create(settings, None)?,
            2,
            1,
            Movie::create(&path)?,
        )?;
    }
    let dir = temp.path().to_owned();
    let media = MediaGate::default();
    let gate = media.clone();
    let (writer, rx) = mpsc::sync_channel(4);
    let (tx, reader) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        serve(&dir, gate, rx, move |seq, reply| {
            let _ = tx.send((seq, reply));
        })
    });
    let run = |seq, body| -> Result<Value> {
        writer
            .send(Job::Request(seq, body))
            .map_err(|_| anyhow::anyhow!("No library"))?;
        let (actual, r) = reader.recv_timeout(Duration::from_secs(12))?;
        assert_eq!(seq, actual);
        r.map_err(anyhow::Error::msg)
    };
    let id = run(1, json!({"op":"import","path":path}))?["id"]
        .as_i64()
        .unwrap();
    let token = run(2, json!({"op":"play","id":id}))?["token"]
        .as_str()
        .unwrap()
        .to_string();
    let index = run(20, json!({"op":"list","query":{}}))?;
    assert_eq!(index["items"][0]["duration"], 2000);
    let preview = run(3, json!({"op":"thumbnail","id":id}))?;
    let input = media.stream(&token).expect("authorized playback stream");
    let mut tail = [0u8; 32];
    // SAFETY: the stack buffer covers the requested suffix.
    unsafe {
        use windows::Win32::System::Com::STREAM_SEEK_END;
        input.Seek(-32, STREAM_SEEK_END, None)?;
        assert_eq!(
            input.Read(tail.as_mut_ptr().cast(), 32, None),
            windows::Win32::Foundation::S_OK
        );
    }
    let b = STANDARD.decode(
        preview["image"]
            .as_str()
            .unwrap()
            .strip_prefix("data:image/jpeg;base64,")
            .unwrap(),
    )?;
    println!(
        "video duration {} ms, thumbnail {} bytes",
        preview["duration"],
        b.len()
    );
    assert_eq!(preview["duration"], 2000);
    assert_eq!(&b[..2], &[0xff, 0xd8]);
    assert_eq!(&b[b.len() - 2..], &[0xff, 0xd9]);
    assert!((512..256 * 144 * 3).contains(&b.len()));
    {
        use windows::Win32::{Graphics::Imaging::*, System::Com::*};
        let _runtime = MediaRuntime::start()?;
        // SAFETY: b outlives the read-only WIC stream. The generated wrapper
        // passes the destination length to CopyPixels. Check actual JPEG
        // positions against frame zero of the Lab reference pattern.
        let mut pixels = vec![0u8; 256 * 144 * 3];
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = wic.CreateStream()?;
            stream.InitializeFromMemory(&b)?;
            let decoder = wic.CreateDecoderFromStream(
                &stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnLoad,
            )?;
            let image =
                WICConvertBitmapSource(&GUID_WICPixelFormat24bppBGR, &decoder.GetFrame(0)?)?;
            image.CopyPixels(std::ptr::null(), 256 * 3, &mut pixels)?;
        }
        let at = |x: usize, y: usize| pixels[(y * 256 + x) * 3];
        let (top, pulse, bottom) = (at(96, 8), at(96, 27), at(96, 135));
        assert!(
            top < 30 && pulse > 220 && bottom > 135 && bottom < 210,
            "Expected upright Lab thumbnail, got rows {top}, {pulse}, {bottom}"
        );
    }
    // JPEG Start of Frame carries the big endian height and width.
    assert!(b
        .windows(9)
        .any(|p| p[..2] == [0xff, 0xc0] && p[5..9] == [0, 144, 1, 0]));
    run(4, json!({"op":"close","token":token}))?;
    assert!(media.stream(&token).is_none());
    writer.send(Job::Shutdown).unwrap();
    worker.join().unwrap();
    Ok(())
}
