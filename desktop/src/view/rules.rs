use super::*;

impl View<'_> {
    pub(super) fn rule_sheet(&mut self, panel: Panel) {
        let a = self.a;
        let m = &a.media;
        let d = &m.state;
        let rules = &d["rules"];
        if rules["valid"] != true {
            self.detail("rec.invalidRules");
            return;
        }
        let ready = a.rules_ready();
        if panel == Panel::Rule {
            let rule = &m.rule;
            self.detail(&rule.name);
            self.field(
                "rule.name",
                if rule.game.is_some() {
                    "clip.game"
                } else {
                    "rec.appName"
                },
            );
            self.toggle(
                "rule.exclude",
                "rec.excludeGame",
                rule.excluded,
                do_it("rule.exclude"),
                ready,
            );
            if rule.excluded {
                self.detail("rec.excluded");
                return;
            }
            self.toggle(
                "rule.fullscreen",
                "rec.gameFullscreen",
                rule.fullscreen,
                do_it("rule.fullscreen"),
                ready,
            );
            self.toggle(
                "rule.auto",
                "rec.enableRule",
                rule.auto,
                do_it("rule.auto"),
                ready,
            );
            self.detail("rec.consent");
            self.toggle(
                "rule.audio",
                "rec.captureAppSound",
                rule.audio,
                do_it("rule.audio"),
                ready,
            );
            self.detail("rec.gamePrivacy");
            self.choices(
                "rule.mode",
                vec![
                    (
                        "rec.storage",
                        choose("rule.mode", "replay"),
                        rule.history && !rule.full,
                    ),
                    (
                        "rec.gameRecord",
                        choose("rule.mode", "record"),
                        !rule.history,
                    ),
                    (
                        "rec.gameBoth",
                        choose("rule.mode", "both"),
                        rule.history && rule.full,
                    ),
                ],
            );
            if rule.history {
                self.number("rule.seconds", "rec.seconds", 15., 1200., 5.);
                self.choices(
                    "rule.storage",
                    vec![
                        ("SSD", choose("rule.ram", false), !rule.ram),
                        ("RAM", choose("rule.ram", true), rule.ram),
                    ],
                );
                if !rule.full {
                    self.detail("rec.bufferOnly");
                }
            }
            self.section("rec.quality");
            self.choices(
                "rule.quality",
                vec![
                    (
                        "rec.defaults",
                        choose("rule.quality", 0u64),
                        rule.preset == 0,
                    ),
                    ("720p30", choose("rule.quality", 1u64), rule.preset == 1),
                    ("1080p60", choose("rule.quality", 2u64), rule.preset == 2),
                ],
            );
            let preset = rule.quality();
            let video = preset.as_ref().unwrap_or(&rule.video);
            self.detail(&format!(
                "{} × {}  ·  {} FPS  ·  {} {}",
                n(&video["width"]),
                n(&video["height"]),
                n(&video["fps"]),
                n(&video["kbps"]),
                a.t("rec.rate")
            ));
            if a.rule_ram_overflow() {
                self.detail("rec.limit");
            }
            self.number("rule.delay", "rec.startIn", 1., 15., 1.);
            self.toggle(
                "rule.close",
                "rec.onlyClosed",
                rule.until_close,
                do_it("rule.close"),
                ready,
            );
            if !rule.until_close {
                self.number("rule.away", "rec.afterAway", 2., 120., 1.);
            }
            return;
        }
        let games = &rules["games"];
        if games.is_object() {
            self.pair(
                ("rule.cancelSearch", "rec.back", do_it("rule.cancelSearch")),
                (
                    "rule.reloadGames",
                    "rec.installedGames",
                    do_it("rule.searchGames"),
                ),
                ready && games["loading"] != true,
            );
            if games["loading"] == true {
                self.detail("rec.working");
                return;
            }
            let files = games["files"].is_array();
            let items = rows(&games[if files { "files" } else { "items" }]);
            if files {
                self.section(s(&games["name"]));
                self.detail("rec.selectExe");
            }
            if items.is_empty() {
                self.detail("rec.gamesEmpty");
                return;
            }
            if items.len() > 5 {
                self.field("rule.search", "Поиск");
            }
            let query = a.field("rule.search").trim().to_lowercase();
            let mut found = false;
            for entry in items {
                let token = n(&entry["token"]);
                let name = s(&entry[if files { "app" } else { "name" }]);
                if !query.is_empty() && !name.to_lowercase().contains(&query) {
                    continue;
                }
                found = true;
                self.row(
                    &format!("rule.game.{token}"),
                    name,
                    if files { "AppWindow" } else { "Gamepad2" },
                    s(&entry["store"]),
                    choose(
                        if files {
                            "rule.game"
                        } else {
                            "rule.searchGames"
                        },
                        token,
                    ),
                    ready,
                );
            }
            if !found {
                self.detail("clip.noResults");
            }
            return;
        }
        self.row(
            "rule.games",
            "rec.installedGames",
            "Gamepad2",
            "Steam · Epic Games",
            do_it("rule.searchGames"),
            ready && rows(&rules["items"]).len() < 32,
        );
        self.gap(8.);
        if d["source"]["window"] == true {
            self.detail(s(&d["source"]["label"]));
            self.pill(
                "rule.add",
                "rec.newRule",
                "Plus",
                do_it("rule.open"),
                Main,
                ready && rows(&rules["items"]).len() < 32,
            );
        } else {
            self.detail("rec.selectWindow");
            self.pill(
                "rule.choose",
                "rec.pick",
                "AppWindow",
                Command::Show(Panel::Sources),
                Main,
                ready,
            );
        }
        if rules["suppressed"] == true {
            self.pill(
                "rule.rearm",
                "rec.armRules",
                "RotateCw",
                rec("retry_rules"),
                Glass,
                ready,
            );
        }
        self.gap(8.);
        for item in rows(&rules["items"]) {
            let id = n(&item["id"]);
            let c = &item["choices"];
            let name = s(&c["name"]);
            let enabled = c["enabled"] == true;
            let excluded = c["excluded"] == true;
            let mode = if excluded {
                "rec.excluded"
            } else if item["replay"]["also_record"] == false {
                "rec.storage"
            } else if item["replay"]["also_record"] == true {
                "rec.gameBoth"
            } else {
                "rec.gameRecord"
            };
            let info = format!(
                "{}  ·  {}  ·  {}p{}  ·  {}",
                a.t(mode),
                s(&item["app"]),
                n(&item["video"]["height"]),
                n(&item["video"]["fps"]),
                a.t(if c["audio"] == true {
                    "rec.app"
                } else {
                    "rec.silent"
                })
            );
            let r = self.take(72.);
            self.card(r, 15.);
            let area = r.inset(12., 7.);
            let label = rect(area.x, area.y, area.w - 151., 30.);
            self.f.text(label, name, font(15).strong(), WHITE);
            self.f.text(
                rect(label.x, label.bottom(), label.w, 22.),
                info,
                font(12),
                SOFT,
            );
            let mut opts = c.clone();
            opts["enabled"] = json!(!enabled);
            self.toggle_at(
                &format!("rule.toggle.{id}"),
                rect(area.right() - 51., area.y + 4., 52., 48.),
                &format!("{} · {name}", a.t("rec.enableRule")),
                "",
                enabled,
                Command::Rec(json!({"op":"edit_rule","id":id,"choices":opts})),
                ready && !excluded,
            );
            self.button(
                &format!("rule.edit.{id}"),
                rect(area.right() - 144., area.cy() - 18., 38., 36.),
                "rec.changeRule",
                "Pencil",
                choose("rule.open", id),
                Glass,
                ready,
            );
            if m.confirm_rule == Some(id) {
                self.gap(6.);
                self.pair(
                    ("rule.cancel", "clip.cancel", do_it("rule.ask")),
                    ("rule.delete", "rec.remove", choose("rule.delete", id)),
                    ready,
                );
            } else {
                self.button(
                    &format!("rule.remove.{id}"),
                    rect(area.right() - 100., area.cy() - 18., 38., 36.),
                    "rec.remove",
                    "Trash2",
                    choose("rule.ask", id),
                    Glass,
                    ready,
                );
            }
            self.gap(9.);
        }
    }
}

