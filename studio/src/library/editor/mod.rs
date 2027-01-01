mod canvas;
mod captions;
pub(super) mod compact;
pub(crate) mod decode;
mod document;
mod project;
mod queue;
mod render;
pub(super) mod titles;
mod tracks;

#[cfg(test)]
mod tests;

use super::{files, store::Catalog};
use anyhow::{ensure, Context, Result};
use document::{Change, Document};
use render::Plan;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc,
    },
    thread::JoinHandle,
};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Open {
        id: i64,
    },
    Modify {
        id: i64,
        revision: i64,
        change: Change,
    },
    Transcribe {
        id: i64,
        revision: i64,
        index: usize,
        track: usize,
    },
    CancelTranscription {
        token: u64,
    },
    Export {
        id: i64,
        revision: i64,
    },
    Status,
    Retry {
        token: u64,
    },
    Cancel {
        token: u64,
    },
    Close {
        id: i64,
    },
}

#[derive(Default)]
pub(super) struct Editor {
    doc: Option<Document>,
    transcription: Option<captions::Transcription>,
    render: Option<Task>,
    waiting: Option<queue::Ticket>,
    outcome: Value,
}
struct Task {
    token: u64,
    ticket: queue::Ticket,
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    work: Option<JoinHandle<Result<PathBuf>>>,
}
impl Drop for Task {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        if let Some(worker) = self.work.take() {
            let _ = worker.join();
        }
    }
}

impl Editor {
    pub fn active(&self) -> bool {
        self.render.is_some() || self.transcription.is_some()
    }
    pub fn status(&self) -> Value {
        if let Some(task) = &self.transcription {
            return task.status();
        }
        match &self.render {
            Some(task) => {
                json!({"state":if task.cancel.load(Ordering::Acquire){"canceling"}else{"running"},
                "owner":task.ticket.owner,"revision":task.ticket.revision,"token":task.token,"progress":task.progress.load(Ordering::Acquire)})
            }
            None => self.outcome.clone(),
        }
    }
    fn doc(&self, id: i64, revision: i64) -> Result<&Document> {
        self.doc
            .as_ref()
            .filter(|doc| doc.anchor == id && doc.revision == revision)
            .context("Reopen the current draft")
    }
    pub fn preview(&self, db: &Catalog, id: i64, revision: i64, at: u64) -> Result<Plan> {
        let p = &self.doc(id, revision)?.project;
        Plan::scrub(db, p, at)
    }
    pub fn request(&mut self, db: &mut Catalog, profile: &Path, cmd: Command) -> Result<Value> {
        match cmd {
            Command::Transcribe {
                id,
                revision,
                index,
                track,
            } => {
                ensure!(
                    !self.active() && self.waiting.is_none(),
                    "Finish the current editor task first"
                );
                let doc = self.doc(id, revision)?;
                self.transcription = Some(captions::Transcription::start(db, doc, index, track)?);
                return Ok(json!({"render":self.status()}));
            }
            Command::CancelTranscription { token } => {
                if let Some(task) = &self.transcription {
                    task.cancel(token)?;
                }
                return Ok(json!({"render":self.status()}));
            }
            Command::Open { id } => {
                if self.doc.as_ref().is_none_or(|d| d.anchor != id) {
                    self.doc = Some(Document::open(db, id)?);
                }
            }
            Command::Modify {
                id,
                revision,
                change,
            } => {
                self.doc(id, revision)?;
                self.doc
                    .as_mut()
                    .context("No current draft")?
                    .change(db, change)?;
            }
            Command::Export { id, revision } => {
                ensure!(
                    !self.active() && self.waiting.is_none(),
                    "Finish the current export first"
                );
                let doc = self.doc(id, revision)?;
                let plan = Plan::prepare(db, &doc.project)?;
                let dir = crate::ui::recording_dir(profile)?;
                crate::worker::check_path(&dir)?;
                std::fs::create_dir_all(&dir)?;
                let dir = files::directory(&dir)?;
                let (ticket, output) = queue::enqueue(db, &dir, id, revision, &doc.project)?;
                self.launch(plan, ticket, output);
                return Ok(json!({"render":self.status()}));
            }
            Command::Close { id } => {
                if self.doc.as_ref().is_some_and(|d| d.anchor == id) {
                    if let Some(task) = &self.transcription {
                        task.stop();
                    }
                    self.doc = None;
                }
                return Ok(json!({"closed":true}));
            }
            Command::Status => return Ok(json!({"render":self.status()})),
            Command::Retry { token } => {
                ensure!(
                    !self.active() && self.waiting.is_some() && self.outcome["token"] == token,
                    "This export has already ended"
                );
                self.resume(db, profile, true)?;
                return Ok(json!({"render":self.status()}));
            }
            Command::Cancel { token } => {
                if let Some(ticket) = &self.waiting {
                    ensure!(
                        self.outcome["token"] == token,
                        "This export has already ended"
                    );
                    ticket.clear(db)?;
                    self.waiting = None;
                    self.outcome = json!({"state":"canceled","token":rand::random::<u64>()});
                    return Ok(json!({"render":self.status()}));
                }
                let task = self
                    .render
                    .as_ref()
                    .filter(|t| t.token == token)
                    .context("This export has already ended")?;
                task.ticket.clear(db)?;
                task.cancel.store(true, Ordering::Release);
                return Ok(json!({"render":self.status()}));
            }
        }
        let mut view = self.doc.as_ref().context("No current draft")?.view();
        view["render"] = self.status();
        Ok(view)
    }
    pub fn finish(&mut self, db: &mut Catalog) -> Option<Value> {
        if self.transcription.is_some() {
            return self.finish_transcription(db);
        }
        if !self.render.as_ref()?.work.as_ref()?.is_finished() {
            return None;
        }
        let mut task = self.render.take()?;
        let token = task.token;
        let result = task
            .work
            .take()?
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("Export worker exited")));
        match result {
            Ok(path) => {
                self.complete(db, task.ticket.clone(), &path);
            }
            Err(_) if task.cancel.load(Ordering::Acquire) => {
                self.outcome = json!({"state":"canceled","owner":task.ticket.owner,
                    "revision":task.ticket.revision});
            }
            Err(error) => self.wait_for_retry(task.ticket.clone(), error),
        }
        self.outcome["token"] = json!(token);
        Some(self.outcome.clone())
    }
}
impl Task {
    fn start(plan: Plan, ticket: queue::Ticket, output: render::OutputFile) -> Result<Self> {
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let done = progress.clone();
        let stop = cancel.clone();
        let work = std::thread::Builder::new()
            .name("silune-editor".into())
            .spawn(move || {
                let out = output.partial.path.clone();
                plan.render(output, |frame, count| {
                    ensure!(!stop.load(Ordering::Acquire), "Canceled");
                    done.store(((frame * 1000 / count).min(999)) as u32, Ordering::Release);
                    Ok(())
                })?;
                Ok(out)
            })?;
        Ok(Self {
            token: rand::random(),
            ticket,
            progress,
            cancel,
            work: Some(work),
        })
    }
}
pub(super) struct Preview {
    pub plan: Plan,
    pub at: u64,
    pub id: i64,
    pub revision: i64,
}
impl Preview {
    pub fn render(self) -> Result<Value> {
        let image = self.plan.preview(self.at)?;
        Ok(json!({"id":self.id,"revision":self.revision,"at":self.at,"image":image}))
    }
}
