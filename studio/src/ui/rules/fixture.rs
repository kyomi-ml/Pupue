//! Live Windows integration with an unprivileged source owned by the test.
//! Only the focus signal is injected, so this never changes desktop focus.
use super::*;
use crate::{ui::moments::Moments, video::Acceleration};
use std::{
    io::{BufRead, BufReader},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    thread,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

struct Fixture(Child);

impl Fixture {
    fn open(folder: &Path) -> Result<(Self, Target)> {
        let mut fixture = Self(
            Command::new(folder.join("fixture.exe"))
                .arg("--source")
                .current_dir(folder)
                .creation_flags(CREATE_NO_WINDOW.0)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?,
        );
        let mut line = String::new();
        BufReader::new(fixture.0.stdout.take().context("Missing fixture stdout")?)
            .read_line(&mut line)?;
        let target = Target::Window {
            handle: line.trim().parse()?,
            pid: fixture.0.id(),
        };
        target.check()?;
        Ok((fixture, target))
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        for _ in 0..100 {
            if let Ok(Some(_)) = self.0.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "Requires the Silune WGC test fixture and packaged worker"]
fn two_recordings_survive_process_restart_and_manual_stop() -> Result<()> {
    let dir = PathBuf::from(
        std::env::var_os("SILUNE_RULE_FIXTURE").context("SILUNE_RULE_FIXTURE required")?,
    );
    ensure!(
        dir.is_absolute() && dir.join("Silune.exe").is_file() && dir.join("fixture.exe").is_file()
    );
    let profile = tempfile::Builder::new()
        .prefix("test-rules-")
        .tempdir_in(&dir)?;
    let folder = profile.path().join("media");
    let prefs = profile.path().join("capture-v1.json");
    let mut m = Model::new(profile.path(), false)?;
    m.fixture_worker = Some(dir.join("Silune.exe"));
    m.prefs.directory = Some(folder.clone());
    m.prefs.clip_markers = true;
    let mut size = None;
    let mut watch = Watch::new(profile.path());
    let mut moments = Moments::default();
    let mut previous = None;
    for second in [false, true] {
        let (_source, target) = Fixture::open(&dir)?;
        let (_, instance, _) = selected(target)?;
        assert_ne!(previous.replace(instance), Some(instance));
        if !second {
            m.select_source(Source {
                label: "Color bars".into(),
                target,
            });
            m.prefs.video = Video {
                width: 640,
                height: 360,
                kbps: 3000,
                fps: 30,
                encoder: Acceleration::Software,
            };
            m.prefs.replay = Some(Options {
                seconds: 15,
                also_record: true,
                ..Default::default()
            });
            watch.save(
                &m,
                Choices {
                    name: "QA".into(),
                    delay: 1,
                    away: 2,
                    audio: false,
                    enabled: true,
                    ..Default::default()
                },
            )?;
            m.source = None;
            m.prefs.video = Video::default();
            m.prefs.replay = None;
            m.persist()?;
            watch = Watch::new(profile.path());
            watch.initialize();
        }
        let before = std::fs::read(&prefs)?;
        let until = Instant::now() + Duration::from_secs(40);
        let (mut seen, mut marked, mut leave) = (false, false, false);
        let mut first_mark = None;
        loop {
            while m.poll()? {}
            moments.tick(&mut m)?;
            watch.tick_with(&mut m, &mut size, false, |book| {
                if leave {
                    None
                } else {
                    matched_window(book, target)
                }
            })?;
            ensure!(!m.error, "Recording failed: {} {}", m.status, m.detail);
            if m.active() {
                seen = true;
                assert_eq!(m.source.as_ref().map(|s| s.target), Some(target));
                assert_eq!(m.game.as_deref(), Some("QA"));
                assert!(!m.mic && m.sound == Sound::Off);
                if m.started && !m.pending && first_mark.is_none() && m.stats.elapsed_ms >= 1300 {
                    moments.mark(&mut m, false)?;
                    first_mark = Some(m.stats.elapsed_ms);
                }
                if !m.pending
                    && !marked
                    && m.stats.markers == 1
                    && first_mark.is_some_and(|t| m.stats.elapsed_ms >= t + 200)
                {
                    moments.mark(&mut m, false)?;
                    marked = true;
                }
                if !leave && !m.pending && marked && m.saved_clips == 1 && m.stats.markers == 2 {
                    if second {
                        leave = true;
                    } else {
                        m.stop()?;
                        watch.manual_stop();
                    }
                }
            } else if seen && !watch.active() {
                break;
            }
            ensure!(
                Instant::now() < until,
                "Timeout, active={seen}, marked={marked}, clips={}, stats={:?}",
                m.saved_clips,
                m.stats
            );
            thread::sleep(Duration::from_millis(20));
        }
        assert!(marked && m.stats.frames >= 30 && m.stats.markers == 2);
        assert!(m.source.is_none() && m.game.is_none() && size.is_none());
        assert_eq!(m.prefs.video.width, Video::default().width);
        assert_eq!(std::fs::read(&prefs)?, before);
        assert_eq!(m.saved_clips, 1);
        println!(
            "{} frames, {} missed, {} markers, {} clip",
            m.stats.frames, m.stats.missed, m.stats.markers, m.saved_clips
        );
        if !second {
            let end = Instant::now() + Duration::from_millis(2100);
            while Instant::now() < end {
                watch.tick_with(&mut m, &mut size, false, |book| {
                    matched_window(book, target)
                })?;
                assert!(!m.busy() && !watch.active());
                thread::sleep(Duration::from_millis(40));
            }
        }
    }
    for prefix in ["Silune ", "Clip "] {
        let count = std::fs::read_dir(&folder)?
            .filter_map(Result::ok)
            .filter(|f| {
                let name = f.file_name();
                let name = name.to_string_lossy();
                name.starts_with(prefix) && name.ends_with(".mp4")
            })
            .count();
        assert_eq!(count, 2);
    }
    if std::env::var_os("SILUNE_KEEP_FIXTURE_OUTPUT").is_some() {
        println!("Saved test output {}", profile.keep().display());
    }
    Ok(())
}
