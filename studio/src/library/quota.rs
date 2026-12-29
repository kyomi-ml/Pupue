//! Disk budgets are opt-in. The only automatic change is moving
//! replaceable replays to the index's recoverable trash. Actual erasure
//! requires a second, explicit action on exactly one managed file.
use super::{files, store::Catalog};
use anyhow::{ensure, Context, Result};
use rusqlite::params;
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Duration, Instant};

pub struct Erase {
    id: i64,
    revision: i64,
    ticket: u64,
    started: Instant,
}
impl Erase {
    pub fn confirm(self, db: &mut Catalog, ticket: &str) -> Result<()> {
        ensure!(
            self.ticket.to_string() == ticket && self.started.elapsed() <= Duration::from_secs(60),
            "Confirmation expired. Review the clip again."
        );
        let tx = db.db.transaction()?;
        let (root,name,signature,owner):(String,String,Vec<u8>,Vec<u8>)=tx.query_row(
            "SELECT root,file,signature,owner FROM clips c JOIN folders f ON c.folder=f.id
            WHERE c.id=?1 AND c.revision=?2 AND trash=1 AND available=1 AND protected=0 AND favorite=0
            AND origin='replay' AND length(owner)>0",
            params![self.id,self.revision],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).context("Clip protected or unavailable")?;
        files::remove_owned(Path::new(&root), &name, &signature, &owner)?;
        tx.execute(
            "DELETE FROM clips WHERE id=?1 AND revision=?2",
            params![self.id, self.revision],
        )?;
        tx.commit()?;
        Ok(())
    }
}
impl Catalog {
    pub fn prepare(&self, id: i64, revision: i64) -> Result<(Erase, Value)> {
        let (file, bytes): (String, i64) = self
            .db
            .query_row(
                "SELECT file,bytes FROM clips
            WHERE id=?1 AND revision=?2 AND trash=1 AND protected=0 AND favorite=0 AND available=1
            AND origin='replay' AND length(owner)>0",
                params![id, revision],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .context("Only unprotected saved replays in Trash can be deleted")?;
        let ticket = rand::random::<u64>();
        Ok((
            Erase {
                id,
                revision,
                ticket,
                started: Instant::now(),
            },
            json!({"ticket":ticket.to_string(),"file":file,"bytes":bytes}),
        ))
    }
    pub fn set_budget(&mut self, folder: i64, mib: i64) -> Result<u64> {
        ensure!((0..=16_777_216).contains(&mib), "Choose 0–16,777,216 MiB");
        let tx = self.db.transaction()?;
        ensure!(
            tx.execute(
                "UPDATE folders SET quota_mib=?1 WHERE id=?2",
                params![mib, folder]
            )? == 1,
            "Folder unavailable"
        );
        let count = apply(&tx, folder)?;
        tx.commit()?;
        Ok(count)
    }
}
pub fn apply(db: &rusqlite::Transaction<'_>, folder: i64) -> Result<u64> {
    let budget: i64 = db.query_row("SELECT quota_mib FROM folders WHERE id=?1", [folder], |r| {
        r.get(0)
    })?;
    if budget == 0 {
        return Ok(0);
    }
    let bytes: i64 = db.query_row(
        "SELECT COALESCE(SUM(bytes),0) FROM clips WHERE folder=?1 AND trash=0 AND available=1",
        [folder],
        |r| r.get(0),
    )?;
    let over = bytes - budget * 1_048_576;
    if over <= 0 {
        return Ok(0);
    }
    // The limit concerns actively retained data. Moving an item to Trash
    // does not free physical space. The UI shows both byte counts.
    let moved=db.execute("WITH eligible AS (
        SELECT id,COALESCE(SUM(bytes) OVER (ORDER BY changed,id ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING),0) AS prior
        FROM clips WHERE folder=?1 AND origin='replay' AND available AND NOT trash AND NOT favorite AND NOT protected
        ) UPDATE clips SET trash=1,revision=revision+1 WHERE id IN (SELECT id FROM eligible WHERE prior<?2)",
        params![folder,over])?;
    Ok(moved as u64)
}
