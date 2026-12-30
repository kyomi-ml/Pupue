use super::*;
use crate::app::editor::edit_time;

fn ratio(shape: &str) -> &'static str {
    match shape {
        "portrait" => "9:16",
        "square" => "1:1",
        _ => "16:9",
    }
}

impl View<'_> {
    pub(super) fn editor_sheet(&mut self, p: Panel) {
        let a = self.a;
        let e = &a.editor;
        let busy = a.changing_edit();
        match p {
            Panel::Editor => self.editor_workspace(),
            Panel::Custom("segments") => {
                for (i, p) in e.parts().iter().enumerate() {
                    self.row(
                        &format!("cut.segment.{i}"),
                        &format!("{:02}   {}", i + 1, s(&p["source"]["title"])),
                        if e.selected == i { "Check" } else { "Film" },
                        &edit_time(e.start(i)),
                        choose("edit.part", i),
                        true,
                    );
                }
            }
            Panel::EditPart => self.editor_part(),
            Panel::EditOutput => {
                self.pill(
                    "cut.out.apply",
                    "rec.apply",
                    "Check",
                    do_it("edit.saveOutput"),
                    Main,
                    !busy,
                );
                self.section("edit.shape");
                self.edit_choices(
                    "shape",
                    &[
                        ("landscape", "16:9"),
                        ("portrait", "9:16"),
                        ("square", "1:1"),
                    ],
                );
                self.section("Разрешение");
                self.number_choices("side", &[360, 720, 1080]);
                self.section("FPS");
                self.number_choices("fps", &[24, 25, 30, 50, 60]);
                self.section("rec.encoder");
                self.edit_choices("encoder", &[("software", "CPU"), ("hardware", "GPU")]);
                self.detail("edit.encoderTip");
            }
            Panel::EditSources => {
                self.field("cut.query", "clip.search");
                let offset = n(&e.list["offset"]);
                let limit = n(&e.list["limit"]);
                let total = n(&e.list["total"]);
                if total > limit && limit != 0 {
                    self.edit_pair(
                        (
                            "cut.page.back",
                            "rec.back",
                            choose("edit.page", offset.saturating_sub(limit)),
                            offset > 0,
                        ),
                        (
                            "cut.page.next",
                            "edit.next",
                            choose("edit.page", offset + limit),
                            offset + limit < total,
                        ),
                    );
                }
                if a.pending("clips", "edit_sources") || e.filter_due.is_some() {
                    self.detail("rec.working");
                    return;
                }
                if total == 0 {
                    self.detail("clip.noResults");
                }
                for item in rows(&e.list["items"]) {
                    let id = n(&item["id"]);
                    self.row(
                        &format!("cut.add.{id}"),
                        s(&item["title"]),
                        "Film",
                        &time(n(&item["duration"]), false),
                        choose("edit.add", id),
                        !busy && item["available"] == true && item["trash"] != true,
                    );
                }
            }
            Panel::EditCaptions => {
                let list = rows(&e.doc["project"]["captions"]);
                self.pill(
                    "cut.caption.new",
                    "edit.newCaption",
                    "Plus",
                    do_it("edit.subtitle"),
                    Main,
                    e.caption_space() && !busy && !e.transcribing(),
                );
                self.section("edit.autoTitle");
                if e.transcribing() {
                    self.detail("edit.autoWorking");
                    self.pill(
                        "cut.auto.stop",
                        "lab.cancel",
                        "X",
                        do_it("edit.cancel"),
                        Glass,
                        !busy && e.render["state"] != "canceling",
                    );
                } else if e.queued() {
                    self.detail("edit.pending");
                } else if e.speech_available() {
                    if e.owns_output() && e.render["state"] == "transcribed" {
                        self.detail(s(&e.render["notice"]));
                    } else {
                        self.detail("edit.autoTip");
                    }
                    for (i, label) in rows(&e.part()["source"]["labels"]).iter().enumerate() {
                        self.row(
                            &format!("cut.auto.{i}"),
                            &format!("{} · {} · {}", a.t("edit.autoStart"), i + 1, s(label)),
                            "AlignLeft",
                            "",
                            choose("edit.autoStart", i),
                            !busy && !e.running(),
                        );
                    }
                } else {
                    self.detail(if !e.caption_space() {
                        "edit.autoLimit"
                    } else {
                        "edit.autoNeed"
                    });
                }
                if list.is_empty() {
                    self.detail("edit.captionTip");
                } else {
                    self.section("edit.captions");
                }
                for (i, c) in list.iter().enumerate() {
                    let stamp = format!(
                        "{} – {}",
                        edit_time(n(&c["start"])),
                        edit_time(n(&c["end"]))
                    );
                    self.row(
                        &format!("caption.{i}"),
                        &s(&c["text"]).replace('\n', " "),
                        "AlignLeft",
                        &stamp,
                        choose("edit.subtitle", i),
                        !busy && !e.transcribing(),
                    );
                }
            }
            Panel::EditCaption => {
                self.pill(
                    "cut.caption.apply",
                    "rec.apply",
                    "Check",
                    do_it("edit.saveCaption"),
                    Main,
                    !busy,
                );
                self.number(
                    "cut.in",
                    "edit.start",
                    0.,
                    e.duration().saturating_sub(1) as f64,
                    10.,
                );
                self.number("cut.out", "edit.end", 1., e.duration() as f64, 10.);
                for i in 0..3 {
                    self.field(
                        &format!("cut.line{i}"),
                        &format!("{} {}", a.t("edit.line"), i + 1),
                    );
                }
                if e.captions.is_some() {
                    self.pill(
                        "cut.caption.remove",
                        "Удалить",
                        "Trash2",
                        do_it("edit.delCaption"),
                        Warn,
                        !busy,
                    );
                }
                self.detail("edit.captionTip");
            }
            Panel::Custom("renderQuit") => {
                self.detail(if e.transcribing() {
                    "edit.autoWorking"
                } else {
                    "edit.exit"
                });
                self.pair(
                    ("cut.stay", "rec.back", Command::Back),
                    ("cut.abort", "lab.cancel", do_it("edit.cancelQuit")),
                    !busy,
                );
            }
            _ => {}
        }
    }
    fn editor_workspace(&mut self) {
        let a = self.a;
        let e = &a.editor;
        let busy = a.changing_edit();
        if e.queued() {
            if e.render["state"] == "saved" {
                self.detail("clip.indexFailed");
                self.detail(s(&e.render["index_error"]));
                self.detail(s(&e.render["path"]));
                self.pill(
                    "cut.copyPath",
                    "edit.path",
                    "Copy",
                    choose("copy", e.render["path"].clone()),
                    Glass,
                    true,
                );
            } else {
                self.detail("edit.pending");
                self.detail(s(&e.render["message"]));
            }
            self.edit_pair(
                ("cut.resume", "clip.retry", do_it("edit.resume"), !busy),
                ("cut.cancel", "lab.cancel", do_it("edit.cancel"), !busy),
            );
        }
        if e.doc.is_null() {
            if e.error.is_empty() {
                self.detail("rec.working");
            } else {
                self.detail(&e.error);
                self.pill(
                    "cut.reload",
                    "rec.refresh",
                    "RefreshCw",
                    do_it("edit.reload"),
                    Glass,
                    !a.changing_edit(),
                );
            }
            return;
        }
        let len = e.parts().len();
        let i = e.selected;
        let out = e.output();
        let top = self.take(42.);
        self.small(
            "cut.undo",
            rect(top.x, top.y, 36., 36.),
            "edit.undo",
            "Undo2",
            do_it("edit.undo"),
            !busy && e.doc["undo"] == true,
        );
        self.small(
            "cut.redo",
            rect(top.x + 38., top.y, 36., 36.),
            "edit.redo",
            "RotateCw",
            do_it("edit.redo"),
            !busy && e.doc["redo"] == true,
        );
        self.f.text(
            rect(top.x + 86., top.y, top.w - 273., 35.),
            s(&e.part()["source"]["title"]),
            font(15).strong(),
            WHITE,
        );
        let export = rect(top.right() - 177., top.y, 177., 36.);
        if e.running() {
            let status = if e.transcribing() {
                a.t("lab.cancel").to_owned()
            } else {
                format!("{}   {}%", a.t("lab.cancel"), n(&e.render["progress"]) / 10)
            };
            self.button(
                "cut.cancel",
                export,
                &status,
                "X",
                do_it("edit.cancel"),
                Glass,
                !busy && e.render["state"] != "canceling",
            );
        } else {
            self.button(
                "cut.export",
                export,
                "edit.export",
                "Download",
                do_it("edit.render"),
                Main,
                !busy && !e.queued(),
            );
        }
        self.gap(5.);
        let h = (self.f.content.h - 203.).clamp(222., 480.);
        let workspace = self.take(h);
        let right = (workspace.w * 0.326).clamp(222., 312.);
        let screen = rect(workspace.x, workspace.y, workspace.w - right - 14., h);
        self.f.fill(screen, 14., BLACK);
        if e.frame_error {
            self.button(
                "cut.retry",
                screen.center(154., 36.),
                "rec.refresh",
                "RefreshCw",
                do_it("edit.retry"),
                Glass,
                true,
            );
        } else if let Some(ref image) = e.image {
            self.f.picture(screen.inset(2., 2.), image.clone(), false);
        } else {
            self.f
                .text(screen, a.t("rec.working"), font(14).mid(), SOFT);
        }
        self.f.edge(screen.inset(0.5, 0.5), 14., RULE, 1.);
        let r = rect(workspace.right() - right, workspace.y, right, h);
        self.card(r, 17.);
        let left = r.x + 11.;
        let inner = r.w - 22.;
        self.f.text(
            rect(left + 6., r.y + 5., inner - 12., 31.),
            format!("{}  {:02} / {:02}", a.t("edit.part"), i + 1, len),
            font(14).strong(),
            WHITE,
        );
        self.small(
            "cut.segments",
            rect(r.right() - 45., r.y + 2., 34., 32.),
            "edit.part",
            "List",
            Command::Show(Panel::Custom("segments")),
            len > 0,
        );
        let options = format!("{}  ·  {}p", ratio(s(&out["shape"])), n(&out["side"]));
        let captions = rows(&e.doc["project"]["captions"]).len().to_string();
        let row_h = ((r.h - 80.) / 4.).clamp(34., 50.);
        for (j, (key, icon, panel, value)) in [
            ("edit.tools", "SlidersHorizontal", Panel::EditPart, ""),
            (
                "edit.captions",
                "AlignLeft",
                Panel::EditCaptions,
                captions.as_str(),
            ),
            (
                "edit.output",
                "Settings2",
                Panel::EditOutput,
                options.as_str(),
            ),
            ("edit.add", "Plus", Panel::EditSources, ""),
        ]
        .into_iter()
        .enumerate()
        {
            let rb = rect(left, r.y + 35. + j as f32 * row_h, inner, row_h);
            self.row_at(
                &format!("cut.tool.{j}"),
                rb,
                key,
                icon,
                value,
                Command::Show(panel),
                !busy && (j != 3 || len < 128),
            );
            self.rule(rb.inset(6., 0.));
        }
        let foot = rect(left, r.bottom() - 41., inner, 36.);
        let status = if e.transcribing() {
            self.t("edit.autoTitle")
        } else if e.running() {
            format!("{}%", n(&e.render["progress"]) / 10)
        } else if busy {
            self.t("rec.working")
        } else if n(&e.doc["revision"]) > 0 {
            self.t("edit.auto")
        } else {
            self.t("edit.original")
        };
        if !e.queued() && e.owns_output() && e.render["state"] == "saved" {
            if e.render["id"].is_number() {
                self.button(
                    "cut.result",
                    foot,
                    "edit.result",
                    "Play",
                    do_it("edit.playOutput"),
                    Glass,
                    true,
                );
            } else {
                self.button(
                    "cut.copyPath",
                    foot,
                    "edit.path",
                    "Copy",
                    choose("copy", e.render["path"].clone()),
                    Glass,
                    true,
                );
            }
        } else {
            self.f.text(foot, status, font(12).mid(), SOFT);
        }
        self.gap(6.);
        let bar = self.take(39.);
        self.small(
            "cut.step.back",
            rect(bar.x, bar.y, 35., 35.),
            "edit.previousFrame",
            "ChevronLeft",
            choose("edit.step", false),
            e.position > 0,
        );
        let playing = e.playing.is_some();
        self.button(
            "cut.play",
            rect(bar.x + 36., bar.y, 35., 35.),
            if playing { "rec.pause" } else { "edit.preview" },
            if playing { "Pause" } else { "Play" },
            do_it("edit.transport"),
            Glass,
            true,
        );
        self.small(
            "cut.step.next",
            rect(bar.x + 71., bar.y, 35., 35.),
            "edit.nextFrame",
            "ChevronRight",
            choose("edit.step", true),
            e.position + 1 < e.duration(),
        );
        self.f.text(
            rect(bar.x + 116., bar.y, bar.w - 280., 35.),
            format!(
                "{}    /    {}",
                edit_time(e.position),
                edit_time(e.duration())
            ),
            font(14).strong(),
            MILK,
        );
        self.button(
            "cut.split",
            rect(bar.right() - 154., bar.y, 154., 35.),
            "edit.split",
            "Scissors",
            do_it("edit.split"),
            Glass,
            e.split() && !busy,
        );
        self.edit_timeline();
        self.gap(7.);
        let bar = self.take(37.);
        let mut x = bar.x;
        for (key, icon, action, ok) in [
            (
                "edit.left",
                "ArrowLeft",
                choose("edit.move", i.saturating_sub(1)),
                i > 0,
            ),
            (
                "edit.right",
                "ChevronRight",
                choose("edit.move", i + 1),
                i + 1 < len,
            ),
            ("edit.duplicate", "Copy", do_it("edit.duplicate"), len < 128),
            ("Удалить", "Trash2", do_it("edit.remove"), len > 1),
        ] {
            self.small(
                &format!("cut.{icon}"),
                rect(x, bar.y, 34., 34.),
                key,
                icon,
                action,
                !busy && ok,
            );
            x += 38.;
        }
        self.f.text(
            rect(x + 5., bar.y, bar.right() - x - 8., 34.),
            a.t("edit.previewTip"),
            font(12).right(),
            SOFT,
        );
        if !e.queued() && e.owns_output() && e.render["state"] == "saved" {
            self.detail(s(&e.render["path"]));
        } else if !e.queued() && e.owns_output() && e.render["state"] == "error" {
            self.detail(s(&e.render["message"]));
        }
    }
    fn edit_timeline(&mut self) {
        let a = self.a;
        let e = &a.editor;
        let r = self.take(59.);
        self.f.fill(r, 12., Ink(0x70000000));
        let b = r.inset(7., 5.);
        let duration = e.duration().max(1);
        let x = |ms: u64| b.x + b.w * (ms.min(duration) as f32 / duration as f32);
        for i in 0..=40 {
            let width = if i % 5 == 0 { 7. } else { 3. };
            self.f.fill(
                rect((b.x + b.w * (i as f32 / 40.)).round(), b.y, 1., width),
                0.,
                RULE,
            );
        }
        for (i, part) in e.parts().iter().enumerate() {
            let start = e.start(i);
            let end = if i + 1 == e.parts().len() {
                duration
            } else {
                e.start(i + 1)
            };
            let left = x(start);
            let rr = rect(left, b.y + 11., (x(end) - left - 2.).max(1.), 30.);
            let active = i == e.selected;
            self.f.fill(
                rr,
                rr.w.min(8.) / 2.,
                if active {
                    Ink(0xffe6e5e7)
                } else {
                    Ink(0xff414146)
                },
            );
            if rr.w > 42. {
                let title = format!("{:02}   {}", i + 1, s(&part["source"]["title"]));
                self.f.text(
                    rr.inset(9., 0.),
                    title,
                    font(12).strong(),
                    if active { DARK } else { WHITE },
                );
            }
        }
        for c in rows(&e.doc["project"]["captions"]) {
            let start = x(n(&c["start"]));
            self.f.fill(
                rect(
                    start,
                    b.bottom() - 5.,
                    (x(n(&c["end"])) - start).max(1.),
                    3.,
                ),
                1.5,
                MILK,
            );
        }
        let at = x(e.position);
        self.f
            .fill(rect(at - 2., r.y + 4., 4., r.h - 7.), 2., Ink(0x9a000000));
        self.f
            .fill(rect(at - 1., r.y + 3., 2., r.h - 7.), 1., WHITE);
        self.f.pill(rect(at - 5., r.y + 1., 10., 10.), WHITE, RULE);
        self.register(
            "edit.position",
            rect(b.x, r.y, b.w, r.h),
            a.t("edit.position"),
            Kind::Number(
                e.position.to_string(),
                0.,
                duration.saturating_sub(1) as f64,
                1.,
            ),
            Command::Field("edit.seek".into()),
            true,
        );
    }
}

