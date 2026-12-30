use super::{Book, Edit};
use anyhow::{ensure, Context, Result};
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const MAX_BOOK: usize = 2 * 1024 * 1024;

#[derive(Debug)]
pub struct Store {
    dir: PathBuf,
    book: Book,
}

fn read(dir: &Path) -> Result<Book> {
    let f = match File::open(dir.join("scenes-v1.json")) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Book::default()),
        Err(e) => return Err(e.into()),
    };
    let mut bytes = Vec::new();
    f.take(MAX_BOOK as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_BOOK, "Scene file too large");
    let book: Book = serde_json::from_slice(&bytes)?;
    book.validate()?;
    Ok(book)
}

impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        Ok(Self {
            dir: dir.to_owned(),
            book: read(dir)?,
        })
    }
    pub fn book(&self) -> &Book {
        &self.book
    }
    pub fn save(&mut self, expected: u64, edit: Edit) -> Result<()> {
        ensure!(
            expected == self.book.revision,
            "Reopen the scene before editing"
        );
        let mut next = self.book.clone();
        next.change(edit)?;
        self.commit(expected, next)
    }
    pub(crate) fn commit(&mut self, expected: u64, next: Book) -> Result<()> {
        ensure!(
            expected == self.book.revision && expected.checked_add(1) == Some(next.revision),
            "Reopen the scene collection"
        );
        next.validate()?;
        let bytes = serde_json::to_vec(&next)?;
        ensure!(bytes.len() <= MAX_BOOK, "Scene file too large");
        std::fs::create_dir_all(&self.dir)?;
        // A separate handle with no sharing serializes compare and replace
        // across app instances, including the first save. Windows closes it on exit.
        let _lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(self.dir.join("scenes-v1.lock"))
            .context("Scene file is busy")?;
        ensure!(
            read(&self.dir)? == self.book,
            "Reopen the scene before editing"
        );
        let mut tmp = tempfile::NamedTempFile::new_in(&self.dir)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        tmp.persist(self.dir.join("scenes-v1.json"))?;
        self.book = next;
        Ok(())
    }
}
