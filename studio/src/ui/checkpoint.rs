//! Offline profile backups. Only the local media catalog and declarative
//! settings travel with the profile. No device activation or token loading.
use anyhow::{ensure, Result};
use rusqlite::{
    backup::{Backup, StepResult},
    Connection, OpenFlags,
};
use std::path::Path;
use std::time::{Duration, Instant};

pub const DATABASE: &str = "clips-v1.sqlite3";
pub const MAX_DB_BYTES: u64 = 512 * 1024 * 1024;
pub const SETTINGS: [(&str, u64); 3] = [
    ("capture-v1.json", 65535),
    ("recording-rules-v1.json", 128 * 1024),
    ("scenes-v1.json", 2 * 1024 * 1024),
];

pub fn check_settings(dir: &Path) -> Result<()> {
    super::model::Preferences::load(&dir.join(SETTINGS[0].0))?;
    super::rules::Book::load(&dir.join(SETTINGS[1].0))?;
    crate::scenes::Store::open(dir)?;
    Ok(())
}

fn inspect(db: &Connection) -> Result<()> {
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA cache_size=-1536")?;
    let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    ensure!((0..=1).contains(&version), "Unsupported catalog version");
    let bytes: i64 = db.query_row(
        "SELECT page_count * page_size FROM pragma_page_count, pragma_page_size",
        [],
        |row| row.get(0),
    )?;
    ensure!(
        (0..=MAX_DB_BYTES as i64).contains(&bytes),
        "Catalog exceeds backup size limit"
    );
    Ok(())
}

pub fn validate_catalog(path: &Path) -> Result<()> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    inspect(&db)?;
    let result: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    ensure!(result == "ok", "Invalid catalog backup");
    Ok(())
}

/// Pin a read transaction so concurrently committed WAL frames cannot
/// change the snapshot halfway through copying. The output is a new file.
pub fn copy_catalog(source: &Path, destination: &Path) -> Result<()> {
    let src = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    src.busy_timeout(Duration::from_secs(2))?;
    src.execute_batch("BEGIN")?;
    inspect(&src)?;
    std::fs::File::create_new(destination)?;
    let mut dst = Connection::open_with_flags(destination, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let deadline = Instant::now() + Duration::from_secs(20);
    {
        let job = Backup::new(&src, &mut dst)?;
        loop {
            match job.step(256)? {
                StepResult::Done => break,
                StepResult::More => {}
                _ => std::thread::sleep(Duration::from_millis(10)),
            }
            ensure!(Instant::now() < deadline, "Catalog backup timed out");
        }
    }
    dst.execute_batch("PRAGMA journal_mode=DELETE;")?;
    drop(dst);
    validate_catalog(destination)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backup_includes_committed_projects_and_queued_export_without_wal_dependency() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join(DATABASE);
        let backup = dir.path().join("copy.db");
        let db = Connection::open(&source)?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
            CREATE TABLE edit_projects_v1(anchor INTEGER PRIMARY KEY,revision INTEGER);
            CREATE TABLE edit_queue_v1(owner INTEGER,revision INTEGER);
            INSERT INTO edit_projects_v1 VALUES (17,3); INSERT INTO edit_queue_v1 VALUES (17,3);
            BEGIN; DELETE FROM edit_queue_v1;",
        )?;
        copy_catalog(&source, &backup)?;
        db.execute_batch("COMMIT;")?;
        let conn = Connection::open_with_flags(backup, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let revision:i64=conn.query_row("SELECT q.revision FROM edit_queue_v1 q JOIN edit_projects_v1 p ON p.anchor=q.owner AND p.revision=q.revision",[], |r| r.get(0))?;
        assert_eq!(revision, 3);
        assert!(copy_catalog(&source, &dir.path().join("copy.db")).is_err());
        Ok(())
    }
}
