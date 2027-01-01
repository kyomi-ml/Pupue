use super::*;
use crate::{
    mf::MediaRuntime,
    mux::Movie,
    session,
    video::{Acceleration, Video},
};

fn ff(path: &Path, args: &[&str]) -> Result<String> {
    use std::os::windows::process::CommandExt;
    let ffmpeg = std::env::var_os("FFMPEG").context("FFMPEG not set")?;
    let result = std::process::Command::new(&ffmpeg)
        .creation_flags(0x08000000)
        .args(["-nostdin", "-v", "error", "-xerror", "-i"])
        .arg(path)
        .args(args)
        .arg("pipe:1")
        .output()?;
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(String::from_utf8(result.stdout)?)
}

fn reference(dir: &Path, count: usize) -> Result<PathBuf> {
    reference_size(dir, count, 640, 360)
}

fn reference_size(dir: &Path, count: usize, width: u32, height: u32) -> Result<PathBuf> {
    let _runtime = MediaRuntime::start()?;
    let path = dir.join("Проверка.mp4");
    let video = Video {
        width,
        height,
        kbps: 2000,
        fps: 30,
        encoder: Acceleration::Software,
    };
    session::reference(
        session::Pipeline::create(video, None)?,
        3,
        count,
        Movie::create(&path)?,
    )?;
    Ok(path)
}

#[test]
fn silent_mp4_stays_intact_and_incomplete_mkv_is_never_published() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let input = reference(dir.path(), 0)?;
    let dest = dir.path().join("Out.mkv");
    let stop = AtomicBool::new(true);
    let convert = || save(File::open(&input)?, &dest, Container::Mkv, None, &stop);
    assert!(convert().is_err() && !dest.exists());
    stop.store(false, Ordering::Release);
    let m4a = dir.path().join("No sound.m4a");
    assert!(save(File::open(&input)?, &m4a, Container::M4a, None, &stop).is_err());
    assert!(!m4a.exists());
    convert()?;
    let raw = std::fs::read(&dest)?;
    assert!(raw.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]));
    assert!(convert().is_err());
    assert_eq!(std::fs::read(&dest)?, raw);
    let broken = dir.path().join("Broken.mp4");
    std::fs::copy(&input, &broken)?;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&broken)?;
    file.set_len(file.metadata()?.len() - 64)?;
    let lost = dir.path().join("Invalid.mkv");
    assert!(save(file, &lost, Container::Mkv, None, &stop).is_err());
    assert!(!lost.exists());
    assert_eq!(dir.path().read_dir()?.count(), 3);
    Ok(())
}

