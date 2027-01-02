use super::*;
use crate::locale::LANGUAGES;

const PANEL_PADDING: f32 = 8.;

impl View<'_> {
    fn settings_group(&mut self, r: Rect, title: &str) {
        self.card(r, CARD_RADIUS);
        // Section text and row rules have their own inset inside the hit area.
        let body = r.inset(CARD_INSET - 4., PANEL_PADDING);
        (self.x, self.w, self.y) = (body.x, body.w, body.y);
        self.section(title);
    }

    pub(super) fn settings_page(&mut self) {
        let a = self.a;
        let (left, all) = (self.x, self.w);
        let group_height = |rows| PANEL_PADDING * 2. + CARD_HEADER + ROW_HEIGHT * rows;
        if a.dev {
            let hint = if a.live {
                "clip.activeDevice"
            } else if a.initial["controllerUnavailable"] == true {
                "clip.inspectProfile"
            } else {
                "clip.nextLaunch"
            };
            let height = if a.trigger_visible() {
                group_height(3.) + detail_height(a.t(hint), all - 2. * (CARD_INSET - 4.))
            } else {
                group_height(2.)
            };
            let developers = rect(left, self.y, all, height);
            self.settings_group(developers, "clip.developers");
            self.row(
                "pref.lab",
                "Silune Lab",
                "FlaskConical",
                "",
                Command::Page(Tab::Lab),
                true,
            );
            self.toggle(
                "pref.showTrigger",
                "clip.reveal",
                a.trigger_visible(),
                Command::TogglePref("showTrigger"),
                !a.live && (!a.trigger_visible() || !a.tools.dirty()),
            );
            if a.trigger_visible() {
                self.toggle(
                    "pref.startTrigger",
                    "clip.optIn",
                    a.prefs["startTrigger"] == true,
                    Command::TogglePref("startTrigger"),
                    a.initial["controllerUnavailable"] != true,
                );
                self.detail(hint);
            }
            self.y = developers.bottom() + CARD_GAP;
        }
        let width = (all - CARD_GAP) * 0.5;
        let card = rect(left, self.y, width, group_height(4.));
        self.settings_group(card, "rec.title");
        self.row(
            "pref.folder",
            "rec.folder",
            "Folder",
            s(&a.media.state["folder"]),
            Command::Show(Panel::Folder),
            !a.media.busy(),
        );
        self.row(
            "pref.keys",
            "rec.keys",
            "Keyboard",
            "",
            Command::Show(Panel::Keys),
            !a.media.busy(),
        );
        self.row(
            "pref.rules",
            "rec.rules",
            "AppWindow",
            "",
            Command::Show(Panel::Rules),
            !a.media.busy(),
        );
        let last = self.take(ROW_HEIGHT);
        self.row_at(
            "pref.library",
            last,
            "clip.folders",
            "HardDrive",
            "",
            Command::Show(Panel::Library),
            true,
        );
        self.settings_group(card.shift(width + CARD_GAP, 0.), "Silune");
        self.toggle(
            "pref.start",
            "Запускать вместе с Windows",
            a.initial["autostart"] == true,
            Command::Main(json!({"action":"autostart","enabled":a.initial["autostart"]!=true})),
            !a.pending("autostart", ""),
        );
        self.row(
            "pref.lang",
            "studio.language",
            "Languages",
            a.tr.name(),
            Command::Show(Panel::Languages),
            true,
        );
        self.row(
            "appearance",
            "studio.personalise",
            "SlidersHorizontal",
            "",
            do_it("appearance.open"),
            true,
        );
        let last = self.take(ROW_HEIGHT);
        self.row_at(
            "pref.updates",
            last,
            "updates.updates",
            "Download",
            s(&a.initial["version"]),
            Command::Show(Panel::Custom("updates")),
            true,
        );
        self.w = all;
        self.x = left;
        self.y = card.bottom() + CARD_GAP;
        self.detail("studio.local");
    }
    pub(super) fn sheet(&mut self, p: Panel) {
        let a = self.a;
        let (w, h) = (self.f.w, self.f.h);
        let title = match p {
            Panel::Search => "Поиск",
            Panel::Sources => "rec.pick",
            Panel::Crop => "rec.area",
            Panel::Quality => "rec.quality",
            Panel::Folder => "rec.folder",
            Panel::Sound => "rec.sound",
            Panel::Mixer => "rec.mixer",
            Panel::Channel => "rec.channelName",
            Panel::AudioDevices => "rec.devices",
            Panel::Headphones => "rec.headphones",
            Panel::Replay => "rec.replay",
            Panel::Keys => "rec.keys",
            Panel::Rules => "rec.rules",
            Panel::Moments => "rec.moments",
            Panel::Overlays => "rec.layers",
            Panel::GameSetup => "Counter-Strike 2",
            Panel::Rule if a.media.rule.game.is_some() => "clip.game",
            Panel::Rule => {
                if a.media.rule.id.is_some() {
                    "rec.changeRule"
                } else {
                    "rec.newRule"
                }
            }
            Panel::Languages => "studio.language",
            Panel::Scale => "Масштаб интерфейса",
            Panel::Quit if a.live_exit() => "live.exit",
            Panel::Quit => "rec.finish",
            Panel::Import => "clip.import",
            Panel::Filters => "clip.filters",
            Panel::Library => "clip.folders",
            Panel::Budget => "clip.budget",
            Panel::Erase => "clip.deleteFile",
            Panel::Detail => "clip.change",
            Panel::Player => s(&a.clips.item["title"]),
            Panel::Editor => "edit.title",
            Panel::EditPart => "edit.part",
            Panel::EditOutput => "edit.output",
            Panel::EditCaptions => "edit.captions",
            Panel::EditCaption => "edit.caption",
            Panel::EditSources => "edit.add",
            Panel::Profiles => "Профили",
            Panel::Diagnostics => "Диагностика",
            Panel::Draft => "Восстановить черновик?",
            Panel::Vault => "vault.title",
            Panel::Display => "rec.monitor",
            Panel::Pixel => "pixel.title",
            Panel::Confirm => "Применить изменения",
            Panel::Custom(key) => match key {
                k if k.starts_with("scene.")
                    || k.starts_with("live.")
                    || k.starts_with("cast.") =>
                {
                    k
                }
                "remote.setup" => "remote.setup",
                "renderQuit" => "edit.export",
                "tour" => "studio.welcome",
                "appearance" => "studio.personalise",
                "updates" => "updates.updates",
                "profile" => "Профиль",
                "extraChoice" => s(&a.initial["schema"]
                    .as_array()
                    .and_then(|list| list.iter().find(|f| f["key"] == a.tools.editor))
                    .unwrap_or(&Value::Null)["label"]),
                "response" => "response.title",
                "segments" => "edit.part",
                "report" => "lab.fullReport",
                "reportCompare" => "lab.compare",
                "reportExport" => "lab.export",
                "removeReport" => "lab.confirmDelete",
                "conflict" => "Профиль изменён на диске",
                "unsaved" => "Закрыть без сохранения?",
                "archive" => "vault.title",
                _ => "Silune",
            },
        };
        let desired = match p {
            Panel::Player => (w - 70., h - 62.),
            Panel::Quality if !a.media.quality_more => (572., 324.),
            Panel::Replay if !a.media.history => (485., 220.),
            Panel::Replay if !a.media.replay_more => (500., 380.),
            Panel::Editor => (1190., 826.),
            Panel::Custom("live.setup") if !a.media.sending() => (
                572.,
                match a.media.stream.preset {
                    3 => 515.,
                    2 => 446.,
                    // The save-key switch and wrapped privacy hint precede Review.
                    i if a.media.state["savedKeys"][i as usize] == true => 528.,
                    _ => 448.,
                } + if a.media.can_publish() { 0. } else { 58. },
            ),
            Panel::Custom("live.options") if a.media.active() && a.media.stream.preset != 3 => (
                572.,
                if a.media.stream.manual_rate {
                    472.
                } else {
                    362.
                },
            ),
            Panel::Custom("live.review") => (572., 508.),
            Panel::Custom("cast.panel") => {
                let show_hint = a.media.camera.info["installed"] == true
                    && !a.media.sharing()
                    && !a.media.can_publish();
                (574., if show_hint { 338. } else { 286. })
            }
            Panel::Custom("cast.review") => {
                let height = if a.media.camera.setup.is_some() {
                    254.
                } else {
                    276.
                };
                (
                    574.,
                    height
                        + if a.media.camera_review_current() {
                            0.
                        } else {
                            52.
                        },
                )
            }
            Panel::Custom("scene.grid") => (1060., 656.),
            Panel::Custom("scene.effects") => (640., 640.),
            Panel::Custom("scene.obs") => (568., 355.),
            Panel::Custom("scene.obsReport") => (590., 520.),
            Panel::Detail
            | Panel::Keys
            | Panel::Mixer
            | Panel::Diagnostics
            | Panel::Profiles
            | Panel::Custom("report" | "info" | "reportExport" | "reportCompare" | "response") => {
                (700., 640.)
            }
            Panel::Quit
            | Panel::Draft
            | Panel::Erase
            | Panel::Custom("unsaved" | "removeReport" | "renderQuit") => (460., 220.),
            Panel::Folder | Panel::Import | Panel::Scale | Panel::Confirm => (560., 300.),
            Panel::Sound | Panel::Custom("tour") => (485., 345.),
            _ => (572., 580.),
        };
        let r = rect(0., 0., w, h).center(desired.0.min(w - 56.), desired.1.min(h - 48.));
        self.f.controls.clear();
        self.f.fill(rect(0., 0., w, h), 0., Ink(0x9e000000));
        self.f.fill(
            r.inset(-8., -8.).shift(0., 7.),
            CARD_RADIUS + 8.,
            Ink(0x50000000),
        );
        self.f.fill(
            r,
            CARD_RADIUS,
            if self.f.optics.solid {
                Ink(0xff18181a)
            } else {
                Ink(0xf719191b)
            },
        );
        self.f.edge(
            r.inset(0.5, 0.5),
            CARD_RADIUS - 0.5,
            if self.f.optics.high { MILK } else { LENS_EDGE },
            1.,
        );
        let header = rect(r.x + 18., r.y + 13., r.w - 36., 39.);
        self.button(
            "sheet.back",
            rect(header.x, header.y + 2., 35., 35.),
            "rec.back",
            "ArrowLeft",
            Command::Back,
            Glass,
            true,
        );
        self.f.text(
            header.inset(48., 0.),
            self.t(title),
            font(19).strong().mid(),
            WHITE,
        );
        self.rule(rect(header.x, r.y + 57., header.w, 3.));
        let rule_actions = p == Panel::Rule && a.media.state["rules"]["valid"] == true;
        let mut body = rect(r.x + 23., r.y + 69., r.w - 46., r.h - 86.);
        if rule_actions {
            // Keep both actions outside the scrolling fields at minimum height.
            body.h -= 38. + 12.;
        }
        self.begin(body);
        match p {
            Panel::Search => {
                let r = self.take(42.);
                self.input_at("query", r, "Поиск", &a.search, None, true);
                self.gap(7.);
                let entries = a.search_entries();
                if entries.is_empty() {
                    self.detail("clip.noResults");
                }
                for (i, key, _) in entries {
                    self.row(
                        &format!("go.{i}"),
                        key,
                        "ArrowUpRight",
                        "",
                        choose("action", i),
                        true,
                    );
                }
            }
            Panel::Languages => {
                for &(k, label) in &LANGUAGES {
                    let selected =
                        a.prefs["lang"]
                            .as_str()
                            .unwrap_or(if a.first { "auto" } else { "ru" })
                            == k;
                    self.row(
                        k,
                        label,
                        if selected { "Check" } else { "" },
                        "",
                        choose("setLanguage", k),
                        true,
                    );
                }
            }
            Panel::Scale => {
                for size in [90, 100, 110] {
                    self.row(
                        &format!("zoom.{size}"),
                        &format!("{size} %"),
                        if a.prefs["scale"] == size {
                            "Check"
                        } else {
                            "Maximize"
                        },
                        "",
                        choose("setScale", size),
                        true,
                    );
                }
            }
            Panel::Quit => {
                let live = a.live_exit();
                self.detail(if live {
                    "live.exitHint"
                } else {
                    "rec.finishHint"
                });
                self.gap(14.);
                self.pair(
                    ("cancel", "Отмена", Command::Back),
                    (
                        "ok",
                        if live {
                            "live.exitConfirm"
                        } else {
                            "Завершить и выйти"
                        },
                        do_it("finish"),
                    ),
                    a.can_finish(),
                );
            }
            Panel::Custom("appearance") => {
                self.row(
                    "pref.scale",
                    "Масштаб интерфейса",
                    "Maximize2",
                    &format!("{} %", a.prefs["scale"].as_u64().unwrap_or(100)),
                    Command::Show(Panel::Scale),
                    true,
                );
                for (key, name) in [
                    ("still", "Уменьшить движение"),
                    ("opaque", "Уменьшить прозрачность"),
                    ("highContrast", "Высокая контрастность"),
                ] {
                    self.toggle(
                        &format!("pref.{key}"),
                        name,
                        a.prefs[key] == true,
                        Command::TogglePref(key),
                        true,
                    );
                }
                self.toggle(
                    "pref.pauseWave",
                    "Остановить фоновую волну",
                    a.prefs["pauseWave"] == true,
                    Command::TogglePref("pauseWave"),
                    a.motion(),
                );
                self.number("transparency", "Прозрачность", 0., 100., 5.);
                self.toggle(
                    "pref.sound",
                    "studio.sounds",
                    a.prefs["uiSounds"] == true,
                    Command::TogglePref("uiSounds"),
                    true,
                );
                self.number("volume", "studio.volume", 0., 100., 5.);
                self.toggle(
                    "pref.saveNotices",
                    "rec.saveNotices",
                    a.save_notices(),
                    Command::Write("saveNotices", json!(!a.save_notices())),
                    true,
                );
                self.number("replayVolume", "rec.noticeVolume", 0., 100., 5.);
                self.toggle(
                    "pref.minimize",
                    "rec.minTray",
                    a.prefs["minimizeToTray"] == true,
                    Command::TogglePref("minimizeToTray"),
                    true,
                );
                self.gap(16.);
                self.pill(
                    "appearance.apply",
                    "rec.apply",
                    "Check",
                    do_it("appearance.apply"),
                    Main,
                    true,
                );
            }
            Panel::Custom("tour") => {
                let step = a.tools.section.min(2);
                let r = self.take(87.);
                self.f.paint.push(Paint::Symbol(r.center(98., 73.)));
                self.detail(["studio.intro", "studio.discovery", "studio.newProfile"][step]);
                self.gap(11.);
                self.pair(
                    ("skip", "studio.skip", do_it("tour.skip")),
                    (
                        "tour.next",
                        if step == 2 {
                            "studio.ready"
                        } else {
                            "studio.next"
                        },
                        do_it("tour.next"),
                    ),
                    true,
                );
            }
            Panel::Custom("updates") => self.updates(),
            Panel::Rule | Panel::Rules => self.rule_sheet(p),
            Panel::Moments | Panel::GameSetup => self.moments(p),
            Panel::Overlays => self.layers(),
            Panel::Sources
            | Panel::Quality
            | Panel::Folder
            | Panel::Replay
            | Panel::Keys
            | Panel::Sound
            | Panel::AudioDevices
            | Panel::Mixer
            | Panel::Headphones
            | Panel::Channel
            | Panel::Crop => self.record_sheet(p),
            Panel::Library
            | Panel::Import
            | Panel::Budget
            | Panel::Erase
            | Panel::Detail
            | Panel::Player
            | Panel::Filters => self.clip_sheet(p),
            Panel::Display
            | Panel::Pixel
            | Panel::Custom("report" | "removeReport" | "reportExport" | "reportCompare") => {
                self.lab_sheet(p)
            }
            Panel::Editor
            | Panel::EditPart
            | Panel::EditCaption
            | Panel::EditCaptions
            | Panel::EditOutput
            | Panel::EditSources
            | Panel::Custom("renderQuit" | "segments") => self.editor_sheet(p),
            Panel::Custom("remote.setup") => self.remote_sheet(),
            Panel::Custom(k) if k.starts_with("cast.") => self.camera_sheet(k),
            Panel::Custom(k) if k.starts_with("live.") => self.live_sheet(k),
            Panel::Custom(k) if k.starts_with("scene.") => self.scene_sheet(k),
            _ => self.tool_sheet(p),
        }
        self.finish();
        if rule_actions {
            self.y = body.bottom() + 12.;
            self.pair(
                ("rule.cancel", "clip.cancel", Command::Back),
                ("rule.apply", "rec.apply", do_it("rule.apply")),
                a.rule_payload().is_some(),
            );
        }
    }
    fn updates(&mut self) {
        let a = self.a;
        let d = &a.tools.distribution;
        let busy = a.pending("distribution", "check");
        self.section(&format!("Silune  {}", s(&a.initial["version"])));
        self.pill(
            "local",
            "Проверить установку",
            "ShieldCheck",
            Command::Main(json!({"action":"checkLocal"})),
            Glass,
            true,
        );
        self.detail("updates.internet");
        for (k, label) in [
            ("stable", "Stable"),
            ("preview", "Preview"),
            ("offline", "Offline"),
        ] {
            self.row(
                k,
                label,
                "Download",
                a.t("Проверить"),
                Command::Main(json!({"action":"distribution","op":"check","channel":k})),
                !busy,
            );
        }
        if !d.is_null() {
            self.detail(&format!(
                "{}  {}",
                a.t(&format!("updates.{}", s(&d["status"]))),
                s(&d["version"])
            ));
            if d["status"] == "verified" {
                self.pill("stage","updates.prepare","Package",choose("confirm",json!({"action":"distribution","channel":"offline","op":"stage","version":d["version"],"token":d["token"],"confirmed":true})),Main,true);
            }
            if d["status"] == "ready" {
                self.detail("updates.prepared");
            }
            for ver in rows(&d["archives"]) {
                self.row(&format!("rollback.{ver}"),"updates.rollback","History",s(ver),choose("confirm",json!({"action":"distribution","channel":"offline","op":"rollback","version":ver,"confirmed":true})),true);
            }
        }
        self.detail("updates.local");
        self.detail(r"%LOCALAPPDATA%\Pupue\updates\incoming");
    }
}
