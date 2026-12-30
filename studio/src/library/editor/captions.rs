//! Offline subtitles read only the chosen segment and track. Commit one undoable
//! project edit after checking both the source fingerprint and the draft revision.
use super::{
    decode::{self, Input, Sound},
    project::{Caption, Part, MAX_CAPTIONS, MS},
    Catalog, Change, Document, Editor,
};
use crate::{
    mf::MediaRuntime,
    speech::{self, Line, MAX_CLIP_MS},
};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc,
    },
    thread::JoinHandle,
};

type SpeechResult = Result<Option<Vec<Line>>>;

pub(super) struct Transcription {
    token: u64,
    owner: i64,
    revision: i64,
    index: usize,
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU32>,
    work: Option<JoinHandle<SpeechResult>>,
}

pub(super) fn check(part: &Part, track: usize) -> Result<()> {
    ensure!(
        part.settings.freeze == 0 && track < usize::from(part.source.tracks),
        "Select an audio track"
    );
    ensure!(
        (1..=MAX_CLIP_MS).contains(&part.settings.end.saturating_sub(part.settings.start)),
        "Trim this segment to 3 minutes"
    );
    Ok(())
}

fn pcm(
    input: Input,
    part: &Part,
    track: usize,
    cancel: &AtomicBool,
    progress: &AtomicU32,
) -> Result<Vec<u8>> {
    check(part, track)?;
    let _runtime = MediaRuntime::start()?;
    let start = part.settings.start;
    let length = part.settings.end - start;
    let mut sound = Sound::open(&input, start * MS, track, 100)?;
    let mut bytes = Vec::with_capacity(length as usize * 32);
    // Each 16 kHz sample averages both channels over three 48 kHz samples.
    // Decode at source speed. Apply project speed only to phrase timestamps.
    for ms in 0..length {
        ensure!(!cancel.load(Ordering::Acquire), "Canceled");
        for i in 0..16 {
            let first = ((start + ms) * 48 + i * 3) as i64;
            let mut pair = [0.; 2];
            for j in 0..3 {
                sound.add(first + j, 0., 1., &mut pair)?;
            }
            let mono = ((pair[0] + pair[1]) * (32768. / 6.)) as i16;
            bytes.extend_from_slice(&mono.to_le_bytes());
        }
        progress.store(((ms + 1) * 500 / length) as u32, Ordering::Relaxed);
    }
    Ok(bytes)
}

impl Transcription {
    pub(super) fn start(db: &Catalog, doc: &Document, index: usize, track: usize) -> Result<Self> {
        let part = doc
            .project
            .parts
            .get(index)
            .context("Segment missing")?
            .clone();
        check(&part, track)?;
        ensure!(
            doc.project.captions.len() < MAX_CAPTIONS,
            "Subtitle limit reached"
        );
        ensure!(
            decode::signature(db, part.source.id)? == part.source.signature,
            "Source changed"
        );
        let input = Input::file(db.read(part.source.id)?)?;
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU32::new(0));
        let stop = cancel.clone();
        let done = progress.clone();
        let work = std::thread::Builder::new()
            .name("silune-transcribe".into())
            .spawn(move || {
                let bytes = pcm(input, &part, track, &stop, &done)?;
                speech::transcribe(bytes, &stop)
            })?;
        Ok(Self {
            token: rand::random(),
            owner: doc.anchor,
            revision: doc.revision,
            index,
            cancel,
            progress,
            work: Some(work),
        })
    }

    pub(super) fn status(&self) -> Value {
        json!({"auto":true,"token":self.token,"owner":self.owner,"revision":self.revision,
            "state":if self.cancel.load(Ordering::Acquire) {"canceling"} else {"running"},
            "progress":self.progress.load(Ordering::Relaxed)})
    }
    pub(super) fn stop(&self) {
        self.cancel.store(true, Ordering::Release);
    }
    pub(super) fn cancel(&self, token: u64) -> Result<()> {
        ensure!(self.token == token, "Expired transcription");
        self.stop();
        Ok(())
    }
}
impl Drop for Transcription {
    fn drop(&mut self) {
        self.stop();
        if let Some(worker) = self.work.take() {
            let _ = worker.join();
        }
    }
}

