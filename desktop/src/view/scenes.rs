use super::*;
fn icon(kind: &str) -> &'static str {
    match kind {
        "color" => "Paintbrush",
        "capture" => "ScreenShare",
        "input" => "AppWindow",
        "browser" => "PanelTop",
        "camera" => "Camera",
        "image" => "Image",
        "text" => "AlignLeft",
        "slideshow" => "Files",
        "video" => "FileVideo",
        _ => "Layers",
    }
}
fn edit(v: Value) -> Command {
    choose("scene.edit", v)
}
fn form(v: Value) -> Command {
    choose("scene.form", v)
}
fn sheet(k: &'static str) -> Command {
    Command::Show(Panel::Custom(k))
}
fn confirm(v: Value) -> Command {
    choose("scene.confirm", v)
}

fn fit_picture(area: Rect, ratio: f32) -> Rect {
    let width = area.w.min(area.h * ratio);
    area.center(width, width / ratio)
}

impl View<'_> {
    pub(super) fn home_scene(&mut self, r: Rect, area: Rect, name: &str) {
        self.f
            .icon(rect(r.x + 18., r.y + 17., 17., 17.), "Layers", WHITE);
        self.f.text(
            rect(r.x + 45., r.y + 10., r.w - 230., 30.),
            name,
            font(15).strong(),
            WHITE,
        );
        self.f.text(
            rect(r.right() - 182., r.y + 10., 160., 30.),
            self.a.media.quality(true),
            font(13).right(),
            MILK,
        );
        if let Some(frame) = self.a.scenes.output_image(&self.a.media) {
            self.f.picture(
                fit_picture(area, self.a.media.scene_ratio()),
                frame.clone(),
                false,
            );
        } else {
            self.f.icon(area.center(50., 50.), "Layers", MUTED);
        }
        self.button(
            "stage.scene",
            rect(area.cx() - 85., r.bottom() - 39., 170., 33.),
            "scene.title",
            "Layers",
            Command::Page(Tab::Scenes),
            Glass,
            true,
        );
    }
    pub(super) fn scenes_page(&mut self) {
        let a = self.a;
        let state = &a.scenes;
        let active = &state.doc["active"];
        let current = state.scene();
        let ready = !a.stage_busy();
        let armed = a.media.state["scene"].is_string();
        let live = a.media.active();
        let h = self.take(55.);
        let primary = rect(
            h.right() - (h.w * 0.26).min(235.),
            h.y + 7.,
            (h.w * 0.26).min(235.),
            38.,
        );
        let tools = primary.x - 96.;
        let book_width = (h.w * 0.25).min(236.);
        let book = rect(tools - 10. - book_width, primary.y, book_width, 38.);
        self.f.text(
            rect(h.x + 3., h.y, book.x - h.x - 12., h.h),
            if armed && live {
                format!("{} · {}", a.t("scene.onAir"), s(&a.media.state["scene"]))
            } else {
                a.t("scene.title").to_owned()
            },
            font(if armed && live { 17 } else { 27 }).strong(),
            WHITE,
        );
        self.button(
            "sc.book",
            book,
            active["name"].as_str().unwrap_or("scene.books"),
            "Folder",
            sheet("scene.books"),
            Glass,
            ready && active["name"].is_string(),
        );
        self.button(
            "ico.sc.mixer",
            rect(tools, primary.y, 38., 38.),
            "rec.mixer",
            "SlidersVertical",
            Command::Show(Panel::Mixer),
            Glass,
            true,
        );
        self.button(
            "ico.sc.live",
            rect(tools + 47., primary.y, 38., 38.),
            if a.media.sending() {
                a.media.stream_label()
            } else {
                "live.setup"
            },
            "Radio",
            sheet("live.setup"),
            if a.media.sending() { Selected } else { Glass },
            !a.media.camera_only()
                && !a.pending("recording", "broadcast")
                && a.media.state["pending"] != true,
        );
        if live {
            self.button(
                "sc.stop",
                primary,
                a.media.label(),
                "Square",
                self.stop_action(),
                Main,
                !a.pending("recording", "stop") && (!a.media.camera_only() || a.camera_stoppable()),
            );
        } else if armed {
            self.button(
                "sc.record",
                primary,
                a.media.label(),
                "Dot",
                rec("start"),
                Main,
                ready && !a.pending("recording", "start"),
            );
        } else {
            self.button(
                "sc.arm",
                primary,
                "scene.arm",
                "Check",
                do_it("scene.arm"),
                Main,
                ready && state.visible(),
            );
        }
        if !state.error.is_empty() {
            self.detail(&state.error);
            self.pill(
                "sc.reload",
                "scene.retry",
                "RefreshCw",
                do_it("scene.reload"),
                Glass,
                ready,
            );
        }
        if current.is_null() {
            self.detail(if a.media.busy() {
                "scene.busy"
            } else {
                "rec.working"
            });
            if ready && state.error.is_empty() {
                self.pill(
                    "sc.load",
                    "scene.retry",
                    "RefreshCw",
                    do_it("scene.reload"),
                    Glass,
                    true,
                );
            }
            return;
        }
        self.gap(5.);
        let layers_left = a.prefs["sceneLayersLeft"] == true;
        let side = (self.w * 0.326).clamp(273., 379.);
        let w = self.w - side - 14.;
        let height = ((w - 16.) / a.media.scene_ratio()).clamp(182., (self.f.h - 315.).max(182.));
        let base = self.take(height + 64.);
        let (image_x, layers_x) = if layers_left {
            (base.right() - w, base.x)
        } else {
            (base.x, base.right() - side)
        };
        let image = rect(image_x, base.y, w, base.h);
        self.card(image, 19.);
        let canvas = rect(image.x + 8., image.y + 8., w - 16., height);
        self.scene_image(canvas, current);
        let y = canvas.bottom() + 7.;
        self.button(
            "sc.preview",
            rect(canvas.x + 2., y, 178f32.min(canvas.w * 0.47), 38.),
            if a.pending("recording", "scene_preview") {
                "rec.working"
            } else {
                "clip.preview"
            },
            "Eye",
            do_it("scene.preview"),
            Glass,
            ready && state.visible(),
        );
        if live && armed {
            self.button(
                "sc.take",
                rect(
                    canvas.right() - 2. - 205f32.min(canvas.w * 0.49),
                    y,
                    205f32.min(canvas.w * 0.49),
                    38.,
                ),
                "scene.mix",
                "ArrowRight",
                do_it("scene.mix"),
                Main,
                ready && state.visible() && a.media.state["stats"]["paused"] != true,
            );
        } else if armed {
            self.button(
                "sc.clear",
                rect(
                    canvas.right() - 2. - 205f32.min(canvas.w * 0.49),
                    y,
                    205f32.min(canvas.w * 0.49),
                    38.,
                ),
                "scene.clear",
                "X",
                do_it("scene.clear"),
                Glass,
                ready,
            );
        } else {
            self.f.text(
                rect(canvas.x + 185., y, canvas.w - 196., 38.),
                a.media.quality(true),
                font(13).right(),
                SOFT,
            );
        }
        let sidebar = rect(layers_x, base.y, side, base.h);
        self.card(sidebar, 19.);
        let pane = sidebar.inset(12., 10.);
        self.f.text(
            rect(pane.x + 5., pane.y, pane.w - 137., 35.),
            a.t("scene.layers"),
            font(17).strong(),
            WHITE,
        );
        self.button(
            "ico.sc.position",
            rect(pane.right() - 125., pane.y, 37., 35.),
            if layers_left {
                "scene.positionRight"
            } else {
                "scene.positionLeft"
            },
            "PanelLeft",
            Command::TogglePref("sceneLayersLeft"),
            if layers_left { Selected } else { Glass },
            true,
        );
        self.button(
            "ico.sc.grid",
            rect(pane.right() - 82., pane.y, 37., 35.),
            "scene.grid",
            "LayoutGrid",
            sheet("scene.grid"),
            Glass,
            ready,
        );
        self.button(
            "ico.sc.add",
            rect(pane.right() - 39., pane.y, 37., 35.),
            "scene.add",
            "Plus",
            sheet("scene.add"),
            Main,
            ready,
        );
        let list = state.layers();
        if list.is_empty() {
            self.f.icon(
                rect(pane.cx() - 16., pane.cy() - 44., 32., 32.),
                "Layers",
                SOFT,
            );
            self.button(
                "sc.empty",
                rect(pane.x + 14., pane.cy() + 7., pane.w - 28., 39.),
                "scene.add",
                "Plus",
                sheet("scene.add"),
                Glass,
                ready,
            );
        } else {
            let count = ((pane.h - 89.) / 41.) as usize;
            for (i, l) in list.iter().rev().take(count).enumerate() {
                self.scene_layer(
                    rect(pane.x, pane.y + 42. + i as f32 * 41., pane.w, 39.),
                    l,
                    ready,
                );
            }
            self.button(
                "sc.list",
                rect(pane.x, pane.bottom() - 36., pane.w, 36.),
                "scene.allLayers",
                "List",
                sheet("scene.allLayers"),
                Glass,
                ready,
            );
        }
        self.gap(13.);
        let h = self.take(92.);
        self.card(h, 18.);
        let r = h.inset(12., 10.);
        let ww = (r.w - 174.) / 3.;
        let list = rows(&active["scenes"]);
        let pos = list
            .iter()
            .position(|c| c["id"] == current["id"])
            .unwrap_or(0);
        let start = pos.saturating_sub(1).min(list.len().saturating_sub(3));
        for (i, it) in list.iter().enumerate().skip(start).take(3) {
            let card = rect(r.x + (i - start) as f32 * ww, r.y, ww - 8., r.h);
            let id = n(&it["id"]);
            let selected = it["id"] == current["id"];
            let key = format!("sc.pick.{id}");
            if selected || self.hot(&key) {
                self.f.fill(
                    card,
                    13.,
                    if selected {
                        Ink(0x24ffffff)
                    } else {
                        Ink(0x12ffffff)
                    },
                );
                self.f.edge(card.inset(0.5, 0.5), 12.5, RULE, 1.);
            }
            self.f.text(
                rect(card.x + 13., card.y + 6., card.w - 24., 22.),
                format!("{:02}", i + 1),
                font(12).strong(),
                SOFT,
            );
            let name = s(&it["name"]);
            self.f.text(
                rect(card.x + 13., card.y + 28., card.w - 23., 32.),
                name,
                font(15).strong(),
                WHITE,
            );
            if selected {
                self.f.icon(
                    rect(card.right() - 29., card.y + 10., 15., 15.),
                    "CircleCheck",
                    WHITE,
                );
            }
            self.register(
                &key,
                card,
                name,
                Kind::Button,
                if selected {
                    sheet("scene.manage")
                } else {
                    edit(json!({"kind":"select","id":id}))
                },
                ready,
            );
        }
        if list.len() < 3 {
            self.button(
                "sc.new",
                rect(r.x + list.len() as f32 * ww, r.y + 15., ww - 8., 42.),
                "scene.new",
                "Plus",
                form(json!({"kind":"scene"})),
                Glass,
                ready,
            );
        }
        self.button(
            "sc.manage",
            rect(r.right() - 168., r.y + 15., 166., 42.),
            "scene.manage",
            "List",
            sheet("scene.manage"),
            Glass,
            ready,
        );
        self.gap(9.);
        if live {
            self.detail(if armed { "scene.mixTip" } else { "scene.busy" });
        } else if !armed {
            self.detail("scene.previewTip");
        }
    }
    fn scene_image(&mut self, r: Rect, current: &Value) {
        self.f.fill(r, 12., Ink(0xff09090b));
        if let Some(image) = self.a.scenes.draft_image(&self.a.media) {
            let picture = fit_picture(r.inset(4., 4.), self.a.media.scene_ratio());
            self.f.picture(picture, image.clone(), false);
        } else {
            self.f.clip(r.inset(4., 4.));
            for i in 1..=2 {
                let x = r.x + r.w * i as f32 / 3.;
                let y = r.y + r.h * i as f32 / 3.;
                self.f.line((x, r.y), (x, r.bottom()), Ink(0x0effffff), 1.);
                self.f.line((r.x, y), (r.right(), y), Ink(0x0effffff), 1.);
            }
            self.f.end();
            self.f
                .icon(rect(r.cx() - 18., r.cy() - 50., 36., 36.), "Layers", MILK);
            let title = if self.a.scenes.visible() {
                s(&current["name"])
            } else {
                self.a.t("scene.empty")
            };
            self.f.text(
                rect(r.x + 20., r.cy(), r.w - 40., 30.),
                title,
                font(18).strong().mid(),
                WHITE,
            );
            self.f.text(
                rect(r.x + 16., r.cy() + 34., r.w - 32., 27.),
                self.a.t(if self.a.scenes.visible() {
                    "scene.sample"
                } else {
                    "scene.emptyTip"
                }),
                font(13).mid(),
                SOFT,
            );
        }
    }
    fn scene_layer(&mut self, r: Rect, l: &Value, ready: bool) {
        let id = n(&l["id"]);
        let stage = &self.a.scenes;
        let item = stage.item(l);
        let locked = l["locked"] == true;
        let hidden = l["hidden"] == true;
        let selected = id == stage.selected;
        let title = stage.name(l);
        let key = format!("sc.layer.{id}");
        if self.hot(&key) || selected {
            self.f
                .fill(r, 10., Ink(if selected { 0x1effffff } else { 0x15ffffff }));
        }
        let icon = if l["group"].is_number() {
            "Boxes"
        } else {
            icon(s(&item["media"]["kind"]))
        };
        self.f
            .icon(rect(r.x + 10., r.cy() - 8., 16., 16.), icon, SOFT);
        self.f.text(
            rect(r.x + 36., r.y, r.w - 112., r.h),
            title,
            font(14),
            if hidden { MUTED } else { WHITE },
        );
        self.register(
            &key,
            rect(r.x, r.y, r.w - 76., r.h),
            title,
            Kind::Button,
            choose("scene.layer", id),
            ready,
        );
        self.small(
            &format!("ico.lock.{id}"),
            rect(r.right() - 73., r.cy() - 17., 34., 34.),
            if locked { "scene.unlock" } else { "scene.lock" },
            if locked { "Lock" } else { "LockOpen" },
            edit(json!({"kind":"lock","id":id})),
            ready,
        );
        self.small(
            &format!("ico.eye.{id}"),
            rect(r.right() - 37., r.cy() - 17., 34., 34.),
            if hidden { "scene.show" } else { "scene.hide" },
            if hidden { "EyeOff" } else { "Eye" },
            edit(json!({"kind":"visibility","id":id})),
            ready && !locked,
        );
    }

    pub(super) fn scene_sheet(&mut self, key: &str) {
        let a = self.a;
        let state = &a.scenes;
        let active = &state.doc["active"];
        let current = state.scene();
        let ready = !a.stage_busy();
        let draft = &state.draft;
        let layer = state.layer();
        let src = state.item(layer);
        let id = state.selected;
        let kind = s(&src["media"]["kind"]);
        match key {
            "scene.keys" => {
                self.detail("scene.keyHelp");
                if !state.error.is_empty() {
                    self.detail(&state.error);
                }
                let bound = a.media.shortcuts.get(a.media.selected).map(|s| &s["scene"]);
                for item in rows(&active["scenes"]) {
                    let id = n(&item["id"]);
                    self.row(
                        &format!("scene.hotkey.{id}"),
                        s(&item["name"]),
                        if bound == Some(&item["id"]) {
                            "Check"
                        } else {
                            "Layers"
                        },
                        &format!("#{id}"),
                        choose("rec.sceneKey", id),
                        ready,
                    );
                }
            }
            "scene.grid" => self.scene_grid(),
            "scene.mix" => self.scene_transition(),
            "scene.effects" => self.scene_effects(),
            "scene.obs" => {
                self.detail("scene.obsHelp");
                self.field("scene.obsFile", "scene.path");
                self.pill(
                    "sc.readObs",
                    "scene.obsCheck",
                    "Search",
                    do_it("scene.readObs"),
                    Main,
                    ready && !a.media.busy() && !a.field("scene.obsFile").trim().is_empty(),
                );
                self.detail("scene.obsIgnore");
                if !state.error.is_empty() {
                    self.detail(&state.error);
                }
            }
            "scene.obsReport" => self.obs_report(),
            "scene.books" => {
                self.pill(
                    "sc.book.new",
                    "scene.newBook",
                    "FolderPlus",
                    form(json!({"kind":"collection"})),
                    Main,
                    ready,
                );
                self.row(
                    "sc.obs",
                    "scene.obs",
                    "Files",
                    "JSON · INI",
                    sheet("scene.obs"),
                    ready && !a.media.busy(),
                );
                for item in rows(&state.doc["collections"]) {
                    let selected = item["id"] == active["id"];
                    self.row(
                        &format!("sc.book.{}", n(&item["id"])),
                        s(&item["name"]),
                        if selected { "Check" } else { "Folder" },
                        "",
                        edit(json!({"kind":"open","id":item["id"]})),
                        ready,
                    );
                }
                self.section(s(&active["name"]));
                self.row(
                    "sc.book.name",
                    "scene.rename",
                    "Pencil",
                    "",
                    form(json!({"kind":"rename","name":active["name"],"id":active["id"]})),
                    ready,
                );
                self.row(
                    "sc.book.delete",
                    "scene.deleteBook",
                    "Trash2",
                    "",
                    confirm(json!({"kind":"delete_collection","id":active["id"]})),
                    ready && rows(&state.doc["collections"]).len() > 1,
                );
            }
            "scene.manage" => {
                self.pill(
                    "sc.scene.new",
                    "scene.new",
                    "Plus",
                    form(json!({"kind":"scene"})),
                    Main,
                    ready,
                );
                for it in rows(&active["scenes"]) {
                    let selected = current["id"] == it["id"];
                    let count = rows(&it["layers"]).len();
                    self.row(
                        &format!("sc.scene.{}", n(&it["id"])),
                        s(&it["name"]),
                        if selected { "Check" } else { "Layers" },
                        &format!("{} · {count}", a.t("scene.layers")),
                        edit(json!({"kind":"select","id":it["id"]})),
                        ready,
                    );
                }
                self.section(s(&current["name"]));
                self.row(
                    "sc.scene.rename",
                    "scene.rename",
                    "Pencil",
                    "",
                    form(json!({"kind":"rename","name":current["name"],"id":current["id"]})),
                    ready,
                );
                self.row(
                    "sc.scene.duplicate",
                    "edit.duplicate",
                    "Copy",
                    "",
                    form(json!({"kind":"duplicate","name":format!("{} 2",s(&current["name"]))})),
                    ready,
                );
                self.row(
                    "sc.scene.delete",
                    "scene.delete",
                    "Trash2",
                    "",
                    confirm(json!({"kind":"remove_scene","id":current["id"]})),
                    ready && rows(&active["scenes"]).len() > 1,
                );
            }
            "scene.add" => {
                for (kind, label) in [
                    ("capture", "scene.primary"),
                    ("input", "scene.extra"),
                    ("browser", "scene.browser"),
                    ("camera", "scene.device"),
                    ("text", "scene.text"),
                    ("color", "scene.color"),
                    ("image", "scene.image"),
                    ("slideshow", "scene.slideshow"),
                    ("video", "scene.video"),
                ] {
                    let cmd = match kind {
                        "capture" => {
                            edit(json!({"kind":"add","name":a.t(label),"media":{"kind":"capture"}}))
                        }
                        "input" | "browser" => {
                            choose("scene.pick", json!({"browser":kind=="browser"}))
                        }
                        "camera" => do_it("scene.cameras"),
                        _ => form(json!({"kind":kind,"name":a.t(label)})),
                    };
                    self.row(
                        &format!("sc.add.{kind}"),
                        label,
                        icon(kind),
                        if kind == "capture" {
                            s(&a.media.state["source"]["label"])
                        } else {
                            ""
                        },
                        cmd,
                        ready,
                    );
                }
                if !rows(&active["sources"]).is_empty() {
                    self.section("scene.existing");
                    for it in rows(&active["sources"]) {
                        let id = n(&it["id"]);
                        let r = self.take(45.);
                        let in_use = rows(&active["scenes"]).iter().any(|scene| {
                            rows(&scene["layers"])
                                .iter()
                                .any(|l| l["item"]["kind"] == "source" && l["item"]["id"] == id)
                        });
                        let w = if in_use { r.w } else { r.w - 52. };
                        self.row_at(
                            &format!("sc.src.{id}"),
                            rect(r.x, r.y, w, r.h),
                            state.bound(&it["id"]).unwrap_or_else(|| s(&it["name"])),
                            icon(s(&it["media"]["kind"])),
                            "",
                            edit(json!({"kind":"place","item":{"kind":"source","id":id}})),
                            ready,
                        );
                        if !in_use {
                            self.small(
                                &format!("ico.src.remove.{id}"),
                                rect(r.right() - 45., r.y, 44., 44.),
                                "scene.remove",
                                "Trash2",
                                confirm(json!({"kind":"remove_source","id":id})),
                                ready,
                            );
                        }
                    }
                }
                if rows(&active["scenes"]).len() > 1 {
                    self.section("scene.nested");
                    for it in rows(&active["scenes"])
                        .iter()
                        .filter(|x| x["id"] != current["id"])
                    {
                        self.row(
                            &format!("sc.nest.{}", n(&it["id"])),
                            s(&it["name"]),
                            "Layers",
                            "",
                            edit(json!({"kind":"place","item":{"kind":"scene","id":it["id"]}})),
                            ready,
                        );
                    }
                }
            }
            "scene.choose" => {
                let browser = draft["browser"] == true;
                self.detail(if browser {
                    "scene.browserTip"
                } else {
                    "scene.bindTip"
                });
                for it in rows(&a.media.sources)
                    .iter()
                    .filter(|i| !browser || i["kind"] == "window")
                {
                    self.row(
                        &format!("sc.bind.{}", n(&it["token"])),
                        s(&it["label"]),
                        if it["kind"] == "window" {
                            "AppWindow"
                        } else {
                            "Monitor"
                        },
                        "",
                        choose("scene.bind", it["token"].clone()),
                        ready,
                    );
                }
                if a.pending("recording", "sources") {
                    self.detail("rec.working");
                }
            }
            "scene.device" => {
                self.detail("scene.deviceTip");
                if a.pending("recording", "cameras") {
                    self.detail("rec.working");
                } else if rows(&a.media.cameras).is_empty() {
                    self.detail("rec.cameraMissing");
                }
                for it in rows(&a.media.cameras) {
                    self.row(
                        &format!("sc.cam.{}", n(&it["token"])),
                        s(&it["name"]),
                        "Camera",
                        "",
                        choose("scene.device", it["token"].clone()),
                        ready,
                    );
                }
            }
            "scene.allLayers" => {
                self.pill(
                    "sc.add",
                    "scene.add",
                    "Plus",
                    sheet("scene.add"),
                    Main,
                    ready,
                );
                for l in state.layers().iter().rev() {
                    let r = self.take(45.);
                    self.scene_layer(r, l, ready);
                }
            }
            "scene.layer" => {
                if layer.is_null() {
                    return;
                }
                let unlocked = ready && layer["locked"] != true;
                let grouped = layer["group"].is_number();
                self.section(state.name(layer));
                self.toggle(
                    "sc.lock",
                    "scene.lock",
                    layer["locked"] == true,
                    edit(json!({"kind":"lock","id":id})),
                    ready,
                );
                self.toggle(
                    "sc.visible",
                    "scene.visible",
                    layer["hidden"] != true,
                    edit(json!({"kind":"visibility","id":id})),
                    unlocked,
                );
                self.row(
                    "sc.pose",
                    "scene.pose",
                    "Move",
                    "",
                    do_it("scene.pose"),
                    unlocked,
                );
                self.row(
                    "sc.effects",
                    "scene.effects",
                    "SlidersHorizontal",
                    "",
                    do_it("scene.effects"),
                    unlocked,
                );
                if matches!(kind, "color" | "image" | "video" | "text" | "slideshow") {
                    self.row(
                        "sc.replace",
                        "scene.replace",
                        "Pencil",
                        "",
                        do_it("scene.replace"),
                        unlocked,
                    );
                }
                if matches!(kind, "input" | "browser") {
                    self.row(
                        "sc.rebind",
                        "scene.bindTipShort",
                        "AppWindow",
                        "",
                        choose(
                            "scene.pick",
                            json!({"id":src["id"],"browser":kind=="browser"}),
                        ),
                        unlocked,
                    );
                }
                if kind == "capture" {
                    self.row(
                        "sc.pick",
                        "rec.pick",
                        "Monitor",
                        s(&a.media.state["source"]["label"]),
                        Command::Show(Panel::Sources),
                        a.media.switch_source(),
                    );
                }
                for (up, icon, label) in [
                    (true, "ArrowUp", "scene.up"),
                    (false, "ArrowDown", "scene.down"),
                ] {
                    self.row(
                        label,
                        label,
                        icon,
                        "",
                        edit(json!({"kind":"order","id":id,"up":up})),
                        unlocked,
                    );
                }
                if grouped {
                    self.row(
                        "sc.ungroup",
                        "scene.ungroup",
                        "Boxes",
                        "",
                        edit(json!({"kind":"ungroup","id":id})),
                        unlocked,
                    );
                    self.section("scene.moveGroup");
                    let r = self.take(41.);
                    let w = r.w * 0.25;
                    for (i, (ic, x, y)) in [
                        ("ChevronLeft", -100, 0),
                        ("ArrowUp", 0, -100),
                        ("ArrowDown", 0, 100),
                        ("ChevronRight", 100, 0),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        self.button(
                            &format!("ico.sc.nudge.{i}"),
                            rect(r.x + w * i as f32, r.y, w - 5., r.h),
                            &format!("{} {x} {y}", a.t("scene.moveGroup")),
                            ic,
                            edit(json!({"kind":"nudge","id":id,"dx":x,"dy":y})),
                            Glass,
                            unlocked,
                        );
                    }
                } else {
                    self.row(
                        "sc.group",
                        "scene.group",
                        "Boxes",
                        "",
                        do_it("scene.group"),
                        unlocked && state.layers().len() > 1,
                    );
                }
                self.row(
                    "sc.layer.remove",
                    if grouped {
                        "scene.removeGroup"
                    } else {
                        "scene.removeLayer"
                    },
                    "Trash2",
                    "",
                    confirm(json!({"kind":"remove_layer","id":id})),
                    unlocked,
                );
            }
            "scene.group" => {
                self.pill(
                    "sc.group.apply",
                    "rec.apply",
                    "Check",
                    edit(json!({"kind":"group","ids":draft})),
                    Main,
                    ready && rows(draft).len() > 1,
                );
                for l in state.layers().iter().rev() {
                    let key = n(&l["id"]);
                    self.toggle(
                        &format!("sc.member.{key}"),
                        state.name(l),
                        rows(draft).contains(&l["id"]),
                        choose("scene.member", key),
                        key != id && l["locked"] != true && l["group"].is_null(),
                    );
                }
            }
            "scene.pose" => self.pose_sheet(),
            "scene.form" => self.scene_form(),
            "scene.remove" => {
                self.detail(if draft["kind"] == "delete_collection" {
                    "scene.confirmBook"
                } else {
                    "scene.confirm"
                });
                self.pill(
                    "sc.remove",
                    "scene.remove",
                    "Trash2",
                    edit(draft.clone()),
                    Warn,
                    ready,
                );
                self.pill(
                    "sc.abort",
                    "rec.back",
                    "ArrowLeft",
                    Command::Back,
                    Glass,
                    true,
                );
            }
            _ => {}
        }
    }

    fn obs_report(&mut self) {
        let a = self.a;
        let r = &a.scenes.import["report"];
        let video = &r["video"];
        if video.is_object() {
            self.detail("scene.obsProfile");
            self.detail(&format!(
                "{} × {}   ·   {} FPS   ·   {} kbps",
                n(&video["width"]),
                n(&video["height"]),
                n(&video["fps"]),
                n(&video["kbps"])
            ));
        } else {
            self.detail("scene.obsKeep");
            self.detail(&format!(
                "{} {}   ·   {} {}   ·   {} {}",
                self.t("scene.title"),
                n(&r["scenes"]),
                self.t("scene.layers"),
                n(&r["layers"]),
                self.t("scene.obsSources"),
                n(&r["sources"])
            ));
        }
        for (field, key) in [
            ("reconnect", "scene.obsReconnect"),
            ("estimated", "scene.obsEstimated"),
            ("skipped", "scene.obsSkipped"),
        ] {
            if n(&r[field]) > 0 {
                self.detail(&format!("{}   ·   {}", self.t(key), n(&r[field])));
            }
        }
        let reasons = rows(&r["reasons"])
            .iter()
            .map(|k| {
                if k == "other" {
                    self.t("scene.obsOther")
                } else {
                    self.t(&format!("obs.{}", s(k)))
                }
            })
            .collect::<Vec<_>>();
        if !reasons.is_empty() {
            self.detail(&reasons.join("  ·  "));
        }
        let files = rows(&r["files"]);
        if !files.is_empty() {
            self.section("scene.obsFiles");
            for file in files {
                let chars = s(file).chars().collect::<Vec<_>>();
                for part in chars.chunks(80) {
                    self.detail(&part.iter().collect::<String>());
                }
            }
        }
        self.detail("scene.obsIgnore");
        if !a.scenes.error.is_empty() {
            self.detail(&a.scenes.error);
        }
        self.pill(
            "sc.applyObs",
            "rec.apply",
            "Check",
            do_it("scene.applyObs"),
            Main,
            !a.stage_busy() && !a.media.busy() && a.scenes.import["token"].is_u64(),
        );
        self.pill(
            "sc.backObs",
            "rec.back",
            "ArrowLeft",
            Command::Back,
            Glass,
            true,
        );
    }
    fn scene_form(&mut self) {
        let a = self.a;
        let state = &a.scenes;
        let form = &state.draft;
        let kind = s(&form["kind"]);
        self.pill(
            "sc.apply",
            "rec.apply",
            "Check",
            do_it("scene.apply"),
            Main,
            !a.stage_busy() && !a.field("scene.name").trim().is_empty(),
        );
        self.field("scene.name", "scene.name");
        match kind {
            "text" | "color" => {
                if kind == "text" {
                    self.field("scene.text", "edit.text");
                    self.number("scene.size", "scene.size", 10., 320., 2.);
                }
                self.field("scene.rgb", "scene.rgb");
                if let Ok(color) =
                    u32::from_str_radix(a.field("scene.rgb").trim().trim_start_matches('#'), 16)
                {
                    let r = self.take(32.);
                    self.f.pill(r, Ink(0xff000000 | color), RULE);
                }
            }
            "image" | "slideshow" | "video" => {
                self.field("scene.path", "scene.path");
                if kind == "video" {
                    self.toggle(
                        "sc.repeat",
                        "scene.loop",
                        form["repeat"] == true,
                        choose("scene.toggle", "repeat"),
                        true,
                    );
                    self.detail("scene.videoTip");
                } else if kind == "slideshow" {
                    self.pill(
                        "sc.path",
                        "scene.moreImages",
                        "Plus",
                        do_it("scene.append"),
                        Glass,
                        !a.field("scene.path").trim().is_empty(),
                    );
                    self.number("scene.seconds", "scene.seconds", 1., 3600., 1.);
                    for (i, p) in rows(&form["paths"]).iter().enumerate() {
                        self.row(
                            &format!("sc.file.{i}"),
                            s(p),
                            "Trash2",
                            "",
                            choose("scene.unlist", i),
                            true,
                        );
                    }
                }
                self.detail("scene.filesTip");
            }
            _ => {}
        }
        if form["id"].is_number() && kind != "rename" {
            self.detail("scene.shared");
        }
    }
    fn pose_sheet(&mut self) {
        let a = self.a;
        let state = &a.scenes;
        let form = &state.draft;
        self.pill(
            "sc.pose.save",
            "rec.apply",
            "Check",
            do_it("scene.poseSave"),
            Main,
            !a.stage_busy(),
        );
        self.choices(
            "sc.tabs",
            ["scene.position", "edit.crop", "scene.snap"]
                .into_iter()
                .enumerate()
                .map(|(i, k)| (k, choose("scene.section", i), i == state.section as usize))
                .collect(),
        );
        match state.section {
            0 => {
                self.number("scene.x", "edit.x", -400., 400., 1.);
                self.number("scene.y", "edit.y", -400., 400., 1.);
                self.number("scene.width", "scene.width", 0.1, 400., 1.);
                self.number("scene.height", "scene.height", 0.1, 400., 1.);
                self.number("scene.angle", "scene.angle", -360., 360., 1.);
                self.number("scene.opacity", "scene.opacity", 0., 100., 1.);
            }
            1 => {
                self.choices(
                    "sc.fit",
                    [
                        ("contain", "edit.fit"),
                        ("cover", "edit.fill"),
                        ("stretch", "scene.stretch"),
                    ]
                    .into_iter()
                    .map(|(key, label)| (label, choose("scene.fit", key), form["fit"] == key))
                    .collect(),
                );
                for key in ["scene.left", "scene.right", "scene.top", "scene.bottom"] {
                    self.number(key, key, 0., 99.99, 1.);
                }
                self.toggle(
                    "sc.flipX",
                    "scene.flipX",
                    form["flip_x"] == true,
                    choose("scene.toggle", "flip_x"),
                    true,
                );
                self.toggle(
                    "sc.flipY",
                    "scene.flipY",
                    form["flip_y"] == true,
                    choose("scene.toggle", "flip_y"),
                    true,
                );
            }
            _ => {
                for (key, label) in [
                    ("center", "scene.center"),
                    ("left", "scene.toLeft"),
                    ("right", "scene.toRight"),
                    ("top", "scene.toTop"),
                    ("bottom", "scene.toBottom"),
                    ("full", "scene.reset"),
                ] {
                    self.row(label, label, "Move", "", choose("scene.snap", key), true);
                }
            }
        }
    }
}