#[test]
fn multitrack_copy_checks_revision_and_preserves_markers_and_encoded_samples() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let input = reference(dir.path(), 3)?;
    let marks = Metadata {
        schema: 1,
        start_ticks: 90_000_000,
        end_ticks: 120_000_000,
        markers_ms: vec![0, 437, 1728, 2999],
    };
    let sidecar = replay::sidecar(&input);
    std::fs::write(&sidecar, serde_json::to_vec(&marks)?)?;
    let mut db = Catalog::open(dir.path())?;
    let id = db.ingest(files::single(&input)?, "import")?;
    let revision = db
        .db
        .query_row("SELECT revision FROM clips WHERE id=?1", [id], |r| {
            r.get::<_, i64>(0)
        })?;
    assert!(source(&db, id, revision + 1).is_err());
    // Use the same command, resolver, temporary file and worker as the UI.
    // Windows may return the on-disk spelling even if the preference uses another case.
    std::fs::create_dir(dir.path().join("EXPORTS"))?;
    let target = dir.path().join("Exports");
    std::fs::write(
        dir.path().join("capture-v1.json"),
        serde_json::to_vec(&json!({"directory":target}))?,
    )?;
    let export = |format: &str| -> Result<PathBuf> {
        let mut worker = Worker::default();
        let (send, recv) = std::sync::mpsc::channel();
        let cmd = serde_json::from_value(
            json!({"op":"copy","id":id,"revision":revision,"format":format}),
        )?;
        worker.submit(&db, dir.path(), cmd, 92, move |seq, result| {
            let _ = send.send((seq, result));
        })?;
        let (seq, reply) = recv.recv_timeout(std::time::Duration::from_secs(30))?;
        assert_eq!(seq, 92);
        let reply = reply.map_err(anyhow::Error::msg)?;
        let file = PathBuf::from(reply["path"].as_str().context("Saved path")?);
        let expected = target.canonicalize()?;
        assert_eq!(file.canonicalize()?.parent(), Some(expected.as_path()));
        assert_eq!(file.extension().unwrap(), format);
        Ok(file)
    };
    let mkv = export("mkv")?;
    let mp4 = export("mp4")?;
    let m4a = export("m4a")?;
    assert!(m4a.metadata()?.len() < input.metadata()?.len());
    assert_eq!(std::fs::read(&mp4)?, std::fs::read(&input)?);
    assert_eq!(
        std::fs::read(replay::sidecar(&mp4))?,
        std::fs::read(&sidecar)?
    );
    let data = std::fs::read(&mkv)?;
    assert_eq!(data.windows(5).filter(|b| *b == b"A_AAC").count(), 4);
    for marker in 1..=4 {
        assert!(data
            .windows(8)
            .any(|b| b == format!("Marker {marker}").as_bytes()));
    }
    if std::env::var_os("FFMPEG").is_some() {
        let sound = ["-map", "0:a", "-c", "copy", "-f", "streamhash"];
        let original = ff(&input, &sound)?;
        assert_eq!(original.lines().count(), 4);
        assert_eq!(
            ff(&m4a, &["-map", "0", "-c", "copy", "-f", "streamhash"])?,
            original
        );
        ff(&m4a, &["-map", "0:a", "-f", "null"])?;
        println!("FFmpeg verified four bit-identical AAC tracks in M4A, no video");
        let hash = [
            "-map",
            "0:v",
            "-map",
            "0:a",
            "-c",
            "copy",
            "-f",
            "streamhash",
        ];
        let before = ff(&input, &hash)?;
        assert_eq!(before.lines().count(), 5);
        assert_eq!(ff(&mkv, &hash)?, before);
        ff(&mkv, &["-map", "0:v", "-map", "0:a", "-f", "null"])?;
        let chapters = ff(
            &mkv,
            &[
                "-map_metadata",
                "0",
                "-map_chapters",
                "0",
                "-f",
                "ffmetadata",
            ],
        )?;
        assert_eq!(chapters.matches("[CHAPTER]").count(), 4, "{chapters}");
        for ms in &marks.markers_ms {
            assert!(
                chapters.contains(&format!("START={}\n", ms * 1_000_000)),
                "{chapters}"
            );
        }
        println!("FFmpeg verified all five encoded streams, decode and four chapters");
    }
    Ok(())
}

#[test]
fn compact_quality_copy_decodes_and_roundtrips_audio() -> Result<()> {
    use crate::library::editor::compact::{export, Mode, Settings};
    let tmp = tempfile::tempdir()?;
    let input = reference(tmp.path(), 1)?;
    let result = export(
        File::open(&input)?,
        tmp.path(),
        Settings {
            mode: Mode::Quality,
            mb: 1,
        },
        |_, _, _| Ok(()),
    )?;
    assert!(result.bytes <= 1_000_000);
    let path = tmp.path().join("Quality.mp4");
    drop(result.file.persist_noclobber(&path)?);
    let sound = tmp.path().join("Audio.m4a");
    save(
        File::open(&path)?,
        &sound,
        Container::M4a,
        None,
        &AtomicBool::new(false),
    )?;
    if std::env::var_os("FFMPEG").is_some() {
        ff(&path, &["-map", "0:v", "-map", "0:a", "-f", "null"])?;
        let hash = ["-map", "0:a", "-c", "copy", "-f", "streamhash"];
        assert_eq!(ff(&path, &hash)?, ff(&sound, &hash)?);
        println!(
            "FFmpeg decoded quality MP4 and verified AAC roundtrip, {} bytes",
            result.bytes
        );
    }
    Ok(())
}