fn additions(
    part: &Part,
    offset_ticks: u64,
    existing: &[Caption],
    mut lines: Vec<Line>,
) -> Result<Vec<Caption>> {
    let limit = part.settings.end - part.settings.start;
    let rate = u64::from(part.settings.speed);
    lines.sort_by_key(|l| l.start);
    let mut last = offset_ticks / MS;
    let mut added = Vec::new();
    for line in lines {
        // Adjacent phrases can overlap by one millisecond after rounding.
        let at = |ms: u64| offset_ticks + ms.min(limit) * MS * 100 / rate;
        let start = last.max(at(line.start) / MS);
        let end = at(line.end).div_ceil(MS);
        if end <= start || line.end <= line.start {
            continue;
        }
        let text = line.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let chars = text.chars().filter(|c| !c.is_control()).collect::<Vec<_>>();
        let count = chars.len().div_ceil(80) as u64;
        for (i, chunk) in chars.chunks(80).enumerate() {
            let a = start + (end - start) * i as u64 / count;
            let b = start + (end - start) * (i as u64 + 1) / count;
            let text = chunk.iter().collect::<String>().trim().to_owned();
            if a >= b || text.is_empty() || existing.iter().any(|c| c.start < b && c.end > a) {
                continue;
            }
            ensure!(
                added.len() + existing.len() < MAX_CAPTIONS,
                "Subtitle limit reached"
            );
            added.push(Caption {
                start: a,
                end: b,
                text,
            });
            last = b;
        }
    }
    Ok(added)
}

