//! A short-lived, two-step picker. Only the chosen installation is searched
//! for executables. The UI can send back a token, never a path or a command.
mod installed;
use super::*;
use crate::library::{file_info, local_directory, open_file};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::JoinHandle,
};

#[derive(Clone)]
struct Game {
    name: String,
    store: &'static str,
    folder: PathBuf,
    launch: Option<PathBuf>,
}

enum Page {
    Installed(Vec<Game>),
    Files(Game, Vec<Executable>),
}

struct Executable {
    path: PathBuf,
    identity: Vec<u8>,
}

struct Scan {
    job: JoinHandle<Page>,
    cancel: Arc<AtomicBool>,
}
impl Drop for Library {
    fn drop(&mut self) {
        self.clear();
    }
}

#[derive(Default)]
pub(super) struct Library {
    first: u64,
    page: Option<Page>,
    scan: Option<Scan>,
}

impl Library {
    pub fn clear(&mut self) {
        self.page = None;
        if let Some(scan) = &self.scan {
            scan.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn index(&self, token: u64) -> Option<usize> {
        token.checked_sub(self.first)?.try_into().ok()
    }

    pub fn discover(&mut self, token: Option<u64>) -> Result<()> {
        ensure!(self.scan.is_none(), "Wait for game discovery");
        let selection = match token {
            None => None,
            Some(id) => {
                let Some(Page::Installed(list)) = &self.page else {
                    anyhow::bail!("Refresh the games list")
                };
                let game = list
                    .get(self.index(id).context("Select a game")?)
                    .context("Select a game")?;
                Some(game.clone())
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let job = std::thread::Builder::new()
            .name("installed-games".into())
            .spawn(move || {
                if let Some(game) = selection {
                    let files = executables(&game, &stop);
                    Page::Files(game, files)
                } else {
                    Page::Installed(installed::read(&stop))
                }
            })?;
        self.page = None;
        self.scan = Some(Scan { job, cancel });
        Ok(())
    }

    pub fn delay(&self) -> Option<Duration> {
        self.scan.as_ref().map(|_| Duration::from_millis(100))
    }

    pub fn poll(&mut self) -> Result<bool> {
        if !self.scan.as_ref().is_some_and(|s| s.job.is_finished()) {
            return Ok(false);
        }
        let scan = self.scan.take().context("Game scan unavailable")?;
        let page = scan
            .job
            .join()
            .map_err(|_| anyhow::anyhow!("Game discovery interrupted"))?;
        if !scan.cancel.load(Ordering::Relaxed) {
            self.replace(page)?;
        }
        Ok(true)
    }

    fn replace(&mut self, page: Page) -> Result<()> {
        // Every page holds fewer than 1024 entries. Closing the picker never
        // recycles a stale selection from a previous page.
        self.first = self
            .first
            .checked_add(1024)
            .context("Game selection limit")?;
        self.page = Some(page);
        Ok(())
    }

    pub fn image(&self, token: u64) -> Result<String> {
        let Some(Page::Files(game, files)) = &self.page else {
            anyhow::bail!("Select the game executable again")
        };
        let selected = files
            .get(self.index(token).context("Select an executable")?)
            .context("Select an executable")?;
        let path = &selected.path;
        // Keep the read handle open while resolving the stored spelling. A
        // launcher update between selection and consent requires a rescan.
        let file = open_exe(&game.folder, path)?;
        ensure!(
            file_info(&file)?.0 == selected.identity,
            "Game executable changed. Refresh the games list"
        );
        // Epic also writes forward slashes and lower-case drive letters.
        // Store the OS spelling used by QueryFullProcessImageNameW.
        let native = path.canonicalize()?;
        let native = native.to_str().context("Invalid game path")?;
        Ok(native.strip_prefix(r"\\?\").unwrap_or(native).to_owned())
    }

    pub fn view(&self) -> Value {
        if self
            .scan
            .as_ref()
            .is_some_and(|s| !s.cancel.load(Ordering::Relaxed))
        {
            return json!({"loading":true});
        }
        let token = |i: usize| self.first + i as u64;
        match &self.page {
            Some(Page::Installed(list)) => json!({"items":list.iter().enumerate().map(|(i,g)|
                json!({"token":token(i),"name":g.name,"store":g.store})).collect::<Vec<_>>()}),
            Some(Page::Files(game, files)) => {
                json!({"name":game.name,"files":files.iter().enumerate().map(|(i,file)|
                json!({"token":token(i),"app":file.path.strip_prefix(&game.folder).ok()})).collect::<Vec<_>>()})
            }
            None => Value::Null,
        }
    }
}

fn open_exe(root: &Path, path: &Path) -> Result<std::fs::File> {
    ensure!(
        path.starts_with(root)
            && path
                .to_str()
                .is_some_and(|s| s.encode_utf16().count() < 2048)
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe")),
        "Game executable unavailable"
    );
    crate::worker::check_path(path)?;
    local_directory(path.parent().context("Missing game folder")?)?;
    open_file(path, false)
}

fn executable(root: &Path, path: &Path) -> Option<Executable> {
    let file = open_exe(root, path).ok()?;
    Some(Executable {
        path: path.to_owned(),
        identity: file_info(&file).ok()?.0,
    })
}

fn executables(game: &Game, stop: &AtomicBool) -> Vec<Executable> {
    let mut list = Vec::new();
    if let Some(launch) = &game.launch {
        if let Some(file) = executable(&game.folder, launch) {
            list.push(file);
        }
    }
    let mut queue = VecDeque::from([(game.folder.clone(), 0)]);
    let mut budget = 4096;
    for _ in 0..48 {
        let Some((dir, depth)) = queue.pop_front() else {
            break;
        };
        if stop.load(Ordering::Relaxed) || budget == 0 || list.len() >= 40 {
            break;
        }
        let Ok(dir) = local_directory(&dir) else {
            continue;
        };
        let Ok(entries) = dir.read_dir() else {
            continue;
        };
        for entry in entries.take(budget) {
            budget -= 1;
            if stop.load(Ordering::Relaxed) || list.len() >= 40 {
                break;
            }
            let Ok(entry) = entry else { continue };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_file() {
                if let Some(file) = executable(&game.folder, &path) {
                    if !list.iter().any(|f| f.identity == file.identity) {
                        list.push(file);
                    }
                }
            } else if kind.is_dir() && depth < 5 && queue.len() < 48 {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                match name.as_str() {
                    "content" | "data" | "assets" | "_commonredist" | "engine" | "movies"
                    | "saves" => (),
                    "bin" | "binaries" | "win64" | "x64" | "win32" | "game" => {
                        queue.push_front((path, depth + 1))
                    }
                    _ => queue.push_back((path, depth + 1)),
                }
            }
        }
    }
    list
}

#[cfg(test)]
mod tests;