#[test]
fn compact_copy_checks_full_file_size_streams_and_cancellation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let input = reference_size(dir.path(), 3, 1280, 720)?;
    let mut db = Catalog::open(dir.path())?;
    let id = db.ingest(files::single(&input)?, "replay")?;
    let revision: i64 = db
        .db
        .query_row("SELECT revision FROM clips WHERE id=?1", [id], |r| r.get(0))?;
    let output = dir.path().join("Exports");
    std::fs::write(
        dir.path().join("capture-v1.json"),
        serde_json::to_vec(&json!({"directory":output}))?,
    )?;
    let command = || -> Result<Command> {
        Ok(serde_json::from_value(
            json!({"op":"compact","id":id,"revision":revision,
            "settings":{"mb":1,"mode":"fast"},"clipboard":false}),
        )?)
    };
    let job = share::Job::prepare(&db, dir.path(), 0, command()?)?;
    let stop = AtomicBool::new(false);
    assert!(job
        .run(&stop, |_| stop.store(true, Ordering::Release))
        .is_err());
    assert_eq!(output.read_dir()?.count(), 0);
    let mut worker = Worker::default();
    let (send, recv) = std::sync::mpsc::channel();
    worker.submit(&db, dir.path(), command()?, 28, move |seq, outcome| {
        let _ = send.send((seq, outcome));
    })?;
    let mut running = false;
    let result = loop {
        let (seq, reply) = recv.recv_timeout(std::time::Duration::from_secs(60))?;
        let data = reply.map_err(anyhow::Error::msg)?;
        if seq == 28 {
            break data;
        }
        assert_eq!(seq, 0);
        assert_eq!(data["compact"]["running"], true);
        running = true;
    };
    assert!(running && result["error"].is_null(), "{result}");
    let movie = PathBuf::from(result["path"].as_str().context("Expected export path")?);
    let bytes = movie.metadata()?.len();
    assert_eq!(result["bytes"], bytes);
    assert!((1..=1_000_000).contains(&bytes));
    assert_eq!(output.read_dir()?.count(), 1);
    assert_eq!(result["video"]["fps"], 24);
    let info = fragments::Layout::read(&mut File::open(&movie)?)?;
    assert_eq!((info.video.width, info.video.height), (960, 540));
    assert_eq!(info.audio.len(), 1);
    assert!(info.video.encoder.h264());
    assert!(info.ms.abs_diff(3000) <= 100, "{}", info.ms);
    if std::env::var_os("FFMPEG").is_some() {
        ff(&movie, &["-map", "0:v", "-map", "0:a", "-f", "null"])?;
        println!("FFmpeg decoded compact MP4 with sound, {bytes}/1000000 bytes");
    }
    Ok(())
}

// Single 128×128 gray key frames encoded offline with libx265 (no SEI,
// no B frames) and libaom-av1. No GPU or installed encoder is needed.
const HEVC: &[u8] = &[
    0, 0, 0, 1, 64, 1, 12, 1, 255, 255, 1, 96, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 30, 186, 2,
    64, 0, 0, 0, 1, 66, 1, 1, 1, 96, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 30, 160, 16, 32, 32, 89,
    110, 146, 147, 11, 192, 90, 2, 0, 0, 3, 0, 2, 0, 0, 3, 0, 60, 16, 0, 0, 0, 1, 68, 1, 192, 115,
    193, 137, 0, 0, 1, 40, 1, 172, 33, 35, 141, 192, 14, 114, 14, 123, 72, 21, 29, 227, 32, 20,
    191, 25, 128, 24, 120, 82,
];
const AV1: &[u8] = &[
    18, 0, 10, 10, 0, 0, 0, 3, 55, 255, 230, 215, 200, 2, 50, 15, 16, 0, 132, 0, 0, 0, 128, 0, 32,
    8, 250, 231, 26, 85, 248,
];

fn movie(path: &Path, encoder: Acceleration, sample: &[u8]) -> Result<()> {
    use crate::{
        mux::Mux,
        video::{ticks, Packet},
    };
    let video = Video {
        width: 128,
        height: 128,
        fps: 30,
        encoder,
        ..Video::default()
    };
    let mut mux = Mux::new(Movie::create(path)?, video, vec![], None)?;
    for i in 0..3 {
        mux.video(Packet {
            time: ticks(i, 30),
            duration: ticks(i + 1, 30) - ticks(i, 30),
            clean: true,
            data: sample.to_vec(),
        })?;
    }
    assert_eq!(mux.finish()?.frames(), 3);
    Ok(())
}

