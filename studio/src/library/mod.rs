//! Single owner for the clip index, separate from the capture clock and
//! the window thread. Disk scans are cancellable and yield after each batch.
mod files;
pub mod player;
mod poster;
mod quota;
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
    List {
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
    Thumbnail { id: i64 },
}
struct Library {
    catalog: Catalog,
    dir: PathBuf,
    media: MediaGate,
    scan: Option<scan::Scan>,
    progress: scan::Progress,
    erase: Option<quota::Erase>,
}
impl Library {
    fn open(dir: &Path, media: MediaGate) -> Result<Self> {
        Ok(Self {
            catalog: Catalog::open(dir)?,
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
            Request::List { query } => {
                let mut value = db.query(query)?;
                value["progress"] = json!(self.progress);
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
                self.media.revoke(None);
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
                let token = self.media.enable(db.read(id)?)?;
                return Ok(json!({"token":token}));
            }
            Request::Close { token } => self.media.revoke(Some(&token)),
        }
        Ok(json!({"ok":true}))
    }
}

/// Idle windows own no SQLite connection until a clip or request arrives.
pub fn serve(
    dir: &Path,
    media: MediaGate,
    rx: Receiver<Job>,
    mut reply: impl FnMut(u64, Result<Value, String>) + Send + Clone + 'static,
) {
    let images = poster::start(reply.clone());
    let mut lib: Option<Library> = None;
    loop {
        let job = if let Some(active) = lib.as_mut().filter(|l| l.scan.is_some()) {
            active.step();
            match rx.try_recv() {
                Ok(job) => job,
                Err(TryRecvError::Disconnected) => break,
                Err(TryRecvError::Empty) => continue,
            }
        } else {
            let Ok(job) = rx.recv() else { break };
            job
        };
        if matches!(job, Job::Shutdown) {
            break;
        }
        let seq = match &job {
            Job::Request(n, _) => *n,
            _ => 0,
        };
        if lib.is_none() {
            match Library::open(dir, media.clone()) {
                Ok(db) => lib = Some(db),
                Err(_) => {
                    if seq != 0 {
                        reply(seq, Err("Unable to open local clip index".into()));
                    } else {
                        reply(0, Ok(json!({"library":{"saved":false}})));
                    }
                    continue;
                }
            }
        }
        let Some(l) = &mut lib else { continue };
        match job {
            Job::Request(n, v) => {
                if let Ok(ImageRequest::Thumbnail { id }) = ImageRequest::deserialize(&v) {
                    let posted = l.catalog.read(id).and_then(|file| {
                        images
                            .as_ref()
                            .context("No preview worker")?
                            .try_send((n, file))
                            .map_err(|_| anyhow::anyhow!("Preview busy"))
                    });
                    if let Err(e) = posted {
                        reply(n, Err(e.to_string()));
                    }
                    continue;
                }
                let result = serde_json::from_value(v)
                    .context("Invalid clip request")
                    .and_then(|r| l.request(r))
                    .map_err(|e| e.to_string());
                reply(n, result);
            }
            Job::Saved {
                path,
                kind,
                game,
                duration,
            } => {
                let saved = l.saved(&path, kind, game.as_deref(), duration).is_ok();
                reply(0, Ok(json!({"library":{"saved":saved}})));
            }
            Job::Shutdown => break,
        }
    }
    media.revoke(None);
}
