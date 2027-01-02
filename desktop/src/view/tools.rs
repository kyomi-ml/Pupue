use super::*;
fn main(action: &str) -> Command {
    Command::Main(json!({"action":action}))
}
impl View<'_> {
    pub(super) fn probe_row(&mut self, id: &str) {
        let a = self.a;
        let state = &a.tools.state;
        let pending = a.pending("probe", "");
        let status = if pending {
            a.t("Проверка…")
        } else if state["lastProbe"]["ok"] == true {
            a.t("Проверен")
        } else if state["checked"] == true {
            a.t("Нет ответа платы")
        } else {
            ""
        };
        self.row(
            id,
            "Проверить подключение",
            "Cable",
            status,
            main("probe"),
            !pending,
        );
    }

    pub(super) fn tools_page(&mut self) {
        let a = self.a;
        let t = &a.tools;
        let state = &t.state;
        let r = self.take(51.);
        self.f.text(
            rect(r.x, r.y, r.w * 0.52, r.h),
            a.t("Триггер"),
            font(27).strong(),
            WHITE,
        );
        let busy = a.pending("save", "");
        self.button(
            "extra.revert",
            rect(r.right() - 284., r.y + 6., 130., 37.),
            "Отменить",
            "Undo2",
            do_it("reset"),
            Glass,
            t.dirty() && !busy,
        );
        self.button(
            "extra.apply",
            rect(r.right() - 146., r.y + 6., 146., 37.),
            "Применить",
            "Check",
            do_it("apply"),
            Main,
            t.dirty() && !busy,
        );
        if a.initial["controllerUnavailable"] == true {
            self.detail("clip.inspectProfile");
            return;
        }
        self.gap(8.);
        let (left, ww, first) = (self.x, self.w, self.y);
        let right = (ww * 0.37).clamp(258., 435.);
        let primary = ww - right - 12.;
        let controls = if a.live { 3. } else { 1. };
        let side_h = 14. + 38. + 44. * (controls + 4.);
        self.card(rect(left + primary + 12., first, right, side_h), 20.);
        self.x = left + primary + 24.;
        self.w = right - 24.;
        self.gap(7.);
        self.section(if a.live {
            "Управление"
        } else {
            "Автономный редактор"
        });
        if a.live {
            for (i, key, action) in [(0, "Пауза", "pause"), (1, "Цветовой триггер", "trigger")]
            {
                let on = state[if i == 0 { "paused" } else { "trigger" }] == true;
                self.toggle(
                    action,
                    key,
                    on,
                    Command::Main(
                        json!({"action":action,"enabled":!on,"connection":state["connection"]}),
                    ),
                    !a.pending(action, ""),
                );
            }
            if state["connected"] != true {
                self.row(
                    "extra.reconnect",
                    "Переподключить",
                    "RefreshCw",
                    "",
                    main("reconnect"),
                    true,
                );
            } else {
                self.row("extra.resume","Проверить и возобновить","CirclePlay","",choose("confirm",json!({"action":"resumeSession","connection":state["connection"],"confirmed":true})), state["canResume"]==true && state["paused"]!=true && !a.pending("resumeSession",""));
            }
        } else {
            self.probe_row("extra.probe");
        }
        for (label, icon, panel, value) in [
            ("board.test", "Crosshair", Panel::Pixel, ""),
            ("Диагностика", "Activity", Panel::Diagnostics, ""),
            ("Профили", "Files", Panel::Profiles, t.profile.as_str()),
            ("vault.title", "HardDrive", Panel::Vault, ""),
        ] {
            self.row(
                &format!("extra.{panel:?}"),
                label,
                icon,
                value,
                Command::Show(panel),
                true,
            );
        }
        self.x = left + 12.;
        self.w = primary - 24.;
        self.y = first + 8.;
        let fields = rows(&a.initial["schema"]);
        let fields_h: f32 = fields
            .iter()
            .map(|field| if field["kind"] == "rgb" { 80. } else { 44. })
            .sum();
        self.card(rect(left, first, primary, fields_h + 74.), 20.);
        for field in fields {
            let key = s(&field["key"]);
            let title = a.t(s(&field["label"]));
            let id = format!("field.{key}");
            let val = &t.values[key];
            match s(&field["kind"]) {
                "bool" => self.toggle(
                    &id,
                    title,
                    val == true,
                    choose("extra", json!([key, val != true])),
                    true,
                ),
                "int_choice" | "choice" => self.row(
                    &id,
                    title,
                    "",
                    &strval(val),
                    choose("chooseExtra", key),
                    true,
                ),
                "rgb" => {
                    self.section(title);
                    let r = self.take(42.);
                    let rgb = Ink(0xff000000
                        | ((n(&val[0]) as u32 & 255) << 16)
                        | ((n(&val[1]) as u32 & 255) << 8)
                        | (n(&val[2]) as u32 & 255));
                    self.f.fill(rect(r.x + 6., r.y + 5., 32., 32.), 10., rgb);
                    let w = (r.w - 48.) / 3.;
                    for (j, name) in ["R", "G", "B"].into_iter().enumerate() {
                        let x = r.x + 47. + j as f32 * w;
                        self.f.text(rect(x, r.y, 20., r.h), name, font(13), MILK);
                        self.input_at(
                            &format!("rgb.{j}"),
                            rect(x + 20., r.y + 4., w - 25., 34.),
                            name,
                            &strval(&val[j]),
                            Some([0., 255., 1.]),
                            true,
                        );
                    }
                }
                _ => {
                    let lo = field["min"].as_f64().unwrap_or(-100000.);
                    let hi = field["max"].as_f64().unwrap_or(100000.).max(lo);
                    let r = self.take(44.);
                    self.number_at(&id, r, title, &strval(val), [lo, hi, 1.]);
                }
            }
        }
        self.gap(12.);
        self.pill(
            "zone",
            "Выбрать центр зоны на мониторе",
            "Crosshair",
            do_it("zone"),
            Glass,
            !a.live || t.state["paused"] == true,
        );
        self.w = ww;
        self.x = left;
        self.y = self.y.max(first + side_h) + 12.;
    }
    fn board_diagnostics(&mut self) {
        let a = self.a;
        let t = &a.tools;
        let pending = a.pending("firmwareInfo", "");
        let status = if pending {
            "Проверка…"
        } else if a.initial["desktopOnly"] == true || t.firmware_verified == Some(false) {
            "board.noImage"
        } else if t.firmware_verified == Some(true) {
            "Проверен"
        } else {
            "Не проверялась"
        };
        self.row(
            "board.flash",
            "board.flash",
            "Package",
            a.t(status),
            do_it("firmware.review"),
            !pending,
        );
        if !t.firmware_review {
            return;
        }
        let state = if a.live {
            &t.state
        } else {
            &t.state["lastProbe"]
        };
        if let (Some(version), Some(protocol)) =
            (state["firmware"].as_u64(), state["protocol"].as_u64())
        {
            self.detail(&format!(
                "{}  v{version}    ·    {}  v{protocol}",
                a.t("Прошивка"),
                a.t("Протокол")
            ));
        }
        if a.initial["desktopOnly"] == true {
            self.detail("board.desktopOnly");
        }
        if let Some(verified) = t.firmware_verified {
            self.detail(&format!(
                "{}  ·  {}",
                a.t("Комплект прошивки"),
                a.t(if verified {
                    "Проверен"
                } else {
                    "board.noImage"
                })
            ));
        } else {
            self.detail("board.review");
            self.pair(
                ("board.cancel", "clip.cancel", do_it("firmware.review")),
                ("board.check", "Проверить", do_it("firmware.check")),
                !pending,
            );
        }
    }
    pub(super) fn tool_sheet(&mut self, p: Panel) {
        let a = self.a;
        let t = &a.tools;
        match p {
            Panel::Draft => {
                self.detail(&format!(
                    "{} · {}",
                    a.t("Изменения"),
                    t.draft["edits"].as_object().map_or(0, |m| m.len())
                ));
                self.pair(
                    ("remove.draft", "Удалить черновик", do_it("removeDraft")),
                    ("restore.draft", "Восстановить", do_it("restoreDraft")),
                    true,
                );
            }
            Panel::Custom("unsaved") => {
                self.detail("Изменения в черновике будут потеряны.");
                self.pair(
                    ("cancel", "Отмена", Command::Back),
                    ("discard", "Закрыть", do_it("discard")),
                    true,
                );
            }
            Panel::Confirm => {
                let detail = match s(&t.confirm["action"]) {
                    "presetDelete" => format!("{} «{}»?", a.t("Удалить"), s(&t.confirm["name"])),
                    "distribution" => self.t("updates.confirm"),
                    "vault" => self.t("vault.hint"),
                    "retentionApply" => self.t("Подтвердить очистку"),
                    "resumeSession" => self.t("Проверить и возобновить"),
                    _ => self.t("Проверка изменений"),
                };
                self.detail(&detail);
                self.pair(
                    ("cancel", "Отмена", Command::Back),
                    ("approve", "Применить", do_it("yes")),
                    true,
                );
            }
            Panel::Custom("extraChoice") => {
                if let Some(f) = rows(&a.initial["schema"])
                    .iter()
                    .find(|f| f["key"] == t.editor)
                {
                    for (i, option) in rows(&f["choices"]).iter().enumerate() {
                        self.row(
                            &format!("option.{i}"),
                            &strval(option),
                            if &t.values[&t.editor] == option {
                                "Check"
                            } else {
                                ""
                            },
                            s(&f["unit"]),
                            choose("extra", json!([t.editor, option])),
                            true,
                        );
                    }
                }
            }
            Panel::Custom("conflict") => {
                for field in rows(&t.conflict) {
                    let k = s(&field["key"]);
                    let pick = &t.resolutions[k];
                    self.section(k);
                    self.choices(
                        k,
                        vec![
                            (
                                &strval(&field["disk"]),
                                choose("conflict", json!([k, false])),
                                pick == false,
                            ),
                            (
                                &strval(&t.values[k]),
                                choose("conflict", json!([k, true])),
                                pick == true,
                            ),
                        ],
                    );
                }
                self.pill(
                    "apply",
                    "Применить",
                    "Check",
                    do_it("apply"),
                    Main,
                    !a.pending("save", ""),
                );
            }
            Panel::Profiles => {
                self.field("preset.name", "Название набора");
                self.pill(
                    "preset.add",
                    "Сохранить набор",
                    "Save",
                    choose("presetEdit", "presetSave"),
                    Main,
                    !a.field("preset.name").trim().is_empty() && !t.dirty(),
                );
                for (i, name) in rows(&t.profiles["presets"]).iter().enumerate() {
                    self.row(
                        &format!("preset.{i}"),
                        s(name),
                        "Files",
                        "",
                        choose("presetSelect", name.clone()),
                        true,
                    );
                }
                self.section("Импорт и экспорт");
                self.field("portable", "JSON набора");
                self.pill(
                    "import.preset",
                    "Импортировать",
                    "FolderInput",
                    do_it("profileImport"),
                    Glass,
                    !a.field("portable").is_empty() && !a.field("preset.name").is_empty(),
                );
                self.pill(
                    "export.preset",
                    "Экспортировать",
                    "Clipboard",
                    main("presetExport"),
                    Glass,
                    true,
                );
                self.section("Восстановление");
                for (i, rev) in rows(&t.profiles["revisions"]).iter().enumerate() {
                    self.row(
                        &format!("revision.{i}"),
                        s(&rev["stamp"]),
                        "History",
                        "",
                        Command::Main(json!({"action":"revisionRead","id":rev["id"]})),
                        true,
                    );
                }
            }
            Panel::Custom("profile") => {
                if !s(&t.preview["folder"]).is_empty() {
                    self.detail("vault.restored");
                    self.detail(s(&t.preview["folder"]));
                }
                self.section("Изменения");
                for diff in rows(&t.preview["changes"]) {
                    let title = rows(&a.initial["schema"])
                        .iter()
                        .find(|f| f["key"] == diff["key"])
                        .map_or(s(&diff["key"]), |f| a.t(s(&f["label"])));
                    self.detail(&format!(
                        "{title}   {}  →  {}",
                        strval(&diff["before"]),
                        strval(&diff["after"])
                    ));
                }
                self.pill(
                    "load",
                    "В черновик",
                    "FileText",
                    do_it("pasteEdits"),
                    Main,
                    t.preview["edits"].is_object(),
                );
                if !t.preset.is_empty() {
                    self.section(&t.preset);
                    self.field("preset.name", "Название набора");
                    for (key, name, icon) in [
                        ("presetDuplicate", "Дублировать под новым именем", "Files"),
                        ("presetRename", "Переименовать", "Pencil"),
                    ] {
                        self.pill(
                            key,
                            name,
                            icon,
                            choose("presetEdit", key),
                            Glass,
                            !a.field("preset.name").is_empty()
                                && a.field("preset.name") != t.preset,
                        );
                    }
                    self.pill(
                        "preset.export",
                        "Экспорт",
                        "Clipboard",
                        Command::Main(json!({"action":"presetExport","name":t.preset})),
                        Glass,
                        true,
                    );
                    self.pill(
                        "preset.delete",
                        "Удалить",
                        "Trash2",
                        choose(
                            "confirm",
                            json!({"action":"presetDelete","name":t.preset,"confirmed":true}),
                        ),
                        Warn,
                        true,
                    );
                }
            }
            Panel::Custom("response") => self.response_sheet(),
            Panel::Diagnostics => {
                let p = &t.performance;
                let version = t.doctor["pupue_version"]
                    .as_str()
                    .unwrap_or(s(&a.initial["version"]));
                let title = match t.doctor["windows_version"].as_str() {
                    Some(msi) => format!("Silune {version}  ·  MSI {msi}"),
                    None => format!("Silune {version}"),
                };
                self.section(&title);
                self.detail(&format!(
                    "Private  ·  {:.1} MiB          RAM  ·  {:.1} MiB",
                    p["privateMiB"].as_f64().unwrap_or_default(),
                    p["workingMiB"].as_f64().unwrap_or_default()
                ));
                self.board_diagnostics();
                if a.live && t.state["timing"].is_object() {
                    self.row(
                        "response.live",
                        "response.title",
                        "Activity",
                        &format!("{:.0} FPS", t.state["fps"].as_f64().unwrap_or_default()),
                        do_it("response"),
                        true,
                    );
                }
                self.row(
                    "doctor",
                    "Проверка состояния",
                    "Activity",
                    "",
                    choose("showInfo", t.doctor.clone()),
                    t.doctor.is_object(),
                );
                self.row(
                    "devices",
                    "clip.inputs",
                    "Mouse",
                    "",
                    main("devices"),
                    !a.pending("devices", ""),
                );
                for d in rows(&t.devices) {
                    self.detail(s(&d["name"]));
                }
                self.row(
                    "report",
                    "Сохранить на ПК",
                    "Package",
                    "",
                    main("bundlePreview"),
                    true,
                );
                self.row(
                    "limit",
                    "Проверить лимит 100 МиБ",
                    "HardDrive",
                    "",
                    Command::Main(json!({"action":"retentionPreview","max_bytes":104857600})),
                    true,
                );
                self.section("Сеансы");
                let sessions = rows(&t.sessions["sessions"]);
                if sessions.is_empty() {
                    self.detail("Сохранённых сеансов пока нет");
                }
                for (j, item) in sessions.iter().enumerate() {
                    let id = &item["id"];
                    self.row(
                        &format!("session.{j}"),
                        s(id),
                        "Activity",
                        "",
                        choose("showInfo", item.clone()),
                        true,
                    );
                    let health = &item["frame_health"];
                    if health["host_timing"].is_object() || health["host_stalled"] == true {
                        let expired = n(&health["expired_frames"]);
                        let suffix = if expired == 0 {
                            String::new()
                        } else {
                            format!("{} · {expired}", a.t("response.expired"))
                        };
                        self.row(
                            &format!("response.{j}"),
                            "response.title",
                            "Activity",
                            &suffix,
                            choose("response", health.clone()),
                            true,
                        );
                    }
                    self.toggle(
                        &format!("pin.{j}"),
                        "Закрепить",
                        item["pinned"] == true,
                        Command::Main(
                            json!({"action":"sessionPin","id":id,"pinned":item["pinned"]!=true}),
                        ),
                        true,
                    );
                    if j > 0 {
                        self.row(
                            &format!("compare.{j}"),
                            "Сравнить",
                            "Files",
                            s(&sessions[0]["id"]),
                            choose("sessionCompare", json!([id, sessions[0]["id"]])),
                            true,
                        );
                    }
                }
            }
            Panel::Vault => {
                self.detail("vault.hint");
                self.pill(
                    "backup",
                    "vault.create",
                    "FolderPlus",
                    Command::Main(json!({"action":"vault","operation":"create","confirmed":true})),
                    Main,
                    !a.pending("vault", ""),
                );
                let copies = rows(&t.vault["copies"]);
                if copies.is_empty() {
                    self.detail("vault.noCopies");
                }
                for (j, item) in copies.iter().enumerate() {
                    self.row(&format!("copy.{j}"),s(&item["time"]),"History",a.t("vault.restore"),choose("confirm",json!({"action":"vault","operation":"restore","id":item["id"],"confirmed":true})),item["status"]!="invalid");
                }
                self.detail("vault.share");
                self.pill(
                    "backup.export",
                    "vault.export",
                    "Clipboard",
                    Command::Main(json!({"action":"vault","operation":"export"})),
                    Glass,
                    true,
                );
                self.field("portable", "JSON набора");
                self.pill(
                    "backup.import",
                    "Импортировать",
                    "FolderInput",
                    do_it("vaultPreview"),
                    Glass,
                    !a.field("portable").is_empty(),
                );
            }
            Panel::Custom("archive") => {
                let names = rows(&t.info["names"])
                    .iter()
                    .filter(|v| !rows(&t.info["conflicts"]).contains(*v))
                    .collect::<Vec<_>>();
                for name in &names {
                    self.detail(s(name));
                }
                self.pill("archive.import","Импортировать","FolderInput",choose("confirm",json!({"action":"vault","operation":"import","content":a.field("portable"),"names":names,"confirmed":true})),Main,!names.is_empty());
            }
            Panel::Custom("info") => {
                let data = &t.info;
                let pretty = serde_json::to_string_pretty(data).unwrap_or_default();
                self.pill(
                    "copy",
                    "Экспорт",
                    "Clipboard",
                    choose("copy", pretty.clone()),
                    Glass,
                    true,
                );
                if !data["id"].is_null() && data["contents"].is_object() {
                    self.pill(
                        "bundle.save",
                        "Сохранить на ПК",
                        "Save",
                        Command::Main(json!({"action":"bundleSave","id":data["id"]})),
                        Main,
                        true,
                    );
                } else if !data["id"].is_null() && !data["max_bytes"].is_null() {
                    self.pill(
                        "cleanup",
                        "Подтвердить очистку",
                        "Trash2",
                        choose(
                            "confirm",
                            json!({"action":"retentionApply","id":data["id"],"confirmed":true}),
                        ),
                        Warn,
                        true,
                    );
                }
                for line in pretty.lines().take(400) {
                    self.detail(line);
                }
            }
            _ => {}
        }
    }
}

