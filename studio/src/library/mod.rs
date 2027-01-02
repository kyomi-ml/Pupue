//! Single owner for the clip index, separate from the capture clock and
//! the window thread. Disk scans are cancellable and yield after each batch.
mod editor;
pub(crate) use editor::{decode as scene_video, titles::raster as scene_title};

pub(crate) fn scene_file(path: &std::path::Path) -> anyhow::Result<std::fs::File> {
    let parent = files::directory(
        path.parent()
            .ok_or_else(|| anyhow::anyhow!("Missing parent"))?,
    )?;
    let name = path
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("Missing file"))?;
    files::open(&parent.join(name), false)
}
mod copy;
mod files;
pub(crate) use files::{
    directory as local_directory, info as file_info, local_parent, open as open_file, unlink,
};
pub mod player;
mod poster;
mod quota;
pub(crate) mod recover;
mod scan;
mod store;
pub mod stream;
#[cfg(test)]
mod tests;

use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError};
use store::{Catalog, Changes, Query};
use stream::MediaGate;

#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Recording,
    Replay,
    Lab,
}
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Recording => "recording",
            Self::Replay => "replay",
            Self::Lab => "lab",
        }
    }
}
pub enum Job {
    Request(u64, Value),
    Saved {
        path: PathBuf,
        kind: Kind,
        game: Option<String>,
        duration: u64,
    },
    Shutdown,
}
pub type Sender = SyncSender<Job>;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Editor {
        command: editor::Command,
    },
    List {
        query: Query,
    },
    EditSources {
        query: Query,
    },
    Import {
        path: PathBuf,
    },
    Recordings,
    Rescan {
        folder: i64,
    },
    Relocate {
        folder: i64,
        path: PathBuf,
    },
    Progress,
    Cancel,
    Edit {
        id: i64,
        revision: i64,
        changes: Changes,
    },
    Trash {
        id: i64,
        revision: i64,
        removed: bool,
    },
    Budget {
        folder: i64,
        mib: i64,
    },
    PrepareErase {
        id: i64,
        revision: i64,
    },
    ConfirmErase {
        ticket: String,
    },
    Play {
        id: i64,
    },
    Close {
        token: String,
    },
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum ImageRequest {
    EditPreview { id: i64, revision: i64, at: u64 },
    Thumbnail { id: i64 },
}
struct Library {
    editor: editor::Editor,
    catalog: Catalog,
    dir: PathBuf,
    media: MediaGate,
    scan: Option<scan::Scan>,
    progress: scan::Progress,
    erase: Option<quota::Erase>,
}
impl Library {
    fn open(dir: &Path, media: MediaGate) -> Result<Self> {
        let mut catalog = Catalog::open(dir)?;
        Ok(Self {
            editor: editor::Editor::reopen(&mut catalog, dir),
            catalog,
            dir: dir.to_owned(),
            media,
            scan: None,
            progress: Default::default(),
            erase: None,
        })
    }
    fn begin(&mut self, folder: i64) -> Result<Value> {
        ensure!(self.scan.is_none(), "A folder scan is already running");
        self.scan = Some(scan::Scan::start(&self.catalog, folder)?);
        self.progress = scan::Progress {
            running: true,
            ..Default::default()
        };
        Ok(json!({"folder":folder,"progress":self.progress}))
    }
    fn step(&mut self) {
        if let Some(scan) = &mut self.scan {
            match scan.step(&mut self.catalog, &mut self.progress) {
                Ok(false) => {}
                Ok(true) => self.scan = None,
                Err(_) => {
                    self.scan = None;
                    self.progress.failed = true;
                    self.progress.running = false;
                }
            }
        }
    }
    fn saved(&mut self, path: &Path, kind: Kind, game: Option<&str>, duration: u64) -> Result<()> {
        let mut entry = files::single(path)?;
        entry.duration = duration.try_into().context("Unsupported clip duration")?;
        self.catalog.ingest_game(entry, kind.name(), game)?;
        Ok(())
    }
    fn request(&mut self, r: Request) -> Result<Value> {
        let db = &mut self.catalog;
        match r {
            Request::Editor { command } => return self.editor.request(db, &self.dir, command),
            Request::EditSources { query } => return db.query(query),
            Request::List { query } => {
                let mut value = db.query(query)?;
                value["progress"] = json!(self.progress);
                value["compact"] = json!(copy::settings(db).unwrap_or_default());
                return Ok(value);
            }
            Request::Recordings => {
                ensure!(self.scan.is_none(), "Wait for this scan");
                let path = crate::ui::recording_dir(&self.dir)?;
                let folder = db.folder(&files::directory(&path)?)?;
                return self.begin(folder);
            }
            Request::Import { path } => {
                ensure!(self.scan.is_none(), "Wait for this scan");
                crate::worker::check_path(&path)?;
                if let Ok(root) = files::directory(&path) {
                    let folder = db.folder(&root)?;
                    return self.begin(folder);
                }
                let entry = files::single(&path)?;
                let id = db.ingest(entry, "import")?;
                self.progress = scan::Progress {
                    scanned: 1,
                    indexed: 1,
                    ..Default::default()
                };
                return Ok(json!({"id":id,"progress":self.progress}));
            }
            Request::Rescan { folder } => return self.begin(folder),
            Request::Relocate { folder, path } => {
                ensure!(self.scan.is_none(), "Wait for this scan");
                db.relocate(folder, &path)?;
                return self.begin(folder);
            }
            Request::Progress => return Ok(json!(self.progress)),
            Request::Cancel => {
                if self.scan.take().is_some() {
                    self.progress.running = false;
                    self.progress.stopped = true;
                }
                return Ok(json!(self.progress));
            }
            Request::Edit {
                id,
                revision,
                changes,
            } => db.edit(id, revision, &changes)?,
            Request::Trash {
                id,
                revision,
                removed,
            } => {
                db.trash(id, revision, removed)?;
                if removed {
                    self.media.revoke_clip(id);
                }
            }
            Request::Budget { folder, mib } => {
                return Ok(json!({"moved":db.set_budget(folder,mib)?}))
            }
            Request::PrepareErase { id, revision } => {
                let (action, info) = db.prepare(id, revision)?;
                self.erase = Some(action);
                return Ok(info);
            }
            Request::ConfirmErase { ticket } => {
                ensure!(self.scan.is_none(), "Wait for this scan");
                self.erase
                    .take()
                    .context("Review the clip before deletion")?
                    .confirm(db, &ticket)?;
            }
            Request::Play { id } => {
                let token = self.media.enable_for_clip(db.read(id)?, Some(id))?;
                return Ok(json!({"token":token}));
            }
            Request::Close { token } => self.media.revoke(Some(&token)),
        }
        Ok(json!({"ok":true}))
    }
}

