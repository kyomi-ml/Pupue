use super::*;

impl View<'_> {
    pub(super) fn remote_sheet(&mut self) {
        let a = self.a;
        let server = &a.media.state["remote"];
        let active = server.is_object();
        let waiting = a.pending("recording", "remote");
        if active {
            let r = self.take(70.);
            self.card(r, 17.);
            let b = r.inset(15., 10.);
            self.f
                .icon(rect(b.x, b.cy() - 10., 20., 20.), "Cable", WHITE);
            self.f.text(
                rect(b.x + 34., b.y, b.w - 189., b.h),
                self.t(a.remote_label()),
                font(15).strong(),
                WHITE,
            );
            self.f.text(
                rect(b.right() - 155., b.y, 155., b.h),
                format!("127.0.0.1:{}", n(&server["port"])),
                font(14).right(),
                MILK,
            );
            self.gap(12.);
            self.pill(
                "remote.stop",
                "remote.stop",
                "Square",
                do_it("remote.stop"),
                Main,
                !waiting,
            );
        } else {
            self.detail("remote.hint");
            self.number("remote.port", "remote.port", 1024., 65535., 1.);
            self.field("remote.secret", "remote.secret");
        }
        let record = if active {
            server["record"] == true
        } else {
            a.media.grants.record
        };
        let scenes = if active {
            server["scenes"] == true
        } else {
            a.media.grants.scenes
        };
        self.section("remote.grants");
        self.toggle(
            "remote.record",
            "remote.record",
            record,
            do_it("remote.record"),
            !active && !waiting,
        );
        self.toggle(
            "remote.scenes",
            "remote.scenes",
            scenes,
            do_it("remote.scenes"),
            !active && !waiting,
        );
        self.detail(if record || scenes {
            "remote.granted"
        } else {
            "remote.read"
        });
        self.detail("remote.session");
        if !active {
            self.pill(
                "remote.start",
                "remote.start",
                "Lock",
                do_it("remote.start"),
                Main,
                !waiting && a.valid_remote(),
            );
        }
    }
}
