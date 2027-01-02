//! Optional capture rules. Match an exact local executable and only its
//! foreground window. Never activate an unrelated display or an audio device.
mod fullscreen;
mod games;
use super::{
    mixing::MixState,
    model::{Model, Preferences, Sound},
};
use crate::{
    capture::{Source, Target},
    convert::Crop,
    replay::Options,
    video::Video,
    wasapi::catalog::process_image,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows::Win32::UI::WindowsAndMessaging::*;

const LIMIT: u64 = 128 * 1024;
const INTERVAL: Duration = Duration::from_millis(350);
const MAX_RULES: usize = 32;

/// The editor can replace the snapshot without granting permission to start.
/// Apply it once and store it in the existing Rule fields.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    // Recording a whole session requires explicit null. A missing replay
    // field in a malformed edit must never turn a buffer into a recording.
    #[serde(deserialize_with = "Option::deserialize")]
    replay: Option<Options>,
    video: Option<Video>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Choices {
    pub name: String,
    pub delay: u32,
    pub away: u32,
    pub audio: bool,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    fullscreen: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    excluded: bool,
    #[serde(skip_serializing)]
    profile: Option<Profile>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    id: u32,
    image: String,
    choices: Choices,
    video: Video,
    gpu: Option<crate::gpu::Card>,
    crop: Option<Crop>,
    cursor: bool,
    replay: Option<Options>,
}

impl Rule {
    fn apply(&mut self, mut choices: Choices) {
        if let Some(profile) = choices.profile.take() {
            self.replay = profile.replay;
            if let Some(video) = profile.video {
                self.video = video;
            }
        }
        self.choices = choices;
    }

    fn enabled(&self) -> bool {
        self.choices.enabled && !self.choices.excluded
    }

    fn validate(&self) -> Result<()> {
        let c = &self.choices;
        let path = Path::new(&self.image);
        ensure!(
            self.id > 0
                && path.is_absolute()
                && !self.image.starts_with(r"\\")
                && self.image.len() <= 8192
                && path.file_name().is_some()
                && !self.image.contains('\0'),
            "Choose an application on a local disk"
        );
        ensure!(
            !c.name.trim().is_empty()
                && c.name.chars().count() <= 80
                && !c.name.chars().any(char::is_control),
            "Invalid application name"
        );
        ensure!(
            (1..=15).contains(&c.delay) && (c.away == 0 || (2..=120).contains(&c.away)),
            "Invalid activation or stop delay"
        );
        ensure!(
            !c.excluded || (!c.enabled && !c.audio),
            "An excluded game cannot start capture"
        );
        ensure!(c.profile.is_none(), "Unexpected game profile");
        self.video.validate()?;
        if let Some(opt) = self.replay {
            opt.validate_duration()?;
        }
        Ok(())
    }
    fn view(&self) -> Value {
        json!({"id":self.id,"app":Path::new(&self.image).file_name().and_then(|n|n.to_str()),
            "choices":self.choices,"video":self.video,"replay":self.replay,"cursor":self.cursor,
            "crop":self.crop,"gpu":self.gpu})
    }
}

#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Book {
    rules: Vec<Rule>,
}

