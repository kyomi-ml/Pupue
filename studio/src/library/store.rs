use anyhow::{ensure, Context, Result};
use chrono::{Local, NaiveDate, TimeZone};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::files::{self, Entry};

pub struct Catalog {
    pub db: Connection,
}
pub const PAGE: i64 = 24;
pub const MAX_FOLDERS: i64 = 128;

#[derive(Default, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Query {
    pub text: String,
    pub game: String,
    pub tag: String,
    pub album: String,
    pub folder: Option<i64>,
    pub day: String,
    pub favorites: bool,
    pub trash: bool,
    pub replays: bool,
    pub largest: bool,
    pub offset: i64,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Changes {
    pub title: String,
    pub game: String,
    pub tags: Vec<String>,
    pub albums: Vec<String>,
    pub favorite: bool,
    pub protected: bool,
}

fn clean(value: &str, limit: usize) -> Result<&str> {
    let v = value.trim();
    ensure!(
        v.chars().count() <= limit && !v.chars().any(|c| c.is_control()),
        "Invalid name or filter"
    );
    Ok(v)
}
fn local_day(day: &str) -> Result<(i64, i64)> {
    if day.is_empty() {
        return Ok((0, i64::MAX));
    }
    let date = NaiveDate::parse_from_str(day, "%Y-%m-%d").context("Choose a calendar date")?;
    let midnight = |d: NaiveDate| -> Result<i64> {
        let dt = d.and_hms_opt(0, 0, 0).context("Invalid date")?;
        Ok(Local
            .from_local_datetime(&dt)
            .earliest()
            .context("Unknown local time")?
            .timestamp_millis())
    };
    Ok((
        midnight(date)?,
        midnight(date.succ_opt().context("Invalid date")?)?,
    ))
}
fn labels(items: &[String]) -> Result<Vec<&str>> {
    ensure!(items.len() <= 16, "Select at most 16 names");
    let mut names = vec![];
    let mut keys = std::collections::BTreeSet::new();
    for item in items {
        let name = clean(item, 48)?;
        ensure!(
            !name.is_empty() && !name.contains(','),
            "Invalid tag or album"
        );
        if keys.insert(name.to_lowercase()) {
            names.push(name);
        }
    }
    Ok(names)
}
fn path_text(p: &Path) -> Result<&str> {
    p.to_str().context("This folder name cannot be displayed")
}
impl Catalog {
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let db =
            Connection::open(dir.join("clips-v1.sqlite3")).context("Open the local clip index")?;
        db.busy_timeout(Duration::from_secs(2))?;
        let schema: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        ensure!(
            (0..=1).contains(&schema),
            "The clip index belongs to a newer version"
        );
        db.execute_batch("PRAGMA foreign_keys=ON;
          PRAGMA trusted_schema=OFF;
          PRAGMA journal_mode=WAL;
          PRAGMA synchronous=FULL;
          PRAGMA wal_autocheckpoint=96;
          PRAGMA cache_size=-1536;
          PRAGMA temp_store=FILE;
          PRAGMA mmap_size=0;
          BEGIN IMMEDIATE;
          CREATE TABLE IF NOT EXISTS folders(
            id INTEGER PRIMARY KEY,
            root TEXT NOT NULL,
            key TEXT NOT NULL UNIQUE,
            generation INTEGER NOT NULL DEFAULT 0,
            quota_mib INTEGER NOT NULL DEFAULT 0
          ) STRICT;
          CREATE TABLE IF NOT EXISTS clips(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            folder INTEGER NOT NULL REFERENCES folders(id),
            file TEXT NOT NULL, file_key TEXT NOT NULL,
            signature BLOB NOT NULL, owner BLOB NOT NULL, bytes INTEGER NOT NULL, changed INTEGER NOT NULL,
            duration INTEGER NOT NULL DEFAULT 0, markers INTEGER NOT NULL DEFAULT 0,
            origin TEXT NOT NULL, title TEXT NOT NULL, game TEXT NOT NULL DEFAULT '',
            game_key TEXT NOT NULL DEFAULT '', search TEXT NOT NULL,
            favorite INTEGER NOT NULL DEFAULT 0, protected INTEGER NOT NULL DEFAULT 1,
            trash INTEGER NOT NULL DEFAULT 0, available INTEGER NOT NULL DEFAULT 1,
            seen INTEGER NOT NULL, revision INTEGER NOT NULL DEFAULT 1,
            UNIQUE(folder,file_key,signature)
          ) STRICT;
          CREATE INDEX IF NOT EXISTS recent ON clips(trash,changed DESC,id DESC);
          CREATE INDEX IF NOT EXISTS usage ON clips(folder,available,trash);
          CREATE TABLE IF NOT EXISTS labels(
            clip INTEGER NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
            is_album INTEGER NOT NULL, label TEXT NOT NULL, key TEXT NOT NULL,
            PRIMARY KEY(clip,is_album,key)
          ) STRICT;
          CREATE INDEX IF NOT EXISTS label ON labels(is_album,key,clip);
          CREATE TABLE IF NOT EXISTS compact_v1(
            id INTEGER PRIMARY KEY CHECK(id=1), settings TEXT NOT NULL
          ) STRICT;
          PRAGMA user_version=1;
          COMMIT;")?;
        Ok(Self { db })
    }