#[test]
fn hevc_and_av1_reject_wrong_configuration_before_copy_or_recovery() -> Result<()> {
    use std::io::Cursor;
    for (encoder, sample, tag, bad) in [
        (
            Acceleration::Hevc,
            HEVC,
            b"hvcC",
            &[0usize, 12, 21, 22, 23, 25, 26, 27, 28, 29][..],
        ),
        (Acceleration::Av1, AV1, b"av1C", &[0, 1, 2, 3, 4, 5, 6][..]),
    ] {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("test.mp4");
        movie(&path, encoder, sample)?;
        let bytes = std::fs::read(path)?;
        let pos = bytes.windows(4).position(|w| w == tag).unwrap();
        let entry = pos - 78 - 8;
        let mdia = bytes.windows(4).position(|w| w == b"mdia").unwrap();
        let mut valid = Cursor::new(&bytes);
        fragments::Layout::read(&mut valid)?;
        fragments::Layout::interrupted(&mut valid)?;
        for index in [mdia - 4, entry, pos - 1, pos]
            .into_iter()
            .chain(bad.iter().map(|n| pos + 4 + n))
        {
            let mut corrupted = bytes.clone();
            corrupted[index] ^= 0xff;
            let mut cursor = Cursor::new(corrupted);
            assert!(
                fragments::Layout::read(&mut cursor).is_err(),
                "{encoder:?} index {index}"
            );
            assert!(
                fragments::Layout::interrupted(&mut cursor).is_err(),
                "{encoder:?} index {index}"
            );
        }
    }
    Ok(())
}

fn check_colour(mkv: &[u8], hdr: bool) {
    // Matroska Colour, then matrix, bit depth, range, transfer and primaries.
    let mut colour = vec![0x55, 0xb0, 0x94];
    let fields = if hdr {
        [9, 10, 1, 16, 9]
    } else {
        [1, 8, 1, 1, 1]
    };
    for (id, value) in [0xb1, 0xb2, 0xb9, 0xba, 0xbb].into_iter().zip(fields) {
        colour.extend_from_slice(&[0x55, id, 0x81, value]);
    }
    assert!(mkv.windows(colour.len()).any(|b| b == colour));
}

