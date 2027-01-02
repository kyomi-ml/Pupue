//! Native layout. Drawing, hit testing, tab order and UI Automation share the
//! same rectangles. All sheets are part of the one top-level client area.
use crate::{app::*, scene::*};
use serde_json::{json, Value};
mod broadcast;
mod cast;
mod clips;
mod editor;
mod home;
mod lab;
mod recording;
mod remote;
mod rules;
mod scenes;
mod settings;
mod tools;

const CARD_RADIUS: f32 = 20.;
const CARD_GAP: f32 = 12.;
const CARD_INSET: f32 = 16.;
const CARD_TITLE: u16 = 17;
const CARD_HEADER: f32 = 38.;
const ROW_HEIGHT: f32 = 44.;
const GLASS_FILL: Ink = Ink(0x1bffffff);
const GLASS_EDGE: Ink = Ink(0x3cffffff);
const LENS_FILL: Ink = Ink(0x36ffffff);
const LENS_EDGE: Ink = Ink(0x58ffffff);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Quiet,
    Glass,
    Main,
    Warn,
    Selected,
}
use Style::*;
struct View<'a> {
    a: &'a App,
    f: Frame,
    x: f32,
    w: f32,
    y: f32,
    scroll: bool,
}
fn width(text: &str, size: f32) -> f32 {
    text.chars()
        .map(|c| match c {
            ' ' | '.' | ',' | 'i' | 'j' | 'I' | 'l' | ':' | '·' | '\'' | '!' | '|' | ';' => 0.29,
            'm' | 'M' | 'W' | 'w' | 'Ы' | 'Ш' | 'Щ' | 'Ж' | 'Ю' | 'Ф' | 'ш' | 'щ' | 'ю' | 'ж' => {
                0.86
            }
            _ if c as u32 >= 0x2e80 => 1.,
            _ if c.is_uppercase() => 0.69,
            _ => 0.555,
        })
        .sum::<f32>()
        * size
}
fn fitted(text: &str, px: u16, w: f32) -> Font {
    let take = width(text, f32::from(px));
    font(if take > w {
        (f32::from(px) * w / take).floor().max(11.) as u16
    } else {
        px
    })
}
fn detail_height(text: &str, w: f32) -> f32 {
    let lines = (width(text, 13.) / (w - 24.).max(1.)).ceil().clamp(1., 5.);
    19. * lines + 12.
}
pub fn draw(a: &App, w: i32, h: i32, dpi: u32) -> Frame {
    let w = w.max(1) as f32;
    let h = h.max(1) as f32;
    let scale = (dpi.clamp(72, 480) as f32 / 96. * a.scale())
        .min(w / 832.)
        .min(h / 520.);
    let (w, h) = (w / scale, h / scale);
    let mut v = View {
        a,
        f: Frame {
            w,
            h,
            scale,
            optics: Optics {
                solid: a.opaque(),
                high: a.high_contrast(),
                glass: a.prefs["transparency"].as_u64().unwrap_or(68).min(100) as u8,
                frozen: a.prefs["pauseWave"] == true,
                ..Default::default()
            },
            ..Default::default()
        },
        x: 20.,
        y: 60.,
        w: w - 40.,
        scroll: false,
    };
    if a.tools.display {
        v.screen();
        return v.f;
    }
    v.header();
    let area = rect(20., 59., w - 40., h - 77.);
    let scrolled = a.tab != Tab::Home;
    if scrolled {
        v.begin(area);
    }
    match a.tab {
        Tab::Home => v.home(area),
        Tab::Record => v.record_page(),
        Tab::Scenes => v.scenes_page(),
        Tab::Clips => v.clips_page(),
        Tab::Settings => v.settings_page(),
        Tab::Lab => v.lab_page(),
        Tab::Extra => v.tools_page(),
    }
    if scrolled {
        v.finish();
    }
    if let Some(p) = a.panel() {
        v.sheet(p);
    }
    if let Some((note, error, _)) = &a.notice {
        let ww = (width(note, 14.) + 82.).clamp(280., w - 80.);
        let h2 = if width(note, 14.) + 72. > ww {
            62.
        } else {
            44.
        };
        let r = rect((w - ww) * 0.5, h - h2 - 22., ww, h2);
        v.f.fill(r, CARD_RADIUS, Ink(0xff202022));
        v.f.edge(r.inset(0.5, 0.5), CARD_RADIUS - 0.5, LENS_EDGE, 1.);
        v.f.icon(
            rect(r.x + 15., r.cy() - 8., 16., 16.),
            if *error {
                "TriangleAlert"
            } else {
                "CircleCheck"
            },
            if *error { RED } else { MILK },
        );
        v.f.text(
            rect(r.x + 42., r.y, ww - 82., h2),
            note,
            font(13).wrap(),
            WHITE,
        );
        v.small(
            "notice",
            rect(r.right() - 34., r.cy() - 15., 30., 30.),
            "Закрыть",
            "X",
            do_it("notice"),
            true,
        );
    }
    v.f
}
impl<'a> View<'a> {
    fn t(&self, key: &str) -> String {
        self.a.t(key).to_string()
    }
    fn hot(&self, id: &str) -> bool {
        self.a.input.hover == id || self.a.input.pressed == id
    }
    fn register(
        &mut self,
        id: &str,
        r: Rect,
        title: &str,
        kind: Kind,
        command: Command,
        enabled: bool,
    ) {
        if self.a.input.focus == id && self.a.input.keyboard && enabled {
            self.f
                .edge(r.inset(-2., -2.), (r.h / 2.).min(14.), WHITE, 1.7);
        }
        self.f.controls.push(Control {
            id: id.into(),
            rect: r,
            title: title.to_owned(),
            kind,
            command,
            enabled,
            scrollable: self.scroll,
        });
    }
    fn begin(&mut self, r: Rect) {
        self.x = r.x;
        self.w = r.w;
        self.y = r.y - self.a.scroll;
        self.f.content = r;
        self.scroll = true;
        self.f.clip(rect(r.x - 5., r.y, r.w + 10., r.h));
    }
    fn finish(&mut self) {
        self.f.end();
        self.scroll = false;
        let area = self.f.content;
        self.f.max_scroll = (self.y + self.a.scroll - area.bottom() + 5.).max(0.);
        if self.f.max_scroll > 1. {
            let len = (area.h * area.h / (area.h + self.f.max_scroll)).max(35.);
            let pos = self.a.scroll / self.f.max_scroll * (area.h - len);
            self.f.fill(
                rect(area.right() + 7., area.y + pos, 3., len),
                2.,
                Ink(0x65ffffff),
            );
        }
    }
    fn take(&mut self, h: f32) -> Rect {
        let r = rect(self.x, self.y, self.w, h);
        self.y += h;
        r
    }
    fn gap(&mut self, h: f32) {
        self.y += h;
    }
    fn section(&mut self, key: &str) {
        let r = self.take(CARD_HEADER).inset(4., 0.);
        let label = self.a.t(key);
        self.f
            .text(r, label, fitted(label, CARD_TITLE, r.w).strong(), WHITE);
    }
    fn title(&mut self, key: &str) {
        let r = self.take(48.);
        self.f.text(r, self.t(key), font(27).strong(), WHITE);
        self.gap(9.);
    }
    fn detail(&mut self, text: &str) {
        let text = self.t(text);
        let r = self.take(detail_height(&text, self.w));
        self.f.text(r.inset(6., 0.), text, font(13).wrap(), SOFT);
    }
    fn card(&mut self, r: Rect, rad: f32) {
        // The backdrop is cached before paint clips are applied. Keep moving
        // and cropped cards out of its key so scrolling cannot refract the header.
        let area = self.f.content;
        if self.scroll
            && (self.a.scroll > 0.
                || self.a.panel().is_some()
                || r.y < area.y
                || r.bottom() > area.bottom()
                || r.x < area.x
                || r.right() > area.right() + 0.5)
        {
            self.f.pane_material(r, rad);
        } else {
            self.f.pane(r, rad);
        }
    }
    fn rule(&mut self, r: Rect) {
        self.f.line(
            (r.x, r.bottom() - 0.5),
            (r.right(), r.bottom() - 0.5),
            RULE,
            1.,
        );
    }
    #[allow(clippy::too_many_arguments)]
    fn button(
        &mut self,
        id: &str,
        r: Rect,
        label: &str,
        icon: &'static str,
        cmd: Command,
        style: Style,
        enabled: bool,
    ) {
        let title = self.t(label);
        let light = style == Main || (style == Selected && self.f.optics.high);
        let down = self.a.input.pressed == id && enabled;
        let hot = self.hot(id) && enabled;
        let alpha = if enabled { 1. } else { 0.56 };
        let dark = if self.f.optics.solid {
            Ink(0xff2b2b30)
        } else {
            GLASS_FILL
        };
        let fill = match style {
            _ if light && down => SOFT,
            _ if light && hot => Ink(0xffffffff),
            _ if light => WHITE,
            Selected if down => Ink(0x54ffffff),
            Selected if hot => Ink(0x43ffffff),
            Selected => LENS_FILL,
            Warn if hot => Ink(0x55ff6057),
            Warn => Ink(0x28ff6057),
            _ if down => Ink(0x48ffffff),
            _ if hot => Ink(0x31ffffff),
            Quiet => Ink(0),
            _ => dark,
        }
        .alpha(alpha);
        let edge = if style == Quiet {
            Ink(0)
        } else if self.f.optics.high {
            MILK
        } else if hot || light || style == Selected {
            LENS_EDGE
        } else if style == Glass {
            GLASS_EDGE
        } else {
            RULE
        };
        self.f.pill(
            if down && self.a.motion() {
                r.inset(1., 1.)
            } else {
                r
            },
            fill,
            edge,
        );
        let ink = if light {
            DARK
        } else if style == Warn {
            RED
        } else if style == Quiet && !hot {
            MILK
        } else {
            WHITE
        }
        .alpha(if light { 1. } else { alpha });
        let ic = if icon.is_empty() { 0. } else { 16. };
        let icon_only = id.starts_with("ico.") || r.w <= r.h + 6.;
        if icon_only {
            self.f.icon(r.center(ic, ic), icon, ink);
        } else {
            let extra = if ic > 0. { ic + 7. } else { 0. };
            let cap = (r.w - 20. - extra).max(10.);
            let strong = matches!(style, Main | Selected) || r.h >= 37.;
            let style = fitted(&title, if r.h >= 37. { 15 } else { 14 }, cap);
            let tw = (width(&title, style.size as f32) + 5.).min(cap);
            let x = r.cx() - (tw + extra) / 2.;
            if icon == "Dot" {
                self.f.fill(rect(x + 2., r.cy() - 5.5, 11., 11.), 5.5, ink);
            } else if icon == "Square" {
                self.f.fill(rect(x + 2., r.cy() - 5.5, 11., 11.), 2.5, ink);
            } else if icon == "ChevronRight" {
                self.f
                    .icon(rect(x + tw + 5., r.cy() - 6., 12., 12.), icon, ink);
            } else if ic > 0. {
                self.f.icon(rect(x, r.cy() - ic / 2., ic, ic), icon, ink);
            }
            let style = if strong { style.strong() } else { style };
            let label_box = if icon.is_empty() {
                r.inset(6., 0.)
            } else if icon == "ChevronRight" {
                rect(x, r.y, tw, r.h)
            } else {
                rect(x + extra, r.y, tw, r.h)
            };
            self.f.text(label_box, &title, style.mid(), ink);
        }
        self.register(id, r, &title, Kind::Button, cmd, enabled);
    }
    fn small(
        &mut self,
        id: &str,
        r: Rect,
        label: &str,
        icon: &'static str,
        cmd: Command,
        enabled: bool,
    ) {
        self.button(id, r, label, icon, cmd, Quiet, enabled);
    }
    fn pill(
        &mut self,
        id: &str,
        label: &str,
        icon: &'static str,
        cmd: Command,
        style: Style,
        enabled: bool,
    ) {
        let r = self.take(39.);
        self.button(id, r, label, icon, cmd, style, enabled);
        self.gap(7.);
    }
    fn pair(&mut self, left: (&str, &str, Command), right: (&str, &str, Command), enabled: bool) {
        let r = self.take(38.);
        let w = (r.w - 10.) / 2.;
        self.button(
            left.0,
            rect(r.x, r.y, w, r.h),
            left.1,
            "",
            left.2,
            Glass,
            true,
        );
        self.button(
            right.0,
            rect(r.x + w + 10., r.y, w, r.h),
            right.1,
            "",
            right.2,
            Main,
            enabled,
        );
        self.gap(7.);
    }
    #[allow(clippy::too_many_arguments)]
    fn toggle_at(
        &mut self,
        id: &str,
        r: Rect,
        label: &str,
        icon: &'static str,
        on: bool,
        cmd: Command,
        enabled: bool,
    ) {
        let title = self.t(label);
        let alpha = if enabled { 1. } else { 0.48 };
        if self.hot(id) && enabled {
            self.f.fill(r, 11., Ink(0x18ffffff));
        }
        let mut x = r.x + 7.;
        if !icon.is_empty() {
            self.f
                .icon(rect(x, r.cy() - 8., 16., 16.), icon, SOFT.alpha(alpha));
            x += 24.;
        }
        let area = rect(x, r.y, r.right() - x - 61., r.h);
        if area.w > 0. {
            let fmt = fitted(&title, 14, area.w).strong();
            self.f.text(area, &title, fmt, WHITE.alpha(alpha));
        }
        let track = rect(r.right() - 48., r.cy() - 11.5, 42., 23.);
        self.f.pill(
            track,
            if on { WHITE } else { Ink(0xff4a4b50) }.alpha(alpha),
            RULE,
        );
        let knob = rect(
            if on {
                track.right() - 21.
            } else {
                track.x + 2.
            },
            track.y + 2.,
            19.,
            19.,
        );
        self.f
            .fill(knob, 10., if on { DARK } else { WHITE }.alpha(alpha));
        if on {
            self.f.icon(
                rect(track.x + 4., r.cy() - 6., 12., 12.),
                "Check",
                DARK.alpha(alpha),
            );
        }
        self.register(id, r, &title, Kind::Switch(on), cmd, enabled);
    }
    fn toggle(&mut self, id: &str, label: &str, on: bool, cmd: Command, enabled: bool) {
        let r = self.take(ROW_HEIGHT);
        self.toggle_at(id, r, label, "", on, cmd, enabled);
        self.rule(r.inset(5., 0.));
    }
    #[allow(clippy::too_many_arguments)]
    fn row_at(
        &mut self,
        id: &str,
        r: Rect,
        label: &str,
        icon: &'static str,
        value: &str,
        cmd: Command,
        enabled: bool,
    ) {
        let title = self.t(label);
        let alpha = if enabled { 1. } else { 0.48 };
        if self.hot(id) && enabled {
            self.f.fill(r, 11., Ink(0x18ffffff));
        }
        let mut x = r.x + 7.;
        if !icon.is_empty() {
            self.f
                .icon(rect(x, r.cy() - 8., 16., 16.), icon, SOFT.alpha(alpha));
            x += 24.;
        }
        self.f.icon(
            rect(r.right() - 17., r.cy() - 6.5, 13., 13.),
            "ChevronRight",
            SOFT.alpha(alpha),
        );
        let available = (r.right() - x - 23.).max(0.);
        let cap = if value.is_empty() {
            available
        } else {
            (width(&title, 14.) + 19.).min(available * 0.63)
        };
        self.f.text(
            rect(x, r.y, cap, r.h),
            &title,
            fitted(&title, 14, cap).strong(),
            MILK.alpha(alpha),
        );
        let space = available - cap - 6.;
        self.f.text(
            rect(x + cap + 6., r.y, space, r.h),
            value,
            fitted(value, 13, space).right(),
            SOFT.alpha(alpha),
        );
        self.register(id, r, &title, Kind::Button, cmd, enabled);
    }
    fn row(
        &mut self,
        id: &str,
        label: &str,
        icon: &'static str,
        value: &str,
        cmd: Command,
        enabled: bool,
    ) {
        let r = self.take(ROW_HEIGHT);
        self.row_at(id, r, label, icon, value, cmd, enabled);
        self.rule(r.inset(5., 0.));
    }
    fn choices(&mut self, id: &str, values: Vec<(&str, Command, bool)>) {
        let r = self.take(37.);
        let len = values.len().max(1) as f32;
        let w = (r.w - 4.) / len;
        self.f.pill(r, Ink(0x66000000), RULE);
        for (i, (title, cmd, selected)) in values.into_iter().enumerate() {
            self.button(
                &format!("{id}.{i}"),
                rect(r.x + 3. + w * i as f32, r.y + 3., w - 2., r.h - 6.),
                title,
                "",
                cmd,
                if selected { Selected } else { Quiet },
                true,
            );
        }
        self.gap(8.);
    }
    fn input_at(
        &mut self,
        id: &str,
        r: Rect,
        name: &str,
        text: &str,
        bounds: Option<[f64; 3]>,
        enabled: bool,
    ) {
        let title = self.t(name);
        let masked;
        let text = if crate::app::broadcast::private(id) {
            masked = "•".repeat(text.chars().count());
            &masked
        } else {
            text
        };
        let active = self.a.input.focus == id;
        let search = matches!(id, "query" | "clips.text" | "window");
        let radius = if search { r.h / 2. } else { 13. };
        self.f.fill(
            r,
            radius,
            if active {
                Ink(0xe5171718)
            } else {
                Ink(0x80111113)
            },
        );
        self.f.edge(
            r.inset(0.5, 0.5),
            radius - 0.5,
            if active || self.f.optics.high {
                WHITE
            } else {
                Ink(0x36ffffff)
            },
            1.,
        );
        let mut content = r.inset(12., 2.);
        if search {
            self.f
                .icon(rect(content.x, r.cy() - 8., 16., 16.), "Search", SOFT);
            content.x += 24.;
            content.w -= 24.;
        }
        let style = font(14);
        if active {
            let prefix = |n: usize| text.chars().take(n).collect::<String>();
            let caret = width(&prefix(self.a.input.cursor), 14.);
            let anchor = width(&prefix(self.a.input.anchor), 14.);
            let shift = (caret - content.w + 3.).max(0.);
            self.f.clip(content);
            if (caret - anchor).abs() > 0.1 {
                self.f.fill(
                    rect(
                        content.x + caret.min(anchor) - shift,
                        r.y + 6.,
                        (caret - anchor).abs(),
                        r.h - 12.,
                    ),
                    3.,
                    Ink(0x66ffffff),
                );
            }
            self.f.text(
                rect(
                    content.x - shift,
                    r.y,
                    content.w.max(width(text, 14.) * 1.3 + 12.),
                    r.h,
                ),
                text,
                style,
                WHITE,
            );
            self.f.fill(
                rect(content.x + caret - shift, r.y + 8., 1., r.h - 16.),
                0.,
                WHITE,
            );
            self.f.end();
        } else {
            self.f.text(
                content,
                if text.is_empty() { &title } else { text },
                style,
                if text.is_empty() { MUTED } else { WHITE },
            );
        }
        let kind = if let Some([min, max, step]) = bounds {
            Kind::Number(text.into(), min, max, step)
        } else {
            Kind::Input(text.into())
        };
        self.register(id, r, &title, kind, Command::Field(id.into()), enabled);
    }
    fn field(&mut self, id: &str, label: &str) {
        let title = self.take(26.);
        self.f
            .text(title.inset(5., 0.), self.t(label), font(13), SOFT);
        let r = self.take(38.);
        self.input_at(id, r, label, self.a.field(id), None, true);
        self.gap(7.);
    }
    fn number_at(&mut self, id: &str, r: Rect, key: &str, value: &str, bounds: [f64; 3]) {
        let ww = (r.w * 0.37).clamp(80., 160.);
        self.f.text(
            rect(r.x + 7., r.y, r.w - ww - 17., r.h),
            self.t(key),
            font(14).strong(),
            MILK,
        );
        self.input_at(
            id,
            rect(r.right() - ww, r.cy() - 17., ww, 34.),
            key,
            value,
            Some(bounds),
            true,
        );
    }
    fn number(&mut self, id: &str, key: &str, min: f64, max: f64, step: f64) {
        let r = self.take(ROW_HEIGHT);
        self.number_at(id, r, key, self.a.field(id), [min, max, step]);
    }
}