impl View<'_> {
    fn scene_effects(&mut self) {
        let a = self.a;
        let fx = &a.scenes.draft;
        let ready = !a.stage_busy();
        self.pill(
            "sc.fx.ok",
            "rec.apply",
            "Check",
            do_it("scene.applyFx"),
            Main,
            ready,
        );
        self.choices(
            "sc.tabs",
            ["scene.grade", "scene.key", "scene.mask", "scene.lutTab"]
                .into_iter()
                .enumerate()
                .map(|(i, k)| {
                    (
                        k,
                        choose("scene.section", i),
                        i == a.scenes.section as usize,
                    )
                })
                .collect(),
        );
        match a.scenes.section {
            0 => {
                for field in [
                    "scene.brightness",
                    "scene.contrast",
                    "scene.saturation",
                    "scene.warmth",
                ] {
                    self.number(field, field, -100., 100., 5.);
                }
            }
            1 => {
                self.toggle(
                    "sc.key",
                    "scene.key",
                    fx["key"] == true,
                    choose("scene.toggle", "key"),
                    ready,
                );
                if fx["key"] == true {
                    self.field("scene.keyColor", "scene.rgb");
                    self.number("scene.tolerance", "scene.tolerance", 0., 1000., 10.);
                    self.number("scene.softness", "scene.softness", 1., 1000., 10.);
                    self.number("scene.spill", "scene.spill", 0., 100., 5.);
                }
            }
            2 => {
                self.choices(
                    "sc.shapes",
                    [
                        ("none", "rec.off"),
                        ("ellipse", "scene.ellipse"),
                        ("rounded", "scene.round"),
                        ("feather", "scene.feather"),
                    ]
                    .into_iter()
                    .map(|(k, label)| (label, choose("scene.mask", k), fx["mask"] == k))
                    .collect(),
                );
                if a.scenes.layer()["item"]["kind"] == "source" {
                    self.field("scene.matte", "scene.matte");
                    self.detail("scene.matteTip");
                }
            }
            _ => {
                if a.scenes.layer()["item"]["kind"] == "source" {
                    if let Some(name) = fx["grade"]["name"].as_str() {
                        self.row(
                            "sc.clearGrade",
                            name,
                            "Trash2",
                            "scene.remove",
                            do_it("scene.clearGrade"),
                            ready,
                        );
                    } else {
                        self.field("scene.lut", "scene.lut");
                        self.detail("scene.lutTip");
                    }
                    self.number("scene.strength", "scene.strength", 0., 100., 5.);
                    self.field("scene.recipe", "scene.recipe");
                    self.pill(
                        "sc.compile",
                        "scene.compile",
                        "SlidersHorizontal",
                        do_it("scene.compile"),
                        Glass,
                        ready && !a.field("scene.recipe").trim().is_empty(),
                    );
                    if !a.scenes.error.is_empty() {
                        self.detail(&a.scenes.error);
                    }
                    self.detail("scene.filterHelp");
                } else {
                    self.detail("scene.direct");
                }
            }
        }
        self.row(
            "sc.fx.clear",
            "scene.defaults",
            "RotateCcw",
            "",
            do_it("scene.defaults"),
            ready,
        );
    }
    fn scene_transition(&mut self) {
        let a = self.a;
        let kind = s(&a.scenes.draft["kind"]);
        let ready = !a.stage_busy()
            && a.media.active()
            && a.media.state["scene"].is_string()
            && a.media.state["stats"]["paused"] != true;
        self.section(&format!(
            "{}  →  {}",
            s(&a.media.state["scene"]),
            s(&a.scenes.scene()["name"])
        ));
        self.choices(
            "sc.transition",
            [
                ("cut", "edit.cut"),
                ("fade", "edit.fade"),
                ("slide", "edit.slide"),
                ("stinger", "scene.stinger"),
            ]
            .into_iter()
            .map(|(k, label)| (label, choose("scene.kind", k), kind == k))
            .collect(),
        );
        if kind != "cut" {
            self.number("scene.duration", "scene.duration", 80., 5000., 50.);
        }
        if kind == "stinger" {
            self.field("scene.movie", "scene.movie");
            self.number("scene.cue", "scene.cue", 10., 90., 5.);
        }
        self.detail("scene.mixTip");
        self.pill(
            "sc.transfer",
            "scene.take",
            "ArrowRight",
            do_it("scene.take"),
            Main,
            ready,
        );
    }
    fn scene_grid(&mut self) {
        let a = self.a;
        let group = &a.scenes;
        let items = rows(&group.doc["active"]["scenes"]);
        let pages = items.len().div_ceil(8);
        let current = group.group_page.min(pages.saturating_sub(1));
        let ready = !a.stage_busy();
        let top = self.take(42.);
        self.button(
            "sc.grid.refresh",
            rect(top.x, top.y, top.w.min(238.), 36.),
            "scene.refresh",
            "RefreshCw",
            choose("scene.grid", current),
            Main,
            ready,
        );
        if pages > 1 {
            for i in 0..pages {
                let r = rect(top.right() - (pages - i) as f32 * 49., top.y, 42., 36.);
                self.button(
                    &format!("sc.grid.page.{i}"),
                    r,
                    &format!("{}", i + 1),
                    "",
                    choose("scene.grid", i),
                    if i == current { Main } else { Glass },
                    ready,
                );
            }
        }
        self.detail("scene.gridTip");
        let ratio = a.media.scene_ratio();
        let width = (self.w - 30.) / 4.;
        let height = ((width - 8.) / ratio).clamp(60., 178.) + 32.;
        let grid = self.take(height * 2. + 12.);
        for (i, sn) in items.iter().skip(8 * current).take(8).enumerate() {
            let id = n(&sn["id"]);
            let r = rect(
                grid.x + (width + 10.) * (i % 4) as f32,
                grid.y + (height + 12.) * (i / 4) as f32,
                width,
                height,
            );
            let name = s(&sn["name"]);
            let key = format!("sc.grid.pick.{id}");
            let selected = group.scene()["id"] == id;
            self.card(r, 13.);
            let area = rect(r.x + 4., r.y + 4., r.w - 8., height - 32.);
            if let Some(pic) = group.thumbnail(&a.media, id) {
                self.f.picture(fit_picture(area, ratio), pic.clone(), false);
            } else {
                self.f.fill(area, 9., Ink(0xff141416));
                self.f.icon(
                    area.center(24., 24.),
                    if group.grid.is_empty() {
                        "Layers"
                    } else {
                        "EyeOff"
                    },
                    SOFT,
                );
            }
            self.f.text(
                rect(r.x + 8., r.bottom() - 27., r.w - 16., 25.),
                name,
                font(13).strong().mid(),
                WHITE,
            );
            if selected || self.hot(&key) {
                self.f.edge(r, 13., if selected { WHITE } else { SOFT }, 1.);
            }
            self.register(
                &key,
                r,
                name,
                Kind::Button,
                if selected {
                    Command::Back
                } else {
                    edit(json!({"kind":"select","id":id}))
                },
                ready,
            );
        }
    }
}
