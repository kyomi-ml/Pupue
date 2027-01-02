use super::*;
use crate::app::clips::{day, size};
impl View<'_> {
    pub(super) fn clips_page(&mut self) {
        let a = self.a;
        let c = &a.clips;
        let r = self.take(38.);
        let w = (r.w * 0.343).clamp(270., 406.);
        self.f.pill(rect(r.x, r.y, w, r.h), Ink(0x9d080808), RULE);
        let fav = c.query["favorites"] == true;
        let trash = c.query["trash"] == true;
        let mut x = r.x + 3.;
        for (k, key, icon, selected, ratio) in [
            ("all", "clip.all", "Film", !fav && !trash, 0.25),
            ("stars", "clip.favorites", "Heart", fav, 0.40),
            ("trash", "clip.trash", "Trash2", trash, 0.35),
        ] {
            let len = (w - 6.) * ratio;
            self.button(
                &format!("clips.{k}"),
                rect(x, r.y + 3., len, r.h - 6.),
                key,
                icon,
                choose("clip.section", k),
                if selected { Selected } else { Quiet },
                true,
            );
            x += len;
        }
        let filter = rect(r.right() - 161., r.y, 38., 38.);
        self.input_at(
            "clips.text",
            rect(r.x + w + 10., r.y, filter.x - r.x - w - 18., r.h),
            "clip.search",
            a.field("clips.text"),
            None,
            true,
        );
        self.button(
            "filter",
            filter,
            "clip.filters",
            "Filter",
            Command::Show(Panel::Filters),
            if c.has_query() { Selected } else { Glass },
            true,
        );
        self.button(
            "add",
            rect(r.right() - 115., r.y, 115., 38.),
            "clip.new",
            "Plus",
            Command::Show(Panel::Import),
            Main,
            !c.progress(),
        );
        self.gap(12.);
        if a.copying() {
            self.cancel_copy();
        }
        if a.editor.running() {
            let status = if a.editor.transcribing() {
                format!("{} · {}", a.t("edit.autoTitle"), a.t("lab.cancel"))
            } else {
                format!(
                    "{}   {}%    ·    {}",
                    a.t("edit.export"),
                    n(&a.editor.render["progress"]) / 10,
                    a.t("lab.cancel")
                )
            };
            self.pill(
                "clips.cancelRender",
                &status,
                "X",
                do_it("edit.cancel"),
                Glass,
                a.editor.render["state"] != "canceling" && !a.changing_edit(),
            );
        }
        if !c.failure.is_empty() {
            self.detail(&c.failure);
            self.pill(
                "library.retry",
                "clip.retry",
                "RefreshCw",
                choose("clip.page", 0),
                Glass,
                true,
            );
        }
        if c.progress() {
            self.scan();
        }
        if trash {
            self.detail("clip.filesStay");
        }
        let items = rows(&c.data["items"]);
        if items.is_empty() {
            let r = self.take((self.f.content.h - 138.).max(216.));
            self.card(r, 21.);
            self.f.icon(
                rect(r.cx() - 16., r.cy() - 65., 32., 32.),
                if c.has_query() { "Search" } else { "Film" },
                SOFT,
            );
            self.f.text(
                rect(r.x + 15., r.cy() - 26., r.w - 30., 32.),
                a.t(if c.has_query() || fav || trash {
                    "clip.noResults"
                } else {
                    "clip.none"
                }),
                font(18).strong().mid(),
                WHITE,
            );
            let b = rect(r.cx() - 109., r.cy() + 22., 218., 38.);
            if c.has_query() || fav || trash {
                self.button(
                    "clear",
                    b,
                    "clip.reset",
                    "RotateCcw",
                    do_it("clip.reset"),
                    Glass,
                    true,
                );
            } else {
                self.button(
                    "find",
                    b,
                    "clip.scan",
                    "RefreshCw",
                    Command::Lib(json!({"op":"recordings"})),
                    Glass,
                    !c.progress(),
                );
            }
        } else {
            let cols = ((self.w + 14.) / 259.).floor().clamp(3., 6.) as usize;
            let ww = (self.w + 14.) / cols as f32 - 14.;
            let h = (ww - 20.) * 0.5625 + 72.;
            for (index, row) in items.chunks(cols).enumerate() {
                if index > 0 {
                    self.gap(12.);
                }
                let y = self.y;
                for (i, item) in row.iter().enumerate() {
                    self.tile(rect(self.x + (ww + 14.) * i as f32, y, ww, h), item, false);
                }
                self.gap(h);
            }
        }
        let (offset, total) = (n(&c.data["offset"]), n(&c.data["total"]));
        if total > 24 || offset > 0 {
            self.gap(12.);
            let row = self.take(40.);
            let end = (offset + items.len() as u64).min(total);
            self.button(
                "prev",
                rect(row.x, row.y, 145., 37.),
                "rec.back",
                "ChevronLeft",
                choose("clip.page", offset.saturating_sub(24)),
                Glass,
                offset > 0,
            );
            self.f.text(
                row,
                format!("{}–{end} / {total}", offset + 1),
                font(14).mid(),
                MILK,
            );
            self.button(
                "next",
                rect(row.right() - 145., row.y, 145., 37.),
                "clip.next",
                "ChevronRight",
                choose("clip.page", offset + 24),
                Glass,
                end < total,
            );
        }
    }
    pub(super) fn tile(&mut self, r: Rect, item: &Value, compact: bool) {
        let r = if compact {
            r
        } else {
            self.card(r, CARD_RADIUS);
            rect(r.x + 10., r.y + 10., r.w - 20., r.h - 17.)
        };
        let a = self.a;
        let id = n(&item["id"]);
        let key = format!("movie.{id}");
        let picture = rect(r.x, r.y, r.w, r.h - if compact { 23. } else { 55. });
        let title = s(&item["title"]);
        let trash = item["trash"] == true;
        let enabled = item["available"] == true && !trash;
        self.f.fill(picture, 12., Ink(0xff202024));
        if let Some(image) = a.clips.posters.get(&id) {
            self.f.picture(picture, image.clone(), true);
        } else {
            self.f.icon(
                picture.center(22., 22.),
                if trash { "Trash2" } else { "Film" },
                SOFT,
            );
        }
        self.f.edge(
            picture.inset(0.5, 0.5),
            12.,
            if self.hot(&key) { WHITE } else { RULE },
            1.,
        );
        if self.hot(&key) && enabled {
            let circle = picture.center(43., 43.);
            self.f.pill(circle, Ink(0xda111113), RULE);
            self.f.icon(circle.center(19., 19.), "Play", WHITE);
        }
        if item["protected"] == true {
            let lock = rect(picture.right() - 29., picture.y + 5., 24., 24.);
            self.f.fill(lock, 7., Ink(0xc8000000));
            self.f.icon(lock.center(13., 13.), "Lock", WHITE);
        }
        if !compact && n(&item["bytes"]) > 0 {
            let size = size(n(&item["bytes"]));
            let chip = rect(
                picture.x + 5.,
                picture.bottom() - 24.,
                width(&size, 12.) + 14.,
                19.,
            );
            self.f.pill(chip, Ink(0xc8050506), RULE);
            self.f.text(chip, size, font(12).strong().mid(), WHITE);
        }
        if n(&item["duration"]) > 0 {
            let time = time(n(&item["duration"]), false);
            let tw = width(&time, 12.) + 14.;
            let chip = rect(picture.right() - tw - 5., picture.bottom() - 24., tw, 19.);
            self.f.pill(chip, Ink(0xc8050506), RULE);
            self.f.text(chip, time, font(12).strong().mid(), WHITE);
        }
        self.register(
            &key,
            picture,
            &format!("{} · {title}", a.t("clip.play")),
            Kind::Button,
            choose("clip.play", id),
            enabled,
        );
        self.f.text(
            rect(r.x, picture.bottom() + 2., r.w, 24.),
            title,
            font(if compact { 13 } else { 15 }).strong(),
            WHITE,
        );
        if compact {
            return;
        }
        let line = rect(r.x, picture.bottom() + 25., r.w, 30.);
        let sub = if item["available"] != true {
            self.t("clip.missing")
        } else if !s(&item["game"]).is_empty() {
            strval(&item["game"])
        } else {
            day(item["changed"].as_i64().unwrap_or_default())
        };
        self.f.text(
            rect(
                line.x,
                line.y,
                (line.w - if trash { 75. } else { 139. }).max(0.),
                30.,
            ),
            sub,
            font(13),
            SOFT,
        );
        let first = rect(line.right() - 65., line.y, 31., 30.);
        let last = first.shift(34., 0.);
        if trash {
            self.small(
                &format!("restore.{id}"),
                first,
                "clip.restore",
                "Undo2",
                choose("clip.trash", id),
                !a.pending("clips", "trash"),
            );
            if item["origin"] == "replay"
                && item["available"] == true
                && item["favorite"] != true
                && item["protected"] != true
            {
                self.button(
                    &format!("delete.{id}"),
                    last,
                    "clip.deleteFile",
                    "Trash2",
                    Command::Lib(json!({"op":"prepare_erase","id":id,"revision":item["revision"]})),
                    Warn,
                    !a.clips.progress(),
                );
            }
        } else {
            self.button(
                &format!("cut.{id}"),
                first.shift(-68., 0.),
                "edit.title",
                "Scissors",
                choose("edit.open", id),
                Quiet,
                enabled,
            );
            self.button(
                &format!("fav.{id}"),
                first.shift(-34., 0.),
                "clip.favorites",
                "Heart",
                choose("clip.heart", id),
                if item["favorite"] == true {
                    Selected
                } else {
                    Quiet
                },
                !a.pending("clips", "edit"),
            );
            self.small(
                &format!("edit.{id}"),
                first,
                "clip.change",
                "Pencil",
                choose("clip.detail", id),
                true,
            );
            self.small(
                &format!("hide.{id}"),
                last,
                "clip.hide",
                "Trash2",
                choose("clip.trash", id),
                !a.pending("clips", "trash") && !a.pending("clips", "edit"),
            );
            if self.hot(&format!("hide.{id}")) {
                let label = a.t("clip.hide");
                let w = (width(label, 13.) + 22.).min(r.w);
                let hint = rect(last.right() - w, last.y - 29., w, 27.);
                self.f.pill(hint, Ink(0xff272729), RULE);
                self.f
                    .text(hint, label, fitted(label, 13, w - 12.).mid(), WHITE);
            }
        }
    }
    fn cancel_copy(&mut self) {
        let progress = &self.a.clips.compact;
        if progress["running"] == true {
            self.detail(&format!(
                "{} · {}% · {}/3",
                self.a.t("rec.compactTitle"),
                n(&progress["progress"]),
                n(&progress["attempt"])
            ));
        }
        self.pill(
            "clip.cancelCopy",
            "clip.mkvCancel",
            "X",
            Command::Lib(json!({"op":"cancel_copy"})),
            Glass,
            !self.a.pending("clips", "cancel_copy"),
        );
    }

    fn copy_clip(&mut self, item: &Value) {
        if self.a.copying() {
            self.cancel_copy();
            return;
        }
        let a = self.a;
        let available = item["available"] == true && item["trash"] != true;
        if s(&item["file"]).to_ascii_lowercase().ends_with(".mp4") {
            self.detail("clip.mkvInfo");
            let row = self.take(38.);
            let width = (row.w - 10.) / 2.;
            for (index, (id, format)) in [("clip.mkvMp4", "mp4"), ("clip.mkvSave", "mkv")]
                .into_iter()
                .enumerate()
            {
                self.button(
                    id, rect(row.x + (width + 10.) * index as f32, row.y, width, row.h),
                    id, "Download", Command::Lib(json!({"op":"copy","id":item["id"],"revision":item["revision"],"format":format})),
                    Glass, available,
                );
            }
            self.gap(7.);
            self.pill(
                "clip.m4a",
                "rec.compactAudio",
                "Download",
                Command::Lib(
                    json!({"op":"copy","id":item["id"],"revision":item["revision"],"format":"m4a"}),
                ),
                Glass,
                available,
            );
        }
        if !available {
            return;
        }
        self.section("rec.compactTitle");
        self.number("compact.mb", "rec.compactLimit", 1., 2000., 1.);
        self.choices(
            "compact.mode",
            [
                ("fast", "rec.compactFast"),
                ("balanced", "rec.compactBalanced"),
                ("quality", "rec.quality"),
            ]
            .into_iter()
            .map(|(mode, title)| (title, choose("clip.mode", mode), a.clips.mode == mode))
            .collect(),
        );
        self.detail("rec.compactHint");
        let mb = n(&a.number("compact.mb"));
        let valid = (1..=2000).contains(&mb);
        if !valid {
            self.detail("rec.invalid");
        } else if let Some(reduction) = crate::app::clips::minimum_reduction(n(&item["bytes"]), mb)
        {
            self.detail(&format!(
                "{:.2} MB → ≤ {mb} MB  ·  {} ≥ {reduction}%",
                n(&item["bytes"]) as f64 / 1_000_000.,
                a.t("rec.compactSavings"),
            ));
        }
        let row = self.take(38.);
        let width = (row.w - 10.) / 2.;
        for (index, (id, title, copy, style)) in [
            ("compact.save", "edit.export", false, Glass),
            ("compact.copy", "rec.compactCopy", true, Main),
        ]
        .into_iter()
        .enumerate()
        {
            self.button(
                id,
                rect(row.x + (width + 10.) * index as f32, row.y, width, row.h),
                title,
                if copy { "Copy" } else { "Download" },
                choose("clip.compact", copy),
                style,
                valid && !a.editor.running(),
            );
        }
        self.gap(7.);
        let saved = &a.clips.saved_copy;
        if saved["id"] == item["id"] && saved["path"].is_string() {
            let video = &saved["video"];
            if video.is_object() {
                self.detail(&format!(
                    "{:.2} MB · {}×{} · {} FPS · {} {}",
                    n(&saved["bytes"]) as f64 / 1_000_000.,
                    n(&video["width"]),
                    n(&video["height"]),
                    n(&video["fps"]),
                    n(&video["kbps"]),
                    a.t("rec.rate")
                ));
            }
            self.detail(s(&saved["path"]));
            self.pill(
                "clip.copyPath",
                "lab.copyPath",
                "Copy",
                choose("copy", saved["path"].clone()),
                Glass,
                true,
            );
        }
    }
    fn scan(&mut self) {
        let p = &self.a.clips.progress;
        self.detail(&format!(
            "{}  {}  ·  {}  {}",
            self.a.t("clip.indexed"),
            n(&p["indexed"]),
            self.a.t("clip.skipped"),
            n(&p["skipped"])
        ));
        if p["failed"] == true {
            self.detail("clip.error");
        }
        if p["stopped"] == true {
            self.detail("clip.stopped");
        }
        if p["running"] == true {
            self.pill(
                "scan.cancel",
                "clip.cancel",
                "X",
                Command::Lib(json!({"op":"cancel"})),
                Glass,
                true,
            );
        }
    }
    pub(super) fn clip_sheet(&mut self, p: Panel) {
        let a = self.a;
        let c = &a.clips;
        let i = &c.item;
        let ok = !c.progress();
        match p {
            Panel::Import => {
                self.field("import", "clip.folderOrFile");
                self.detail("clip.importTip");
                self.pill(
                    "import.confirm",
                    "clip.import",
                    "FolderInput",
                    do_it("clip.import"),
                    Main,
                    !a.field("import").trim().is_empty() && ok && !a.pending("clips", "import"),
                );
                self.pill(
                    "import.scan",
                    "clip.scan",
                    "RefreshCw",
                    Command::Lib(json!({"op":"recordings"})),
                    Glass,
                    ok,
                );
            }
            Panel::Library => {
                self.pill(
                    "library.scan",
                    "clip.scan",
                    "RefreshCw",
                    Command::Lib(json!({"op":"recordings"})),
                    Glass,
                    ok,
                );
                if !c.progress.is_null() {
                    self.scan();
                }
                for folder in rows(&c.data["folders"]) {
                    self.row(
                        &format!("folder.{}", folder["id"]),
                        s(&folder["root"]),
                        "Folder",
                        &size(n(&folder["bytes"])),
                        choose("clip.budget", folder["id"].clone()),
                        true,
                    );
                }
                self.detail("clip.policy");
            }
            Panel::Budget => {
                let folder = &c.folder;
                self.detail(s(&folder["root"]));
                self.detail(&size(n(&folder["bytes"])));
                self.number("budget", "clip.budget", 0., 16_777_216., 128.);
                self.detail("clip.policy");
                self.pill(
                    "budget.save",
                    "rec.apply",
                    "Check",
                    do_it("clip.saveBudget"),
                    Main,
                    ok && !a.pending("clips", "budget"),
                );
                self.pill(
                    "folder.scan",
                    "clip.rescan",
                    "RefreshCw",
                    Command::Lib(json!({"op":"rescan","folder":folder["id"]})),
                    Glass,
                    ok,
                );
                self.field("new.folder", "clip.relocate");
                self.pill(
                    "relocate",
                    "clip.relocate",
                    "FolderOpen",
                    do_it("clip.relocate"),
                    Glass,
                    ok && !a.field("new.folder").trim().is_empty(),
                );
            }
            Panel::Filters => {
                self.pair(
                    ("reset", "clip.reset", do_it("clip.reset")),
                    ("filter.apply", "rec.apply", do_it("clip.applyFilters")),
                    true,
                );
                self.gap(10.);
                for (key, label) in [
                    ("replays", "rec.replaysOnly"),
                    ("largest", "rec.largestFirst"),
                ] {
                    self.toggle(
                        &format!("clips.{key}"),
                        label,
                        c.filter[key] == true,
                        choose("clip.quick", key),
                        true,
                    );
                }
                self.field("filter.day", "clip.date");
                self.detail("YYYY-MM-DD");
                for (id, key, list) in [
                    ("game", "clip.game", "games"),
                    ("tag", "clip.tag", "tags"),
                    ("album", "clip.album", "albums"),
                ] {
                    self.field(&format!("filter.{id}"), key);
                    for (j, name) in rows(&c.data[list]).iter().take(4).enumerate() {
                        self.row(
                            &format!("pick.{id}.{j}"),
                            s(name),
                            "",
                            "",
                            choose("clip.pick", json!([id, name])),
                            true,
                        );
                    }
                }
                self.section("clip.folderName");
                self.row(
                    "folder.any",
                    "clip.all",
                    if c.filter["folder"].is_null() {
                        "Check"
                    } else {
                        "Folder"
                    },
                    "",
                    choose("clip.filterFolder", Value::Null),
                    true,
                );
                for f in rows(&c.data["folders"]) {
                    self.row(
                        &format!("location.{}", f["id"]),
                        s(&f["root"]),
                        if f["id"] == c.filter["folder"] {
                            "Check"
                        } else {
                            "Folder"
                        },
                        "",
                        choose("clip.filterFolder", f["id"].clone()),
                        true,
                    );
                }
            }
            Panel::Detail => {
                self.detail(&format!(
                    "{} · {} · {}",
                    s(&i["file"]),
                    size(n(&i["bytes"])),
                    day(i["changed"].as_i64().unwrap_or_default())
                ));
                self.pill(
                    "meta.cut",
                    "edit.title",
                    "Scissors",
                    choose("edit.open", i["id"].clone()),
                    Glass,
                    i["available"] == true && i["trash"] != true,
                );
                self.copy_clip(i);
                self.field("meta.title", "clip.name");
                self.field("meta.game", "clip.game");
                self.field("meta.tags", "clip.tags");
                self.field("meta.albums", "clip.albums");
                self.detail("clip.commas");
                self.toggle(
                    "detail.fav",
                    "clip.favorites",
                    i["favorite"] == true,
                    choose("clip.toggle", "favorite"),
                    true,
                );
                self.toggle(
                    "detail.lock",
                    "clip.protected",
                    i["protected"] == true,
                    choose("clip.toggle", "protected"),
                    i["origin"] != "import",
                );
                if i["origin"] == "import" {
                    self.detail("clip.fixedProtection");
                }
                self.gap(8.);
                self.pill(
                    "meta.save",
                    "rec.apply",
                    "Check",
                    do_it("clip.save"),
                    Main,
                    !a.pending("clips", "edit") && !a.field("meta.title").trim().is_empty(),
                );
                self.pill(
                    "meta.trash",
                    "clip.hide",
                    "Trash2",
                    choose("clip.trash", i["id"].clone()),
                    Warn,
                    !a.pending("clips", "trash") && !a.pending("clips", "edit"),
                );
            }
            Panel::Erase => {
                let e = &c.confirm;
                self.detail(&format!("{} · {}", s(&e["file"]), size(n(&e["bytes"]))));
                self.pill(
                    "erase",
                    "clip.deleteFile",
                    "Trash2",
                    Command::Lib(json!({"op":"confirm_erase","ticket":e["ticket"]})),
                    Warn,
                    ok && !a.pending("clips", "confirm_erase"),
                );
            }
            Panel::Player => {
                let state = &c.playback;
                let screen = self.take((self.f.content.h - 87.).max(150.));
                self.f.fill(screen, 8., BLACK);
                if state.failed || c.lease.is_none() && !a.pending("clips", "play") {
                    self.f.text(
                        screen.inset(10., 10.),
                        a.t("clip.failed"),
                        font(15).wrap().mid(),
                        MILK,
                    );
                } else {
                    if let Some(poster) = c.posters.get(&n(&c.item["id"])) {
                        self.f.picture(screen, poster.clone(), false);
                    }
                    if !state.ready {
                        let label = a.t("rec.working");
                        let plate = screen.center((width(label, 15.) + 38.).min(screen.w), 38.);
                        self.f.pill(plate, Ink(0xc509090b), RULE);
                        self.f.text(plate, label, font(15).mid(), WHITE);
                    }
                    self.f.player = Some(screen);
                }
                let track = self.take(28.);
                let fill = (state.current / state.duration.max(0.001)).clamp(0., 1.) as f32;
                self.f.fill(track.center(track.w, 4.), 2., RULE);
                self.f.fill(
                    rect(track.x, track.cy() - 2., track.w * fill, 4.),
                    2.,
                    WHITE,
                );
                self.f.fill(
                    rect(track.x + track.w * fill - 5., track.cy() - 5., 10., 10.),
                    5.,
                    WHITE,
                );
                self.register(
                    "play.position",
                    track,
                    a.t("clip.seek"),
                    Kind::Number(
                        state.current.round().to_string(),
                        0.,
                        state.duration.max(0.),
                        1.,
                    ),
                    Command::Field("clip.seek".into()),
                    state.ready,
                );
                let bar = self.take(40.);
                self.button(
                    "transport",
                    rect(bar.x, bar.y, 128., 40.),
                    if state.playing {
                        "rec.pause"
                    } else {
                        "clip.play"
                    },
                    if state.playing { "Pause" } else { "Play" },
                    do_it("clip.transport"),
                    Main,
                    state.ready,
                );
                self.small(
                    "play.cut",
                    rect(bar.x + 135., bar.y, 40., 40.),
                    "edit.title",
                    "Scissors",
                    choose("edit.open", c.item["id"].clone()),
                    !a.in_editor(),
                );
                self.f.text(
                    bar.inset(178., 0.),
                    format!(
                        "{} / {}",
                        time((state.current * 1000.) as u64, false),
                        time((state.duration * 1000.) as u64, false)
                    ),
                    font(15).mid(),
                    MILK,
                );
                self.button(
                    "play.audio",
                    rect(bar.right() - 175., bar.y, 175., 40.),
                    if state.muted {
                        "clip.audio"
                    } else {
                        "rec.mute"
                    },
                    if state.muted { "Volume2" } else { "VolumeX" },
                    do_it("clip.mute"),
                    Glass,
                    state.ready,
                );
            }
            _ => {}
        }
    }
}
