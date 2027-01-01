//! Read local launcher manifests only on a user-initiated refresh. No client
//! login, shell launches, account data, icon downloads or volume crawling.
use super::*;
use windows::{core::w, Win32::System::Registry::*};

const MAX_GAMES: usize = 256;
const MAX_MANIFEST: u64 = 256 * 1024;

fn steam_root() -> Option<PathBuf> {
    let mut buffer = [0u16; 2048];
    let mut bytes = size_of_val(&buffer) as u32;
    // SAFETY: RegGetValueW queries only the Steam installation setting.
    // The writable buffer is sized in bytes and is live until return.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Valve\\Steam"),
            w!("SteamPath"),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
        .ok()
        .ok()?;
    }
    let end = buffer.iter().position(|&n| n == 0)?;
    Some(PathBuf::from(String::from_utf16(&buffer[..end]).ok()?))
}

fn manifest(path: &Path) -> Option<String> {
    let mut text = String::new();
    open_file(path, false)
        .ok()?
        .take(MAX_MANIFEST + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= MAX_MANIFEST).then_some(text)
}

// Steam emits the installation fields as quoted pairs, one per line.
// Ignore nested objects and unsupported syntax instead of interpreting them.
fn pairs(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|line| {
        let line = line.trim().strip_prefix('"')?;
        let (key, rest) = line.split_once('"')?;
        let value = rest.trim().strip_prefix('"')?.strip_suffix('"')?;
        (!value.contains('"') && !value.is_empty()).then_some((key, value))
    })
}

fn steam(text: &str, apps: &Path) -> Option<Game> {
    let field = |key| pairs(text).find_map(|(k, v)| k.eq_ignore_ascii_case(key).then_some(v));
    let install = field("installdir")?;
    if install.contains(['/', '\\', ':', '\0']) || matches!(install, "." | "..") {
        return None;
    }
    let folder = local_directory(&apps.join("common").join(install)).ok()?;
    Some(Game {
        name: field("name")?.to_owned(),
        store: "Steam",
        folder,
        launch: None,
    })
}

fn epic(text: &str) -> Option<Game> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Item {
        display_name: String,
        install_location: PathBuf,
        launch_executable: PathBuf,
        #[serde(default, rename = "bIsIncompleteInstall")]
        incomplete: bool,
    }
    let item: Item = serde_json::from_str(text).ok()?;
    if item.incomplete
        || !item
            .launch_executable
            .components()
            .all(|p| matches!(p, std::path::Component::Normal(_)))
        || item.launch_executable.as_os_str().is_empty()
    {
        return None;
    }
    let folder = local_directory(&item.install_location).ok()?;
    let launch = folder.join(item.launch_executable);
    open_exe(&folder, &launch).ok()?;
    Some(Game {
        name: item.display_name,
        store: "Epic Games",
        folder,
        launch: Some(launch),
    })
}

pub(super) fn read(stop: &AtomicBool) -> Vec<Game> {
    let root = steam_root()
        .or_else(|| std::env::var_os("ProgramFiles(x86)").map(|d| PathBuf::from(d).join("Steam")));
    let epic = std::env::var_os("ProgramData")
        .map(|d| PathBuf::from(d).join(r"Epic\EpicGamesLauncher\Data\Manifests"));
    catalog(root, epic, stop)
}

pub(super) fn catalog(
    root: Option<PathBuf>,
    epic_dir: Option<PathBuf>,
    stop: &AtomicBool,
) -> Vec<Game> {
    let mut locations = Vec::new();
    if let Some(dir) = epic_dir.and_then(|d| local_directory(&d).ok()) {
        locations.push((dir, false));
    }
    if let Some(apps) = root.and_then(|d| local_directory(&d.join("steamapps")).ok()) {
        let text = manifest(&apps.join("libraryfolders.vdf")).unwrap_or_default();
        locations.push((apps, true));
        for (_, value) in pairs(&text)
            .filter(|(k, _)| k.eq_ignore_ascii_case("path"))
            .take(12)
        {
            if stop.load(Ordering::Relaxed) {
                return Vec::new();
            }
            let root = PathBuf::from(value.replace(r"\\", r"\"));
            if let Ok(dir) = local_directory(&root.join("steamapps")) {
                if !locations.iter().any(|(d, _)| *d == dir) {
                    locations.push((dir, true));
                }
            }
        }
    }
    let mut list = Vec::<Game>::new();
    let mut budget = 512;
    for (dir, is_steam) in locations {
        let Ok(entries) = dir.read_dir() else {
            continue;
        };
        for file in entries.take(1024).flatten() {
            if stop.load(Ordering::Relaxed) || list.len() >= MAX_GAMES || budget == 0 {
                break;
            }
            let name = file.file_name().to_string_lossy().to_ascii_lowercase();
            let supported = if is_steam {
                name.starts_with("appmanifest_") && name.ends_with(".acf")
            } else {
                name.ends_with(".item")
            };
            if !supported {
                continue;
            }
            budget -= 1;
            let Some(text) = manifest(&file.path()) else {
                continue;
            };
            let game = if is_steam {
                steam(&text, &dir)
            } else {
                epic(&text)
            };
            if let Some(mut game) = game {
                game.name = game
                    .name
                    .trim()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(80)
                    .collect();
                if !game.name.is_empty() && !list.iter().any(|g| g.folder == game.folder) {
                    list.push(game);
                }
            }
        }
    }
    list.sort_by_cached_key(|g| g.name.to_lowercase());
    list
}