impl Editor {
    fn apply_lines(
        &mut self,
        db: &Catalog,
        task: &Transcription,
        lines: Vec<Line>,
    ) -> Result<&'static str> {
        let Some(doc) = self
            .doc
            .as_mut()
            .filter(|d| d.anchor == task.owner && d.revision == task.revision)
        else {
            return Ok("edit.autoChanged");
        };
        let part = doc
            .project
            .parts
            .get(task.index)
            .context("Missing segment")?;
        if decode::signature(db, part.source.id)? != part.source.signature {
            return Ok("edit.autoChanged");
        }
        if lines.is_empty() {
            return Ok("edit.autoEmpty");
        }
        let offset = doc.layout.start_ticks[task.index];
        let Ok(added) = additions(part, offset, &doc.project.captions, lines) else {
            return Ok("edit.autoLimit");
        };
        if added.is_empty() {
            return Ok("edit.autoOverlap");
        }
        doc.change(db, Change::Recognized(added))?;
        Ok("edit.autoDone")
    }

    pub(super) fn finish_transcription(&mut self, db: &Catalog) -> Option<Value> {
        if !self.transcription.as_ref()?.work.as_ref()?.is_finished() {
            return None;
        }
        let mut task = self.transcription.take()?;
        let result = task.work.take()?.join();
        let outcome = if task.cancel.load(Ordering::Acquire) {
            "edit.autoCanceled"
        } else {
            match result {
                Ok(Ok(Some(lines))) => self
                    .apply_lines(db, &task, lines)
                    .unwrap_or("edit.autoFailed"),
                Ok(Ok(None)) => "edit.autoMissing",
                _ => "edit.autoFailed",
            }
        };
        let mut status = task.status();
        status["state"] = json!("transcribed");
        status["notice"] = json!(outcome);
        Some(status)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{project::Source, tests::fixture, Command};
    use super::*;
    use std::time::{Duration, Instant};

    fn line(start: u64, end: u64, text: &str) -> Line {
        Line {
            start,
            end,
            text: text.into(),
        }
    }

    #[test]
    fn timeline_offsets_speed_and_limits() -> Result<()> {
        let mut part = Part::new(Source {
            id: 1,
            title: "Synthetic".into(),
            duration: 300_000,
            tracks: 1,
            labels: vec!["Mix".into()],
            signature: [0; 32],
        });
        assert!(check(&part, 0).is_err());
        part.settings.start = 120_000;
        part.settings.speed = 200;
        check(&part, 0)?;
        assert!(check(&part, 1).is_err());
        part.settings.freeze = 100;
        assert!(check(&part, 0).is_err());
        part.settings.freeze = 0;
        let kept = Caption {
            start: 1500,
            end: 1750,
            text: "Manual".into(),
        };
        let generated = additions(
            &part,
            1000 * MS,
            std::slice::from_ref(&kept),
            vec![
                line(1000, 1700, "Skip overlap"),
                line(0, 1000, "  A\n B "),
                line(1500, 2000, &"界".repeat(90)),
                line(179_000, u64::MAX, "Tail"),
            ],
        )?;
        assert_eq!(generated.len(), 4);
        assert_eq!(
            generated[0],
            Caption {
                start: 1000,
                end: 1500,
                text: "A B".into()
            }
        );
        assert_eq!(generated[1].start, kept.end);
        assert_eq!(generated[1].text.chars().count(), 80);
        assert_eq!(generated[2].end, 2000);
        assert_eq!(generated[3].end, 91_000);
        let tail = additions(&part, MS / 2, &[], vec![line(0, 1001, "Tail")])?;
        assert_eq!(tail[0].end, 501);
        assert!(additions(
            &part,
            0,
            &vec![kept; MAX_CAPTIONS],
            vec![line(0, 100, "Full")]
        )
        .is_err());
        Ok(())
    }

    #[test]
    #[ignore = "Media Foundation synthetic MP4 with independent AAC tracks, no capture or playback"]
    fn decoded_audio_undo_and_stale_results() -> Result<()> {
        let _runtime = MediaRuntime::start()?;
        let dir = tempfile::tempdir()?;
        let (db, source) = fixture(dir.path())?;
        let mut doc = Document::open(&db, source.id)?;
        let keep = Caption {
            start: 0,
            end: 500,
            text: "Manual".into(),
        };
        doc.change(
            &db,
            Change::Subtitle {
                index: None,
                caption: keep.clone(),
            },
        )?;
        let part = &doc.project.parts[0];
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU32::new(0));
        let decode_track = |track| {
            pcm(
                Input::file(db.read(source.id)?)?,
                part,
                track,
                &cancel,
                &progress,
            )
        };
        let first = decode_track(1)?;
        let second = decode_track(2)?;
        assert_eq!(first.len(), part.settings.end as usize * 32);
        assert_ne!(first, second);
        assert!(first.iter().any(|b| *b != 0));
        assert_eq!(progress.load(Ordering::Acquire), 500);
        cancel.store(true, Ordering::Release);
        assert!(decode_track(0).is_err());
        cancel.store(false, Ordering::Release);
        let task = Transcription {
            owner: doc.anchor,
            revision: doc.revision,
            index: 0,
            token: 1,
            cancel,
            progress,
            work: None,
        };
        let mut editor = Editor {
            doc: Some(doc),
            ..Default::default()
        };
        let lines = || {
            vec![
                line(0, 300, "Overlap"),
                line(550, 900, "One"),
                line(1100, 1500, "Two"),
            ]
        };
        assert_eq!(editor.apply_lines(&db, &task, lines())?, "edit.autoDone");
        assert_eq!(editor.apply_lines(&db, &task, lines())?, "edit.autoChanged");
        assert_eq!(Document::open(&db, source.id)?.project.captions.len(), 3);
        let current = editor.doc.as_mut().unwrap();
        assert_eq!(current.project.captions[0], keep);
        current.change(&db, Change::Undo)?;
        assert_eq!(Document::open(&db, source.id)?.project.captions, [keep]);
        Ok(())
    }

    fn wait(editor: &mut Editor, db: &mut Catalog) -> Result<Value> {
        let start = Instant::now();
        loop {
            if let Some(result) = editor.finish(db) {
                return Ok(result);
            }
            ensure!(start.elapsed() < Duration::from_secs(30), "Timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    #[ignore = "Packaged speech companion with a generated file. No microphone or speakers."]
    fn synthetic_clip_cancel_retry_and_local_engine() -> Result<()> {
        let _runtime = MediaRuntime::start()?;
        let dir = tempfile::tempdir()?;
        let (mut db, source) = fixture(dir.path())?;
        let id = source.id;
        let mut editor = Editor::default();
        editor.request(&mut db, dir.path(), Command::Open { id })?;
        let start = || Command::Transcribe {
            id,
            revision: 0,
            index: 0,
            track: 1,
        };
        let state = editor.request(&mut db, dir.path(), start())?;
        let token = state["render"]["token"].as_u64().unwrap();
        assert!(editor.request(&mut db, dir.path(), start()).is_err());
        assert!(editor
            .request(
                &mut db,
                dir.path(),
                Command::CancelTranscription { token: token ^ 1 }
            )
            .is_err());
        editor.request(&mut db, dir.path(), Command::CancelTranscription { token })?;
        assert_eq!(wait(&mut editor, &mut db)?["notice"], "edit.autoCanceled");
        editor.request(&mut db, dir.path(), start())?;
        let result = wait(&mut editor, &mut db)?;
        println!("Generated clip local speech result: {}", result["notice"]);
        assert!(matches!(
            result["notice"].as_str(),
            Some("edit.autoMissing" | "edit.autoEmpty")
        ));
        assert_eq!(editor.doc.unwrap().revision, 0);
        Ok(())
    }
}
