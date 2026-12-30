//! Atomic per-clip drafts use the existing library transaction log. A damaged
//! current version is never treated as permission to reset a project.
use super::super::store::Catalog;
use super::{decode, project::*};
use anyhow::{bail, ensure, Context, Result};
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::VecDeque;

const LIMIT: usize = 2 * 1024 * 1024;
const HISTORY: usize = 32;
const MEMORY: usize = 4 * 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Output {
        output: Output,
    },
    Set {
        index: usize,
        settings: Settings,
    },
    Split {
        index: usize,
        at: u64,
    },
    Duplicate {
        index: usize,
    },
    Move {
        index: usize,
        to: usize,
    },
    Remove {
        index: usize,
    },
    Add {
        id: i64,
    },
    Subtitle {
        index: Option<usize>,
        caption: Caption,
    },
    DeleteSubtitle {
        index: usize,
    },
    #[serde(skip)]
    Recognized(Vec<Caption>),
    Undo,
    Redo,
}

pub struct Document {
    pub anchor: i64,
    pub revision: i64,
    pub project: Project,
    pub layout: Layout,
    fingerprint: [u8; 32],
    recovered: bool,
    undo: VecDeque<Vec<u8>>,
    redo: VecDeque<Vec<u8>>,
}

fn unpack(bytes: &[u8]) -> Result<Project> {
    ensure!(bytes.len() <= LIMIT, "Project too large");
    let p: Project = serde_json::from_slice(bytes)?;
    p.layout()?;
    Ok(p)
}
fn push(stack: &mut VecDeque<Vec<u8>>, value: Vec<u8>) {
    stack.push_back(value);
    while stack.len() > HISTORY || stack.iter().map(Vec::len).sum::<usize>() > MEMORY {
        stack.pop_front();
    }
}

impl Document {
    pub fn open(db: &Catalog, id: i64) -> Result<Self> {
        ensure!(id > 0, "Select a clip first");
        let fingerprint = decode::signature(db, id)?;
        db.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS edit_projects_v1(
            anchor INTEGER PRIMARY KEY, signature BLOB NOT NULL,
            revision INTEGER NOT NULL CHECK(revision>0), payload BLOB NOT NULL, previous BLOB
        ) STRICT;",
        )?;
        let row = db
            .db
            .query_row(
                "SELECT signature,revision,
            CASE WHEN length(payload)<=?2 THEN payload END,
            CASE WHEN length(previous)<=?2 THEN previous END
            FROM edit_projects_v1 WHERE anchor=?1",
                params![id, LIMIT as i64],
                |r| {
                    Ok((
                        r.get::<_, Vec<u8>>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, Option<Vec<u8>>>(2)?,
                        r.get::<_, Option<Vec<u8>>>(3)?,
                    ))
                },
            )
            .optional()?;
        let (revision, project, recovered) = match row {
            None => (0, Project::new(decode::describe(db, id)?), false),
            Some((key, rev, payload, old)) => {
                ensure!(
                    key == fingerprint && (1..i64::MAX).contains(&rev),
                    "Project belongs to a different source"
                );
                match payload.and_then(|v| unpack(&v).ok()) {
                    Some(p) => (rev, p, false),
                    None => (
                        rev,
                        unpack(&old.context("Draft damaged. The original video is intact.")?)
                            .context("Cannot recover the draft. The original video is intact.")?,
                        true,
                    ),
                }
            }
        };
        let layout = project.layout()?;
        Ok(Self {
            anchor: id,
            revision,
            project,
            layout,
            fingerprint,
            recovered,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
        })
    }
    pub fn view(&self) -> Value {
        let speech: Vec<_> = self
            .project
            .parts
            .iter()
            .map(|part| super::captions::check(part, 0).is_ok())
            .collect();
        json!({"id":self.anchor,"revision":self.revision,"project":self.project,
            "starts":self.layout.starts_ms(),"start_ticks":self.layout.start_ticks,
            "speech":speech,"caption_limit":MAX_CAPTIONS,
            "duration":self.layout.duration_ms(),"undo":!self.undo.is_empty(),"redo":!self.redo.is_empty(),
            "recovered":self.recovered})
    }
    pub fn change(&mut self, db: &Catalog, change: Change) -> Result<()> {
        let before = serde_json::to_vec(&self.project)?;
        let mut next = self.project.clone();
        let n = next.parts.len();
        let undo = matches!(change, Change::Undo);
        let redo = matches!(change, Change::Redo);
        match change {
            Change::Undo => next = unpack(self.undo.back().context("Nothing to undo")?)?,
            Change::Redo => next = unpack(self.redo.back().context("Nothing to redo")?)?,
            Change::Output { output } => next.output = output,
            Change::Add { id } => next.parts.push(Part::new(decode::describe(db, id)?)),
            Change::Set { index, settings } => {
                next.parts
                    .get_mut(index)
                    .context("Segment missing")?
                    .settings = settings
            }
            Change::Split { index, at } => next.split(index, at)?,
            Change::Move { index, to } => {
                ensure!(index < n && to < n, "Invalid new position");
                let p = next.parts.remove(index);
                next.parts.insert(to, p);
            }
            Change::Remove { index } => {
                ensure!(index < n && n > 1, "Keep at least one segment");
                next.parts.remove(index);
            }
            Change::Duplicate { index } => {
                let part = next.parts.get(index).context("Segment missing")?.clone();
                next.parts.insert(index + 1, part);
            }
            Change::Subtitle { index, caption } => {
                if let Some(index) = index {
                    *next.captions.get_mut(index).context("Subtitle missing")? = caption;
                } else {
                    next.captions.push(caption);
                }
                next.captions.sort_by_key(|c| c.start);
            }
            Change::DeleteSubtitle { index } => {
                ensure!(index < next.captions.len(), "Subtitle missing");
                next.captions.remove(index);
            }
            Change::Recognized(lines) => {
                next.captions.extend(lines);
                next.captions.sort_by_key(|c| c.start);
            }
        }
        let layout = next.layout()?;
        if next == self.project && !self.recovered {
            return Ok(());
        }
        let data = serde_json::to_vec(&next)?;
        ensure!(
            data.len() <= LIMIT && before.len() <= LIMIT,
            "Draft exceeds the project limit"
        );
        let new_rev = self.revision.checked_add(1).context("Too many revisions")?;
        ensure!(
            decode::signature(db, self.anchor)? == self.fingerprint,
            "The original clip changed"
        );
        // Compare revision and update both copies in one durable SQLite write.
        let changed = if self.revision == 0 {
            db.db.execute(
                "INSERT INTO edit_projects_v1 (anchor,signature,revision,payload,previous)
                VALUES(?1,?2,1,?3,?4) ON CONFLICT(anchor) DO NOTHING",
                params![self.anchor, self.fingerprint.as_slice(), data, before],
            )?
        } else {
            db.db.execute(
                "UPDATE edit_projects_v1 SET payload=?3,previous=?4,revision=revision+1
                WHERE anchor=?1 AND signature=?2 AND revision=?5",
                params![
                    self.anchor,
                    self.fingerprint.as_slice(),
                    data,
                    before,
                    self.revision
                ],
            )?
        };
        if changed != 1 {
            bail!("Draft changed elsewhere. Reopen the clip.")
        }
        if undo {
            self.undo.pop_back();
            push(&mut self.redo, before);
        } else {
            if redo {
                self.redo.pop_back();
            } else {
                self.redo.clear();
            }
            push(&mut self.undo, before);
        }
        self.project = next;
        self.layout = layout;
        self.revision = new_rev;
        self.recovered = false;
        Ok(())
    }
}
