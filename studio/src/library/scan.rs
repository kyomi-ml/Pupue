use super::{
    files,
    store::{put, Catalog},
};
use anyhow::{ensure, Result};
use serde::Serialize;
use std::fs::ReadDir;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Default, Clone, Serialize)]
pub struct Progress {
    pub running: bool,
    pub scanned: u64,
    pub indexed: u64,
    pub skipped: u64,
    pub stopped: bool,
    pub failed: bool,
}
pub struct Scan {
    dir: PathBuf,
    items: ReadDir,
    folder: i64,
    generation: i64,
    complete: bool,
}
impl Scan {
    pub fn start(db: &Catalog, folder: i64) -> Result<Self> {
        let dir = files::directory(&db.folder_path(folder)?)?;
        let items = dir.read_dir()?;
        let generation = db.db.query_row(
            "UPDATE folders SET generation=generation+1 WHERE id=?1 RETURNING generation",
            [folder],
            |r| r.get(0),
        )?;
        Ok(Self {
            dir,
            items,
            folder,
            generation,
            complete: true,
        })
    }
    /// One short transaction at a time. Stop, pause, playback, search and
    /// incoming completed clips need not wait for a whole disk scan.
    pub fn step(&mut self, db: &mut Catalog, p: &mut Progress) -> Result<bool> {
        let now = Instant::now();
        ensure!(
            files::directory(&self.dir)? == self.dir,
            "Clip directory changed during scan"
        );
        let tx = db.db.transaction()?;
        let mut next = p.clone();
        let mut finished = false;
        for i in 0..64 {
            if i > 0 && now.elapsed() >= Duration::from_millis(28) {
                break;
            }
            let Some(entry) = self.items.next() else {
                finished = true;
                break;
            };
            let Ok(entry) = entry else {
                self.complete = false;
                next.skipped += 1;
                continue;
            };
            let Some(file) = entry.file_name().to_str().map(str::to_owned) else {
                next.skipped += 1;
                continue;
            };
            if !files::accepted(&file) {
                continue;
            }
            next.scanned += 1;
            match files::scan_file(&self.dir, &file) {
                Ok(item) => {
                    put(&tx, self.folder, self.generation, &item, "import")?;
                    next.indexed += 1;
                }
                Err(err) => {
                    // A sharing violation during another application's write
                    // does not establish that the previously indexed file vanished.
                    if err.downcast_ref::<std::io::Error>().is_some_and(|e| {
                        matches!(
                            e.kind(),
                            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::WouldBlock
                        ) || matches!(e.raw_os_error(), Some(32 | 33))
                    }) {
                        tx.execute("UPDATE clips SET seen=?1 WHERE folder=?2 AND file_key=?3 AND available=1",rusqlite::params![self.generation,self.folder,file.to_lowercase()])?;
                    }
                    next.skipped += 1;
                }
            }
        }
        if finished {
            // A cancellation, enumeration failure or removed drive must not
            // mark unseen rows as missing. Never erase tags or user titles.
            let current: i64 = tx.query_row(
                "SELECT generation FROM folders WHERE id=?1",
                [self.folder],
                |r| r.get(0),
            )?;
            ensure!(
                current == self.generation && files::directory(&self.dir)? == self.dir,
                "Rescan interrupted"
            );
            if self.complete {
                tx.execute("UPDATE clips SET available=0,revision=revision+1 WHERE folder=?1 AND available=1 AND seen<>?2",
                    [self.folder,self.generation])?;
            }
            next.failed = !self.complete;
            next.running = false;
        }
        tx.commit()?;
        *p = next;
        Ok(finished)
    }
}
