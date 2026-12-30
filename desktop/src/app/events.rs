use super::*;
use std::borrow::Cow;

/// Input uses virtual key codes and UTF-16 WM_CHAR pairs. Selection positions
/// are Unicode scalar indices. Clipboard I/O is handled by the window host.
fn edit_boundary(s: &str, index: usize) -> usize {
    s.char_indices().nth(index).map_or(s.len(), |x| x.0)
}
fn selection(s: &str, a: usize, b: usize) -> std::ops::Range<usize> {
    edit_boundary(s, a.min(b))..edit_boundary(s, a.max(b))
}
fn clean(value: &str, limit: usize) -> String {
    value
        .chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .collect()
}
impl App {
    // Several keyboard messages can arrive before the next layout. The frame
    // identifies the field, but its text is stale (or masked for passwords).
    fn edit_value(&self, c: &Control) -> Option<Cow<'_, str>> {
        c.edit()?;
        let Command::Field(key) = &c.command else {
            return None;
        };
        Some(match key.as_str() {
            "query" => Cow::Borrowed(&self.search),
            "edit.seek" => Cow::Owned(self.editor.position.to_string()),
            "clip.seek" => Cow::Owned(self.clips.playback.current.round().to_string()),
            "key.hold_ms" | "key.seconds" => {
                let binding = self.media.shortcuts.get(self.media.selected)?;
                Cow::Owned(strval(&binding[&key[4..]]))
            }
            "rgb.0" | "rgb.1" | "rgb.2" => {
                let index = usize::from(key.as_bytes()[4] - b'0');
                Cow::Owned(strval(&self.tools.values["color"][index]))
            }
            k if k.starts_with("field.") => Cow::Owned(strval(&self.tools.values[&k[6..]])),
            _ => Cow::Borrowed(self.field(key)),
        })
    }

    pub fn activate(&mut self, c: &Control) {
        if !c.enabled {
            return;
        }
        if c.edit().is_some() {
            self.focus_control(c, true);
            return;
        }
        self.command(c.command.clone());
    }
    pub fn focus_control(&mut self, c: &Control, select: bool) {
        if !c.enabled || c.kind == Kind::Note {
            return;
        }
        self.input.focus = c.id.clone();
        if let Some(value) = self.edit_value(c) {
            let n = value.chars().count();
            self.input.cursor = n;
            self.input.anchor = if select { 0 } else { n };
        }
        self.dirty = true;
    }
    pub fn make_visible(&mut self, frame: &Frame, c: &Control) {
        if c.scrollable {
            let d = if c.rect.y < frame.content.y + 3. {
                c.rect.y - frame.content.y - 4.
            } else {
                (c.rect.bottom() - frame.content.bottom() + 4.).max(0.)
            };
            if d != 0. {
                self.scroll = (self.scroll + d).clamp(0., frame.max_scroll);
                self.dirty = true;
            }
        }
    }
    fn tab_move(&mut self, frame: &Frame, backward: bool) {
        let controls = frame
            .controls
            .iter()
            .filter(|c| c.enabled && c.kind != Kind::Note)
            .collect::<Vec<_>>();
        if controls.is_empty() {
            return;
        }
        let pos = controls.iter().position(|c| c.id == self.input.focus);
        let len = controls.len();
        let next = if backward {
            (pos.unwrap_or(0) + len - 1) % len
        } else {
            pos.map_or(0, |i| (i + 1) % len)
        };
        self.focus_control(controls[next], true);
        self.make_visible(frame, controls[next]);
    }
    pub fn field_set(&mut self, c: &Control, value: &str) {
        if !c.enabled || c.edit().is_none() {
            return;
        }
        let Command::Field(key) = &c.command else {
            return;
        };
        let text = clean(
            value,
            match key.as_str() {
                "portable" => 65536,
                "query" | "clips.text" => 160,
                "cut.title" => 120,
                "cut.line0" | "cut.line1" | "cut.line2" => 240,
                "cut.query" => 160,
                "meta.title" => 160,
                "meta.game" | "rule.name" | "scene.name" => 80,
                "scene.text" => 500,
                "directory" | "new.folder" | "import" => 2048,
                _ => 1024,
            },
        );
        let fraction = matches!(
            key.as_str(),
            "scene.x"
                | "scene.y"
                | "scene.width"
                | "scene.height"
                | "scene.left"
                | "scene.right"
                | "scene.top"
                | "scene.bottom"
        );
        let text = if fraction {
            text.replace(',', ".")
        } else {
            text
        };
        if matches!(c.kind, Kind::Number(..)) {
            let digits = text.strip_prefix('-').unwrap_or(&text);
            if text.len() > 12
                || !digits
                    .chars()
                    .all(|c| c.is_ascii_digit() || (fraction && c == '.'))
                || digits
                    .split_once('.')
                    .is_some_and(|(_, part)| part.contains('.') || part.len() > 2)
            {
                return;
            }
        }
        self.input.cursor = text.chars().count();
        self.input.anchor = self.input.cursor;
        self.dirty = true;
        match key.as_str() {
            "query" => {
                self.search = text;
                self.scroll = 0.;
            }
            "edit.seek" => {
                if let Ok(ms) = text.parse() {
                    self.seek_edit(ms, true);
                }
            }
            "clip.seek" => {
                if let Ok(secs) = text.parse::<f64>() {
                    self.clip_do("clip.seek", json!(secs));
                }
            }
            "key.hold_ms" | "key.seconds" => {
                if let Some(b) = self.media.shortcuts.get_mut(self.media.selected) {
                    b[&key[4..]] = text.parse::<u64>().map_or(Value::Null, |x| json!(x));
                }
            }
            "rgb.0" | "rgb.1" | "rgb.2" => {
                let i = key.as_bytes()[4] as usize - 48;
                let mut rgb = self.tools.values["color"].clone();
                if let Some(slot) = rgb.get_mut(i) {
                    *slot = text
                        .parse::<u64>()
                        .map_or_else(|_| json!(text), |v| json!(v));
                    self.update_extra("color", rgb);
                }
            }
            k if k.starts_with("field.") => {
                let val = text
                    .parse::<i64>()
                    .map_or_else(|_| json!(text), |v| json!(v));
                self.update_extra(&k[6..], val);
            }
            _ => {
                if key == "cut.query" {
                    self.filter_sources();
                }
                if key == "clips.text" {
                    self.clip_search(&text);
                }
                self.fields.insert(key.clone(), text);
            }
        }
    }
    fn replace_selection(&mut self, c: &Control, new: &str) {
        let Some(value) = self.edit_value(c) else {
            return;
        };
        let mut full = value.into_owned();
        let (a, b) = (self.input.cursor, self.input.anchor);
        let part = selection(&full, a, b);
        let new = clean(new, 65536);
        full.replace_range(part, &new);
        self.field_set(c, &full);
        self.input.cursor = self.input.cursor.min(a.min(b) + new.chars().count());
        self.input.anchor = self.input.cursor;
    }
    pub fn paste(&mut self, frame: &Frame, value: &str) {
        if let Some(c) = frame.find(&self.input.focus) {
            self.replace_selection(c, value);
        }
    }
    pub fn character(&mut self, frame: &Frame, unit: u16) {
        if self.learning() || unit < 32 || unit == 127 {
            return;
        }
        if (0xd800..=0xdbff).contains(&unit) {
            self.input.surrogate = Some(unit);
            return;
        }
        let value = if let Some(high) = self.input.surrogate.take() {
            String::from_utf16_lossy(&[high, unit])
        } else {
            String::from_utf16_lossy(&[unit])
        };
        self.paste(frame, &value);
    }
    fn step(&mut self, c: &Control, d: f64) {
        if let Kind::Number(_, min, max, step) = c.kind {
            let Some(raw) = self.edit_value(c) else {
                return;
            };
            let value = (raw.parse::<f64>().unwrap_or(min) + d * step).clamp(min, max);
            self.field_set(c, &((value * 100.).round() / 100.).to_string());
        }
    }
    pub fn step_value(&mut self, c: &Control, up: bool) {
        self.step(c, if up { 1. } else { -1. })
    }
    fn edit_key(&mut self, c: &Control, key: u16, ctrl: bool, shift: bool) -> bool {
        let Some(text) = self.edit_value(c) else {
            return false;
        };
        let len = text.chars().count();
        let (a, b) = (self.input.cursor.min(len), self.input.anchor.min(len));
        match key {
            65 if ctrl => {
                self.input.anchor = 0;
                self.input.cursor = len;
            }
            67 | 88 if ctrl && broadcast::private(&c.id) => {}
            67 | 88 if ctrl => {
                if a != b {
                    let selected = text[selection(&text, a, b)].to_owned();
                    self.effects.push_back(Effect::Clipboard(selected));
                }
                if key == 88 {
                    self.replace_selection(c, "");
                }
            }
            86 if ctrl => self.effects.push_back(Effect::Paste),
            8 | 46 => {
                if a == b {
                    self.input.anchor = if key == 8 {
                        a.saturating_sub(1)
                    } else {
                        (a + 1).min(len)
                    };
                }
                self.replace_selection(c, "");
            }
            35 | 36 | 37 | 39 => {
                self.input.cursor = match key {
                    35 => len,
                    36 => 0,
                    37 if ctrl => 0,
                    39 if ctrl => len,
                    37 if !shift && a != b => a.min(b),
                    39 if !shift && a != b => a.max(b),
                    37 => a.saturating_sub(1),
                    _ => (a + 1).min(len),
                };
                if !shift {
                    self.input.anchor = self.input.cursor;
                }
            }
            38 | 40 if matches!(c.kind, Kind::Number(..)) => self.step_value(c, key == 38),
            13 if self.panel() == Some(Panel::Search) => {
                if let Some(id) = self.search_entries().first().map(|(i, _, _)| *i) {
                    self.leave_panel();
                    self.command_from_search(id);
                }
            }
            13 => {
                self.input.focus.clear();
            }
            _ => return false,
        }
        self.dirty = true;
        true
    }
    pub fn key(&mut self, frame: &Frame, key: u16, mods: u8, repeat: bool) -> bool {
        self.input.keyboard = true;
        self.dirty = true;
        let (ctrl, shift) = (mods & 2 != 0, mods & 4 != 0);
        if self.learning() {
            if !repeat {
                self.receive_key(key, mods);
            }
            return true;
        }
        let c = frame.find(&self.input.focus);
        if !matches!(key, 13 | 32) || !c.is_some_and(|c| c.command == Command::Page(Tab::Settings))
        {
            self.input.gesture.reset();
        }
        if key == 27 {
            if self.lab_active() {
                self.finish_lab("stopped");
            } else if self.panel().is_some() {
                self.leave_panel();
            } else if self.notice.is_some() {
                self.notice = None;
            } else if !self.input.focus.is_empty() {
                self.input.focus.clear();
            } else {
                self.navigate(Tab::Home);
            }
            return true;
        }
        if self.panel() == Some(Panel::Editor) {
            match key {
                90 | 89 if ctrl && !repeat => {
                    let redo = shift || key == 89;
                    let k = if redo { "redo" } else { "undo" };
                    if self.editor.doc[k] == true {
                        self.edit_do(if redo { "edit.redo" } else { "edit.undo" }, Value::Null);
                    }
                    return true;
                }
                37 | 39 if !ctrl => {
                    self.edit_do("edit.step", json!(key == 39));
                    return true;
                }
                32 if !repeat && c.is_none_or(|x| x.id == "edit.position") => {
                    self.edit_do("edit.transport", Value::Null);
                    return true;
                }
                _ => {}
            }
        }
        if key == 75 && ctrl && !repeat {
            self.show(Panel::Search);
            return true;
        }
        if key == 9 {
            self.tab_move(frame, shift);
            return true;
        }
        if let Some(c) = c.filter(|c| c.edit().is_some()) {
            self.edit_key(c, key, ctrl, shift);
            return true;
        }
        if let Some(c) = c.filter(|c| matches!(c.kind, Kind::Tab(_)) && matches!(key, 37 | 39)) {
            let tabs: Vec<_> = frame
                .controls
                .iter()
                .filter(|x| matches!(x.kind, Kind::Tab(_)))
                .collect();
            if let Some(i) = tabs.iter().position(|x| x.id == c.id) {
                let i = if key == 37 {
                    (i + tabs.len() - 1) % tabs.len()
                } else {
                    (i + 1) % tabs.len()
                };
                self.activate(tabs[i]);
                self.focus_control(tabs[i], false);
            }
            return true;
        }
        if matches!(key, 13 | 32) && !repeat {
            if let Some(c) = c {
                self.activate(c);
                return true;
            }
            if self.panel() == Some(Panel::Player) && self.clips.playback.ready {
                self.clip_do("clip.transport", Value::Null);
                return true;
            }
        }
        match key {
            33 | 34 | 35 | 36 | 38 | 40 => {
                let v = match key {
                    33 => -frame.content.h,
                    34 => frame.content.h,
                    35 => frame.max_scroll,
                    36 => -frame.max_scroll,
                    38 => -44.,
                    _ => 44.,
                };
                self.scroll = (self.scroll + v).clamp(0., frame.max_scroll);
            }
            122 if !repeat => self.command(Command::Window(WindowOp::Maximize)),
            _ => return false,
        }
        true
    }
    pub fn mouse_move(&mut self, frame: &Frame, x: f32, y: f32, us: u64) {
        let hit = frame.hit(x, y);
        let key = hit.map_or("", |c| c.id.as_str());
        if let Some(run) = &mut self.tools.lab {
            if let Some(area) = frame.find("lab.pad") {
                run.position(us, x, y, area.rect);
            }
        }
        if matches!(
            self.input.pressed.as_str(),
            "play.position" | "edit.position"
        ) {
            self.seek_point(frame, x);
            return;
        }
        if self.input.drag_start.is_some_and(|sx| (sx - x).abs() > 4.)
            || self.input.lens.drag.is_some()
        {
            if let Some(target) = hit.filter(|c| matches!(c.kind, Kind::Tab(_))) {
                let next = target.rect;
                self.input.lens.target = Some(next);
                if self.motion() {
                    self.input.lens.drag = Some(x);
                    self.input.lens.tick(self.now);
                }
                self.dirty = true;
            }
        }
        if self.input.hover != key
            || x <= 135. && y < 83.
            || self
                .input
                .pointer
                .is_some_and(|(x, y)| x <= 135. && y < 83.)
        {
            self.input.hover = key.to_string();
            self.dirty = true;
        }
        self.input.pointer = Some((x, y));
    }
    pub fn mouse_leave(&mut self) {
        self.input.pointer = None;
        self.input.hover.clear();
        self.dirty = true;
        if let Some(run) = &mut self.tools.lab {
            run.position(self.now * 1000, -1., -1., Rect::default());
        }
    }
    fn seek_point(&mut self, frame: &Frame, x: f32) {
        if let Some(r) = frame.find("edit.position").map(|c| c.rect) {
            let ratio = ((x - r.x) / r.w.max(1.)).clamp(0., 1.) as f64;
            self.seek_edit((ratio * self.editor.duration() as f64).round() as u64, true);
        } else if let Some(r) = frame.find("play.position").map(|c| c.rect) {
            let at = ((x - r.x) / r.w.max(1.)).clamp(0., 1.) as f64 * self.clips.playback.duration;
            self.clip_do("clip.seek", json!(at));
        }
    }
    pub fn button(
        &mut self,
        frame: &Frame,
        x: f32,
        y: f32,
        key: usize,
        mods: u8,
        down: bool,
    ) -> bool {
        if down && self.learning() && matches!(key, 3 | 4) {
            self.receive_key((key + 2) as u16, mods);
            return true;
        }
        let c = frame.hit(x, y);
        if self.lab_active() && c.is_some_and(|c| c.id == "lab.pad") {
            if let Some(run) = &mut self.tools.lab {
                run.button(self.now, key, down);
            }
            return true;
        }
        if self.tools.display {
            if !down {
                self.position_on_display(x, y, frame.w, frame.h);
            }
            return true;
        }
        if key != 0 {
            self.input.gesture.reset();
            return false;
        }
        self.input.keyboard = false;
        self.dirty = true;
        if down {
            let Some(c) = c else {
                self.input.gesture.reset();
                self.input.focus.clear();
                self.input.pressed.clear();
                if self.panel().is_none() && y < 55. {
                    self.effects.push_back(Effect::Window(WindowOp::Drag));
                }
                return false;
            };
            if c.command != Command::Page(Tab::Settings) {
                self.input.gesture.reset();
            }
            if !c.enabled {
                return true;
            }
            self.input.pressed = c.id.clone();
            self.input.drag_start = matches!(c.kind, Kind::Tab(_)).then_some(x);
            if c.id == "play.position" || c.id == "edit.position" {
                self.seek_point(frame, x);
            }
            if c.edit().is_some() {
                self.focus_control(c, true);
            } else {
                self.input.focus.clear();
            }
        } else {
            let dragged = self.input.drag_start.take().is_some();
            self.input.lens.drag = None;
            let pressed = std::mem::take(&mut self.input.pressed);
            if let Some(c) =
                c.filter(|c| c.id == pressed || dragged && matches!(c.kind, Kind::Tab(_)))
            {
                if c.id == "play.position" || c.id == "edit.position" {
                    self.seek_point(frame, x);
                } else if c.edit().is_none() {
                    self.activate(c);
                }
            } else {
                self.input.gesture.reset();
            }
        }
        true
    }
    pub fn wheel(&mut self, frame: &Frame, x: f32, y: f32, delta: i16, horizontal: bool) {
        if self.lab_active() && frame.hit(x, y).is_some_and(|c| c.id == "lab.pad") {
            if let Some(run) = &mut self.tools.lab {
                run.wheel(delta > 0, horizontal);
            }
            return;
        }
        self.input.gesture.reset();
        if !horizontal {
            self.scroll = (self.scroll - delta as f32 * 0.52).clamp(0., frame.max_scroll);
            self.dirty = true;
        }
    }
    pub(crate) fn search_entries(&self) -> Vec<(usize, &str, Command)> {
        let keys = [
            ("Обзор", Command::Page(Tab::Home)),
            ("rec.title", Command::Page(Tab::Record)),
            ("scene.title", Command::Page(Tab::Scenes)),
            ("rec.clips", Command::Page(Tab::Clips)),
            ("rec.pick", Command::Show(Panel::Sources)),
            ("remote.setup", Command::Show(Panel::Custom("remote.setup"))),
            ("live.setup", Command::Show(Panel::Custom("live.setup"))),
            ("cast.panel", Command::Show(Panel::Custom("cast.panel"))),
            ("rec.quality", Command::Show(Panel::Quality)),
            ("rec.replay", Command::Show(Panel::Replay)),
            ("rec.keys", Command::Show(Panel::Keys)),
            ("rec.rules", Command::Show(Panel::Rules)),
            ("rec.moments", Command::Show(Panel::Moments)),
            ("rec.layers", Command::Show(Panel::Overlays)),
            ("rec.mixer", Command::Show(Panel::Mixer)),
            ("rec.folder", Command::Show(Panel::Folder)),
            ("clip.import", Command::Show(Panel::Import)),
            ("clip.folders", Command::Show(Panel::Library)),
            ("Silune Lab", Command::Page(Tab::Lab)),
            ("Настройки", Command::Page(Tab::Settings)),
            ("studio.language", Command::Show(Panel::Languages)),
            ("Масштаб интерфейса", Command::Show(Panel::Scale)),
            ("Триггер", Command::Page(Tab::Extra)),
            ("Профили", Command::Show(Panel::Profiles)),
            ("Диагностика", Command::Show(Panel::Diagnostics)),
        ];
        let needle = self.search.trim().to_lowercase();
        keys.into_iter()
            .enumerate()
            .filter(|(_, (_, cmd))| {
                self.trigger_visible()
                    || !matches!(
                        cmd,
                        Command::Page(Tab::Extra)
                            | Command::Show(Panel::Profiles | Panel::Diagnostics)
                    )
            })
            .map(|(i, (key, c))| (i, self.t(key), c))
            .filter(|(_, name, _)| name.to_lowercase().contains(&needle))
            .collect()
    }
    pub(super) fn command_from_search(&mut self, index: usize) {
        if let Some((_, _, c)) = self
            .search_entries()
            .into_iter()
            .find(|(i, _, _)| *i == index)
        {
            self.command(c);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_handles_unicode_and_multibyte_text() {
        assert_eq!(&"Му🎬日"[selection("Му🎬日", 3, 1)], "у🎬");
    }
}