impl View<'_> {
    fn response_sheet(&mut self) {
        let t = &self.a.tools;
        let health = if t.info.is_null() {
            &t.state["timing"]
        } else {
            &t.info
        };
        if health["host_stalled"] == true {
            self.detail("response.stall");
        }
        let timing = &health["host_timing"];
        let windows = rows(&timing["windows"]);
        if windows.is_empty() {
            self.detail("response.legacy");
            return;
        }
        self.detail("response.hint");
        self.gap(7.);
        let edges = [0., 0.137, 0.372, 0.60, 0.836, 1.];
        let head = self.take(37.);
        self.card(head, 11.);
        let cell = |r: Rect, i: usize| {
            rect(
                r.x + r.w * edges[i] + 3.,
                r.y,
                r.w * (edges[i + 1] - edges[i]) - 6.,
                r.h,
            )
        };
        for (i, key) in [
            "response.minute",
            "response.age",
            "response.signal",
            "response.usb",
            "response.expired",
        ]
        .iter()
        .enumerate()
        {
            let r = cell(head, i);
            let title = self.t(key);
            self.f
                .text(r, &title, fitted(&title, 13, r.w).strong().mid(), MILK);
        }
        let display = |entry: &Value| match (entry["mean_ms"].as_f64(), entry["max_ms"].as_f64()) {
            (Some(mean), Some(high)) => format!("{mean:.1}  /  {high:.1}"),
            _ => "—".to_string(),
        };
        for w in windows.iter().take(13) {
            let row = self.take(37.);
            let mut fields = vec![(n(&w["start_s"]) / 60).to_string()];
            for metric in ["frame_age", "onset_write", "status_rtt"] {
                fields.push(display(&w[metric]));
            }
            fields.push(n(&w["expired"]).to_string());
            for (i, field) in fields.iter().enumerate() {
                let r = cell(row, i);
                self.f.text(
                    r,
                    field,
                    fitted(field, 14, r.w).mid(),
                    if i == 2 { WHITE } else { SOFT },
                );
            }
            self.rule(row.inset(6., 0.));
        }
    }
}