impl Book {
    pub(super) fn load(file: &Path) -> Result<Self> {
        if !file.try_exists()? {
            return Ok(Self::default());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(file)?
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= LIMIT, "Rule file too large");
        let s: Self = serde_json::from_slice(&bytes)?;
        s.validate()?;
        Ok(s)
    }
    fn validate(&self) -> Result<()> {
        ensure!(self.rules.len() <= MAX_RULES, "Too many rules");
        for (i, r) in self.rules.iter().enumerate() {
            r.validate()?;
            ensure!(
                !self.rules[..i]
                    .iter()
                    .any(|a| a.id == r.id || a.image == r.image),
                "Duplicate capture rule"
            );
        }
        Ok(())
    }
    fn matching(&self, image: &str) -> Option<&Rule> {
        if self
            .rules
            .iter()
            .any(|r| r.choices.excluded && r.image.eq_ignore_ascii_case(image))
        {
            return None;
        }
        self.rules.iter().find(|r| r.enabled() && r.image == image)
    }
    fn save(&self, file: &Path) -> Result<()> {
        self.validate()?;
        let data = serde_json::to_vec_pretty(self)?;
        ensure!(data.len() as u64 <= LIMIT, "Too many application settings");
        let dir = file.parent().context("Missing settings directory")?;
        std::fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(&data)?;
        tmp.as_file().sync_all()?;
        tmp.persist(file)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Instance {
    pid: u32,
    born: u64,
}
impl Instance {
    fn exited(self) -> bool {
        use windows::Win32::{
            Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, FILETIME, WAIT_OBJECT_0},
            System::Threading::{
                GetProcessTimes, OpenProcess, WaitForSingleObject,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            },
        };
        // SAFETY: query this PID without waiting or acquiring control of it.
        // The handle remains open across both checks. Access errors keep the ban.
        unsafe {
            let handle = match OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                self.pid,
            ) {
                Ok(handle) => handle,
                Err(e) => return e.code() == ERROR_INVALID_PARAMETER.to_hresult(),
            };
            let mut created = FILETIME::default();
            let mut exit = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            let exited = WaitForSingleObject(handle, 0) == WAIT_OBJECT_0
                || GetProcessTimes(handle, &mut created, &mut exit, &mut kernel, &mut user).is_ok()
                    && (u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
                        != self.born;
            let _ = CloseHandle(handle);
            exited
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Match {
    instance: Instance,
    handle: usize,
    id: u32,
    // Used only to debounce movement between monitors, never as a target.
    monitor: Option<usize>,
}
impl Match {
    fn target(self) -> Target {
        Target::Window {
            handle: self.handle,
            pid: self.instance.pid,
        }
    }
    fn still_same(self) -> bool {
        self.target().check().is_ok()
            && process_image(self.instance.pid).is_ok_and(|(_, time)| time == self.instance.born)
    }
}

fn selected(target: Target) -> Result<(String, Instance, usize)> {
    let Target::Window { pid, handle } = target else {
        anyhow::bail!("Select a single application window first")
    };
    ensure!(pid != std::process::id(), "Use an external application");
    target.check()?;
    let (path, born) = process_image(pid)?;
    target.check()?;
    Ok((path, Instance { pid, born }, handle))
}

fn foreground(book: &Book) -> Option<Match> {
    // SAFETY: this copies IDs of a visible foreground HWND. It neither
    // activates the window nor reads its title, contents or input stream.
    let target = unsafe {
        let w = GetForegroundWindow();
        let mut pid = 0;
        if w.0.is_null()
            || !IsWindowVisible(w).as_bool()
            || IsIconic(w).as_bool()
            || GetWindowLongW(w, GWL_EXSTYLE) & WS_EX_TOOLWINDOW.0 as i32 != 0
            || GetWindowThreadProcessId(w, Some(&mut pid)) == 0
        {
            return None;
        }
        Target::Window {
            pid,
            handle: w.0 as _,
        }
    };
    matched_window(book, target)
}
fn matched_window(book: &Book, target: Target) -> Option<Match> {
    let (path, instance, handle) = selected(target).ok()?;
    let rule = book.matching(&path)?;
    let monitor = if rule.choices.fullscreen {
        Some(fullscreen::monitor(handle)?)
    } else {
        None
    };
    Some(Match {
        instance,
        handle,
        id: rule.id,
        monitor,
    })
}

// Monotonic time is injected so rapid focus reversals and process reuse
// are deterministic in the tests.
#[derive(Default)]
struct Schedule {
    candidate: Option<(Match, Instant)>,
    blocked: Vec<Instance>,
    saturated: bool,
    lost: Option<Instant>,
}
impl Schedule {
    fn reset(&mut self) {
        *self = Self::default();
    }
    fn suppress(&mut self, instance: Instance) {
        self.suppress_with(instance, Instance::exited);
    }
    fn suppress_with(&mut self, instance: Instance, exited: impl Fn(Instance) -> bool) {
        self.candidate = None;
        if self.saturated || self.blocked.contains(&instance) {
            return;
        }
        if self.blocked.len() >= MAX_RULES {
            self.blocked.retain(|&old| !exited(old));
        }
        // A live instance for which there is no slot must remain suppressed,
        // even after another process exits. Only an explicit rearm clears this.
        if self.blocked.len() >= MAX_RULES {
            self.saturated = true;
        } else {
            self.blocked.push(instance);
        }
    }
    fn ready(&mut self, next: Option<Match>, delay: u32, now: Instant) -> bool {
        let Some(m) = next.filter(|m| !self.saturated && !self.blocked.contains(&m.instance))
        else {
            self.candidate = None;
            return false;
        };
        match self.candidate {
            Some((old, since)) if old == m => {
                if now.saturating_duration_since(since) >= Duration::from_secs(delay.into()) {
                    self.candidate = None;
                    return true;
                }
            }
            _ => self.candidate = Some((m, now)),
        }
        false
    }
    fn stop(&mut self, active: Match, front: Option<Match>, away: u32, now: Instant) -> bool {
        if away == 0
            || front.is_some_and(|m| {
                m.instance == active.instance
                    && (active.monitor.is_none() || m.handle == active.handle)
            })
        {
            self.lost = None;
            return false;
        }
        let since = *self.lost.get_or_insert(now);
        now.saturating_duration_since(since) >= Duration::from_secs(away.into())
    }
}

// Temporary quality and source choices are never written over the user's
// manual setup. A rule cannot inherit a microphone, additional apps or a monitor.
struct Previous {
    hit: Match,
    prefs: Preferences,
    source: Option<Source>,
    crop: Option<Crop>,
    size: Option<(u32, u32)>,
    sound: Sound,
    mic: bool,
    mix: MixState,
    stopping: bool,
}

impl Previous {
    fn take(hit: Match, model: &mut Model, size: Option<(u32, u32)>) -> Self {
        Self {
            hit,
            prefs: model.prefs.clone(),
            source: model.source.take(),
            crop: model.crop.take(),
            size,
            sound: std::mem::take(&mut model.sound),
            mic: std::mem::take(&mut model.mic),
            mix: std::mem::take(&mut model.mix),
            stopping: false,
        }
    }
    fn restore(self, model: &mut Model, size: &mut Option<(u32, u32)>) {
        *size = self.size;
        model.source = self.source;
        model.prefs = self.prefs;
        model.crop = self.crop;
        model.sound = self.sound;
        model.mic = self.mic;
        model.mix = self.mix;
        model.game = None;
    }
}

pub(super) struct Watch {
    book: Book,
    path: PathBuf,
    valid: bool,
    schedule: Schedule,
    next: Instant,
    previous: Option<Previous>,
    initialized: bool,
    games: games::Library,
}
impl Watch {
    pub fn new(dir: &Path) -> Self {
        let path = dir.join("recording-rules-v1.json");
        let book = Book::load(&path);
        Self {
            path,
            valid: book.is_ok(),
            book: book.unwrap_or_default(),
            schedule: Schedule::default(),
            previous: None,
            next: Instant::now(),
            initialized: false,
            games: Default::default(),
        }
    }
    pub fn initialize(&mut self) {
        self.initialized = true;
    }
    pub fn view(&self) -> Value {
        let pending = self.schedule.candidate.map(|(m, _)| m.id);
        json!({"items":self.book.rules.iter().map(Rule::view).collect::<Vec<_>>(),
            "active":self.previous.as_ref().map(|p|p.hit.id),"pending":pending,
            "suppressed":!self.schedule.blocked.is_empty(),"valid":self.valid,
            "games":self.games.view()})
    }
    pub fn delay(&self) -> Option<Duration> {
        self.capture_delay()
            .into_iter()
            .chain(self.games.delay())
            .min()
    }
    fn capture_delay(&self) -> Option<Duration> {
        (self.initialized
            && (!self.schedule.saturated || self.previous.is_some())
            && self.book.rules.iter().any(Rule::enabled))
        .then(|| {
            self.next
                .saturating_duration_since(Instant::now())
                .min(INTERVAL)
        })
    }
    fn update(&mut self, mutate: impl FnOnce(&mut Vec<Rule>) -> Result<()>) -> Result<()> {
        ensure!(self.valid, "Existing capture rules could not be read");
        let mut book = self.book.clone();
        mutate(&mut book.rules)?;
        book.save(&self.path)?;
        self.book = book;
        self.schedule.candidate = None;
        self.next = Instant::now();
        Ok(())
    }
    pub fn save(&mut self, model: &Model, choices: Choices) -> Result<()> {
        let (image, _, _) = selected(
            model
                .source
                .as_ref()
                .context("Select a window first")?
                .target,
        )?;
        self.insert(model, image, model.crop, choices)
    }
    pub fn discover(&mut self, game: Option<u64>) -> Result<()> {
        self.games.discover(game)
    }
    pub fn clear_games(&mut self) {
        self.games.clear();
    }
    pub fn add_game(&mut self, model: &Model, token: u64, choices: Choices) -> Result<()> {
        let image = self.games.image(token)?;
        ensure!(choices.profile.is_some(), "Review the game recording mode");
        self.insert(model, image, None, choices)?;
        self.clear_games();
        Ok(())
    }
    fn insert(
        &mut self,
        model: &Model,
        image: String,
        crop: Option<Crop>,
        choices: Choices,
    ) -> Result<()> {
        self.update(|items| {
            let id = items
                .iter()
                .map(|p| p.id)
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .context("ID overflow")?;
            ensure!(
                !items.iter().any(|r| r.image.eq_ignore_ascii_case(&image)),
                "A rule for this application already exists"
            );
            let mut rule = Rule {
                id,
                image,
                choices: Default::default(),
                video: model.prefs.video,
                gpu: model.prefs.gpu,
                crop,
                cursor: model.prefs.cursor,
                replay: model.prefs.replay,
            };
            rule.apply(choices);
            if let Some(replay) = rule.replay {
                replay.validate(rule.video, usize::from(rule.choices.audio))?;
            }
            items.push(rule);
            Ok(())
        })
    }
    pub fn edit(&mut self, id: u32, choices: Option<Choices>) -> Result<()> {
        self.update(|items| {
            let i = items
                .iter()
                .position(|r| r.id == id)
                .context("Capture rule unavailable")?;
            if let Some(value) = choices {
                let changed = value.profile.is_some();
                items[i].apply(value);
                if changed {
                    if let Some(replay) = items[i].replay {
                        replay.validate(items[i].video, usize::from(items[i].choices.audio))?;
                    }
                }
            } else {
                items.remove(i);
            }
            Ok(())
        })
    }
    pub fn rearm(&mut self) {
        self.schedule.reset();
        self.next = Instant::now();
    }
    pub fn manual_stop(&mut self) {
        if let Some(p) = &mut self.previous {
            p.stopping = true;
            self.schedule.suppress(p.hit.instance);
        }
    }
    pub fn active(&self) -> bool {
        self.previous.is_some()
    }
    pub fn tick(
        &mut self,
        model: &mut Model,
        size: &mut Option<(u32, u32)>,
        learning: bool,
    ) -> Result<bool> {
        let scanned = self.games.poll()?;
        Ok(self.tick_with(model, size, learning, foreground)? || scanned)
    }
    fn tick_with(
        &mut self,
        model: &mut Model,
        size: &mut Option<(u32, u32)>,
        learning: bool,
        front: impl Fn(&Book) -> Option<Match>,
    ) -> Result<bool> {
        if self.previous.is_some() && !model.active() {
            self.restore(model, size);
            return Ok(true);
        }
        let now = Instant::now();
        if self.capture_delay().is_none() || now < self.next {
            return Ok(false);
        }
        self.next = now + INTERVAL;
        if let Some(p) = &mut self.previous {
            if p.stopping || model.pending {
                return Ok(false);
            }
            let away = self
                .book
                .rules
                .iter()
                .find(|r| r.id == p.hit.id)
                .context("Active capture rule missing")?
                .choices
                .away;
            let lost = !p.hit.still_same();
            if lost || away > 0 && self.schedule.stop(p.hit, front(&self.book), away, now) {
                model.stop()?;
                p.stopping = true;
                return Ok(true);
            }
            return Ok(false);
        }
        if learning || model.busy() || !model.valid_settings {
            return Ok(self.schedule.candidate.take().is_some());
        }
        let hit = front(&self.book);
        let rule = hit.and_then(|m| self.book.rules.iter().find(|r| r.id == m.id));
        let old = self.schedule.candidate;
        if !self
            .schedule
            .ready(hit, rule.map_or(1, |r| r.choices.delay), now)
        {
            return Ok(old != self.schedule.candidate);
        }
        let Some((hit, rule)) = hit.zip(rule) else {
            return Ok(false);
        };
        // A disappearing window or a stale crop must not degrade to a
        // different source. One error per process until explicitly retried.
        self.previous = Some(Previous::take(hit, model, *size));
        let start = (|| {
            let target = hit.target();
            let dims = target.dimensions()?;
            if let Some(crop) = rule.crop {
                crop.checked(dims.0, dims.1)?;
            }
            ensure!(
                hit.still_same() && front(&self.book) == Some(hit),
                "Application changed"
            );
            *size = Some(dims);
            model.source = Some(Source {
                label: rule.choices.name.clone(),
                target,
            });
            model.game = Some(rule.choices.name.clone());
            model.prefs.video = rule.video;
            model.prefs.gpu = rule.gpu;
            model.prefs.cursor = rule.cursor;
            model.prefs.replay = rule.replay;
            model.crop = rule.crop;
            model.sound = if rule.choices.audio {
                Sound::App
            } else {
                Sound::Off
            };
            model.start(false)
        })();
        if let Err(e) = start {
            self.schedule.suppress(hit.instance);
            self.restore(model, size);
            return Err(e);
        }
        Ok(true)
    }
    fn restore(&mut self, m: &mut Model, size: &mut Option<(u32, u32)>) {
        if let Some(p) = self.previous.take() {
            if !p.stopping {
                self.schedule.suppress(p.hit.instance);
            }
            p.restore(m, size);
        }
        self.schedule.candidate = None;
        self.schedule.lost = None;
        self.next = Instant::now() + INTERVAL;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hit() -> Match {
        Match {
            instance: Instance { pid: 31, born: 42 },
            handle: 255,
            id: 2,
            monitor: None,
        }
    }
    fn rule() -> Rule {
        Rule {
            id: 2,
            image: r"C:\Games\Demo.exe".into(),
            choices: Choices {
                name: "Demo".into(),
                delay: 2,
                away: 4,
                audio: false,
                enabled: true,
                ..Default::default()
            },
            video: Video::default(),
            gpu: None,
            crop: None,
            cursor: false,
            replay: None,
        }
    }
    #[test]
    fn legacy_game_replay_can_open_even_if_the_requested_length_exceeds_current_memory() {
        let mut stored = rule();
        stored.video.kbps = 200_000;
        let mut data = serde_json::to_value(stored).unwrap();
        data["replay"] = json!({"storage":"ssd","seconds":1200,"also_record":false});
        let loaded: Rule = serde_json::from_value(data).unwrap();
        loaded.validate().unwrap();
        let replay = loaded.replay.unwrap();
        assert!(replay.validate(loaded.video, 0).is_err());
        assert_eq!(
            loaded.view()["replay"],
            json!({"storage":"ram","seconds":1200,"also_record":false})
        );
        assert_eq!(loaded.video.kbps, 200_000);
        assert!(loaded.enabled());
    }
    #[test]
    fn focus_bounces_never_start_duplicate_sessions_and_manual_stop_latches() {
        let mut s = Schedule::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let a = hit();
        let b = Match { handle: 333, ..a };
        assert!(!s.ready(Some(a), 2, at(0)));
        assert!(!s.ready(None, 2, at(1900)));
        assert!(!s.ready(Some(a), 2, at(2100)));
        assert!(!s.ready(Some(b), 2, at(4000)));
        assert!(!s.ready(Some(b), 2, at(5999)));
        assert!(s.ready(Some(b), 2, at(6000)));
        assert!(!s.stop(b, None, 2, at(6001)));
        assert!(!s.stop(b, Some(a), 2, at(8000)));
        assert!(!s.stop(b, None, 2, at(9000)));
        assert!(s.stop(b, None, 2, at(11000)));
        assert!(!s.stop(b, None, 0, at(20000)));
        s.suppress(a.instance);
        assert!(!s.ready(Some(b), 1, at(21000)));
        assert!(!s.ready(Some(a), 1, at(24000)));
        let next = Match {
            instance: Instance {
                born: 45,
                ..a.instance
            },
            ..a
        };
        assert!(!s.ready(Some(next), 1, at(24100)));
        assert!(s.ready(Some(next), 1, at(25100)));
        s.reset();
        assert!(!s.ready(Some(a), 1, at(25101)));
        assert!(s.ready(Some(a), 1, at(26101)));
    }
    #[test]
    fn fullscreen_monitor_change_restarts_delay_and_dialog_cannot_keep_session_alive() {
        let mut schedule = Schedule::default();
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let first = Match {
            monitor: Some(1),
            ..hit()
        };
        let second = Match {
            monitor: Some(2),
            ..first
        };
        assert!(!schedule.ready(Some(first), 2, at(0)));
        assert!(!schedule.ready(Some(second), 2, at(1)));
        assert!(!schedule.ready(Some(second), 2, at(2)));
        assert!(schedule.ready(Some(second), 2, at(3)));
        assert_eq!(
            second.target(),
            Target::Window {
                handle: 255,
                pid: 31
            }
        );
        let dialog = Match {
            handle: 888,
            ..second
        };
        assert!(!schedule.stop(second, Some(dialog), 2, at(4)));
        assert!(schedule.stop(second, Some(dialog), 2, at(6)));
    }

    #[test]
    fn exact_path_exclusion_persists_without_polling_or_grants() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut watch = Watch::new(dir.path());
        watch.initialize();
        watch.update(|v| {
            v.push(rule());
            Ok(())
        })?;
        assert!(watch.book.matching(r"C:\Games\Demo.exe").is_some());
        assert!(watch.book.matching(r"C:\Private\Demo.exe").is_none());
        let mut c = rule().choices;
        c.excluded = true;
        assert!(watch.edit(2, Some(c.clone())).is_err());
        c.enabled = false;
        watch.edit(2, Some(c))?;
        let mut restored = Watch::new(dir.path());
        restored.initialize();
        assert!(restored.delay().is_none());
        assert!(restored.book.matching(r"C:\Games\Demo.exe").is_none());
        assert_eq!(restored.view()["items"][0]["choices"]["excluded"], true);
        Ok(())
    }

    #[test]
    fn game_profile_is_applied_once_and_never_implicitly_enables_recording() -> Result<()> {
        let mut v = serde_json::to_value(rule().choices)?;
        v["profile"] = json!({});
        assert!(serde_json::from_value::<Choices>(v.clone()).is_err());
        v["profile"] = json!({"replay":{"seconds":30,"storage":"ssd","also_record":false}});
        let mut changed = rule();
        changed.apply(serde_json::from_value(v.clone())?);
        changed.validate()?;
        assert_eq!(
            changed.replay,
            Some(Options {
                seconds: 30,
                ..Options::default()
            })
        );
        assert!(changed.view()["choices"].get("profile").is_none());
        assert_eq!(changed.view()["replay"]["storage"], "ram");
        v["profile"]["replay"]["storage"] = json!("ram");
        v["profile"]["replay"]["seconds"] = json!(1201);
        changed.apply(serde_json::from_value(v.clone())?);
        assert!(changed.validate().is_err());
        v["profile"]["replay"] = Value::Null;
        changed.apply(serde_json::from_value(v)?);
        changed.validate()?;
        assert!(changed.replay.is_none());
        Ok(())
    }
    #[test]
    fn suppression_reclaims_only_exited_instances_and_fails_closed_when_full() {
        let mut s = Schedule::default();
        let instance = |n: u32| Instance {
            pid: 31 + n,
            born: 42,
        };
        for n in 0..MAX_RULES as u32 {
            s.suppress_with(instance(n), |_| false);
        }
        let recycled = Instance {
            born: 99,
            ..instance(1)
        };
        s.suppress_with(recycled, |old| old == instance(1));
        assert!(s.blocked.contains(&instance(0)));
        assert!(s.blocked.contains(&recycled));
        assert!(!s.blocked.contains(&instance(1)) && !s.saturated);
        let start = Instant::now();
        let extra = instance(MAX_RULES as u32);
        s.suppress_with(extra, |_| false);
        assert!(s.saturated && s.blocked.len() == MAX_RULES);
        for instance in [instance(0), recycled, extra, instance(90)] {
            let m = Some(Match { instance, ..hit() });
            assert!(!s.ready(m, 1, start));
            assert!(!s.ready(m, 1, start + Duration::from_secs(2)));
        }
        s.reset();
        assert!(!s.ready(Some(hit()), 1, start));
        assert!(s.ready(Some(hit()), 1, start + Duration::from_secs(2)));
    }
    #[test]
    fn opt_in_survives_restart_and_a_bad_file_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let mut watch = Watch::new(dir.path());
        assert!(watch.delay().is_none());
        watch
            .update(|v| {
                v.push(rule());
                Ok(())
            })
            .unwrap();
        assert!(watch
            .update(|v| {
                v.push(rule());
                Ok(())
            })
            .is_err());
        let mut reload = Watch::new(dir.path());
        assert!(reload.delay().is_none());
        reload.initialize();
        assert!(reload.delay().is_some());
        assert!(!reload.view().to_string().contains("Games"));
        let mut bad = rule().choices;
        bad.delay = 0;
        assert!(reload.edit(2, Some(bad)).is_err());
        assert_eq!(reload.book.rules[0].choices.delay, 2);
        reload.edit(2, None).unwrap();
        assert!(reload.delay().is_none());
        std::fs::write(&reload.path, "{broken").unwrap();
        let mut invalid = Watch::new(dir.path());
        invalid.initialize();
        assert!(invalid.delay().is_none());
        assert!(invalid
            .update(|v| {
                v.push(rule());
                Ok(())
            })
            .is_err());
        assert_eq!(std::fs::read_to_string(invalid.path).unwrap(), "{broken");
    }
    #[test]
    fn rule_does_not_inherit_manual_inputs_and_restore_keeps_prior_options() {
        let dir = tempfile::tempdir().unwrap();
        let mut model = Model::new(dir.path(), false).unwrap();
        model.mic = true;
        model.sound = Sound::Output;
        model.mix.headphones = Some(("private".into(), "test".into()));
        let mut size = None;
        let s = Previous::take(hit(), &mut model, Some((640, 480)));
        assert!(!model.mic && model.sound == Sound::Off && model.mix.headphones.is_none());
        model.game = Some("test".into());
        model.prefs.cursor = true;
        model.persist().unwrap();
        assert!(!dir.path().join("capture-v1.json").exists());
        s.restore(&mut model, &mut size);
        assert!(model.mic && model.sound == Sound::Output && model.mix.headphones.is_some());
        assert!(!model.prefs.cursor);
        assert_eq!(size, Some((640, 480)));
        assert!(model.game.is_none());
    }
}

#[cfg(test)]
mod fixture;