fn render_event(outcome: Value) -> Value {
    let mut result = json!({"render":outcome});
    if outcome["state"] == "saved" {
        result["library"] = if outcome["id"].is_i64() {
            json!({"saved":true})
        } else {
            json!({"saved":false,"path":outcome["path"],"error":outcome["index_error"]})
        };
    }
    result
}

fn index_event(path: &Path, result: Result<()>) -> Value {
    match result {
        Ok(()) => json!({"library":{"saved":true}}),
        Err(error) => json!({"library":{"saved":false,"path":path,"error":error.to_string()}}),
    }
}

/// Idle windows own no SQLite connection until a clip or request arrives.
pub fn serve(
    dir: &Path,
    media: MediaGate,
    rx: Receiver<Job>,
    reply: impl FnMut(u64, Result<Value, String>) + Send + Clone + 'static,
) {
    serve_with_window(dir, media, rx, 0, reply)
}

pub fn serve_with_window(
    dir: &Path,
    media: MediaGate,
    rx: Receiver<Job>,
    window: isize,
    mut reply: impl FnMut(u64, Result<Value, String>) + Send + Clone + 'static,
) {
    let images = poster::start(reply.clone());
    let mut copies = copy::Worker::new(window);
    let mut lib = editor::Editor::pending(dir)
        .then(|| Library::open(dir, media.clone()).ok())
        .flatten();
    if let Some(recovered) = &lib {
        reply(0, Ok(render_event(recovered.editor.status())));
    }
    let mut next_progress = std::time::Instant::now();
    loop {
        if let Some(l) = lib.as_mut() {
            if let Some(outcome) = l.editor.finish(&mut l.catalog) {
                reply(0, Ok(render_event(outcome)));
            } else if l.editor.active() && std::time::Instant::now() >= next_progress {
                reply(0, Ok(json!({"render":l.editor.status()})));
                next_progress = std::time::Instant::now() + std::time::Duration::from_millis(250);
            }
        }
        let job = if let Some(active) = lib.as_mut().filter(|l| l.scan.is_some()) {
            active.step();
            match rx.try_recv() {
                Ok(job) => job,
                Err(TryRecvError::Disconnected) => break,
                Err(TryRecvError::Empty) => continue,
            }
        } else if lib.as_ref().is_some_and(|l| l.editor.active()) {
            match rx.recv_timeout(std::time::Duration::from_millis(100)) {
                Ok(job) => job,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            }
        } else {
            let Ok(job) = rx.recv() else { break };
            job
        };
        if matches!(job, Job::Shutdown) {
            break;
        }
        if lib.is_none() {
            match Library::open(dir, media.clone()) {
                Ok(db) => lib = Some(db),
                Err(error) => {
                    match &job {
                        Job::Request(seq, _) => {
                            reply(*seq, Err("Unable to open local clip index".into()))
                        }
                        Job::Saved { path, .. } => reply(0, Ok(index_event(path, Err(error)))),
                        Job::Shutdown => break,
                    }
                    continue;
                }
            }
        }
        let Some(l) = &mut lib else { continue };
        match job {
            Job::Request(n, v) => {
                if let Ok(command) = copy::Command::deserialize(&v) {
                    let compact = command.compact();
                    let result = if compact && l.editor.active() {
                        Err(anyhow::anyhow!("rec.compactBusy"))
                    } else {
                        copies.submit(&l.catalog, dir, command, n, reply.clone())
                    };
                    if let Err(e) = result {
                        if compact {
                            let data = json!({"error":e.to_string(),"rejected":true});
                            reply(
                                n,
                                Ok(if n == 0 {
                                    json!({"compact":data})
                                } else {
                                    data
                                }),
                            );
                        } else {
                            reply(n, Err(e.to_string()));
                        }
                    }
                    continue;
                }
                if let Ok(command) = ImageRequest::deserialize(&v) {
                    let request = match command {
                        ImageRequest::Thumbnail { id } => {
                            l.catalog.read(id).map(poster::Work::Thumbnail)
                        }
                        ImageRequest::EditPreview { id, revision, at } => {
                            l.editor.preview(&l.catalog, id, revision, at).map(|plan| {
                                poster::Work::Edit(Box::new(editor::Preview {
                                    plan,
                                    id,
                                    revision,
                                    at,
                                }))
                            })
                        }
                    };
                    let posted = request.and_then(|work| {
                        images
                            .as_ref()
                            .context("No preview worker")?
                            .try_send((n, work))
                            .map_err(|_| anyhow::anyhow!("Preview busy"))
                    });
                    if let Err(e) = posted {
                        reply(n, Err(e.to_string()));
                    }
                    continue;
                }
                let result = serde_json::from_value(v)
                    .context("Invalid clip request")
                    .and_then(|r| {
                        if copies.encoding()
                            && matches!(
                                r,
                                Request::Editor {
                                    command: editor::Command::Export { .. }
                                        | editor::Command::Retry { .. }
                                        | editor::Command::Transcribe { .. }
                                }
                            )
                        {
                            anyhow::bail!("Wait for the current compact copy to finish")
                        }
                        l.request(r)
                    })
                    .map_err(|e| e.to_string());
                reply(n, result);
            }
            Job::Saved {
                path,
                kind,
                game,
                duration,
            } => {
                let result = l.saved(&path, kind, game.as_deref(), duration);
                reply(0, Ok(index_event(&path, result)));
            }
            Job::Shutdown => break,
        }
    }
    media.revoke(None);
}

