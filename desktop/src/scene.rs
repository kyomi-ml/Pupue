//! A frame contains drawing primitives and the matching hit and accessibility tree.
//! Positions are in logical pixels relative to the single client area.
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect {
        x,
        y,
        w: w.max(0.),
        h: h.max(0.),
    }
}
impl Rect {
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
    pub fn cx(self) -> f32 {
        self.x + self.w / 2.
    }
    pub fn cy(self) -> f32 {
        self.y + self.h / 2.
    }
    pub fn inset(self, x: f32, y: f32) -> Self {
        rect(self.x + x, self.y + y, self.w - 2. * x, self.h - 2. * y)
    }
    pub fn shift(self, x: f32, y: f32) -> Self {
        rect(self.x + x, self.y + y, self.w, self.h)
    }
    pub fn center(self, w: f32, h: f32) -> Self {
        rect(self.cx() - w / 2., self.cy() - h / 2., w, h)
    }
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
    pub fn intersects(self, other: Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink(pub u32);
impl Ink {
    pub fn alpha(self, a: f32) -> Self {
        Self(
            (self.0 & 0xffffff)
                | ((((self.0 >> 24) as f32) * a.clamp(0., 1.)).round() as u32) << 24,
        )
    }
}
pub const WHITE: Ink = Ink(0xfffafafb);
pub const MILK: Ink = Ink(0xffe6e6e8);
pub const SOFT: Ink = Ink(0xffc7c7cb);
pub const MUTED: Ink = Ink(0xffafafb4);
pub const RULE: Ink = Ink(0x24ffffff);
pub const DARK: Ink = Ink(0xff101012);
pub const BLACK: Ink = Ink(0xff050506);
pub const RED: Ink = Ink(0xffff6d65);
pub const GREEN: Ink = Ink(0xff61d98b);
#[derive(Default, Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Mid,
    Right,
}
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct Font {
    pub size: u16,
    pub bold: bool,
    pub align: Align,
    pub wrap: bool,
}
pub fn font(size: u16) -> Font {
    Font {
        size,
        bold: false,
        align: Align::Left,
        wrap: false,
    }
}
impl Font {
    pub fn strong(mut self) -> Self {
        self.bold = true;
        self
    }
    pub fn mid(mut self) -> Self {
        self.align = Align::Mid;
        self
    }
    pub fn right(mut self) -> Self {
        self.align = Align::Right;
        self
    }
    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }
}
pub enum Paint {
    Box(Rect, f32, Ink),
    Edge(Rect, f32, Ink, f32),
    Line((f32, f32), (f32, f32), Ink, f32),
    Text(Rect, String, Font, Ink),
    Icon(Rect, &'static str, Ink),
    Image(Rect, Arc<str>, bool),
    Symbol(Rect),
    Clip(Rect),
    End,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Home,
    Record,
    Scenes,
    Clips,
    Lab,
    Extra,
    Settings,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Search,
    Sources,
    Crop,
    Quality,
    Folder,
    Sound,
    Mixer,
    Channel,
    AudioDevices,
    Headphones,
    Replay,
    Keys,
    Rules,
    Rule,
    Moments,
    GameSetup,
    Overlays,
    Languages,
    Scale,
    Quit,
    Import,
    Filters,
    Library,
    Budget,
    Erase,
    Detail,
    Player,
    Editor,
    EditPart,
    EditOutput,
    EditSources,
    EditCaptions,
    EditCaption,
    Profiles,
    Diagnostics,
    Draft,
    Vault,
    Display,
    Pixel,
    Confirm,
    Custom(&'static str),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Page(Tab),
    Show(Panel),
    Back,
    Window(WindowOp),
    Do(&'static str, Value),
    Write(&'static str, Value),
    Rec(Value),
    Lib(Value),
    Main(Value),
    Field(String),
    TogglePref(&'static str),
}
pub fn do_it(action: &'static str) -> Command {
    Command::Do(action, Value::Null)
}
pub fn choose(action: &'static str, parameter: impl Into<Value>) -> Command {
    Command::Do(action, parameter.into())
}
pub fn rec(op: &str) -> Command {
    Command::Rec(serde_json::json!({"op":op}))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowOp {
    Close,
    Minimize,
    Maximize,
    Quit,
    Hide,
    Drag,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Button,
    Switch(bool),
    Input(String),
    Number(String, f64, f64, f64),
    Tab(bool),
    Note,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub id: String,
    pub rect: Rect,
    pub title: String,
    pub kind: Kind,
    pub command: Command,
    pub enabled: bool,
    pub scrollable: bool,
}
impl Control {
    pub fn edit(&self) -> Option<&str> {
        match &self.kind {
            Kind::Input(s) | Kind::Number(s, ..) => Some(s),
            _ => None,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Optics {
    pub solid: bool,
    pub frozen: bool,
    pub high: bool,
    pub glass: u8,
    pub panes: Vec<(Rect, f32)>,
}
#[derive(Default)]
pub struct Frame {
    pub w: f32,
    pub h: f32,
    pub scale: f32,
    pub paint: Vec<Paint>,
    pub controls: Vec<Control>,
    pub optics: Optics,
    pub content: Rect,
    pub max_scroll: f32,
    pub lens: Option<Rect>,
    pub reflection: Option<(f32, f32)>,
    pub player: Option<Rect>,
}
impl Frame {
    pub fn hit(&self, x: f32, y: f32) -> Option<&Control> {
        self.controls
            .iter()
            .rev()
            .find(|c| c.rect.contains(x, y) && (!c.scrollable || self.content.contains(x, y)))
    }
    pub fn find(&self, key: &str) -> Option<&Control> {
        self.controls.iter().find(|c| c.id == key)
    }
    pub fn fill(&mut self, r: Rect, radius: f32, c: Ink) {
        self.paint.push(Paint::Box(r, radius, c))
    }
    pub fn edge(&mut self, r: Rect, radius: f32, c: Ink, px: f32) {
        self.paint.push(Paint::Edge(r, radius, c, px))
    }
    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), c: Ink, px: f32) {
        self.paint.push(Paint::Line(a, b, c, px))
    }
    pub fn text(&mut self, r: Rect, s: impl Into<String>, style: Font, c: Ink) {
        let s = s.into();
        if !s.is_empty() && r.w > 0. && r.h > 0. {
            self.paint.push(Paint::Text(
                r,
                s,
                style,
                if self.optics.high && (c == SOFT || c == MUTED) {
                    WHITE
                } else {
                    c
                },
            ))
        }
    }
    pub fn icon(&mut self, r: Rect, name: &'static str, c: Ink) {
        if !name.is_empty() {
            self.paint.push(Paint::Icon(r, name, c))
        }
    }
    pub fn clip(&mut self, r: Rect) {
        self.paint.push(Paint::Clip(r))
    }
    pub fn end(&mut self) {
        self.paint.push(Paint::End)
    }
    pub fn picture(&mut self, r: Rect, image: Arc<str>, cover: bool) {
        self.paint.push(Paint::Image(r, image, cover))
    }
    pub fn pane(&mut self, r: Rect, rad: f32) {
        if !self.optics.solid && self.optics.panes.len() < 8 {
            self.optics.panes.push((r, rad));
        }
        self.pane_material(r, rad);
    }
    pub(crate) fn pane_material(&mut self, r: Rect, rad: f32) {
        let a = 1. - f32::from(self.optics.glass.min(100)) * 0.006;
        self.fill(
            r,
            rad,
            if self.optics.solid {
                Ink(0xff18181a)
            } else {
                Ink(0xff19191b).alpha(a)
            },
        );
        self.edge(
            r.inset(0.5, 0.5),
            rad - 0.5,
            if self.optics.high {
                SOFT
            } else {
                Ink(0x35ffffff)
            },
            1.,
        );
    }
    pub fn pill(&mut self, r: Rect, fill: Ink, line: Ink) {
        self.fill(r, r.h / 2., fill);
        self.edge(r.inset(0.5, 0.5), r.h / 2. - 0.5, line, 1.)
    }
}