impl View<'_> {
    pub(super) fn moments(&mut self, panel: Panel) {
        let a = self.a;
        let m = &a.media;
        let d = &m.state;
        let s = &d["moments"];
        let ready = |op| !a.pending("recording", op);
        if panel == Panel::GameSetup {
            self.detail("rec.gsiInfo");
            self.field("gsi.dir", "rec.gsiCfg");
            self.detail("gamestate_integration_silune.cfg");
            let path = a.field("gsi.dir").trim().trim_matches('"');
            self.pill(
                "gsi.export",
                "rec.gsiExport",
                "FileText",
                Command::Rec(json!({"op":"setup_cs2","directory":path})),
                Main,
                !m.busy() && ready("setup_cs2") && std::path::Path::new(path).is_absolute(),
            );
            return;
        }
        self.toggle(
            "moments.auto",
            "rec.clipMarkers",
            s["auto"] == true,
            Command::Rec(json!({"op":"clip_markers","enabled":s["auto"]!=true})),
            !m.busy() && ready("clip_markers"),
        );
        self.detail("rec.highlightsHelp");
        self.section("rec.speech");
        self.detail("rec.speechHelp");
        let voice = s["voice"] == true;
        if voice {
            self.detail(if s["ready"] == true {
                "rec.ready"
            } else {
                "rec.working"
            });
        } else {
            self.field("voice.phrase", "rec.phrase");
        }
        let phrase = a.field("voice.phrase").trim();
        let data = if voice { Value::Null } else { json!(phrase) };
        self.toggle(
            "voice.permission",
            "rec.allowSpeech",
            voice,
            Command::Rec(json!({"op":"speech","phrase":data})),
            ready("speech")
                && (voice
                    || m.active()
                        && !m.camera_only()
                        && !m.uplink()
                        && d["started"] == true
                        && d["stats"]["paused"] != true
                        && d["pending"] != true
                        && (2..=6).contains(&phrase.split_whitespace().count())),
        );
        self.section("Counter-Strike 2");
        if s["configured"] == true {
            self.toggle(
                "gsi.active",
                "rec.gsiKills",
                s["gsi"] == true,
                Command::Rec(json!({"op":"cs2","enabled":s["gsi"]!=true})),
                !m.busy() && ready("cs2"),
            );
        }
        self.pill(
            "gsi.open",
            if s["configured"] == true {
                "rec.gsiReset"
            } else {
                "rec.gsiExport"
            },
            "Gamepad2",
            Command::Show(Panel::GameSetup),
            Glass,
            !m.busy(),
        );
    }
}

