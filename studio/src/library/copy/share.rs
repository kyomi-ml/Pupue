use super::{
    clipboard::{self, Clipboard},
    files, running, Catalog, Command,
};
use crate::library::editor::compact::{self, Settings};
use anyhow::{ensure, Context, Result};
use rusqlite::OptionalExtension;
use serde_json::{json, Value};
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

pub(in crate::library) fn settings(db: &Catalog) -> Result<Settings> {
    let saved: Option<String> = db
        .db
        .query_row("SELECT settings FROM compact_v1 WHERE id=1", [], |r| {
            r.get(0)
        })
        .optional()?;
    let value: Settings = saved
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default();
    value.bytes()?;
    Ok(value)
}

fn latest(db: &Catalog) -> Result<(i64, i64)> {
    db.db
        .query_row(
            "SELECT id,revision FROM clips WHERE origin='replay' AND available AND NOT trash
         ORDER BY changed DESC,id DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .context("rec.compactNoReplay")
}

pub(super) struct Job {
    source: File,
    dir: PathBuf,
    settings: Settings,
    clipboard: Option<Clipboard>,
}

impl Job {
    pub fn prepare(db: &Catalog, profile: &Path, window: isize, command: Command) -> Result<Self> {
        let (id, revision, options, copy) = match command {
            Command::CopyLast => {
                let (id, revision) = latest(db)?;
                (id, revision, settings(db)?, true)
            }
            Command::Compact {
                id,
                revision,
                settings,
                clipboard,
            } => (id, revision, settings, clipboard),
            _ => anyhow::bail!("Invalid compact copy"),
        };
        options.bytes()?;
        let clipboard = copy.then(|| Clipboard::begin(window)).transpose()?;
        let current: i64 = db
            .db
            .query_row(
                "SELECT revision FROM clips WHERE id=?1 AND available AND NOT trash",
                [id],
                |r| r.get(0),
            )
            .context("Clip unavailable")?;
        ensure!(current == revision, "Clip changed. Refresh the list.");
        let source = db.read(id)?;
        let dir = if copy {
            profile.join("compact-v1")
        } else {
            crate::ui::recording_dir(profile)?
        };
        files::local_parent(&dir)?;
        std::fs::create_dir_all(&dir)?;
        let dir = files::directory(&dir)?;
        if matches!(command, Command::Compact { .. }) {
            db.db.execute(
                "INSERT INTO compact_v1(id, settings) VALUES(1, ?1)
                 ON CONFLICT(id) DO UPDATE SET settings=excluded.settings",
                [serde_json::to_string(&options)?],
            )?;
        }
        Ok(Self {
            source,
            dir,
            settings: options,
            clipboard,
        })
    }

    pub fn run(self, cancel: &AtomicBool, mut event: impl FnMut(Value)) -> Result<Value> {
        running(cancel)?;
        crate::replay::check_space(&self.dir, self.settings.bytes()?)?;
        let mut next = Instant::now();
        let result = compact::export(self.source, &self.dir, self.settings, |attempt, i, n| {
            running(cancel)?;
            if i == 0 || Instant::now() >= next {
                event(json!({"running":true,"attempt":attempt,"progress":100*i/n}));
                next = Instant::now() + Duration::from_millis(250);
            }
            Ok(())
        })?;
        running(cancel)?;
        let mut info = json!({"bytes":result.bytes,"video":result.video,"attempt":result.attempt});
        if let Some(clipboard) = self.clipboard {
            clipboard::publish(result.file, &self.dir, |path| {
                running(cancel)?;
                clipboard.publish(path)
            })?;
            info["copied"] = json!(true);
        } else {
            let path = self.dir.join(format!(
                "Silune Compact {}.mp4",
                chrono::Local::now().format("%Y-%m-%d %H-%M-%S-%3f")
            ));
            result
                .file
                .persist_noclobber(&path)
                .context("Cannot save compact video")?;
            info["path"] = json!(path);
        }
        Ok(info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::editor::compact::Mode;

    #[test]
    fn hotkey_without_a_replay_returns_an_event_without_using_the_clipboard() -> Result<()> {
        use crate::library::{serve, stream::MediaGate, Job};
        use std::sync::mpsc::channel;
        let tmp = tempfile::tempdir()?;
        let (send, jobs) = channel();
        let (reply, events) = channel();
        send.send(Job::Request(0, json!({"op":"copy_last"})))?;
        send.send(Job::Shutdown)?;
        serve(tmp.path(), MediaGate::default(), jobs, move |n, data| {
            let _ = reply.send((n, data));
        });
        let (seq, event) = events.try_recv()?;
        assert_eq!(seq, 0);
        assert_eq!(
            event.map_err(anyhow::Error::msg)?["compact"]["error"],
            "rec.compactNoReplay"
        );
        assert!(!tmp.path().join("compact-v1").exists());
        Ok(())
    }

    #[test]
    fn latest_replay_ignores_imports_trash_and_missing_and_checks_revision() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let mut db = Catalog::open(dir)?;
        assert!(latest(&db).is_err());
        let mut ids = Vec::new();
        for (i, origin) in ["replay", "replay", "replay", "import", "recording"]
            .into_iter()
            .enumerate()
        {
            let path = dir.join(format!("Replay {i}.mp4"));
            std::fs::write(&path, b"\0\0\0\x18ftypisom\0\0\0\x02isommp42")?;
            ids.push(db.ingest(files::single(&path)?, origin)?);
        }
        db.db
            .execute("UPDATE clips SET trash=1 WHERE id=?1", [ids[1]])?;
        db.db
            .execute("UPDATE clips SET available=0 WHERE id=?1", [ids[2]])?;
        let (id, revision) = latest(&db)?;
        assert_eq!(id, ids[0]);
        assert!(Job::prepare(&db, dir, 0, Command::CopyLast).is_err());
        let saved = Settings {
            mb: 37,
            mode: Mode::Quality,
        };
        let make = |rev| {
            Job::prepare(
                &db,
                dir,
                0,
                Command::Compact {
                    id,
                    revision: rev,
                    settings: saved,
                    clipboard: false,
                },
            )
        };
        assert!(make(revision + 1).is_err());
        assert_eq!(settings(&db)?, Settings::default());
        std::fs::write(
            dir.join("capture-v1.json"),
            serde_json::to_vec(&json!({"directory":dir.join("Exports")}))?,
        )?;
        drop(make(revision)?);
        drop(db);
        assert_eq!(settings(&Catalog::open(dir)?)?, saved);
        Ok(())
    }
}
