//! A single durable job mirrors the editor's one active export. The snapshot
//! survives draft edits, but can never redirect output to a different folder.
use super::{
    files,
    project::Project,
    render::{OutputFile, Partial},
    Catalog, Editor, Plan, Result, Task,
};
use anyhow::{ensure, Context};
use rusqlite::{params, OptionalExtension};
use serde_json::json;
use std::path::Path;
const MAX: i64 = 2 * 1024 * 1024;

fn create(db: &Catalog) -> Result<()> {
    db.db.execute_batch(
        "CREATE TABLE IF NOT EXISTS edit_queue_v1(
        slot INTEGER PRIMARY KEY CHECK(slot=1),owner INTEGER NOT NULL CHECK(owner>0),
        revision INTEGER NOT NULL CHECK(revision>=0),destination TEXT NOT NULL,
        name TEXT NOT NULL,payload BLOB NOT NULL CHECK(length(payload) BETWEEN 1 AND 2097152),
        attempts INTEGER NOT NULL DEFAULT 0 CHECK(attempts BETWEEN 0 AND 2),
        identity BLOB, published INTEGER NOT NULL DEFAULT 0
    ) STRICT;",
    )?;
    // Older jobs used a random staging directory. Never guess its name.
    if !db.db.column_exists(None, c"edit_queue_v1", c"identity")? {
        let tx = db.db.unchecked_transaction()?;
        tx.execute_batch(
            "ALTER TABLE edit_queue_v1 ADD COLUMN identity BLOB;
            ALTER TABLE edit_queue_v1 ADD COLUMN published INTEGER NOT NULL DEFAULT 0;",
        )?;
        tx.commit()?;
    }
    Ok(())
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Ticket {
    pub owner: i64,
    pub revision: i64,
    pub name: String,
    identity: Option<Vec<u8>>,
}
impl Ticket {
    pub fn clear(&self, db: &Catalog) -> Result<()> {
        db.db.execute(
            "DELETE FROM edit_queue_v1 WHERE slot=1 AND owner=?1 AND revision=?2 AND name=?3 AND identity IS ?4",
            params![self.owner, self.revision, self.name, self.identity],
        )?;
        Ok(())
    }
}
pub(super) fn enqueue(
    db: &Catalog,
    dir: &Path,
    id: i64,
    revision: i64,
    project: &Project,
) -> Result<(Ticket, OutputFile)> {
    let name = format!(
        "Silune Edit {}-{:016x}.mp4",
        chrono::Local::now().format("%Y-%m-%d %H-%M-%S-%3f"),
        rand::random::<u64>()
    );
    let out = dir.join(&name);
    create(db)?;
    let snapshot = serde_json::to_vec(project)?;
    ensure!(snapshot.len() <= MAX as usize, "Export project too large");
    let output = OutputFile::create(&out)?;
    let identity = Some(output.partial.identity.clone());
    db.db.execute(
        "INSERT INTO edit_queue_v1(slot,owner,revision,destination,name,payload,identity)
        VALUES(1,?1,?2,?3,?4,?5,?6)",
        params![
            id,
            revision,
            dir.to_str().context("Unsupported export folder")?,
            name,
            snapshot,
            identity
        ],
    )?;
    Ok((
        Ticket {
            owner: id,
            revision,
            name,
            identity,
        },
        output,
    ))
}

