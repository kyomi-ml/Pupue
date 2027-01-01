use super::*;
use crate::app::recording::{chord, command_label};
impl View<'_> {
    pub(super) fn stop_action(&self) -> Command {
        if self.a.media.camera_only() {
            do_it("cast.off")
        } else {
            rec("stop")
        }
    }

    pub(super) fn record_page(&mut self) {
        let a = self.a;
        let m = &a.media;
        let d = &m.state;
        let busy = m.busy();
        let running = m.active();
        let paused = d["stats"]["paused"] == true;
        let waiting = |op| a.pending("recording", op);
        let r = self.take(131.);
        self.card(r, 21.);
        let z = r.inset(20., 13.);
        let title = if m.camera_only() {
            m.camera_title()
        } else if m.uplink() {
            m.stream_label()
        } else if running {
            if paused {
                "rec.pause"
            } else if d["replay"]["also_record"] == false {
                "rec.buffering"
            } else {
                "rec.recording"
            }
        } else if d["lab"] == true {
            "rec.lab"
        } else {
            "rec.title"
        };
        if running {
            self.f.fill(
                rect(z.x, z.y + 8., 7., 7.),
                4.,
                if m.camera_only() { MILK } else { RED },
            );
        }
        self.f.text(
            rect(z.x + if running { 15. } else { 0. }, z.y, 300., 22.),
            a.t(title),
            font(14),
            SOFT,
        );
        self.f.text(
            rect(z.x, z.y + 17., 340., 61.),
            m.time(),
            font(46).strong(),
            WHITE,
        );
        let outputs = rows(&d["mixer"]["outputs"]).len();
        self.f.text(
            rect(z.x, z.bottom() - 26., z.w * 0.6, 24.),
            if m.camera_only() {
                "1280 × 720 · 30 FPS · NV12".to_owned()
            } else if m.uplink() {
                format!("H.264 · {} kbps", n(&m.broadcast()["kbps"]))
            } else {
                format!("{} · {} · {outputs}", m.movie_format(), a.t("rec.routes"))
            },
            font(13),
            SOFT,
        );
        let primary = rect(z.right() - 180., z.cy() - 22., 180., 44.);
        self.button(
            "rec.primary",
            primary,
            m.label(),
            if running { "Square" } else { "Dot" },
            if running {
                self.stop_action()
            } else {
                do_it("rec.quick")
            },
            Main,
            !waiting("start")
                && !waiting("stop")
                && if m.camera_only() {
                    a.camera_stoppable()
                } else if running {
                    d["started"] == true
                } else {
                    m.ready()
                },
        );
        if running && !m.camera_only() {
            self.button(
                "rec.pause",
                rect(primary.x - 51., z.cy() - 21., 42., 42.),
                if paused {
                    "rec.resume"
                } else if m.sending() {
                    "live.pause"
                } else {
                    "rec.pause"
                },
                if paused { "Play" } else { "Pause" },
                rec("pause"),
                Glass,
                !m.uplink() && d["started"] == true && !waiting("pause") && d["pending"] != true,
            );
        } else if !running {
            self.button(
                "rec.keysShort",
                rect(primary.x - 51., z.cy() - 21., 42., 42.),
                "rec.keys",
                "Keyboard",
                Command::Show(Panel::Keys),
                Glass,
                !busy,
            );
        }
        self.button(
            "rec.photo",
            rect(
                primary.x - if m.camera_only() { 51. } else { 102. },
                z.cy() - 21.,
                42.,
                42.,
            ),
            "rec.screenshot",
            "Camera",
            rec("snapshot"),
            Glass,
            d["canSnapshot"] == true && !waiting("snapshot"),
        );
        self.gap(12.);
        self.live_bar();
        if !m.failure.is_empty() {
            self.detail(&m.failure);
            self.pill(
                "rec.retry",
                "clip.retry",
                "RefreshCw",
                Command::Rec(json!({"op":"inspect","ru":a.tr.ru()})),
                Glass,
                true,
            );
        }
        if running && m.length() > 0 {
            let r = self.take(84.);
            self.card(r, 20.);
            let area = r.inset(17., 8.);
            let ms = n(&d["stats"]["replay_ms"]);
            self.f.text(
                rect(area.x, area.y, 148., 26.),
                format!("{}  /  {}", time(ms, false), time(m.length() * 1000, false)),
                font(13).strong(),
                MILK,
            );
            let line = rect(area.x + 148., area.y + 11., area.w - 297., 3.);
            self.f.fill(line, 1.5, RULE);
            self.f.fill(
                rect(
                    line.x,
                    line.y,
                    line.w * (ms as f32 / (m.length() * 1000) as f32).min(1.),
                    3.,
                ),
                1.5,
                MILK,
            );
            self.f.text(
                rect(area.right() - 143., area.y, 143., 26.),
                format!("{}  ·  {}", a.t("rec.clips"), n(&d["savedClips"])),
                font(13).right(),
                MILK,
            );
            let ok = d["started"] == true && !waiting("clip");
            for (i, (x, w, label, icon, cmd)) in [
                (
                    0.,
                    173.,
                    "rec.clip",
                    "Film",
                    Command::Rec(json!({"op":"clip","short":false})),
                ),
                (
                    181.,
                    78.,
                    "00:15",
                    "",
                    Command::Rec(json!({"op":"clip","short":true})),
                ),
                (267., 175., "rec.marker", "Bookmark", rec("mark")),
            ]
            .into_iter()
            .enumerate()
            {
                self.button(
                    &format!("buffer.{i}"),
                    rect(area.x + x, area.y + 31., w, 33.),
                    label,
                    icon,
                    cmd,
                    if i == 0 { Main } else { Glass },
                    ok,
                );
            }
            if m.replay_shortfall() {
                self.detail(&format!(
                    "{}  ·  {} ↓ {}",
                    a.t("rec.limit"),
                    a.t("rec.quality"),
                    a.t("rec.rate")
                ));
            }
            self.gap(11.);
        }
        self.status();
        let scene = d["scene"].as_str();
        let source = scene
            .or_else(|| d["source"]["label"].as_str())
            .unwrap_or(a.t("rec.pick"));
        let crop = &d["source"]["crop"];
        let crop = if crop.is_object() {
            format!("{} × {}", crop["width"], crop["height"])
        } else {
            self.t("rec.whole")
        };
        let mut replay = self.t("rec.off");
        if m.length() > 0 {
            replay = format!(
                "{} · {}{}",
                time(m.length() * 1000, false),
                s(&d["replay"]["storage"]).to_uppercase(),
                if d["replay"]["also_record"] == true {
                    " + MP4"
                } else {
                    ""
                }
            );
        }
        let quality = if m.camera_only() {
            m.quality(true)
        } else {
            format!(
                "{} · {:.1} Mbps · {}",
                m.quality(true),
                n(&d["video"]["kbps"]) as f64 / 1000.,
                if d["video"]["encoder"] == "software" {
                    "CPU"
                } else {
                    "GPU"
                }
            )
        };
        let block = rect(self.x, self.y, self.w, 220.);
        self.card(block, 19.);
        for (i, (label, ic, value, p, ok)) in [
            (
                "rec.source",
                "Monitor",
                source,
                Panel::Sources,
                m.switch_source(),
            ),
            (
                "rec.area",
                "Crop",
                crop.as_str(),
                Panel::Crop,
                m.switch_source() && d["source"].is_object(),
            ),
            (
                "rec.replay",
                "History",
                replay.as_str(),
                Panel::Replay,
                !busy,
            ),
            (
                "rec.quality",
                "SlidersHorizontal",
                quality.as_str(),
                Panel::Quality,
                !busy,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let r = self.take(44.).inset(14., 0.);
            self.row_at(
                &format!("record.{i}"),
                r,
                label,
                ic,
                value,
                Command::Show(p),
                ok,
            );
            self.rule(r);
        }
        let r = self.take(44.).inset(14., 0.);
        let cursor = d["cursor"] == true;
        self.toggle_at(
            "cursor",
            r,
            "rec.cursor",
            "MousePointer2",
            cursor,
            Command::Rec(json!({"op":"cursor","enabled":!cursor})),
            !busy,
        );
        self.gap(12.);
        self.card(rect(self.x, self.y, self.w, 132.), 19.);
        let r = self.take(44.).inset(14., 0.);
        self.row_at(
            "sound",
            r,
            "rec.sound",
            "Volume2",
            a.t(if m.camera_only() {
                "rec.off"
            } else {
                m.sound_label()
            }),
            Command::Show(Panel::Sound),
            !busy,
        );
        self.rule(r);
        let r = self.take(44.).inset(14., 0.);
        self.toggle_at(
            "mic",
            r,
            "rec.microphone",
            "Mic",
            d["mic"] == true && !m.camera_only(),
            Command::Rec(json!({"op":"microphone","enabled":d["mic"]!=true})),
            !busy,
        );
        self.rule(r);
        let r = self.take(44.).inset(14., 0.);
        self.row_at(
            "mix",
            r,
            "rec.mixer",
            "SlidersVertical",
            &format!("{}  ·  {outputs}", a.t("rec.routes")),
            Command::Show(Panel::Mixer),
            !m.camera_only(),
        );
        self.gap(12.);
        self.card(rect(self.x, self.y, self.w, 220.), 19.);
        let r = self.take(44.).inset(14., 0.);
        self.row_at(
            "rules",
            r,
            "rec.rules",
            "AppWindow",
            &rows(&d["rules"]["items"]).len().to_string(),
            Command::Show(Panel::Rules),
            true,
        );
        self.rule(r);
        let r = self.take(44.).inset(14., 0.);
        self.row_at(
            "moments",
            r,
            "rec.moments",
            "Bookmark",
            if d["moments"]["voice"] == true {
                a.t("rec.speech")
            } else if d["moments"]["listening"] == true {
                "CS2"
            } else {
                ""
            },
            Command::Show(Panel::Moments),
            true,
        );
        self.rule(r);
        let r = self.take(44.).inset(14., 0.);
        self.row_at(
            "layers",
            r,
            if scene.is_some() {
                "scene.title"
            } else {
                "rec.layers"
            },
            "Layers",
            scene.unwrap_or_else(|| s(&d["overlay"]["camera"])),
            if scene.is_some() {
                Command::Page(Tab::Scenes)
            } else {
                Command::Show(Panel::Overlays)
            },
            !busy,
        );
        self.rule(r);
        let r = self.take(44.).inset(14., 0.);
        self.row_at(
            "dir",
            r,
            "rec.folder",
            "Folder",
            &d["freeBytes"]
                .as_u64()
                .map(|count| {
                    format!(
                        "{} {:.1} GiB · {}",
                        a.t("rec.space"),
                        count as f64 / 1073741824.,
                        s(&d["folder"])
                    )
                })
                .unwrap_or_else(|| s(&d["folder"]).into()),
            Command::Show(Panel::Folder),
            !busy,
        );
        self.rule(r);
        let r = self.take(44.).inset(14., 0.);
        self.row_at(
            "keys",
            r,
            "rec.keys",
            "Keyboard",
            &rows(&d["bindings"]).len().to_string(),
            Command::Show(Panel::Keys),
            !busy,
        );
    }
    pub(super) fn status(&mut self) {
        let a = self.a;
        let d = &a.media.state;
        let rules = &d["rules"];
        if d["moments"]["voice"] == true {
            self.pill(
                "voice.stop",
                "rec.speech",
                "MicOff",
                Command::Rec(json!({"op":"speech","phrase":null})),
                Warn,
                !a.pending("recording", "speech"),
            );
        }
        for (key, label) in [("active", "rec.autoActive"), ("pending", "rec.waitingRule")] {
            if let Some(rule) = rows(&rules["items"])
                .iter()
                .find(|r| r["id"].is_u64() && r["id"] == rules[key])
            {
                self.detail(&format!("{} · {}", a.t(label), s(&rule["choices"]["name"])));
            }
        }
        for key in ["status", "detail", "note"] {
            if let Some(value) = d[key].as_str().filter(|s| !s.trim().is_empty()) {
                let r = self.take(29.);
                self.f.text(
                    r.inset(8., 0.),
                    value,
                    font(13),
                    if d["error"] == true { RED } else { SOFT },
                );
            }
        }
        let stats = &d["stats"];
        if d["screen"]["audioReset"] == true {
            self.detail("rec.didReset");
        }
        if a.media.active() && d["source"]["single"] == true && d["scene"].is_null() {
            self.detail(if stats["dxgi"] == true { "DXGI" } else { "WGC" });
        }
        if stats["border_declined"] == true {
            self.detail("rec.borderDenied");
        }
        if stats["camera_lost"] == true {
            self.detail(if a.media.active() {
                "rec.cameraFail"
            } else {
                "rec.cameraMissing"
            });
        }
        if stats["overlay_lost"] == true {
            self.detail(if a.media.active() {
                "rec.layerFail"
            } else {
                "rec.layersMissing"
            });
        }
        if a.media.active() && stats["camera"] == true {
            self.detail(&format!(
                "{} · {}",
                a.t("rec.camera"),
                s(&d["overlay"]["camera"])
            ));
        }
        if stats["encode_busy"] == true {
            self.detail("rec.encoderBusy");
        }
        if n(&stats["encode_us"]) > 0 {
            self.detail(&format!(
                "{} {:.2} ms · max {:.2} ms · > Δt × {}",
                a.t("rec.encodeTime"),
                n(&stats["encode_us"]) as f64 / 1000.,
                n(&stats["max_encode_us"]) as f64 / 1000.,
                n(&stats["slow_encode"])
            ));
        }
        if n(&stats["received"]) > 0 && d["scene"].is_null() {
            self.detail(&format!(
                "{} {} · {} {}",
                a.t("rec.framesNew"),
                n(&stats["frames"]).saturating_sub(n(&stats["repeated"])),
                a.t("rec.framesRepeat"),
                n(&stats["repeated"])
            ));
        }
        if n(&stats["recovered"]) > 0 {
            self.detail(&format!("DXGI ↻ {}", n(&stats["recovered"])));
        }
        if n(&stats["missed"]) > 0 {
            self.detail(&format!("{} · {}", a.t("rec.missed"), stats["missed"]));
        }
        if stats["monitor_lost"] == true {
            self.detail("rec.monitorLost");
        }
        if !rows(&stats["disconnected"]).is_empty() {
            self.detail("rec.lost");
        }
        if d["bindingConflict"] == true {
            self.detail("rec.conflict");
        }
    }
    pub(super) fn record_sheet(&mut self, p: Panel) {
        let a = self.a;
        let m = &a.media;
        let d = &m.state;
        let ok = !m.busy();
        let ready = |op| !a.pending("recording", op);
        match p {
            Panel::Sources => {
                let r = self.take(38.);
                self.input_at(
                    "window",
                    rect(r.x, r.y, r.w - 50., r.h),
                    "rec.filter",
                    a.field("window"),
                    None,
                    true,
                );
                self.button(
                    "refresh",
                    rect(r.right() - 38., r.y, 38., 38.),
                    "rec.refresh",
                    "RefreshCw",
                    rec("sources"),
                    Glass,
                    ready("sources"),
                );
                self.toggle(
                    "sources.more",
                    "rec.more",
                    m.sources_more,
                    do_it("rec.more"),
                    true,
                );
                let sc = &d["screen"];
                if m.sources_more {
                    let cursor = d["cursor"] == true;
                    self.toggle(
                        "cursor",
                        "rec.cursor",
                        cursor,
                        Command::Rec(json!({"op":"cursor","enabled":!cursor})),
                        ok && ready("cursor"),
                    );
                    if d["source"].is_object() {
                        let crop = &d["source"]["crop"];
                        let value = if crop.is_object() {
                            format!("{} × {}", crop["width"], crop["height"])
                        } else {
                            self.t("rec.whole")
                        };
                        self.row(
                            "source.crop",
                            "rec.area",
                            "Crop",
                            &value,
                            Command::Show(Panel::Crop),
                            m.switch_source(),
                        );
                    }
                    if d["source"]["single"] == true || sc["remember"] == true {
                        let checked = sc["remember"] == true;
                        self.toggle(
                            "remember",
                            "rec.keepMonitor",
                            checked,
                            Command::Rec(json!({"op":"remember","enabled":!checked})),
                            ready("remember") && ok,
                        );
                        if checked {
                            let startup = sc["startup"] == true;
                            self.toggle(
                                "startup_buffer",
                                "rec.startReplay",
                                startup,
                                Command::Rec(json!({"op":"startup_buffer","enabled":!startup})),
                                ready("startup_buffer")
                                    && ok
                                    && (startup || sc["canStart"] == true),
                            );
                            if sc["unavailable"] == true {
                                self.detail("rec.displayGone");
                            } else if !startup && sc["canStart"] != true {
                                self.detail("rec.replayNeeds");
                            } else if d["sound"] == "output" {
                                self.detail("rec.replaySound");
                            }
                        }
                    }
                    self.section("WGC");
                    for (id, key, label) in [
                        ("borderless", "borderless", "rec.noBorder"),
                        ("fast_poll", "fast_poll", "rec.freshFrames"),
                    ] {
                        let checked = sc["options"][key] == true;
                        self.toggle(
                            id,
                            label,
                            checked,
                            Command::Rec(json!({"op":id,"enabled":!checked})),
                            ok && ready(id) && sc["pending"] != true,
                        );
                        if id == "borderless" {
                            if sc["pending"] == true {
                                self.detail("rec.working");
                            }
                            if sc["denied"] == true {
                                self.detail("rec.borderDenied");
                            }
                        }
                    }
                }
                if matches!(d["sound"].as_str(), Some("app" | "split")) {
                    self.detail("rec.willReset");
                }
                let filter = a.field("window").to_lowercase();
                let list = rows(&m.sources);
                if !ready("sources") {
                    self.detail("rec.working");
                }
                let mut found = false;
                for (kind, title, icon) in [
                    ("duplicate", "DXGI", "MonitorPlay"),
                    ("monitor", "WGC", "Monitor"),
                    ("displays", "rec.displays", "ScreenShare"),
                    ("auto", "rec.autoDisplay", "Monitor"),
                    ("window", "rec.windows", "AppWindow"),
                ] {
                    if !m.sources_more && !matches!(kind, "auto" | "window") {
                        continue;
                    }
                    let mut first = true;
                    for src in list.iter().filter(|v| {
                        v["kind"] == kind && s(&v["label"]).to_lowercase().contains(&filter)
                    }) {
                        if first {
                            self.section(title);
                            first = false;
                            found = true;
                        }
                        let name = if kind == "displays" {
                            format!("{} · {}", a.t(title), s(&src["label"]))
                        } else {
                            strval(&src["label"])
                        };
                        self.row(
                            &format!("source.{}", src["token"]),
                            &name,
                            if src["current"] == true {
                                "Check"
                            } else {
                                icon
                            },
                            "",
                            Command::Rec(json!({"op":"select","token":src["token"]})),
                            ready("select") && ready("sources") && m.switch_source(),
                        );
                    }
                }
                if ready("sources") && !found {
                    self.detail(if filter.is_empty() {
                        "rec.empty"
                    } else {
                        "clip.noResults"
                    });
                }
            }
            Panel::Quality => {
                let standard = [
                    ("720p · 30", [1280, 720, 30, 8000]),
                    ("1080p · 60", [1920, 1080, 60, 20000]),
                    ("1440p · 60", [2560, 1440, 60, 35000]),
                    ("4K · 60", [3840, 2160, 60, 60000]),
                ];
                let fast = [
                    ("1080p · 120", [1920, 1080, 120, 35000]),
                    ("1080p · 144", [1920, 1080, 144, 45000]),
                    ("1440p · 120", [2560, 1440, 120, 50000]),
                ];
                let fields = ["width", "height", "fps", "kbps"].map(|key| a.number(key));
                let mut preset = false;
                for (id, formats) in [
                    ("preset", standard.as_slice()),
                    ("preset.fast", fast.as_slice()),
                ] {
                    self.choices(
                        id,
                        formats
                            .iter()
                            .map(|(label, values)| {
                                let selected = fields
                                    .iter()
                                    .zip(values)
                                    .all(|(field, value)| field == value);
                                preset |= selected;
                                (*label, choose("rec.size", json!(values)), selected)
                            })
                            .collect(),
                    );
                }
                self.toggle(
                    "quality.more",
                    "rec.more",
                    m.quality_more,
                    do_it("rec.more"),
                    true,
                );
                if !m.quality_more && !preset {
                    self.detail(&format!(
                        "{} × {} · {} FPS · {} {}",
                        a.field("width"),
                        a.field("height"),
                        a.field("fps"),
                        a.field("kbps"),
                        a.t("rec.rate")
                    ));
                }
                if m.quality_more {
                    self.number("width", "rec.width", 128., 4096., 2.);
                    self.number("height", "rec.height", 128., 4096., 2.);
                    self.number("fps", "FPS", 1., 240., 1.);
                    self.number("kbps", "rec.rate", 128., 200000., 1000.);
                    if let Some(kbps) = a
                        .number("kbps")
                        .as_u64()
                        .filter(|v| (128..=200000).contains(v))
                    {
                        let rate =
                            (kbps + 160 * (rows(&d["mixer"]["outputs"]).len().min(6) as u64)) * 125;
                        let cap = n(&d["freeBytes"]);
                        let bytes = crate::app::clips::size;
                        self.detail(&format!(
                            "MP4 · ~{} / 60 s · ~{} / 1 h",
                            bytes(rate * 60),
                            bytes(rate * 3600)
                        ));
                        if cap > 0 {
                            self.detail(&format!(
                                "{} · {} · ~{}",
                                a.t("rec.freeDisk"),
                                bytes(cap),
                                time(cap / rate * 1000, true)
                            ));
                        }
                        if m.length() > 0 {
                            let need =
                                rate * (m.length() + n(&d["replayBudget"]["padding_seconds"]));
                            self.detail(&format!(
                                "{} · ~{} {}",
                                a.t("rec.replay"),
                                bytes(need),
                                s(&d["replay"]["storage"]).to_uppercase()
                            ));
                            if d["replay"]["storage"] == "ram"
                                && need > n(&d["replayBudget"]["ram_bytes"])
                            {
                                self.detail("rec.ramOver");
                            }
                        }
                    }
                    self.section("rec.encoder");
                    self.choices(
                        "codec",
                        vec![
                            (
                                "H.264 · GPU",
                                choose("rec.encoder", "hardware"),
                                m.encoder == "hardware",
                            ),
                            (
                                "H.264 · CPU",
                                choose("rec.encoder", "software"),
                                m.encoder == "software",
                            ),
                        ],
                    );
                    self.choices(
                        "codec.extra",
                        vec![
                            ("HEVC", choose("rec.encoder", "hevc"), m.encoder == "hevc"),
                            (
                                "HEVC HDR",
                                choose("rec.encoder", "hevc_hdr"),
                                m.encoder == "hevc_hdr",
                            ),
                            ("AV1", choose("rec.encoder", "av1"), m.encoder == "av1"),
                        ],
                    );
                    if m.encoder != "software" {
                        if m.encoder == "hevc_hdr" {
                            self.detail("rec.hdrSingle");
                        }
                        if m.optional_codec() {
                            self.detail("rec.codecTest");
                        }
                        self.section("rec.card");
                        self.row(
                            "gpu.auto",
                            "rec.autoCard",
                            if m.gpu.is_null() { "Check" } else { "Monitor" },
                            "",
                            choose("rec.gpu", Value::Null),
                            true,
                        );
                        for (i, gpu) in rows(&m.gpus).iter().enumerate() {
                            self.row(
                                &format!("gpu.{i}"),
                                s(&gpu["name"]),
                                if m.gpu == gpu["key"] {
                                    "Check"
                                } else {
                                    "Monitor"
                                },
                                s(&gpu["brand"]),
                                choose("rec.gpu", gpu["key"].clone()),
                                true,
                            );
                        }
                        self.detail("rec.driver");
                    }
                }
                self.gap(6.);
                self.pill(
                    "video.save",
                    if ready("check_codec") {
                        "rec.apply"
                    } else {
                        "rec.working"
                    },
                    "Check",
                    do_it("rec.video"),
                    Main,
                    ok && ready("video") && ready("check_codec"),
                );
            }
            Panel::Crop => {
                self.pill(
                    "crop.whole",
                    "rec.whole",
                    "Maximize",
                    Command::Rec(json!({"op":"crop","region":null})),
                    Glass,
                    m.switch_source(),
                );
                let (w, h) = (
                    n(&d["source"]["size"][0]) as f64,
                    n(&d["source"]["size"][1]) as f64,
                );
                self.section(&format!("{w} × {h}"));
                self.number("crop.x", "X", 0., (w - 1.).max(0.), 1.);
                self.number("crop.y", "Y", 0., (h - 1.).max(0.), 1.);
                self.number("crop.width", "rec.width", 1., w.max(1.), 1.);
                self.number("crop.height", "rec.height", 1., h.max(1.), 1.);
                self.gap(13.);
                self.pill(
                    "crop.apply",
                    "rec.apply",
                    "Crop",
                    do_it("rec.area"),
                    Main,
                    m.switch_source() && ready("crop"),
                );
            }
            Panel::Folder => {
                self.field("directory", "rec.folder");
                self.gap(10.);
                self.pair(
                    (
                        "default",
                        "rec.defaults",
                        Command::Rec(json!({"op":"folder","path":null})),
                    ),
                    ("dir.apply", "rec.apply", do_it("rec.directory")),
                    ok && ready("folder") && !a.field("directory").is_empty(),
                );
            }
            Panel::Replay => {
                let mut valid = true;
                self.toggle(
                    "history",
                    "rec.history",
                    m.history,
                    do_it("rec.history"),
                    true,
                );
                if m.history {
                    self.number("seconds", "rec.seconds", 15., 1200., 5.);
                    self.toggle("full", "rec.full", m.full, do_it("rec.full"), true);
                    if !m.full {
                        self.detail("rec.bufferOnly");
                    }
                    self.toggle(
                        "replay.more",
                        "rec.more",
                        m.replay_more,
                        do_it("rec.more"),
                        true,
                    );
                    if m.replay_more {
                        self.section("rec.storage");
                        self.choices(
                            "storage",
                            vec![
                                (
                                    "SSD",
                                    if m.ram {
                                        do_it("rec.ram")
                                    } else {
                                        do_it("noop")
                                    },
                                    !m.ram,
                                ),
                                (
                                    "RAM",
                                    if m.ram {
                                        do_it("noop")
                                    } else {
                                        do_it("rec.ram")
                                    },
                                    m.ram,
                                ),
                            ],
                        );
                    }
                    let seconds = a.number("seconds").as_u64().unwrap_or_default();
                    if !(15..=1200).contains(&seconds) {
                        valid = false;
                        self.detail("rec.invalid");
                    } else {
                        let estimate = m.replay_estimate(seconds);
                        let size = estimate.bytes as f64 / 1048576.;
                        if m.ram && (m.replay_more || estimate.bytes > estimate.ram_bytes) {
                            self.detail(&format!(
                                "{} ≈ {size:.1} / {} MiB  ·  RAM ≈ {}",
                                a.t("rec.storage"),
                                estimate.ram_bytes / 1048576,
                                time(estimate.ram_seconds * 1000, false)
                            ));
                            if estimate.bytes > estimate.ram_bytes {
                                valid = false;
                                self.detail("rec.limit");
                                if let Some(rate) = estimate.lower_kbps {
                                    self.detail(&format!(
                                        "{}  ·  ≤ {rate} {}",
                                        a.t("rec.quality"),
                                        a.t("rec.rate")
                                    ));
                                }
                            }
                        } else if m.replay_more {
                            self.detail(&format!("{} ≈ {size:.1} MiB", a.t("rec.storage")));
                        }
                    }
                }
                self.gap(11.);
                self.pill(
                    "replay.save",
                    "rec.apply",
                    "Check",
                    do_it("rec.replay"),
                    Main,
                    valid && ok && ready("replay"),
                );
            }
            Panel::Keys => self.hotkeys(),
            _ => self.mixer(p),
        }
    }
}

