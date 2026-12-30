use super::*;
impl View<'_> {
    pub(super) fn camera_sheet(&mut self, key: &str) {
        let a = self.a;
        let m = &a.media;
        let info = &m.camera.info;
        let ready = !a.camera_pending();
        if key == "cast.review" {
            let install = m.camera.setup;
            let (prompt, action) = match install {
                Some(true) => ("cast.installHelp", "cast.install"),
                Some(false) => ("cast.removeHelp", "cast.remove"),
                None => ("cast.privacy", "cast.on"),
            };
            if install.is_none() {
                let name = m.state["scene"]
                    .as_str()
                    .or(m.state["source"]["label"].as_str())
                    .unwrap_or_default();
                let r = self.take(38.).inset(4., 0.);
                self.f.text(r, name, fitted(name, 16, r.w).strong(), WHITE);
            }
            self.detail(prompt);
            let current = m.camera_review_current();
            if !current {
                self.detail("cast.changed");
            }
            self.pill(
                "cast.confirm",
                action,
                if install.is_some() { "Shield" } else { "Video" },
                do_it("cast.confirm"),
                if install == Some(false) { Warn } else { Main },
                ready
                    && current
                    && if install.is_none() {
                        m.can_publish() && !m.sharing()
                    } else {
                        !m.busy()
                    },
            );
            self.pill(
                "cast.back",
                "rec.back",
                "ArrowLeft",
                Command::Back,
                Glass,
                ready,
            );
            return;
        }
        self.detail("cast.help");
        if m.sharing() {
            self.section(m.camera_title());
            self.detail(if m.camera_only() {
                "cast.alone"
            } else {
                "cast.linked"
            });
            self.pill(
                "cast.off",
                "cast.off",
                "Square",
                do_it("cast.off"),
                Main,
                a.camera_stoppable(),
            );
        } else if info.is_null() && !ready {
            self.detail("rec.working");
        } else if info.is_null() {
            self.pill(
                "cast.reload",
                "clip.retry",
                "RefreshCw",
                do_it("cast.reload"),
                Glass,
                ready,
            );
        } else {
            if info["supported"] != true {
                self.detail("cast.unsupported");
            } else if info["installed"] == true {
                self.detail(if m.active() {
                    "cast.linked"
                } else {
                    "cast.alone"
                });
                self.pill(
                    "cast.on",
                    "cast.on",
                    "Video",
                    do_it("cast.on"),
                    Main,
                    ready && m.can_publish(),
                );
                if !m.can_publish() {
                    self.detail("cast.select");
                }
            } else if info["bundled"] == true {
                self.detail("cast.installHelp");
                self.pill(
                    "cast.install",
                    "cast.install",
                    "Download",
                    do_it("cast.install"),
                    Main,
                    ready && !m.busy(),
                );
                if m.busy() {
                    self.detail("cast.idle");
                }
            } else {
                self.detail("cast.unbundled");
            }
            if info["installed"] == true {
                self.row(
                    "cast.remove",
                    "cast.remove",
                    "Trash2",
                    "",
                    do_it("cast.remove"),
                    ready && !m.busy(),
                );
            }
        }
    }
}