impl Editor {
    pub(in crate::library) fn pending(profile: &Path) -> bool {
        let path = profile.join("clips-v1.sqlite3");
        if !path.is_file() {
            return false;
        }
        let Ok(db) =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        else {
            return false;
        };
        db.query_row("SELECT 1 FROM edit_queue_v1 WHERE slot=1", [], |_| Ok(()))
            .is_ok()
    }
    pub(in crate::library) fn reopen(db: &mut Catalog, profile: &Path) -> Self {
        let mut editor = Self::default();
        if let Err(error) = editor.resume(db, profile, false) {
            editor.outcome = json!({"state":"error","message":error.to_string()});
        }
        editor
    }
    pub(super) fn wait_for_retry(&mut self, ticket: Ticket, error: anyhow::Error) {
        self.outcome = json!({"state":"error","pending":true,"token":rand::random::<u64>(),
            "owner":ticket.owner,"revision":ticket.revision,"message":error.to_string()});
        self.waiting = Some(ticket);
    }
    pub(super) fn launch(&mut self, plan: Plan, ticket: Ticket, output: OutputFile) {
        match Task::start(plan, ticket.clone(), output) {
            Ok(task) => {
                self.waiting = None;
                self.outcome = serde_json::Value::Null;
                self.render = Some(task);
            }
            Err(error) => self.wait_for_retry(ticket, error),
        }
    }
    pub(super) fn complete(&mut self, db: &mut Catalog, ticket: Ticket, out: &Path) {
        let indexed = (|| -> Result<i64> {
            db.db.execute(
                "UPDATE edit_queue_v1 SET published=1 WHERE slot=1 AND name=?1 AND identity IS ?2",
                params![ticket.name, ticket.identity],
            )?;
            let entry = files::single(out)?;
            if let Some(expected) = &ticket.identity {
                ensure!(
                    expected.len() == super::render::ID_BYTES
                        && entry.identity.starts_with(expected),
                    "The exported file changed"
                );
            }
            db.ingest(entry, "edit")
        })();
        self.outcome = json!({"state":"saved","owner":ticket.owner,"revision":ticket.revision,
            "progress":1000,"path":out,"token":rand::random::<u64>()});
        match indexed {
            Ok(id) => {
                self.outcome["id"] = json!(id);
                self.waiting = None;
                if ticket.clear(db).is_err() {
                    self.outcome["queue_error"] = json!(true);
                }
            }
            Err(error) => {
                self.outcome["index_error"] = json!(error.to_string());
                self.outcome["pending"] = json!(true);
                self.waiting = Some(ticket);
            }
        }
    }
    pub(super) fn resume(&mut self, db: &mut Catalog, profile: &Path, manual: bool) -> Result<()> {
        create(db)?;
        let row = db
            .db
            .query_row(
                "SELECT owner, revision, substr(destination,1,2049),substr(name,1,128),
        CASE WHEN length(payload)<=?1 THEN payload END, attempts, substr(identity,1,21), published
        FROM edit_queue_v1 WHERE slot=1",
                [MAX],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<Vec<u8>>>(4)?,
                        r.get::<_, i64>(5)?,
                        r.get::<_, Option<Vec<u8>>>(6)?,
                        r.get::<_, bool>(7)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, revision, destination, name, payload, attempts, identity, published)) = row
        else {
            ensure!(!manual, "Export was changed");
            return Ok(());
        };
        let mut ticket = Ticket {
            owner: id,
            revision,
            name,
            identity,
        };
        ensure!(
            !manual || self.waiting.as_ref() == Some(&ticket),
            "Export was changed"
        );
        let result = (|| -> Result<()> {
            let name = &ticket.name;
            ensure!(
                name.starts_with("Silune Edit ")
                    && name.ends_with(".mp4")
                    && name.len() < 128
                    && name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b' ')),
                "Invalid export file name"
            );
            let dir = files::directory(&crate::ui::recording_dir(profile)?)?;
            ensure!(
                dir == Path::new(&destination),
                "Export folder changed. Start the export again."
            );
            let out = dir.join(name);
            let exists = match out.symlink_metadata() {
                Ok(meta) => {
                    ensure!(meta.is_file(), "Unexpected export destination");
                    true
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                Err(error) => return Err(error.into()),
            };
            if exists {
                // Publication is atomic. Re-index a completed movie after a
                // crash between the rename and the SQLite acknowledgement.
                if !published {
                    if let Some(expected) = &ticket.identity {
                        let (identity, _) = files::info(&files::open(&out, false)?)?;
                        ensure!(
                            expected.len() == super::render::ID_BYTES
                                && identity.starts_with(expected),
                            "Another file occupies the export destination"
                        );
                    }
                }
                self.complete(db, ticket.clone(), &out);
                return Ok(());
            }
            ensure!(!published, "The exported video was moved or is unavailable");
            if let Some(identity) = &ticket.identity {
                Partial::clean(&out, identity)?;
            }
            ensure!(
                manual || attempts < 2,
                "Export was interrupted twice. Review the project before retrying."
            );
            let project: Project =
                serde_json::from_slice(&payload.context("Missing export snapshot")?)?;
            let plan = Plan::prepare(db, &project)?;
            let output = OutputFile::create(&out)?;
            ensure!(
                db.db.execute(
                    "UPDATE edit_queue_v1 SET attempts=?1,identity=?2
                     WHERE slot=1 AND attempts=?3 AND name=?4 AND identity IS ?5 AND published=0",
                    params![
                        if manual { 0 } else { attempts + 1 },
                        output.partial.identity,
                        attempts,
                        ticket.name,
                        ticket.identity
                    ]
                )? == 1,
                "Export was changed"
            );
            ticket.identity = Some(output.partial.identity.clone());
            self.launch(plan, ticket.clone(), output);
            Ok(())
        })();
        if let Err(error) = result {
            self.wait_for_retry(ticket, error);
        }
        Ok(())
    }
}