impl View<'_> {
    fn hotkeys(&mut self) {
        let a = self.a;
        let m = &a.media;
        let learning = a.learning();
        let err = a.key_problem();
        let locked =
            a.pending("recording", "bindings") || a.pending("recording", "learn") || learning;
        let r = self.take(42.);
        self.button(
            "add.key",
            rect(r.x, r.y, r.w * 0.54, 37.),
            "rec.addKey",
            "Plus",
            do_it("rec.addKey"),
            Glass,
            m.shortcuts.len() < 24 && !locked,
        );
        self.button(
            "bind",
            rect(r.right() - r.w * 0.4, r.y, r.w * 0.4, 37.),
            "rec.apply",
            "Check",
            do_it("rec.bind"),
            Main,
            err.is_none() && !locked && !m.busy(),
        );
        if let Some(b) = m.shortcuts.get(m.selected) {
            self.section("rec.action");
            self.choices(
                "key.cmd",
                ["record", "pause", "clip", "mark", "snapshot"]
                    .into_iter()
                    .map(|name| {
                        (
                            command_label(name),
                            choose("rec.keyCommand", name),
                            b["command"] == name,
                        )
                    })
                    .collect(),
            );
            self.row(
                "key.copyLast",
                "rec.copyLast",
                if b["command"] == "copy_last" {
                    "Check"
                } else {
                    "Copy"
                },
                "",
                choose("rec.keyCommand", "copy_last"),
                true,
            );
            self.section("rec.gesture");
            let mut list = vec![
                (
                    "rec.tap",
                    choose("rec.keyGesture", "press"),
                    b["gesture"] == "press",
                ),
                (
                    "rec.hold",
                    choose("rec.keyGesture", "hold"),
                    b["gesture"] == "hold",
                ),
            ];
            if b["command"] == "record" {
                list.push((
                    "rec.while",
                    choose("rec.keyGesture", "while_held"),
                    b["gesture"] == "while_held",
                ));
            }
            self.choices("key.gesture", list);
            if b["gesture"] != "press" {
                let r = self.take(44.);
                self.number_at(
                    "key.hold_ms",
                    r,
                    "rec.threshold",
                    &strval(&b["hold_ms"]),
                    [if b["gesture"] == "hold" { 100. } else { 0. }, 5000., 50.],
                );
            }
            if b["command"] == "clip" {
                self.toggle(
                    "key.duration",
                    "rec.fromBuffer",
                    b["seconds"].is_null(),
                    do_it("rec.keyDuration"),
                    !locked,
                );
                if !b["seconds"].is_null() {
                    let r = self.take(44.);
                    self.number_at(
                        "key.seconds",
                        r,
                        "rec.length",
                        &strval(&b["seconds"]),
                        [15., 1200., 5.],
                    );
                }
            }
            self.gap(8.);
            let r = self.take(43.);
            let code = chord(n(&b["key"]), n(&b["modifiers"]));
            self.f.text(
                rect(r.x + 6., r.y, r.w - 289., 36.),
                &code,
                font(16).strong(),
                WHITE,
            );
            self.button(
                "key.learn",
                rect(r.right() - 282., r.y, 148., 36.),
                if learning {
                    "rec.listening"
                } else {
                    "rec.learn"
                },
                "Keyboard",
                do_it("rec.keyLearn"),
                Glass,
                !locked,
            );
            self.button(
                "key.remove",
                rect(r.right() - 125., r.y, 125., 36.),
                "rec.remove",
                "Trash2",
                do_it("rec.removeKey"),
                Warn,
                !locked,
            );
            self.choices(
                "modifier",
                [(2, "Ctrl"), (1, "Alt"), (4, "Shift")]
                    .into_iter()
                    .map(|(bit, name)| {
                        (
                            name,
                            choose("rec.keyMod", bit),
                            n(&b["modifiers"]) & bit != 0,
                        )
                    })
                    .collect(),
            );
        }
        if let Some(err) = err {
            self.detail(err);
        }
        for (i, key) in m.shortcuts.iter().enumerate() {
            if key["command"] == "scene" {
                continue;
            }
            let gesture = a.t(match s(&key["gesture"]) {
                "hold" => "rec.hold",
                "while_held" => "rec.while",
                _ => "rec.tap",
            });
            let mut label = format!("{} · {gesture}", a.t(command_label(s(&key["command"]))));
            if n(&key["seconds"]) > 0 {
                label += &format!(" · {} s", key["seconds"]);
            }
            self.row(
                &format!("chord.{i}"),
                &label,
                if i == m.selected { "Check" } else { "Keyboard" },
                &chord(n(&key["key"]), n(&key["modifiers"])),
                choose("rec.keyIndex", i),
                !locked,
            );
        }
        self.detail("rec.pair");
        self.detail("rec.keyHint");
    }
    fn mixer(&mut self, p: Panel) {
        let a = self.a;
        let m = &a.media;
        let d = &m.state;
        let mixer = &d["mixer"];
        let list = rows(&mixer["channels"]);
        let ok = !m.busy();
        match p {
            Panel::Sound => {
                for (key, icon) in [
                    ("off", "VolumeX"),
                    ("output", "Volume2"),
                    ("app", "AppWindow"),
                    ("split", "SlidersVertical"),
                ] {
                    if matches!(key, "app" | "split") && d["source"]["window"] != true {
                        continue;
                    }
                    self.row(
                        &format!("sound.{key}"),
                        &format!("rec.{key}"),
                        if d["sound"] == key { "Check" } else { icon },
                        if key == "split" {
                            a.t("rec.separate")
                        } else {
                            ""
                        },
                        Command::Rec(json!({"op":"sound","sound":key})),
                        ok && !a.pending("recording", "sound"),
                    );
                }
                // Older profiles can mute a channel independently of the source.
                // Only an explicit user action can re-enable such a channel.
                for (i, channel) in list.iter().enumerate() {
                    let strip = &channel["settings"];
                    let muted = strip["volume"].as_f64() == Some(0.);
                    if strip["mute"] != true && !muted {
                        continue;
                    }
                    let role = match s(&strip["name"]) {
                        "System" => "rec.output",
                        "Application" => "rec.app",
                        "Other" => "rec.other",
                        "Microphone" => "rec.microphone",
                        _ => continue,
                    };
                    let mut audible = strip.clone();
                    audible["mute"] = json!(false);
                    if muted {
                        audible["volume"] = json!(1.);
                    }
                    self.toggle(
                        &format!("sound.silent.{i}"),
                        &format!("{} · {}", a.t(role), a.t("rec.silent")),
                        true,
                        Command::Rec(json!({"op":"channel","index":i,"settings":audible})),
                        ok && !a.pending("recording", "channel"),
                    );
                }
            }
            Panel::Mixer => {
                self.row(
                    "mix.source",
                    "rec.sound",
                    "Volume2",
                    a.t(if m.camera_only() {
                        "rec.off"
                    } else {
                        m.sound_label()
                    }),
                    Command::Show(Panel::Sound),
                    ok,
                );
                self.toggle(
                    "mix.mic",
                    "rec.microphone",
                    d["mic"] == true && !m.camera_only(),
                    Command::Rec(json!({"op":"microphone","enabled":d["mic"]!=true})),
                    ok,
                );
                self.row(
                    "headphones",
                    "rec.headphones",
                    "Headphones",
                    mixer["headphones"].as_str().unwrap_or(a.t("rec.off")),
                    Command::Show(Panel::Headphones),
                    ok,
                );
                self.gap(9.);
                self.pill(
                    "mix.add",
                    "rec.addSource",
                    "Plus",
                    Command::Show(Panel::AudioDevices),
                    Glass,
                    ok && list.len() < 5,
                );
                if list.is_empty() {
                    self.detail("rec.silent");
                }
                for (i, c) in list.iter().enumerate() {
                    let label = c["label"].as_str().unwrap_or(s(&c["settings"]["name"]));
                    let muted = c["settings"]["mute"] == true;
                    let value = if muted {
                        self.t("rec.mute")
                    } else {
                        format!(
                            "{:.0} %",
                            100. * c["settings"]["volume"].as_f64().unwrap_or(1.)
                        )
                    };
                    self.row(
                        &format!("strip.{i}"),
                        label,
                        if muted {
                            "VolumeX"
                        } else if c["input"] == "input" {
                            "Mic"
                        } else {
                            "Volume2"
                        },
                        &value,
                        choose("rec.channel", i),
                        true,
                    );
                    if a.media.active() {
                        let health = &d["stats"]["audio_inputs"][i];
                        if let Some(issue) = health["issue"].as_str() {
                            let msg = match issue {
                                "denied" => "rec.audioDenied",
                                "ended" => "rec.audioEnded",
                                "stalled" => "rec.audioStalled",
                                "busy" => "rec.audioBusy",
                                _ => "rec.audioUnavailable",
                            };
                            self.detail(msg);
                            if health["retrying"] == true {
                                self.detail("rec.audioRetrying");
                            }
                        } else if health["clipping"] == true {
                            self.detail("rec.micClipping");
                        } else if health["silent"] == true {
                            self.detail("rec.micSilent");
                        }
                        if n(&health["gaps"]) > 0 || n(&health["reconnects"]) > 0 {
                            self.detail(&format!(
                                "{} {} ms · {} {}",
                                a.t("rec.audioGap"),
                                n(&health["gap_ms"]),
                                a.t("rec.audioReconnected"),
                                n(&health["reconnects"])
                            ));
                        }
                    }
                    let meter = self.take(7.).inset(5., 2.);
                    let level = d["stats"]["levels"][i]
                        .as_f64()
                        .unwrap_or_default()
                        .clamp(0., 1.) as f32;
                    self.f.fill(meter, 1.5, RULE);
                    self.f.fill(
                        rect(meter.x, meter.y, meter.w * level, meter.h),
                        1.5,
                        if level > 0.95 { RED } else { MILK },
                    );
                }
                self.section("rec.routes");
                let auto = list.iter().all(|c| c["settings"]["routes"].is_null());
                if auto && !list.is_empty() {
                    self.detail("rec.automatic");
                }
                for (i, line) in rows(&mixer["outputs"]).iter().enumerate() {
                    let title = line
                        .as_str()
                        .or_else(|| line["name"].as_str())
                        .unwrap_or("AAC");
                    self.detail(&format!("{:02}   {title}", i + 1));
                }
            }
            Panel::Headphones | Panel::AudioDevices => {
                let headphones = p == Panel::Headphones;
                let system = list
                    .iter()
                    .any(|c| matches!(s(&c["input"]), "other" | "output"));
                let app = list.iter().any(|c| c["input"] == "application");
                if headphones {
                    self.row(
                        "phone.off",
                        "rec.off",
                        "VolumeX",
                        "",
                        Command::Rec(json!({"op":"headphones","token":null})),
                        ok,
                    );
                    self.detail("rec.micTip");
                } else {
                    self.toggle("voice", "rec.voice", m.voice, do_it("rec.voice"), true);
                    if system || app {
                        self.detail("rec.duplicate");
                    }
                }
                self.pill(
                    "audio.refresh",
                    "rec.refresh",
                    "RefreshCw",
                    rec("audio_list"),
                    Glass,
                    !a.pending("recording", "audio_list"),
                );
                for (kind, label, icon) in [
                    ("application", "rec.windows", "AppWindow"),
                    ("input", "rec.microphone", "Mic"),
                    ("output", "rec.output", "Headphones"),
                ] {
                    if headphones && kind != "output" {
                        continue;
                    }
                    self.section(label);
                    for item in rows(&m.audio).iter().filter(|v| v["kind"] == kind) {
                        let cmd = if headphones {
                            json!({"op":"headphones","token":item["token"]})
                        } else {
                            json!({"op":"add_audio","token":item["token"],"voice":m.voice&&kind=="application"})
                        };
                        let conflict = !headphones
                            && (kind == "application" && system || kind == "output" && app);
                        self.row(
                            &format!("device.{}", item["token"]),
                            s(&item["label"]),
                            icon,
                            "",
                            Command::Rec(cmd),
                            ok && !conflict && !a.pending("recording", "audio_list"),
                        );
                    }
                }
            }
            Panel::Channel => {
                let value = &m.strip;
                let channel = &mixer["channels"][m.channel];
                self.pill(
                    "mix.apply",
                    "rec.apply",
                    "Check",
                    do_it("rec.saveStrip"),
                    Main,
                    m.route_mask() != 0 && !a.pending("recording", "channel") && !a.learning(),
                );
                self.choices(
                    "bus.pages",
                    ["rec.channelName", "dsp.effects", "dsp.duck"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, k)| (k, choose("rec.busPage", i), m.bus_page == i))
                        .collect(),
                );
                if m.bus_page != 0 {
                    self.dynamics(list);
                    return;
                }
                self.field("strip.name", "rec.channelName");
                self.number("strip.gain", "rec.gain", 0., 400., 5.);
                self.number("strip.delay", "rec.delay", 0., 2000., 5.);
                for (k, name, enabled) in [
                    ("mono", "rec.mono", true),
                    ("mute", "rec.mute", true),
                    ("monitor", "rec.listen", !mixer["headphones"].is_null()),
                ] {
                    self.toggle(
                        k,
                        name,
                        value[k] == true,
                        choose("rec.channelSwitch", k),
                        enabled,
                    );
                }
                if channel["input"] == "input" {
                    self.toggle(
                        "ptt",
                        "rec.ptt",
                        !value["ptt"].is_null(),
                        do_it("rec.ptt"),
                        ok,
                    );
                    if !value["ptt"].is_null() {
                        self.row(
                            "mic.key",
                            if a.learning() {
                                "rec.listening"
                            } else {
                                "rec.learn"
                            },
                            "Keyboard",
                            &chord(n(&value["ptt"][0]), n(&value["ptt"][1])),
                            do_it("rec.pttLearn"),
                            ok && !a.learning(),
                        );
                    }
                }
                self.section("rec.routes");
                self.toggle(
                    "mix.auto",
                    "rec.automatic",
                    value["routes"].is_null(),
                    do_it("rec.automatic"),
                    ok,
                );
                if !value["routes"].is_null() {
                    self.choices(
                        "track",
                        ["rec.mix", "A", "B", "C", "D", "E"]
                            .into_iter()
                            .enumerate()
                            .map(|(i, k)| {
                                (
                                    k,
                                    choose("rec.track", 1u64 << i),
                                    m.route_mask() & (1 << i) != 0,
                                )
                            })
                            .collect(),
                    );
                }
                if channel["extra"] == true {
                    self.pill(
                        "mix.delete",
                        "rec.remove",
                        "Trash2",
                        Command::Rec(json!({"op":"remove_audio","index":m.channel})),
                        Warn,
                        ok,
                    );
                }
            }
            _ => {}
        }
    }
}