impl View<'_> {
    fn edit_choices(&mut self, field: &str, items: &[(&str, &str)]) {
        let e = &self.a.editor;
        self.choices(
            &format!("cut.{field}"),
            items
                .iter()
                .map(|(value, label)| {
                    (
                        *label,
                        choose("edit.set", json!([field, value])),
                        e.draft[field] == *value,
                    )
                })
                .collect(),
        );
        self.gap(7.);
    }
    fn number_choices(&mut self, key: &str, items: &[u32]) {
        let labels = items.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let current = &self.a.editor.draft[key];
        self.choices(
            &format!("cut.{key}"),
            items
                .iter()
                .zip(&labels)
                .map(|(v, label)| {
                    (
                        label.as_str(),
                        choose("edit.set", json!([key, v])),
                        *current == *v,
                    )
                })
                .collect(),
        );
        self.gap(6.);
    }
    fn edit_pair(&mut self, l: (&str, &str, Command, bool), r: (&str, &str, Command, bool)) {
        let row = self.take(42.);
        let w = (row.w - 8.) / 2.;
        self.button(l.0, rect(row.x, row.y, w, 36.), l.1, "", l.2, Glass, l.3);
        self.button(
            r.0,
            rect(row.x + w + 8., row.y, w, 36.),
            r.1,
            "",
            r.2,
            Glass,
            r.3,
        );
    }
    fn editor_part(&mut self) {
        let a = self.a;
        let e = &a.editor;
        let part = e.part();
        self.pill(
            "cut.apply",
            "rec.apply",
            "Check",
            do_it("edit.savePart"),
            Main,
            !a.changing_edit(),
        );
        self.choices(
            "cut.section",
            ["edit.trim", "edit.crop", "edit.style", "rec.sound"]
                .into_iter()
                .enumerate()
                .map(|(i, k)| (k, choose("edit.section", i), e.section == i as u64))
                .collect(),
        );
        self.gap(8.);
        match e.section {
            0 => {
                let d = n(&part["source"]["duration"]);
                self.detail(&format!(
                    "{}   ·   {}  /  {}",
                    s(&part["source"]["title"]),
                    edit_time(e.source_time()),
                    edit_time(d)
                ));
                self.number(
                    "cut.start",
                    "edit.start",
                    0.,
                    d.saturating_sub(1) as f64,
                    10.,
                );
                self.number("cut.end", "edit.end", 1., d as f64, 10.);
                self.edit_pair(
                    ("cut.left", "edit.setIn", choose("edit.fill", "start"), true),
                    ("cut.right", "edit.setOut", choose("edit.fill", "end"), true),
                );
                self.number("cut.speed", "edit.speed", 25., 400., 5.);
                self.number("cut.freeze", "edit.freeze", 0., 60000., 100.);
                self.detail("edit.freezeHint");
            }
            1 => {
                self.choices(
                    "cut.fit",
                    vec![
                        (
                            "edit.fit",
                            choose("edit.set", json!(["fit", true])),
                            e.draft["fit"] == true,
                        ),
                        (
                            "edit.fill",
                            choose("edit.set", json!(["fit", false])),
                            e.draft["fit"] == false,
                        ),
                    ],
                );
                self.gap(9.);
                self.number("cut.zoom", "edit.zoom", 100., 400., 5.);
                self.number("cut.x", "edit.x", -100., 100., 1.);
                self.number("cut.y", "edit.y", -100., 100., 1.);
                self.detail("edit.cropTip");
            }
            2 => {
                self.field("cut.title", "edit.text");
                self.section("edit.look");
                for (j, entries) in [
                    [
                        ("natural", "edit.natural"),
                        ("mono", "edit.mono"),
                        ("contrast", "edit.contrast"),
                    ],
                    [
                        ("warm", "edit.warm"),
                        ("cool", "edit.cool"),
                        ("negative", "edit.negative"),
                    ],
                ]
                .iter()
                .enumerate()
                {
                    self.choices(
                        &format!("cut.look{j}"),
                        entries
                            .iter()
                            .map(|&(v, k)| {
                                (
                                    k,
                                    choose("edit.set", json!(["look", v])),
                                    e.draft["look"] == v,
                                )
                            })
                            .collect(),
                    );
                    self.gap(5.);
                }
                if e.selected > 0 {
                    self.section("edit.transition");
                    self.edit_choices(
                        "join",
                        &[
                            ("cut", "edit.cut"),
                            ("fade", "edit.fade"),
                            ("slide", "edit.slide"),
                            ("dip", "edit.dip"),
                        ],
                    );
                    if e.draft["join"] != "cut" {
                        self.number("cut.blend", "edit.transitionMs", 1., 5000., 50.);
                    }
                } else {
                    self.detail("edit.noJoin");
                }
            }
            _ => {
                let labels = rows(&part["source"]["labels"]);
                if labels.is_empty() {
                    self.detail("edit.silent");
                } else {
                    self.detail("edit.gains");
                    for (i, key) in labels.iter().enumerate() {
                        let name = s(key).trim();
                        let label = if name.is_empty() {
                            self.t("edit.track")
                        } else {
                            name.to_string()
                        };
                        self.number(
                            &format!("cut.audio{i}"),
                            &format!("{}   ·   {label}   %", i + 1),
                            0.,
                            200.,
                            5.,
                        );
                    }
                }
            }
        }
    }
}