fn check_recovery_and_mkv(
    path: &Path,
    encoder: Acceleration,
    count: usize,
    audio: usize,
) -> Result<()> {
    use crate::{library::recover::Recovery, mp4::Format};
    use fragments::{Fragments, Layout};
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir()?;
    let mut input = File::open(path)?;
    ensure!(
        input.metadata()?.len() <= 8 * 1024 * 1024,
        "Oversized test fixture"
    );
    let layout = Layout::read(&mut input)?;
    assert_eq!(layout.video.encoder, encoder);
    assert_eq!(layout.audio.len(), audio);
    let id: &[u8] = if encoder == Acceleration::Av1 {
        b"V_AV1"
    } else {
        b"V_MPEGH/ISO/HEVC"
    };
    let mut segments = Fragments::new(&layout, input.metadata()?.len());
    let mut samples = Vec::new();
    let mut frames = 0;
    while segments.read(&mut input, &mut samples)? {
        frames += samples.iter().filter(|s| s.track == 1).count();
    }
    assert_eq!(frames, count);
    let private = layout.decoder.mp4().2;
    let format = Format {
        video: layout.video,
        decoder: layout.decoder,
        audio: layout.audio,
    };
    let mut data = format.init()?;
    assert_eq!(layout.offset, data.len() as u64);
    // Reset both duration fields and interrupt the index while retaining
    // all complete fragments. A full rebuild should match byte for byte.
    let original = std::fs::read(path)?;
    data.extend_from_slice(&original[layout.offset as usize..segments.position() as usize + 4]);
    let target = temp.path().join("Silune 2026-02-01 12-00-00-000.mp4");
    let partial = target.with_extension("mp4.partial");
    std::fs::write(&partial, &data)?;
    let mut job = Recovery::start(target).context("Recovery worker")?;
    let until = Instant::now() + Duration::from_secs(10);
    let (fixed, ms) = loop {
        if let Some(result) = job.poll() {
            break result?;
        }
        ensure!(Instant::now() < until, "Recovery timed out");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(ms, layout.ms);
    assert!(std::fs::read(partial)? == data);
    assert!(std::fs::read(&fixed)? == original);
    let mkv = temp.path().join("output.mkv");
    save(
        File::open(fixed)?,
        &mkv,
        Container::Mkv,
        None,
        &AtomicBool::new(false),
    )?;
    let raw = std::fs::read(&mkv)?;
    check_colour(&raw, encoder.hdr());
    assert!(raw.windows(id.len()).any(|b| b == id));
    assert!(raw.windows(private.len()).any(|b| b == private));
    if std::env::var_os("FFMPEG").is_some() {
        let hash = [
            "-map",
            "0:v",
            "-map",
            "0:a?",
            "-c",
            "copy",
            "-f",
            "streamhash",
        ];
        let hashes = ff(path, &hash)?;
        assert_eq!(hashes.lines().count(), audio + 1);
        assert_eq!(ff(&mkv, &hash)?, hashes);
        let frame_hash = ["-map", "0:v", "-fps_mode", "passthrough", "-f", "framemd5"];
        let expected = ff(path, &frame_hash)?;
        assert_eq!(
            expected.lines().filter(|s| !s.starts_with('#')).count(),
            count
        );
        assert_eq!(ff(&mkv, &frame_hash)?, expected);
        ff(&mkv, &["-map", "0:v", "-map", "0:a?", "-f", "null"])?;
        println!(
            "FFmpeg verified {} frames, {audio} audio tracks and recovery for {encoder:?} ({})",
            count,
            String::from_utf8_lossy(id)
        );
    }
    Ok(())
}

#[test]
fn hevc_and_av1_preserve_configuration_frames_and_recover_missing_index() -> Result<()> {
    for (encoder, sample) in [(Acceleration::Hevc, HEVC), (Acceleration::Av1, AV1)] {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("input.mp4");
        movie(&path, encoder, sample)?;
        check_recovery_and_mkv(&path, encoder, 3, 0)?;
    }
    // Optional 3-second synthetic hardware fixture from the encoder probe.
    for (fixture, encoder) in [
        ("SILUNE_TEST_HEVC", Acceleration::Hevc),
        ("SILUNE_TEST_HEVC_HDR", Acceleration::HevcHdr),
    ] {
        if let Some(path) = std::env::var_os(fixture) {
            check_recovery_and_mkv(Path::new(&path), encoder, 90, 3)?;
        }
    }
    Ok(())
}

#[test]
fn main10_requires_matching_depth_and_pq_before_recovery_and_remux() -> Result<()> {
    use fragments::Layout;
    use std::io::Cursor;
    // Synthetic VPS, Main 10 profile prefix, PPS and IDR placeholder.
    // This tests the container headers only. Hardware decoding is separate.
    let packet = [
        0, 0, 1, 64, 1, 12, 0, 0, 1, 66, 1, 1, 2, 32, 0, 0, 3, 0, 144, 0, 0, 3, 0, 0, 3, 0, 120, 0,
        0, 1, 68, 1, 192, 0, 0, 1, 38, 1, 128,
    ];
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("hdr.mp4");
    movie(&path, Acceleration::HevcHdr, &packet)?;
    let bytes = std::fs::read(&path)?;
    let layout = Layout::interrupted(&mut Cursor::new(&bytes))?;
    assert_eq!(layout.video.encoder, Acceleration::HevcHdr);
    let config = layout.decoder.mp4().2;
    assert_eq!(&config[17..19], &[0xfa, 0xfa]);
    let mkv = dir.path().join("hdr.mkv");
    save(
        File::open(&path)?,
        &mkv,
        Container::Mkv,
        None,
        &AtomicBool::new(false),
    )?;
    let encoded = std::fs::read(mkv)?;
    check_colour(&encoded, true);
    assert!(encoded.windows(config.len()).any(|b| b == config));
    let cfg = bytes.windows(4).position(|w| w == b"hvcC").unwrap() + 4;
    let col = bytes.windows(4).position(|w| w == b"colr").unwrap();
    // Wrong Main profile, mismatched luma/chroma precision, missing colr,
    // inconsistent primaries, transfer, matrix or range.
    for (i, bad) in [
        (cfg + 1, 1),
        (cfg + 17, 0xf8),
        (cfg + 18, 0xf8),
        (col, 0),
        (col + 9, 1),
        (col + 11, 1),
        (col + 13, 1),
        (col + 14, 128),
    ] {
        let mut damaged = bytes.clone();
        damaged[i] = bad;
        let mut input = Cursor::new(damaged);
        assert!(Layout::interrupted(&mut input).is_err());
        assert!(Layout::read(&mut input).is_err());
    }
    Ok(())
}