#[cfg(test)]
mod saved_tests {
    use super::*;
    use std::{fs, sync::mpsc::channel};

    #[test]
    fn saved_event_returns_path_on_sqlite_failure_and_acknowledges_only_a_commit() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path();
        let path = home.join("saved.mp4");
        fs::write(&path, b"\0\0\0\x18ftypisom\0\0\0\x02isommp42")?;
        let submit = || -> Result<Value> {
            let (send, jobs) = channel();
            let (reply, events) = channel();
            send.send(Job::Saved {
                path: path.clone(),
                kind: Kind::Recording,
                game: None,
                duration: 123,
            })?;
            send.send(Job::Shutdown)?;
            serve(home, MediaGate::default(), jobs, move |n, data| {
                reply.send((n, data)).unwrap();
            });
            let (seq, event) = events.try_recv()?;
            assert_eq!(seq, 0);
            event.map_err(anyhow::Error::msg)
        };
        let db = Catalog::open(home)?;
        db.db.execute_batch(
            "CREATE TRIGGER reject_clip BEFORE INSERT ON clips
            BEGIN SELECT RAISE(FAIL,'Index write failed'); END;",
        )?;
        let failed = submit()?;
        assert_eq!(failed["library"]["saved"], false);
        assert_eq!(failed["library"]["path"], json!(path));
        assert_eq!(failed["library"]["error"], "Index write failed");
        assert_eq!(db.query(Query::default())?["total"], 0);
        assert!(path.exists());
        db.db.execute_batch("DROP TRIGGER reject_clip;")?;
        assert_eq!(submit()?["library"]["saved"], true);
        assert_eq!(db.query(Query::default())?["total"], 1);
        Ok(())
    }
}