    pub fn folder(&self, root: &Path) -> Result<i64> {
        let path = path_text(root)?;
        let key = path.to_lowercase();
        if let Some(id) = self
            .db
            .query_row("SELECT id FROM folders WHERE key=?1", [&key], |r| {
                r.get::<_, i64>(0)
            })
            .optional()?
        {
            return Ok(id);
        }
        ensure!(
            self.db
                .query_row("SELECT COUNT(*) FROM folders", [], |r| r.get::<_, i64>(0))?
                < MAX_FOLDERS,
            "The clip folder limit was reached"
        );
        self.db.execute(
            "INSERT INTO folders(root,key) VALUES (?1,?2)",
            params![path, key],
        )?;
        Ok(self.db.last_insert_rowid())
    }

    pub fn folder_path(&self, id: i64) -> Result<PathBuf> {
        let s: String = self
            .db
            .query_row("SELECT root FROM folders WHERE id=?1", [id], |r| r.get(0))
            .context("Unknown clip folder")?;
        Ok(PathBuf::from(s))
    }
    pub fn relocate(&self, id: i64, new: &Path) -> Result<()> {
        let old = self.folder_path(id)?;
        let new = files::directory(new)?;
        ensure!(old != new, "Choose a different folder");
        ensure!(
            !old.try_exists()?,
            "The old folder still exists. Import a copy separately."
        );
        // Match a previously indexed file in the new folder before rebinding.
        let mut stmt=self.db.prepare("SELECT file,signature FROM clips WHERE folder=?1 ORDER BY available DESC, changed DESC LIMIT 256")?;
        let mut rows = stmt.query([id])?;
        let mut matched = false;
        while let Some(r) = rows.next()? {
            let name = r.get::<_, String>(0)?;
            let signature = r.get::<_, Vec<u8>>(1)?;
            if files::matches(&new, &name, &signature).is_ok() {
                matched = true;
                break;
            }
        }
        ensure!(matched, "No matching recording in this folder");
        drop(rows);
        drop(stmt);
        let path = path_text(&new)?;
        let tx = self.db.unchecked_transaction()?;
        tx.execute(
            "UPDATE folders SET root=?1,key=?2 WHERE id=?3",
            params![path, path.to_lowercase(), id],
        )?;
        // Cross-volume copies lose deletion rights, even for identical samples.
        tx.execute("UPDATE clips SET available=0, protected=1, origin='import', owner=x'', revision=revision+1 WHERE folder=?1",[id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn ingest(&mut self, entry: Entry, origin: &str) -> Result<i64> {
        self.ingest_game(entry, origin, None)
    }
    pub fn ingest_game(&mut self, entry: Entry, origin: &str, game: Option<&str>) -> Result<i64> {
        let root = self.folder(&entry.root)?;
        let generation =
            self.db
                .query_row("SELECT generation FROM folders WHERE id=?1", [root], |r| {
                    r.get(0)
                })?;
        let tx = self.db.transaction()?;
        let id = put(&tx, root, generation, &entry, origin)?;
        if let Some(game) = game {
            let name = clean(game, 80)?;
            tx.execute(
                "UPDATE clips SET game=?1,game_key=?2,search=search||' '||?2,revision=revision+1
                WHERE id=?3 AND game='' AND origin IN ('recording','replay')",
                params![name, name.to_lowercase(), id],
            )?;
        }
        if origin == "replay" {
            super::quota::apply(&tx, root)?;
        }
        tx.commit()?;
        Ok(id)
    }
    pub fn query(&self, q: Query) -> Result<Value> {
        ensure!((0..=10_000_000).contains(&q.offset), "Invalid clip page");
        let (from, until) = local_day(&q.day)?;
        let search = clean(&q.text, 160)?.to_lowercase();
        let game = clean(&q.game, 80)?.to_lowercase();
        let tag = clean(&q.tag, 48)?.to_lowercase();
        let album = clean(&q.album, 48)?.to_lowercase();
        let folder = q.folder.unwrap_or(0);
        let condition=" FROM clips c WHERE trash=?1 AND (NOT ?2 OR favorite)
            AND (?3=0 OR folder=?3) AND changed>=?4 AND changed<?5
            AND (?6='' OR game_key=?6)
            AND (?7='' OR instr(search,?7)>0)
            AND (?8='' OR EXISTS(SELECT 1 FROM labels l WHERE l.clip=c.id AND is_album=0 AND l.key=?8))
            AND (?9='' OR EXISTS(SELECT 1 FROM labels l WHERE l.clip=c.id AND is_album=1 AND l.key=?9))
            AND (NOT ?10 OR origin='replay')";
        let filters = params![
            q.trash,
            q.favorites,
            folder,
            from,
            until,
            game,
            search,
            tag,
            album,
            q.replays
        ];
        let count: i64 =
            self.db
                .query_row(&format!("SELECT count(*){condition}"), filters, |r| {
                    r.get(0)
                })?;
        let offset = q.offset.min((count.saturating_sub(1) / PAGE) * PAGE);
        let order = if q.largest {
            "bytes DESC, changed DESC, c.id DESC"
        } else {
            "changed DESC, c.id DESC"
        };
        let sql = format!(
            "SELECT c.id,folder,file,bytes,changed,duration,markers,origin,title,game,
            favorite,protected,trash,available,revision {condition}
            ORDER BY {order} LIMIT {PAGE} OFFSET {offset}"
        );
        let mut stmt = self.db.prepare(&sql)?;
        let mut rows = stmt.query(filters)?;
        let mut names = self
            .db
            .prepare("SELECT is_album,label FROM labels WHERE clip=?1 ORDER BY key")?;
        let mut items = vec![];
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let mut tags = vec![];
            let mut albums = vec![];
            let mut label_rows = names.query([id])?;
            while let Some(l) = label_rows.next()? {
                let name: String = l.get(1)?;
                if l.get::<_, bool>(0)? {
                    albums.push(name);
                } else {
                    tags.push(name);
                }
            }
            items.push(json!({"id":id,"folder":r.get::<_,i64>(1)?,"file":r.get::<_,String>(2)?,
                "bytes":r.get::<_,i64>(3)?,"changed":r.get::<_,i64>(4)?,"duration":r.get::<_,i64>(5)?,
                "markers":r.get::<_,i64>(6)?,"origin":r.get::<_,String>(7)?,"title":r.get::<_,String>(8)?,
                "game":r.get::<_,String>(9)?,"favorite":r.get::<_,bool>(10)?,"protected":r.get::<_,bool>(11)?,
                "trash":r.get::<_,bool>(12)?,"available":r.get::<_,bool>(13)?,
                "revision":r.get::<_,i64>(14)?,"tags":tags,"albums":albums}));
        }
        let mut folders = vec![];
        let mut stmt = self.db.prepare(
            "SELECT f.id, f.root, f.quota_mib,
            COALESCE(SUM(CASE WHEN c.available THEN c.bytes ELSE 0 END),0),
            COALESCE(SUM(CASE WHEN c.trash AND c.available THEN c.bytes ELSE 0 END),0)
            FROM folders f LEFT JOIN clips c ON f.id=c.folder GROUP BY f.id ORDER BY f.key",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            folders.push(json!({"id":r.get::<_,i64>(0)?,"root":r.get::<_,String>(1)?,
                "quota":r.get::<_,i64>(2)?,"bytes":r.get::<_,i64>(3)?,"trash":r.get::<_,i64>(4)?}));
        }
        let choices = |sql: &str| -> Result<Vec<String>> {
            let mut s = self.db.prepare(sql)?;
            let values = s
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?;
            Ok(values)
        };
        let albums = choices(
            "SELECT min(label) FROM labels WHERE is_album=1 GROUP BY key ORDER BY key LIMIT 128",
        )?;
        let tags = choices(
            "SELECT min(label) FROM labels WHERE is_album=0 GROUP BY key ORDER BY key LIMIT 128",
        )?;
        let games=choices("SELECT min(game) FROM clips WHERE game<>'' GROUP BY game_key ORDER BY game_key LIMIT 128")?;
        Ok(
            json!({"items":items,"total":count,"offset":offset,"limit":PAGE,"folders":folders,"albums":albums,"tags":tags,"games":games}),
        )
    }

    pub fn edit(&mut self, id: i64, revision: i64, changes: &Changes) -> Result<()> {
        let title = clean(&changes.title, 160)?;
        ensure!(!title.is_empty(), "Choose a title");
        let game = clean(&changes.game, 80)?;
        let tags = labels(&changes.tags)?;
        let albums = labels(&changes.albums)?;
        let tx = self.db.transaction()?;
        let (file, origin): (String, String) =
            tx.query_row("SELECT file,origin FROM clips WHERE id=?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        let search = format!(
            "{title} {file} {game} {} {}",
            tags.join(" "),
            albums.join(" ")
        )
        .to_lowercase();
        let locked = changes.protected || origin == "import";
        let changed = tx.execute(
            "UPDATE clips SET title=?1,game=?2,game_key=?3,search=?4,favorite=?5,protected=?6,
          revision=revision+1 WHERE id=?7 AND revision=?8 AND trash=0",
            params![
                title,
                game,
                game.to_lowercase(),
                search,
                changes.favorite,
                locked,
                id,
                revision
            ],
        )?;
        ensure!(changed == 1, "Clip changed. Refresh the list.");
        tx.execute("DELETE FROM labels WHERE clip=?1", [id])?;
        for (album, list) in [(false, tags), (true, albums)] {
            for label in list {
                tx.execute(
                    "INSERT INTO labels VALUES(?1,?2,?3,?4)",
                    params![id, album, label, label.to_lowercase()],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn trash(&self, id: i64, revision: i64, removed: bool) -> Result<()> {
        ensure!(self.db.execute("UPDATE clips SET trash=?1,revision=revision+1 WHERE id=?2 AND revision=?3 AND trash<>?1",
            params![removed,id,revision])?==1,"Clip changed. Refresh the list.");
        Ok(())
    }

    pub fn read(&self, id: i64) -> Result<std::fs::File> {
        let (root,name,identity):(String,String,Vec<u8>)=self.db.query_row(
            "SELECT root,file,signature FROM clips c JOIN folders f ON f.id=c.folder WHERE c.id=?1 AND c.available AND NOT c.trash",
            [id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).context("Clip unavailable")?;
        files::matches(Path::new(&root), &name, &identity)
    }
}
pub fn put(
    tx: &Transaction<'_>,
    root: i64,
    generation: i64,
    entry: &Entry,
    kind: &str,
) -> Result<i64> {
    let file = &entry.file;
    let key = file.to_lowercase();
    let sig = entry.signature.as_slice();
    tx.execute("UPDATE clips SET available=0,revision=revision+1 WHERE folder=?1 AND file_key=?2 AND available AND signature<>?3",params![root,key,sig])?;
    let title = Path::new(file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Clip")
        .chars()
        .take(160)
        .collect::<String>();
    let search = format!("{title} {file}").to_lowercase();
    let protected = kind != "replay";
    let owner = if kind == "import" {
        &[][..]
    } else {
        entry.identity.as_slice()
    };
    let id=tx.query_row("INSERT INTO clips(folder,file,file_key,signature,bytes,changed,duration,markers,
        origin,title,search,protected,seen,owner) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
        ON CONFLICT(folder,file_key,signature) DO UPDATE SET available=1,seen=excluded.seen,
        duration=max(duration,excluded.duration),markers=excluded.markers,changed=excluded.changed,
        revision=revision+(NOT available)
        RETURNING id", params![root,file,key,sig,entry.bytes,entry.changed,entry.duration,entry.markers,kind,title,search,protected,generation,owner],|r|r.get(0))?;
    Ok(id)
}
