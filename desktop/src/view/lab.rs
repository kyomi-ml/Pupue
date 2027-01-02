use super::*;
fn signed(ms: Option<i64>, after: bool) -> String {
    match ms {
        None => "—".into(),
        Some(0) => {
            if after {
                "pixel.justAfter".into()
            } else {
                "pixel.justBefore".into()
            }
        }
        Some(n) => format!("{n:+} ms"),
    }
}
impl View<'_> {
    pub(super) fn lab_page(&mut self) {
        let a = self.a;
        let t = &a.tools;
        let m = &a.media;
        self.title("Silune Lab");
        let r = self.take(141.);
        self.card(r, 20.);
        let z = r.inset(18., 12.);
        self.f.text(
            rect(z.x, z.y, z.w, 28.),
            a.t("rec.lab"),
            font(19).strong(),
            WHITE,
        );
        self.f.text(
            rect(z.x, z.y + 30., z.w - 203., 77.),
            a.t("rec.labHint"),
            font(14).wrap(),
            SOFT,
        );
        self.f.text(
            rect(z.x, z.y + 83., z.w - 203., 31.),
            a.t("rec.gpuHint"),
            font(13),
            MUTED,
        );
        let ready = !m.state.is_null()
            && !m.busy()
            && !a.pending("recording", "gpu_test")
            && !a.pending("recording", "lab");
        self.button(
            "lab.video",
            rect(z.right() - 192., z.y + 13., 192., 39.),
            "rec.test",
            "Video",
            rec("lab"),
            Main,
            ready,
        );
        self.button(
            "lab.gpu",
            rect(z.right() - 192., z.y + 65., 192., 39.),
            "rec.testGpu",
            "Monitor",
            rec("gpu_test"),
            Glass,
            ready,
        );
        self.status();
        self.gap(12.);
        let mut tabs = Vec::new();
        for j in 0..3 {
            tabs.push((
                a.tr.list("lab.tabs", j),
                choose("lab.page", j),
                t.lab_page == j,
            ));
        }
        if a.trigger_visible() {
            tabs.push((a.t("pixel.tab"), do_it("lab.pixel"), t.lab_page == 3));
        }
        self.choices("lab.page", tabs);
        match t.lab_page {
            1 => {
                self.detail("lab.displayHelp");
                self.pill(
                    "lab.monitor",
                    "rec.monitor",
                    "Monitor",
                    do_it("lab.screen"),
                    Main,
                    true,
                );
            }
            2 => {
                self.section("lab.localTests");
                if rows(&t.history).is_empty() {
                    self.detail("lab.firstReport");
                }
                for (i, sample) in rows(&t.history).iter().enumerate() {
                    self.row(
                        &format!("report.{i}"),
                        &crate::app::clips::day(sample["created"].as_i64().unwrap_or_default()),
                        "Activity",
                        &format!(
                            "{}  ·  {} Hz",
                            time(n(&sample["duration"]), false),
                            strval(&sample["hz"])
                        ),
                        choose("lab.select", sample.clone()),
                        true,
                    );
                }
            }
            3 if a.trigger_visible() => self.pixel(),
            _ => self.mouse_lab(),
        }
    }
    fn mouse_lab(&mut self) {
        let a = self.a;
        let t = &a.tools;
        let r = self.take(48.);
        self.f.text(
            rect(r.x + 5., r.y, r.w * 0.32, r.h),
            a.t("lab.mouseTitle"),
            font(19).strong(),
            WHITE,
        );
        if t.lab.is_none() {
            for (i, secs) in [10, 15, 30, 60].into_iter().enumerate() {
                self.button(
                    &format!("duration.{i}"),
                    rect(r.right() - 405. + i as f32 * 61., r.y + 7., 58., 33.),
                    &format!("{secs} {}", a.t("lab.second")),
                    "",
                    choose("lab.duration", secs * 1000),
                    if t.duration == secs * 1000 {
                        Selected
                    } else {
                        Quiet
                    },
                    true,
                );
            }
        } else if let Some(run) = &t.lab {
            self.f.text(
                r,
                time(run.limit - run.elapsed(a.now), false),
                font(20).strong().mid(),
                WHITE,
            );
        }
        let active = t.lab.is_some();
        self.button(
            "mouse.run",
            rect(r.right() - 151., r.y + 4., 151., 38.),
            if active { "lab.stop" } else { "lab.start" },
            if active { "Square" } else { "Play" },
            do_it(if active { "lab.stop" } else { "lab.start" }),
            Main,
            true,
        );
        self.gap(5.);
        let area = self.take(127.);
        self.card(area, 17.);
        if let Some(run) = &t.lab {
            let inner = area.inset(9., 9.);
            self.trace(inner, &run.trace);
            self.f.text(
                rect(inner.x, inner.y, inner.w, 26.),
                format!(
                    "{}  ·  {}       {}  ·  {:.1}       {}  ·  {}",
                    a.t("lab.moves"),
                    run.moves,
                    a.t("lab.frequency"),
                    run.hz().unwrap_or_default(),
                    a.t("lab.presses"),
                    run.counts().iter().sum::<u32>()
                ),
                font(14).strong().mid(),
                WHITE,
            );
        } else {
            self.f.icon(
                rect(area.cx() - 13., area.cy() - 37., 26., 26.),
                "Mouse",
                MILK,
            );
            self.f.text(
                area.shift(0., 11.),
                a.t("lab.moveHere"),
                font(15).mid(),
                MILK,
            );
        }
        self.register(
            "lab.pad",
            area,
            a.t("lab.region"),
            Kind::Note,
            do_it("noop"),
            true,
        );
        self.gap(6.);
        if !active && t.report.is_object() {
            self.row(
                "report.open",
                "lab.fullReport",
                "ChartNoAxesCombined",
                &format!("{} Hz", strval(&t.report["hz"])),
                Command::Show(Panel::Custom("report")),
                true,
            );
            self.pill(
                "report.save",
                "lab.saveLatest",
                "Save",
                do_it("lab.save"),
                Glass,
                t.history.is_array() && !a.pending("labSave", ""),
            );
        }
        self.detail("lab.rateHelp");
        self.detail("lab.localHint");
        self.choices(
            "lab.slot",
            (1..=8)
                .map(|i| {
                    (
                        ["1", "2", "3", "4", "5", "6", "7", "8"][i - 1],
                        choose("lab.slot", i),
                        t.lab_slot == i as u64,
                    )
                })
                .collect(),
        );
    }
    fn trace(&mut self, area: Rect, trace: &[[u32; 3]]) {
        let point = |s: [u32; 3]| {
            (
                area.x + area.w * s[1] as f32 / 1000.,
                area.y + area.h * s[2] as f32 / 1000.,
            )
        };
        for pair in trace.windows(2) {
            if pair[1][0].saturating_sub(pair[0][0]) < 500 {
                self.f
                    .line(point(pair[0]), point(pair[1]), MILK.alpha(0.7), 1.5);
            }
        }
    }
    fn pixel(&mut self) {
        let a = self.a;
        let t = &a.tools;
        let p = &t.state["pixel"];
        let id = n(&p["active"]);
        let blocked = if !a.live || p.is_null() {
            "offline"
        } else if t.dirty() {
            "dirty"
        } else {
            s(&p["blocked"])
        };
        if a.panel() != Some(Panel::Pixel) {
            self.section("pixel.title");
        }
        let active = id > 0;
        if a.initial["controllerUnavailable"] == true {
            self.detail("clip.inspectProfile");
            return;
        }
        if !a.live {
            self.detail("pixel.intro");
            self.toggle(
                "pixel.optIn",
                "clip.optIn",
                a.prefs["startTrigger"] == true,
                Command::TogglePref("startTrigger"),
                !a.pending("preferences", ""),
            );
            self.detail("board.optIn");
            self.probe_row("pixel.probe");
            self.gap(12.);
        } else if active {
            self.detail("pixel.ready");
            self.detail("pixel.escape");
        } else if blocked.is_empty() {
            self.detail("pixel.intro");
            self.detail("pixel.still");
        } else {
            self.detail(&format!("pixel.{blocked}"));
        }
        let conditions = &p["conditions"];
        if conditions.is_object() {
            self.detail(&format!(
                "{} {}    ·    {} × {} px    ·    {}    ·    Δ < {}",
                a.t("rec.monitor"),
                n(&conditions["monitor"]),
                n(&conditions["width"]),
                n(&conditions["height"]),
                s(&conditions["rgb"]),
                n(&conditions["tolerance"])
            ));
        }
        let action = if active {
            json!({"action":"pixelCancel","run":id})
        } else {
            json!({"action":"pixelStart","confirmed":true,"connection":t.state["connection"],"lang":a.tr.code})
        };
        self.pill(
            "pixel.run",
            if active {
                "pixel.cancel"
            } else if p["last"].is_object() {
                "pixel.again"
            } else {
                "pixel.launch"
            },
            "Crosshair",
            Command::Main(action),
            Main,
            (blocked.is_empty() || active)
                && !a.pending("pixelStart", "")
                && !a.pending("pixelCancel", ""),
        );
        let result = &p["last"];
        if !active && result.is_object() {
            self.section(&format!("pixel.{}", s(&result["outcome"])));
            if !matches!(
                s(&result["outcome"]),
                "pass" | "falseClicks" | "missed" | "unverified"
            ) {
                return;
            }
            let ms = |v: &Value| {
                if v.is_number() {
                    format!("{} {}", strval(v), a.t("pixel.ms"))
                } else {
                    "—".into()
                }
            };
            self.detail(&format!(
                "{}  ·  {}  /  {}      {}  ·  {}",
                a.t("pixel.first"),
                ms(&result["firstMs"][0]),
                ms(&result["firstMs"][1]),
                a.t("pixel.mean"),
                ms(&result["interval"]["meanMs"])
            ));
            self.detail(&format!(
                "{}  ·  {}",
                a.t("pixel.falseClicks"),
                n(&result["falseClicks"])
            ));
            for (i, stage) in [
                "background",
                "outside",
                "center",
                "cleared",
                "repeat",
                "after",
            ]
            .into_iter()
            .enumerate()
            {
                self.detail(&format!(
                    "{}   ·   {}  {}    ·    {}  {}",
                    a.t(&format!("pixel.{stage}")),
                    a.t("pixel.frames"),
                    n(&result["frames"][i]),
                    a.t("pixel.clicks"),
                    n(&result["clicks"][i])
                ));
            }
            self.section("pixel.lastClick");
            for (i, timing) in rows(&result["removals"]).iter().take(2).enumerate() {
                let label = signed(
                    timing["lastClickMs"].as_i64(),
                    n(&result["clicks"][3 + i * 2]) > 0,
                );
                self.detail(&format!("{:02}    {}", i + 1, a.t(&label)));
                for (key, label) in [
                    ("clearSentMs", "pixel.clearSent"),
                    ("firstBlankMs", "pixel.firstBlank"),
                    ("staleFrames", "pixel.pendingFrames"),
                    ("queueMs", "pixel.queueWait"),
                ] {
                    self.detail(&format!("{}  ·  {}", a.t(label), strval(&timing[key])));
                }
            }
            self.detail("pixel.edgeHelp");
            self.detail("pixel.note");
        }
    }
    pub(super) fn lab_sheet(&mut self, p: Panel) {
        let a = self.a;
        let t = &a.tools;
        match p {
            Panel::Display => {
                for (i, screen) in rows(&t.monitors).iter().enumerate() {
                    self.row(
                        &format!("lab.display.{i}"),
                        s(&screen["name"]),
                        if i == t.display_index {
                            "Check"
                        } else {
                            "Monitor"
                        },
                        &format!("{} × {}", screen["width"], screen["height"]),
                        choose("lab.monitor", i),
                        true,
                    );
                }
                self.gap(10.);
                self.pill(
                    "lab.display",
                    if t.map_zone {
                        "Выбрать центр зоны на мониторе"
                    } else {
                        "На весь экран"
                    },
                    "Maximize",
                    do_it("lab.open"),
                    Main,
                    !a.pending("labDisplay", "") && !rows(&t.monitors).is_empty(),
                );
                if !t.map_zone {
                    for i in 0..12 {
                        self.row(
                            &format!("pattern.{i}"),
                            a.tr.list("lab.patterns", i),
                            if i == t.pattern { "Check" } else { "Image" },
                            "",
                            choose("lab.pattern", i),
                            true,
                        );
                    }
                }
            }
            Panel::Custom("removeReport") => {
                self.pair(
                    ("cancel", "Отмена", Command::Back),
                    ("confirm", "lab.remove", do_it("lab.erase")),
                    true,
                );
            }
            Panel::Custom("reportCompare") => {
                self.row(
                    "report.reset",
                    "clip.reset",
                    "RotateCcw",
                    "",
                    do_it("lab.compare"),
                    true,
                );
                for (i, sample) in rows(&t.history)
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r["created"] != t.report["created"])
                {
                    self.row(
                        &format!("compare.{i}"),
                        &crate::app::clips::day(sample["created"].as_i64().unwrap_or_default()),
                        if t.compare["created"] == sample["created"] {
                            "Check"
                        } else {
                            "Activity"
                        },
                        &format!(
                            "{} · {} Hz",
                            time(n(&sample["duration"]), false),
                            strval(&sample["hz"])
                        ),
                        choose("lab.compare", sample.clone()),
                        true,
                    );
                }
            }
            Panel::Custom("reportExport") => {
                let ready = !a.pending("labExport", "");
                self.toggle(
                    "export.private",
                    "lab.privateMode",
                    !t.include_setup,
                    do_it("lab.setup"),
                    ready,
                );
                self.detail(if t.include_setup {
                    "lab.includeSetup"
                } else {
                    "lab.privacy"
                });
                self.field("lab.directory", "clip.folderName");
                self.gap(12.);
                let r = self.take(42.);
                let width = (r.w - 24.) / 4.;
                for (i, ext) in ["json", "csv", "png", "pdf"].iter().enumerate() {
                    self.button(
                        &format!("export.{ext}"),
                        rect(r.x + (width + 8.) * i as f32, r.y, width, 38.),
                        &ext.to_ascii_uppercase(),
                        "Download",
                        choose("lab.export", *ext),
                        Glass,
                        ready,
                    );
                }
                if !t.exported.is_empty() {
                    self.section("lab.saved");
                    self.detail(&t.exported);
                    self.pill(
                        "export.copy",
                        "lab.copyPath",
                        "Clipboard",
                        choose("copy", t.exported.as_str()),
                        Glass,
                        true,
                    );
                }
            }
            Panel::Custom("report") => {
                let v = &t.report;
                self.pair(
                    (
                        "report.compare",
                        "lab.compare",
                        Command::Show(Panel::Custom("reportCompare")),
                    ),
                    (
                        "report.export",
                        "lab.export",
                        Command::Show(Panel::Custom("reportExport")),
                    ),
                    true,
                );
                if t.compare.is_object() {
                    self.detail(&format!(
                        "{}   ·   {} Hz   /   {} Hz   ·   P95  {}   /   {} ms",
                        a.t("lab.different"),
                        strval(&v["hz"]),
                        strval(&t.compare["hz"]),
                        strval(&v["intervals"][1]),
                        strval(&t.compare["intervals"][1])
                    ));
                    self.detail("lab.qualityHint");
                }
                self.gap(10.);
                let trace = rows(&v["trace"])
                    .iter()
                    .map(|pos| [n(&pos[0]) as u32, n(&pos[1]) as u32, n(&pos[2]) as u32])
                    .collect::<Vec<_>>();
                let map = self.take(130.);
                self.f.fill(map, 16., Ink(0xa0000000));
                self.trace(map.inset(10., 10.), &trace);
                self.section("lab.intervals");
                self.detail(&format!(
                    "{}    {} Hz    ·    {}  {}    ·    {}  {}",
                    a.t("lab.frequency"),
                    strval(&v["hz"]),
                    a.t("lab.moves"),
                    v["moves"],
                    a.t("lab.gaps"),
                    v["gaps"]
                ));
                self.detail(&format!(
                    "P50   {}      P95   {}      P99   {}      P99.9   {}",
                    v["intervals"][0], v["intervals"][1], v["intervals"][2], v["intervals"][3]
                ));
                self.detail("lab.percentileHelp");
                self.section("lab.presses");
                for (i, b) in rows(&v["buttons"]).iter().enumerate() {
                    self.detail(&format!(
                        "{}    ·    {}   /   ≤250 ms  {}   /   {} ms   /   max {} ms",
                        a.tr.list("lab.buttons", i),
                        b[0],
                        b[1],
                        b[2],
                        b[3]
                    ));
                }
                self.detail(&format!("{}   ·   {}", a.t("lab.wheel"), v["wheel"]));
                self.detail("lab.clickHelp");
                if rows(&v["conditions"]["repeats"])
                    .iter()
                    .any(|count| n(count) > 0)
                {
                    self.detail(&format!(
                        "{}  ·  {}",
                        a.t("lab.repeats"),
                        v["conditions"]["repeats"]
                    ));
                    self.detail("lab.repeatHint");
                }
                let saved = rows(&t.history)
                    .iter()
                    .any(|d| d["created"] == v["created"]);
                if saved {
                    self.pill(
                        "report.delete",
                        "lab.remove",
                        "Trash2",
                        do_it("lab.delete"),
                        Warn,
                        true,
                    );
                } else {
                    self.pill(
                        "report.save",
                        "lab.saveLatest",
                        "Save",
                        do_it("lab.save"),
                        Main,
                        true,
                    );
                }
            }
            Panel::Pixel => self.pixel(),
            _ => {}
        }
    }
    pub(super) fn screen(&mut self) {
        self.f.optics.solid = true;
        let (w, h) = (self.f.w, self.f.h);
        let t = &self.a.tools;
        let area = rect(0., 0., w, h);
        if t.map_zone {
            let (x, y) = self.a.input.pointer.unwrap_or((w / 2., h / 2.));
            self.f.line((x, 0.), (x, h), SOFT, 1.);
            self.f.line((0., y), (w, y), SOFT, 1.);
            self.f.text(
                rect(20., 18., w - 40., 34.),
                self.t("Выбрать центр зоны на мониторе"),
                font(17).mid(),
                WHITE,
            );
            return;
        }
        match t.pattern {
            0 => {
                for i in 0..=255 {
                    self.f.fill(
                        rect(i as f32 * w / 256., 0., w / 256. + 1., h),
                        0.,
                        Ink(0xff000000 | (i * 0x010101)),
                    );
                }
            }
            1 => self.f.fill(
                rect(
                    (self.a.now as f32 / 1000. * 575.) % w,
                    h * 0.4,
                    w * 0.05,
                    h * 0.2,
                ),
                0.,
                WHITE,
            ),
            10 => {
                for i in 0..8 {
                    let gray = if (self.a.now / 500 + i) % 2 == 0 {
                        0x383838
                    } else {
                        0xd1d1d1
                    };
                    self.f.fill(
                        rect(i as f32 * w / 8., 0., w / 8., h),
                        0.,
                        Ink(0xff000000 | gray),
                    );
                }
            }
            11 => {
                let i = self.a.now / 16 % 64;
                self.f.fill(
                    rect(
                        (i % 8) as f32 * w / 8.,
                        (i / 8) as f32 * h / 8.,
                        w / 8.,
                        h / 8.,
                    ),
                    0.,
                    Ink(0xffffffff),
                );
            }
            other => self.f.fill(
                area,
                0.,
                Ink(0xff000000
                    | [
                        0, 0, 0xffffff, 0, 0xff0000, 0xff00, 0xff, 0x808080, 0x1a1a1a, 0xe6e6e6,
                    ][other.min(9)]),
            ),
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn no_ambiguous_millisecond_at_removal() {
        assert_eq!(super::signed(Some(0), true), "pixel.justAfter");
        assert_eq!(super::signed(Some(0), false), "pixel.justBefore");
        assert_eq!(super::signed(Some(-21), true), "-21 ms");
        assert_eq!(super::signed(None, false), "—");
    }
}
