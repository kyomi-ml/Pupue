use super::*;

impl View<'_> {
    pub(super) fn live_bar(&mut self) {
        let a = self.a;
        let m = &a.media;
        let sending = m.sending();
        let sharing = m.sharing();
        let pending = a.pending("recording", "broadcast") || m.state["pending"] == true;
        let r = self.take(53.);
        let width = (r.w - 12.) * 0.5;
        let rate = if sending && width >= 405. {
            format!(
                "{} kbps · {} MiB",
                n(&m.broadcast()["kbps"]),
                n(&m.broadcast()["total_bytes"]) / 1048576
            )
        } else if sending {
            format!("{} kbps", n(&m.broadcast()["kbps"]))
        } else {
            "RTMPS · RTMP · SRT".to_string()
        };
        for (x, id, title, icon, value, panel, enabled, stop) in [
            (
                r.x,
                "live.open",
                if sending {
                    m.stream_label()
                } else {
                    "live.setup"
                },
                "Radio",
                rate.as_str(),
                "live.setup",
                !pending && !m.camera_only(),
                sending.then_some(("live.stop", "live.end", !pending)),
            ),
            (
                r.x + width + 12.,
                "cast.open",
                m.camera_title(),
                "Video",
                "720p · 30 FPS",
                "cast.panel",
                true,
                sharing.then_some(("cast.stop", "cast.off", a.camera_stoppable())),
            ),
        ] {
            let card = rect(x, r.y, width, r.h);
            self.card(card, 18.);
            let line = card.inset(12., 5.);
            let end = if stop.is_some() { 43. } else { 0. };
            self.row_at(
                id,
                rect(line.x, line.y, line.w - end, line.h),
                title,
                icon,
                value,
                Command::Show(Panel::Custom(panel)),
                enabled,
            );
            if let Some((id, action, enabled)) = stop {
                self.button(
                    id,
                    rect(line.right() - 34., line.cy() - 17., 34., 34.),
                    action,
                    "Square",
                    do_it(action),
                    Glass,
                    enabled,
                );
            }
        }
        self.gap(12.);
    }
    fn stream_metric(&mut self, name: &str, value: &str) {
        let r = self.take(34.).inset(5., 0.);
        let left = r.w * 0.49;
        self.f
            .text(rect(r.x, r.y, left, r.h), self.t(name), font(13), SOFT);
        self.f.text(
            rect(r.x + left + 4., r.y, r.w - left - 4., r.h),
            value,
            font(14).right().strong(),
            WHITE,
        );
        self.rule(r);
    }
    fn stream_status(&mut self) {
        let a = self.a;
        let m = &a.media;
        let v = m.broadcast();
        let r = self.take(74.);
        self.card(r, 18.);
        let b = r.inset(18., 10.);
        let key = m.stream_label();
        self.f
            .icon(rect(b.x, b.cy() - 10., 20., 20.), "Radio", MILK);
        self.f.text(
            rect(b.x + 34., b.y, b.w - 196., b.h),
            self.t(key),
            font(17).strong(),
            WHITE,
        );
        self.f.text(
            rect(b.right() - 161., b.y, 161., b.h),
            format!("{} kbps", n(&v["kbps"])),
            font(20).strong().right(),
            WHITE,
        );
        self.gap(9.);
        if matches!(s(&v["state"]), "failed" | "retry") {
            self.detail(match n(&v["reason"]) {
                1 => "live.refused",
                2 => "live.lost",
                3 => "live.timeout",
                5 => "live.encoder",
                _ => "live.failed",
            });
        }
        self.pill(
            "live.end",
            "live.end",
            "Square",
            do_it("live.end"),
            Main,
            !a.pending("recording", "broadcast") && m.state["pending"] != true,
        );
        self.stream_metric(
            "rec.source",
            m.state["scene"]
                .as_str()
                .or_else(|| m.state["source"]["label"].as_str())
                .unwrap_or("—"),
        );
        self.stream_metric(
            "live.target",
            &format!(
                "{} kbps{}",
                n(&v["target_kbps"]),
                if v["adaptive"] == true {
                    " · Auto"
                } else {
                    ""
                }
            ),
        );
        self.stream_metric(
            "live.frames",
            &format!(
                "{}  ·  {:.2} MiB",
                n(&v["frames"]),
                n(&v["total_bytes"]) as f64 / 1048576.
            ),
        );
        self.stream_metric("live.dropped", &n(&v["dropped"]).to_string());
        self.stream_metric("live.retries", &n(&v["retries"]).to_string());
        self.stream_metric("live.backlog", &format!("{} KiB", n(&v["backlog"]) / 1024));
        if n(&v["retransmits"]) + n(&v["srt_dropped"]) + n(&v["rtt_ms"]) > 0 {
            self.stream_metric("SRT · RTT", &format!("{} ms", n(&v["rtt_ms"])));
            self.stream_metric(
                "live.loss",
                &format!("{} / {}", n(&v["srt_dropped"]), n(&v["retransmits"])),
            );
        }
        self.stream_metric(
            "rec.sound",
            a.t(if v["audio"] == true {
                "live.mix"
            } else {
                "rec.off"
            }),
        );
        self.stream_metric(
            "live.security",
            a.t(if v["encrypted"] == true {
                "live.secure"
            } else {
                "live.plain"
            }),
        );
        self.detail(if m.uplink() {
            "live.noFile"
        } else {
            "live.pauseHelp"
        });
    }
    fn live_review(&mut self) {
        let a = self.a;
        let m = &a.media;
        let form = &m.stream;
        let d = &m.state;
        let address = a.field("live.address").trim();
        let protected = address.starts_with("rtmps://")
            || form.preset == 3 && !a.field("live.phrase").is_empty();
        let source = d["scene"]
            .as_str()
            .or_else(|| d["source"]["label"].as_str())
            .unwrap_or("—");
        let rate = if form.manual_rate {
            a.field("live.rate").to_string()
        } else {
            n(&d["video"]["kbps"]).to_string()
        };
        let output = if form.only && !m.active() {
            "live.only"
        } else if d["replay"]["also_record"] == false {
            "rec.buffer"
        } else {
            "MP4"
        };
        let sound = if form.muted || rows(&d["tracks"]).is_empty() {
            "rec.off"
        } else {
            "live.mix"
        };
        self.section("live.sendTo");
        self.detail(address);
        self.stream_metric("rec.source", source);
        self.stream_metric(
            "rec.quality",
            &format!("{} · {rate} kbps", m.quality(false)),
        );
        self.stream_metric("rec.sound", a.t(sound));
        if sound == "live.mix" {
            let channels = rows(&d["mixer"]["channels"]);
            let names = if channels.is_empty() {
                rows(&d["tracks"]).iter().map(s).collect::<Vec<_>>()
            } else {
                channels
                    .iter()
                    .filter(|channel| channel["assigned"].as_u64().unwrap_or(1) & 1 != 0)
                    .map(|channel| s(&channel["settings"]["name"]))
                    .collect::<Vec<_>>()
            }
            .join(" · ");
            self.detail(&names);
        }
        self.stream_metric("live.local", a.t(output));
        self.stream_metric(
            "live.security",
            a.t(if protected {
                "live.secure"
            } else {
                "live.plain"
            }),
        );
        self.gap(11.);
        if !protected {
            self.detail("live.clearWarning");
        }
        if form.use_key {
            self.detail("live.savedKey");
        }
        if form.save_key {
            self.detail("live.storeKey");
        }
        self.detail("live.consent");
        let current = form.guard == d["liveGuard"] && a.live_error().is_none();
        if !current {
            self.detail("live.changed");
        }
        self.pill(
            "live.go",
            "live.go",
            "Radio",
            do_it("live.go"),
            Main,
            current && !a.pending("recording", "broadcast"),
        );
    }
    pub(super) fn live_sheet(&mut self, k: &str) {
        let a = self.a;
        let m = &a.media;
        let form = &m.stream;
        if m.sending() {
            self.stream_status();
            return;
        }
        if k == "live.review" {
            self.live_review();
            return;
        }
        if k == "live.options" {
            self.toggle(
                "live.separate",
                "live.separate",
                form.manual_rate,
                do_it("live.separate"),
                true,
            );
            if form.manual_rate {
                self.number("live.rate", "live.rate", 256., 100000., 250.);
                self.toggle(
                    "live.adapt",
                    "live.adapt",
                    form.adaptive,
                    do_it("live.adapt"),
                    true,
                );
                self.detail("live.adaptHelp");
            } else {
                self.detail("live.shared");
            }
            self.toggle(
                "live.reconnect",
                "live.reconnect",
                !form.no_retry,
                do_it("live.reconnect"),
                true,
            );
            self.toggle(
                "live.sound",
                "live.mix",
                !form.muted,
                do_it("live.sound"),
                true,
            );
            if !m.active() {
                self.toggle(
                    "live.only",
                    "live.only",
                    form.only,
                    do_it("live.only"),
                    true,
                );
                if form.only {
                    self.detail("live.noFile");
                }
            }
            if form.preset == 3 {
                self.number("live.delay", "live.delay", 20., 8000., 10.);
            }
            self.gap(10.);
            self.pill("live.done", "live.done", "Check", Command::Back, Main, true);
            return;
        }
        let srt = form.preset == 3;
        self.choices(
            "live.service",
            ["Twitch", "YouTube", "RTMP(S)", "SRT"]
                .into_iter()
                .enumerate()
                .map(|(i, name)| (name, choose("live.preset", i), form.preset as usize == i))
                .collect(),
        );
        if form.preset > 1 {
            self.field("live.address", "live.address");
        } else {
            self.detail(a.field("live.address"));
        }
        if form.preset < 2 && m.state["savedKeys"][form.preset as usize] == true {
            self.toggle(
                "live.savedKey",
                "live.savedKey",
                form.use_key,
                do_it("live.savedKey"),
                true,
            );
            self.row(
                "live.dropKey",
                "live.dropKey",
                "Trash2",
                "",
                do_it("live.dropKey"),
                !a.pending("recording", "forget_stream_key"),
            );
        }
        if !form.use_key {
            self.field("live.key", if srt { "live.streamId" } else { "live.key" });
            if form.preset < 2 {
                self.toggle(
                    "live.storeKey",
                    "live.storeKey",
                    form.save_key,
                    do_it("live.storeKey"),
                    true,
                );
            }
        }
        if srt {
            self.field("live.phrase", "live.phrase");
        }
        if !form.use_key && !form.save_key {
            self.detail("live.private");
        }
        let value = if form.manual_rate {
            format!("{} kbps", a.field("live.rate"))
        } else {
            m.quality(false)
        };
        self.row(
            "live.options",
            "live.options",
            "SlidersHorizontal",
            &value,
            Command::Show(Panel::Custom("live.options")),
            true,
        );
        self.gap(13.);
        let ready = m.can_publish();
        if !ready {
            self.detail("live.select");
        }
        self.pill(
            "live.review",
            "live.review",
            "ArrowUpRight",
            do_it("live.review"),
            Main,
            ready && !a.pending("recording", "broadcast"),
        );
    }
}
