//! Copy jobs are independent of the timeline editor. Hold the verified
//! source file for the whole operation, and publish only completed output.
mod clipboard;
pub(super) mod fragments;
mod m4a;
mod mkv;
mod share;
pub(super) use share::settings;
#[cfg(test)]
mod tests;

use super::{files, store::Catalog};
use crate::replay::{self, Metadata};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread::JoinHandle;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Container {
    Mp4,
    Mkv,
    M4a,
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Copy {
        id: i64,
        revision: i64,
        format: Container,
    },
    Compact {
        id: i64,
        revision: i64,
        settings: super::editor::compact::Settings,
        clipboard: bool,
    },
    CopyLast,
    CancelCopy,
}
impl Command {
    pub fn compact(&self) -> bool {
        matches!(self, Self::Compact { .. } | Self::CopyLast)
    }
}

#[derive(Default)]
pub(super) struct Worker {
    active: Option<(Arc<AtomicBool>, JoinHandle<()>)>,
    compact: bool,
    window: isize,
}
impl Drop for Worker {
    fn drop(&mut self) {
        if let Some((stop, job)) = self.active.take() {
            stop.store(true, Ordering::Release);
            let _ = job.join();
        }
    }
}
impl Worker {
    pub fn new(window: isize) -> Self {
        Self {
            window,
            active: None,
            compact: false,
        }
    }
    pub fn encoding(&self) -> bool {
        self.compact
            && self
                .active
                .as_ref()
                .is_some_and(|(_, job)| !job.is_finished())
    }
    pub fn submit(
        &mut self,
        db: &Catalog,
        profile: &Path,
        command: Command,
        seq: u64,
        mut reply: impl FnMut(u64, Result<Value, String>) + Send + 'static,
    ) -> Result<()> {
        if matches!(command, Command::CancelCopy) {
            if let Some((cancel, _)) = &self.active {
                cancel.store(true, Ordering::Release);
            }
            reply(seq, Ok(json!({"ok":true})));
            return Ok(());
        };
        ensure!(
            self.active.as_ref().is_none_or(|(_, t)| t.is_finished()),
            if command.compact() {
                "rec.compactBusy"
            } else {
                "A copy is in progress"
            }
        );
        self.compact = command.compact();
        if self.compact {
            let job = share::Job::prepare(db, profile, self.window, command)?;
            let stop = Arc::new(AtomicBool::new(false));
            let cancel = stop.clone();
            let task = std::thread::Builder::new()
                .name("silune-compact".into())
                .spawn(move || {
                    let result = job.run(&cancel, |progress| {
                        reply(0, Ok(json!({"compact":progress})))
                    });
                    let outcome = match result {
                        Ok(value) => value,
                        Err(_) if cancel.load(Ordering::Acquire) => json!({"canceled":true}),
                        Err(e) => json!({"error":e.to_string()}),
                    };
                    reply(
                        seq,
                        Ok(if seq == 0 {
                            json!({"compact":outcome})
                        } else {
                            outcome
                        }),
                    );
                })?;
            self.active = Some((stop, task));
            return Ok(());
        }
        let Command::Copy {
            id,
            revision,
            format,
        } = command
        else {
            anyhow::bail!("Invalid copy request");
        };
        let (source, metadata) = source(db, id, revision)?;
        let dir = crate::ui::recording_dir(profile)?;
        crate::worker::check_path(&dir)?;
        std::fs::create_dir_all(&dir)?;
        let out = files::directory(&dir)?.join(format!(
            "Silune Copy {}.{}",
            chrono::Local::now().format("%Y-%m-%d %H-%M-%S-%3f"),
            match format {
                Container::Mp4 => "mp4",
                Container::Mkv => "mkv",
                Container::M4a => "m4a",
            }
        ));
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let task = std::thread::Builder::new()
            .name("silune-copy".into())
            .spawn(move || {
                let result = match save(source, &out, format, metadata.as_ref(), &cancel) {
                    Ok(()) => Ok(json!({"path":out})),
                    Err(_) if cancel.load(Ordering::Acquire) => Ok(json!({"canceled":true})),
                    Err(e) if e.to_string() == "rec.compactNoAac" => {
                        Ok(json!({"error":"rec.compactNoAac"}))
                    }
                    Err(e) => Err(e.to_string()),
                };
                reply(seq, result);
            })?;
        self.active = Some((stop, task));
        Ok(())
    }
}

fn source(db: &Catalog, id: i64, revision: i64) -> Result<(File, Option<Metadata>)> {
    let (root, name, count): (String, String, i64) = db
        .db
        .query_row(
            "SELECT root,file,markers FROM clips c JOIN folders f ON f.id=c.folder
         WHERE c.id=?1 AND c.revision=?2 AND c.available AND NOT c.trash",
            [id, revision],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .context("Clip changed. Refresh the list.")?;
    ensure!(
        Path::new(&name)
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("mp4")),
        "Select an MP4 recording"
    );
    let file = db.read(id)?;
    let path = PathBuf::from(root).join(name);
    let meta = if replay::sidecar(&path).try_exists()? {
        Some(files::markers(&path).context("Cannot read clip markers")?)
    } else {
        None
    };
    ensure!(
        meta.as_ref().map_or(0, |m| m.markers_ms.len() as i64) == count,
        "Markers changed. Rescan the folder."
    );
    Ok((file, meta))
}

fn running(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Acquire), "Canceled");
    Ok(())
}

fn save(
    mut file: File,
    dest: &Path,
    format: Container,
    meta: Option<&Metadata>,
    cancel: &AtomicBool,
) -> Result<()> {
    running(cancel)?;
    let directory = dest.parent().context("Missing copy folder")?;
    let sidecar = replay::sidecar(dest);
    ensure!(
        !dest.try_exists()? && !sidecar.try_exists()?,
        "Copy already exists"
    );
    let size = file.metadata()?.len();
    if matches!(format, Container::M4a) {
        // The video payload can be many gigabytes larger than the requested
        // audio. Silune writes each AAC track at 20,000 bytes per second.
        let info = fragments::Layout::read(&mut file)?;
        replay::check_space(directory, 65_536 + 24 * info.ms * info.audio.len() as u64)?;
    } else {
        replay::check_space(directory, size)?;
    }
    let mut tmp = tempfile::NamedTempFile::new_in(directory)?;
    let mut notes = None;
    {
        let mut writer = BufWriter::with_capacity(256 * 1024, tmp.as_file_mut());
        match format {
            Container::Mkv => mkv::write(&mut file, &mut writer, meta, cancel)?,
            Container::M4a => m4a::write(&mut file, &mut writer, cancel)?,
            Container::Mp4 => {
                let mut buf = vec![0; 128 * 1024];
                let mut copied = 0;
                loop {
                    running(cancel)?;
                    let len = file.read(&mut buf)?;
                    if len == 0 {
                        break;
                    }
                    writer.write_all(&buf[..len])?;
                    copied += len as u64;
                }
                ensure!(copied == size, "Incomplete clip");
                if let Some(meta) = meta {
                    let mut data = tempfile::NamedTempFile::new_in(directory)?;
                    serde_json::to_writer(&mut data, meta)?;
                    data.as_file().sync_all()?;
                    notes = Some(data);
                }
            }
        }
        writer.flush()?;
    }
    tmp.as_file().sync_all()?;
    running(cancel)?;
    tmp.persist_noclobber(dest).context("Could not save copy")?;
    if let Some(notes) = notes {
        notes
            .persist_noclobber(sidecar)
            .context("MP4 saved but markers could not be published")?;
    }
    Ok(())
}
