mod canvas;
mod decode;
mod document;
mod project;
mod render;
mod titles;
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
    Export {
        id: i64,
        revision: i64,
    },
    Status,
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
    render: Option<Task>,
    outcome: Value,
}
struct Task {
    token: u64,
    owner: i64,
    revision: i64,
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
        self.render.is_some()
    }
    pub fn status(&self) -> Value {
        match &self.render {
            Some(task) => {
                json!({"state":if task.cancel.load(Ordering::Acquire){"canceling"}else{"running"},
                "owner":task.owner,"revision":task.revision,"token":task.token,"progress":task.progress.load(Ordering::Acquire)})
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
    pub fn request(&mut self, db: &Catalog, profile: &Path, cmd: Command) -> Result<Value> {
        match cmd {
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
                ensure!(!self.active(), "An export is already running");
                let doc = self.doc(id, revision)?;
                let plan = Plan::prepare(db, &doc.project)?;
                let dir = crate::ui::recording_dir(profile)?;
                crate::worker::check_path(&dir)?;
                std::fs::create_dir_all(&dir)?;
                let dir = files::directory(&dir)?;
                let out = dir.join(format!(
                    "Silune Edit {}.mp4",
                    chrono::Local::now().format("%Y-%m-%d %H-%M-%S-%3f")
                ));
                self.render = Some(Task::start(plan, out, id, revision)?);
                self.outcome = Value::Null;
                return Ok(json!({"render":self.status()}));
            }
            Command::Close { id } => {
                if self.doc.as_ref().is_some_and(|d| d.anchor == id) {
                    self.doc = None;
                }
                return Ok(json!({"closed":true}));
            }
            Command::Status => return Ok(json!({"render":self.status()})),
            Command::Cancel { token } => {
                let task = self
                    .render
                    .as_ref()
                    .filter(|t| t.token == token)
                    .context("This export has already ended")?;
                task.cancel.store(true, Ordering::Release);
                return Ok(json!({"render":self.status()}));
            }
        }
        let mut view = self.doc.as_ref().context("No current draft")?.view();
        view["render"] = self.status();
        Ok(view)
    }
    pub fn finish(&mut self, db: &mut Catalog) -> Option<Value> {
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
        self.outcome = match result {
            Ok(path) => {
                let saved = files::single(&path).and_then(|e| db.ingest(e, "edit"));
                json!({"state":"saved","token":token,"progress":1000,"path":path,"id":saved.ok()})
            }
            Err(_) if task.cancel.load(Ordering::Acquire) => {
                json!({"state":"canceled","token":token})
            }
            Err(err) => json!({"state":"error","token":token,"message":err.to_string()}),
        };
        self.outcome["owner"] = json!(task.owner);
        self.outcome["revision"] = json!(task.revision);
        Some(self.outcome.clone())
    }
}
impl Task {
    fn start(plan: Plan, out: PathBuf, owner: i64, revision: i64) -> Result<Self> {
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let done = progress.clone();
        let stop = cancel.clone();
        let work = std::thread::Builder::new()
            .name("silune-editor".into())
            .spawn(move || {
                plan.export(&out, |frame, count| {
                    ensure!(!stop.load(Ordering::Acquire), "Canceled");
                    done.store(((frame * 1000 / count).min(999)) as u32, Ordering::Release);
                    Ok(())
                })?;
                Ok(out)
            })?;
        Ok(Self {
            token: rand::random(),
            owner,
            revision,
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
