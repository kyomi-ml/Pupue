use super::*;
impl View<'_> {
    pub(super) fn header(&mut self) {
        let a = self.a;
        let w = self.f.w;
        self.f.edge(
            rect(1., 1., w - 2., self.f.h - 2.),
            21.,
            Ink(0x20ffffff),
            1.,
        );
        let mut inside = false;
        for (i, (name, color, op)) in [
            (
                if a.live {
                    "Закрыть в трей"
                } else {
                    "Закрыть"
                },
                Ink(0xffff5f57),
                WindowOp::Close,
            ),
            ("Свернуть", Ink(0xfffebc2e), WindowOp::Minimize),
            ("На весь экран", Ink(0xff28c840), WindowOp::Maximize),
        ]
        .into_iter()
        .enumerate()
        {
            let (x, y) = (28. + 20. * i as f32, 30.);
            let id = format!("frame.{i}");
            let r = rect(x - 10., y - 12., 20., 24.);
            let dist = a
                .input
                .pointer
                .map_or(100., |(mx, my)| (x - mx).hypot(y - my));
            inside |= dist < 15.;
            let p = (1. - dist / 52.).max(0.);
            let rad = if a.motion() {
                6. * (1. + 0.40 * p * p * (3. - 2. * p))
            } else {
                6.
            };
            let spot = r.center(2. * rad, 2. * rad);
            self.f.fill(spot, rad, color);
            self.f.edge(spot, rad, Ink(0x3c000000), 0.7);
            if inside
                || self.hot(&id)
                || a.input
                    .pointer
                    .is_some_and(|(x, y)| (17. ..=80.).contains(&x) && (18. ..=42.).contains(&y))
            {
                let ink = Ink(0x99000000);
                match i {
                    0 => {
                        self.f
                            .line((x - 2.7, y - 2.7), (x + 2.7, y + 2.7), ink, 1.3);
                        self.f
                            .line((x - 2.7, y + 2.7), (x + 2.7, y - 2.7), ink, 1.3);
                    }
                    1 => self.f.line((x - 3.3, y), (x + 3.3, y), ink, 1.3),
                    _ => {
                        for d in [-1., 1.] {
                            self.f
                                .line((x + 3. * d, y), (x + 3. * d, y + 3. * d), ink, 1.35);
                            self.f
                                .line((x, y + 3. * d), (x + 3. * d, y + 3. * d), ink, 1.35);
                        }
                    }
                }
            }
            self.register(&id, r, a.t(name), Kind::Button, Command::Window(op), true);
        }
        let session = a.media.active().then(|| {
            let d = &a.media.state;
            let paused = d["stats"]["paused"] == true;
            let buffer = d["replay"]["also_record"] == false;
            let label = if d["pending"] == true || d["started"] != true {
                "rec.working"
            } else if paused {
                "rec.pause"
            } else if buffer {
                "rec.buffering"
            } else {
                "rec.recording"
            };
            let timer = a.media.time();
            self.f.fill(rect(85., 17., 77., 25.), 12.5, Ink(0x70000000));
            if paused {
                for x in [92., 97.] {
                    self.f.fill(rect(x, 25., 3., 10.), 1., WHITE);
                }
            } else if buffer {
                self.f.edge(rect(92., 25.5, 8., 8.), 4.5, WHITE, 1.8);
            } else {
                self.f.fill(rect(92., 25.5, 8., 8.), 4.5, RED);
            }
            self.f.text(
                rect(104., 8., 55., 43.),
                &timer,
                fitted(&timer, 12, 55.).strong(),
                WHITE,
            );
            format!("{} · {timer}", a.t(label))
        });
        if session.is_none() {
            self.f
                .text(rect(92., 8., 65., 43.), "Silune", font(16).strong(), WHITE);
        }
        let pages = [
            (Tab::Home, "rec.title", "Video"),
            (Tab::Clips, "rec.clips", "Film"),
            (Tab::Extra, "Триггер", "Mouse"),
            (Tab::Settings, "Настройки", "Settings"),
        ];
        let pages: Vec<_> = pages
            .into_iter()
            .filter(|(t, _, _)| *t != Tab::Extra || a.trigger_visible())
            .map(|(tab, key, icon)| {
                let text = a.t(key);
                let width = (width(text, 14.) + 54.).clamp(97., 161.);
                (tab, text, icon, width)
            })
            .collect();
        let want = pages.iter().map(|p| p.3).sum::<f32>();
        let cap = (w - 238.).min(want);
        let nav = rect(((w - cap - 8.) / 2.).max(169.), 8., cap + 8., 43.);
        self.f.pane(nav, 21.5);
        self.f.fill(nav.inset(1., 1.), 20., Ink(0x60000000));
        let mut x = nav.x + 4.;
        let mut tabs = Vec::new();
        for (tab, label, icon, l) in pages {
            let r = rect(x, nav.y + 4., l * cap / want, 35.);
            x = r.right();
            if tab == a.tab {
                self.f.lens = Some(r);
            }
            tabs.push((tab, label, icon, r));
        }
        if let Some(target) = self.f.lens {
            let r = if a.motion() {
                a.input.lens.pos.unwrap_or(target)
            } else {
                target
            };
            self.f.clip(nav.inset(1., 1.));
            self.f.pill(r, LENS_FILL, LENS_EDGE);
            if a.motion() && !self.f.optics.solid && !self.f.optics.frozen {
                let travel = ((r.cx() - target.cx()).abs() / 125.).min(1.);
                if travel > 0.001 {
                    self.f.reflection = Some((r.cx(), travel));
                }
            }
            self.f.end();
        }
        for (tab, label, icon, r) in tabs {
            let active = tab == a.tab;
            let id = format!("page.{tab:?}");
            if self.hot(&id) && !active {
                self.f.fill(r, 17.5, Ink(0x13ffffff));
            }
            let show_icon = (r.w - width(label, 11.)) > 26.;
            let space = if show_icon { 22. } else { 0. };
            let cap = (r.w - 12. - space).max(0.);
            let style = fitted(label, 14, cap);
            let tw = (width(label, style.size as f32) + 5.).min(cap);
            let left = r.cx() - (tw + space) * 0.5;
            let ink = if active { WHITE } else { MILK };
            if show_icon {
                self.f.icon(rect(left, r.cy() - 7.5, 15., 15.), icon, ink);
            }
            self.f.text(
                rect(left + space, r.y, tw, r.h),
                label,
                if active {
                    style.strong().mid()
                } else {
                    style.mid()
                },
                ink,
            );
            let status = if tab == Tab::Home {
                session.as_deref().unwrap_or(label)
            } else {
                label
            };
            self.register(&id, r, status, Kind::Tab(active), Command::Page(tab), true);
        }
        self.button(
            "header.search",
            rect(w - 52., 12., 34., 34.),
            "Поиск",
            "Search",
            Command::Show(Panel::Search),
            Glass,
            true,
        );
    }
    pub(super) fn home(&mut self, area: Rect) {
        let gap = CARD_GAP;
        let right = (area.w * 0.34).clamp(274., 432.);
        let top = (area.h * 0.662).min(area.h - 145.);
        let left = area.w - right - gap;
        let stage = rect(area.x, area.y, left, top);
        let recent = rect(stage.x, stage.bottom() + gap, left, area.h - top - gap);
        let transport = rect(stage.right() + gap, area.y, right, top);
        let audio = rect(transport.x, recent.y, right, recent.h);
        self.stage(stage);
        self.transport(transport);
        self.card(recent, CARD_RADIUS);
        let box1 = recent.inset(CARD_INSET, 10.);
        self.f.text(
            rect(box1.x, box1.y, box1.w - 120., 32.),
            self.t("rec.clips"),
            font(CARD_TITLE).strong(),
            WHITE,
        );
        self.small(
            "recent.all",
            rect(box1.right() - 90., box1.y, 92., 32.),
            "clip.all",
            "ChevronRight",
            Command::Page(Tab::Clips),
            true,
        );
        let clips = rows(&self.a.clips.data["items"]);
        if clips.is_empty() {
            let cy = recent.y + 40. + (recent.h - 43.) / 2.;
            let failure = !self.a.clips.failure.is_empty();
            self.f.icon(
                rect(recent.cx() - 12., cy - 42., 24., 24.),
                if failure { "TriangleAlert" } else { "Film" },
                SOFT,
            );
            self.f.text(
                rect(box1.x, cy - 16., box1.w, 28.),
                self.t(if failure { "clip.error" } else { "clip.none" }),
                font(14).mid(),
                SOFT,
            );
            self.button(
                "recent.import",
                rect(recent.cx() - 65., cy + 14., 130., 34.),
                if failure { "clip.retry" } else { "clip.import" },
                "FolderInput",
                if failure {
                    Command::Lib(json!({"op":"list","query":{}}))
                } else {
                    Command::Show(Panel::Import)
                },
                Glass,
                true,
            );
        } else {
            let w = (box1.w - 20.) / 3.;
            for (i, item) in clips.iter().take(3).enumerate() {
                let tile = rect(
                    box1.x + (w + 10.) * i as f32,
                    box1.y + 39.,
                    w,
                    (box1.h - 40.).min(w * 0.5625 + 26.),
                );
                self.tile(tile, item, true);
            }
        }
        self.card(audio, CARD_RADIUS);
        let inner = audio.inset(CARD_INSET, 10.);
        self.f.text(
            rect(inner.x, inner.y, inner.w, 32.),
            self.t("clip.audioHome"),
            font(CARD_TITLE).strong(),
            WHITE,
        );
        let sm = rect(inner.x, inner.y + 34., inner.w, (inner.h - 34.) / 2.);
        let d = &self.a.media;
        self.f
            .icon(rect(sm.x, sm.cy() - 8., 16., 16.), "Volume2", MILK);
        let value = rect(sm.x + 26., sm.cy() - 14., sm.w - 26., 28.);
        self.f.pill(value, GLASS_FILL, GLASS_EDGE);
        self.f.text(
            rect(value.x + 11., value.y, value.w - 36., value.h),
            self.t(d.sound_label()),
            font(13),
            MILK,
        );
        self.f.icon(
            rect(value.right() - 22., value.cy() - 7., 14., 14.),
            "ChevronsUpDown",
            MILK,
        );
        self.register(
            "home.sound",
            sm,
            self.a.t("rec.sound"),
            Kind::Button,
            Command::Show(Panel::Sound),
            !d.busy(),
        );
        self.rule(sm);
        let on = d.state["mic"] == true;
        self.toggle_at(
            "home.mic",
            sm.shift(0., sm.h).inset(-7., 0.),
            "rec.microphone",
            "Mic",
            on,
            Command::Rec(json!({"op":"microphone","enabled":!on})),
            !d.busy(),
        );
    }
    fn stage(&mut self, r: Rect) {
        let m = &self.a.media;
        let src = &m.state["source"];
        self.card(r, CARD_RADIUS);
        self.f
            .fill(r.inset(1., 1.), CARD_RADIUS - 1., Ink(0x87070708));
        let middle = r.inset(CARD_INSET, 43.);
        if let Some(title) = m.state["scene"].as_str() {
            self.home_scene(r, middle, title);
            return;
        }
        if let Some(image) = &m.preview {
            self.f.picture(middle, image.clone(), false);
        } else {
            self.f.clip(r.inset(7., 7.));
            let mut sy = r.y + 12.;
            while sy < r.bottom() - 10. {
                let mut sx = r.x + 14.;
                while sx < r.right() - 10. {
                    let p = (1. - ((sx - r.cx()) / (r.w * 0.6)).abs()).max(0.);
                    self.f
                        .fill(rect(sx, sy, 1.5, 1.5), 0.7, Ink(0x22ffffff).alpha(p));
                    sx += 15.;
                }
                sy += 15.;
            }
            self.f.end();
            for dy in [-1., 1.] {
                for dx in [-1., 1.] {
                    let (x, y) = (r.cx() + dx * r.w * 0.39, r.cy() + dy * (r.h / 2. - 56.));
                    self.f.line((x, y), (x - dx * 15., y), Ink(0x79ffffff), 1.);
                    self.f.line((x, y), (x, y - dy * 15.), Ink(0x79ffffff), 1.);
                }
            }
            let cy = r.cy() - 30.;
            self.f
                .paint
                .push(Paint::Symbol(rect(r.cx() - 62., cy - 46.5, 124., 93.)));
        }
        let top = rect(r.x + CARD_INSET, r.y + 10., r.w - 2. * CARD_INSET, 32.);
        self.f
            .icon(rect(top.x, top.cy() - 8., 16., 16.), "Monitor", MILK);
        let name = src["label"].as_str().unwrap_or(self.a.t("rec.source"));
        self.f.text(
            rect(top.x + 23., top.y, top.w - 24., top.h),
            name,
            font(15).strong(),
            MILK,
        );
        if !m.failure.is_empty() && !m.active() {
            self.f.text(
                rect(r.x + 22., r.cy() + 2., r.w - 44., 44.),
                &m.failure,
                font(13).wrap().mid(),
                MILK,
            );
            self.button(
                "rec.retry",
                rect(r.cx() - 90., r.cy() + 48., 180., 36.),
                "clip.retry",
                "RefreshCw",
                Command::Rec(json!({"op":"inspect","ru":self.a.tr.ru()})),
                Glass,
                !self.a.pending("recording", "inspect"),
            );
            return;
        }
        if m.preview.is_none() {
            let (title, action, icon) = if src.is_object() {
                ("clip.preview", do_it("rec.preview"), "Image")
            } else {
                ("rec.pick", Command::Show(Panel::Sources), "Plus")
            };
            let w = (width(self.a.t(title), 15.) + 52.).clamp(174., r.w - 75.);
            let b = rect(r.cx() - w / 2., r.cy() + 22., w, 39.);
            self.button(
                "stage.pick",
                b,
                title,
                icon,
                action,
                Glass,
                !self.a.pending("recording", "preview") && (src.is_object() || m.switch_source()),
            );
        } else {
            self.small(
                "stage.refresh",
                rect(r.right() - 93., r.bottom() - 47., 34., 34.),
                "clip.preview",
                "RefreshCw",
                do_it("rec.preview"),
                !self.a.pending("recording", "preview"),
            );
        }
        let stats = &m.state["stats"];
        let message = if m.preview_failed {
            Some("clip.missingSource")
        } else if m.preview.is_some() && m.preview_blank {
            Some("clip.blankPreview")
        } else if stats["border_declined"] == true {
            Some("rec.borderDenied")
        } else if !rows(&stats["disconnected"]).is_empty() {
            Some("rec.lost")
        } else if m.state["bindingConflict"] == true {
            Some("rec.conflict")
        } else if m.state["screen"]["audioReset"] == true {
            Some("rec.didReset")
        } else if m.replay_shortfall() {
            Some("rec.shortened")
        } else if stats["paused"] != true && self.a.capture_badge().1.is_some() {
            Some("rec.bufferHint")
        } else {
            None
        };
        if let Some(key) = message {
            let shortcut;
            let note = if let Some((gesture, binding, duration)) =
                m.replay_key().filter(|_| key == "rec.bufferHint")
            {
                shortcut = self
                    .a
                    .t(gesture)
                    .replace("{key}", &binding)
                    .replace("{ms}", &duration.to_string());
                &shortcut
            } else {
                self.a.t(key)
            };
            let line = rect(top.x, r.bottom() - 48., top.w - 91., 40.);
            self.f
                .text(line, note, fitted(note, 13, line.w * 2.).wrap(), MILK);
        }
        self.button(
            "stage.photo",
            rect(r.right() - 51., r.bottom() - 47., 34., 34.),
            "rec.screenshot",
            "Camera",
            rec("snapshot"),
            Glass,
            m.state["canSnapshot"] == true && !self.a.pending("recording", "snapshot"),
        );
    }
    fn transport(&mut self, r: Rect) {
        self.card(r, CARD_RADIUS);
        let d = &self.a.media;
        let a = r.inset(CARD_INSET, 13.);
        let live = d.active();
        let paused = d.state["stats"]["paused"] == true;
        let block = (a.h * 0.405).min(149.);
        let preset_height = (a.h - block - 52.).clamp(90., 147.);
        let title = if d.state["pending"] == true || (live && d.state["started"] != true) {
            "rec.working"
        } else if live && paused {
            "rec.pause"
        } else if live && d.length() > 0 && d.state["replay"]["also_record"] == false {
            "rec.replayReady"
        } else if live {
            "rec.recording"
        } else if d.ready() {
            "rec.ready"
        } else {
            "rec.title"
        };
        let title = self.t(title);
        self.f.text(
            rect(a.x, a.y, a.w, 28.),
            &title,
            fitted(&title, CARD_TITLE, a.w).mid().strong(),
            MILK,
        );
        let time = rect(a.x, a.y + 24., a.w, block - 29.);
        let style = fitted("00:00:00", 38, time.w).strong().mid();
        self.f.text(time, d.time(), style, WHITE);
        let enabled = !self.a.pending("recording", "start")
            && !self.a.pending("recording", "stop")
            && (if live {
                d.state["started"] == true
            } else {
                d.ready()
            })
            && (!d.camera_only() || self.a.camera_stoppable())
            && d.state["pending"] != true;
        let can_pause = live && !d.camera_only() && !d.uplink();
        let primary = rect(
            a.x,
            a.y + block,
            if can_pause { a.w - 47. } else { a.w },
            39.,
        );
        if can_pause {
            self.button(
                "rec.pause",
                rect(a.right() - 39., primary.y, 39., 39.),
                if paused { "rec.resume" } else { "rec.pause" },
                if paused { "Play" } else { "Pause" },
                rec("pause"),
                Glass,
                enabled && !self.a.pending("recording", "pause"),
            );
        }
        self.button(
            "rec.primary",
            primary,
            d.label(),
            if live { "Square" } else { "Dot" },
            if live {
                self.stop_action()
            } else {
                rec("start")
            },
            Main,
            enabled,
        );
        let replay_active = live && d.length() > 0;
        let capacity_ms = d.length().saturating_mul(1000);
        let available_ms = n(&d.state["stats"]["replay_ms"]).min(capacity_ms);
        if replay_active {
            let progress = available_ms as f32 / capacity_ms as f32;
            let track = rect(a.x, a.y + block + 44., a.w, 2.);
            self.f.fill(track, 1., RULE);
            self.f.fill(
                rect(track.x, track.y, track.w * progress, track.h),
                1.,
                MILK,
            );
        }
        let item = preset_height / 3.;
        let editable = !d.busy();
        let mut row = rect(a.x - 6., a.bottom() - preset_height, a.w + 12., item);
        let value = d.quality(false);
        let subject = d.state["scene"]
            .as_str()
            .or_else(|| d.state["source"]["label"].as_str())
            .unwrap_or(self.a.t("rec.pick"));
        let replay = if replay_active {
            crate::app::time(available_ms, false)
        } else if d.length() == 0 {
            self.t("rec.off")
        } else {
            crate::app::time(capacity_ms, false)
        };
        for (i, (name, icon, value, p, ok)) in [
            (
                "rec.quality",
                "SlidersHorizontal",
                value.as_str(),
                Panel::Quality,
                editable,
            ),
            (
                "rec.source",
                "Monitor",
                subject,
                Panel::Sources,
                d.switch_source(),
            ),
            (
                if d.saving_clip() {
                    "rec.savingClip"
                } else if replay_active {
                    "rec.saveNow"
                } else {
                    "rec.replay"
                },
                "History",
                replay.as_str(),
                Panel::Replay,
                editable,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            self.row_at(
                &format!("home.rec.{i}"),
                row,
                name,
                icon,
                value,
                if i == 2 && replay_active {
                    Command::Rec(json!({"op":"clip","short":false}))
                } else {
                    Command::Show(p)
                },
                if i == 2 && replay_active {
                    self.a.capture_badge().1.is_some()
                } else {
                    ok
                },
            );
            if i < 2 {
                self.rule(row.inset(6., 0.));
            }
            row.y += item;
        }
    }
}