impl View<'_> {
    fn dynamics(&mut self, inputs: &[Value]) {
        let m = &self.a.media;
        let f = &m.strip["filters"];
        if m.bus_page == 1 {
            for k in ["high_pass", "denoise", "limit", "compress"] {
                let id = format!("dsp.{k}");
                self.toggle(&id, &id, f[k] == true, choose("rec.dsp", k), true);
                if k == "denoise" && f[k] == true {
                    self.number("dsp.cutoff_db", "dsp.floor", -80., -15., 1.);
                }
                if k == "limit" && f[k] == true {
                    self.number("dsp.ceiling_db", "dsp.ceiling", -24., 0., 1.);
                }
            }
            if f["compress"] != true {
                return;
            }
            self.number("dsp.ratio", "dsp.ratio", 1., 20., 1.);
        } else {
            self.detail("dsp.tip");
            let selected = f["sidechain"].as_str();
            self.row(
                "dsp.off",
                "rec.off",
                if selected.is_none() {
                    "Check"
                } else {
                    "Volume2"
                },
                "",
                choose("rec.duck", Value::Null),
                true,
            );
            for (i, c) in inputs.iter().enumerate() {
                if i == m.channel {
                    continue;
                }
                let name = s(&c["settings"]["name"]);
                self.row(
                    &format!("dsp.source.{i}"),
                    c["label"].as_str().unwrap_or(name),
                    if Some(name) == selected {
                        "Check"
                    } else {
                        "AudioLines"
                    },
                    name,
                    choose("rec.duck", name),
                    true,
                );
            }
            if selected.is_none() {
                return;
            }
            self.number("dsp.duck_db", "dsp.depth", 0., 48., 1.);
        }
        self.number("dsp.threshold_db", "dsp.threshold", -60., 0., 1.);
        self.number("dsp.attack_ms", "dsp.attack", 1., 200., 1.);
        self.number("dsp.release_ms", "dsp.release", 10., 3000., 10.);
    }
}