impl View<'_> {
    pub(super) fn layers(&mut self) {
        let a = self.a;
        let m = &a.media;
        let source = &m.state["source"];
        let draft = &m.layers;
        let busy =
            m.busy() || a.pending("recording", "overlay") || a.pending("recording", "cameras");
        if !source.is_object() || source["key"] != draft["source"] {
            self.detail("rec.pick");
            self.pill(
                "layers.choose",
                "rec.pick",
                "Monitor",
                Command::Show(Panel::Sources),
                Main,
                m.switch_source(),
            );
            return;
        }
        self.detail("rec.layerHelp");
        self.toggle(
            "layers.keys",
            "rec.pad",
            draft["keys"] == true,
            do_it("rec.pad"),
            !busy && source["window"] == true,
        );
        self.detail(if source["window"] == true {
            "rec.padHelp"
        } else {
            "rec.selectWindow"
        });
        self.section("rec.camera");
        if m.cameras.is_array() {
            self.row(
                "camera.off",
                "rec.off",
                if draft["camera"].is_null() {
                    "Check"
                } else {
                    "Video"
                },
                "",
                do_it("rec.camera"),
                !busy,
            );
            if rows(&m.cameras).is_empty() {
                self.detail("rec.cameraNone");
            }
            for item in rows(&m.cameras) {
                let token = n(&item["token"]);
                self.row(
                    &format!("camera.{token}"),
                    s(&item["name"]),
                    if draft["camera"] == token {
                        "Check"
                    } else {
                        "Video"
                    },
                    "",
                    choose("rec.camera", token),
                    !busy,
                );
            }
        }
        self.gap(6.);
        self.pill(
            "camera.list",
            "rec.cameraList",
            "RefreshCw",
            rec("cameras"),
            Glass,
            !busy,
        );
        if draft["camera"].is_u64() {
            self.choices(
                "camera.anchor",
                vec![
                    (
                        "rec.topLeft",
                        choose("rec.left", true),
                        draft["left"] == true,
                    ),
                    (
                        "rec.topRight",
                        choose("rec.left", false),
                        draft["left"] != true,
                    ),
                ],
            );
        }
        self.gap(6.);
        self.pair(
            ("layers.cancel", "clip.cancel", Command::Back),
            ("layers.apply", "rec.apply", do_it("rec.layers")),
            !busy,
        );
    }
}
