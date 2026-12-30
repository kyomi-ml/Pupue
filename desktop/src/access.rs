//! Windows UI Automation adapter for the native scene. The action callback
//! only queues requests; application state is touched on the owner thread.
use crate::{
    scene::{Control, Frame, Kind},
    App,
};
use accesskit::{
    Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Rect, Role,
    Toggled, TreeId, TreeInfo, TreeUpdate,
};
use accesskit_windows::{Adapter, QueuedEvents, HWND, LPARAM, LRESULT, WPARAM};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::mpsc::{sync_channel, Receiver, SyncSender},
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const ROOT: NodeId = NodeId(1);
fn id(key: &str) -> NodeId {
    let mut h = DefaultHasher::new();
    key.hash(&mut h);
    NodeId(h.finish().max(2))
}
struct Dispatch {
    window: isize,
    wake: u32,
    tx: SyncSender<ActionRequest>,
}
impl ActionHandler for Dispatch {
    fn do_action(&mut self, req: ActionRequest) {
        if self.tx.try_send(req).is_ok() {
            // SAFETY: this is a wakeup only, never passing a pointer to another
            // thread. Dropping the owner disconnects the channel.
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.window as _)),
                    self.wake,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}
fn node(c: &Control, scale: f32) -> Node {
    let mut item = Node::new(match c.kind {
        Kind::Note => Role::Label,
        Kind::Switch(_) => Role::Switch,
        Kind::Input(_) if crate::app::broadcast::private(&c.id) => Role::PasswordInput,
        Kind::Input(_) => Role::TextInput,
        Kind::Number(..) => Role::SpinButton,
        Kind::Button | Kind::Tab(_) => Role::Button,
    });
    item.set_label(&*c.title);
    item.set_author_id(&*c.id);
    let r = c.rect;
    item.set_bounds(Rect {
        x0: (r.x * scale) as f64,
        y0: (r.y * scale) as f64,
        x1: (r.right() * scale) as f64,
        y1: (r.bottom() * scale) as f64,
    });
    if !c.enabled {
        item.set_disabled();
    }
    if c.kind != Kind::Note {
        item.add_action(Action::Focus);
    }
    if c.scrollable {
        item.add_action(Action::ScrollIntoView);
    }
    if let Some(value) = c.edit() {
        if !crate::app::broadcast::private(&c.id) {
            item.set_value(value);
        }
        item.add_action(Action::SetValue);
        if let Kind::Number(_, min, max, step) = c.kind {
            item.set_min_numeric_value(min);
            item.set_max_numeric_value(max);
            item.set_numeric_value_step(step);
            if let Ok(value) = value.parse::<f64>() {
                item.set_numeric_value(value);
            }
            item.add_action(Action::Increment);
            item.add_action(Action::Decrement);
        }
    } else if c.kind != Kind::Note {
        item.add_action(Action::Click);
        if let Kind::Switch(v) = c.kind {
            item.set_toggled(if v { Toggled::True } else { Toggled::False });
        }
        // Navigation buttons remain invocable, including the current page.
        if let Kind::Tab(true) = c.kind {
            item.set_description("✓");
        }
    }
    item
}
fn tree(app: &App, frame: &Frame, first: bool) -> TreeUpdate {
    let mut root = Node::new(Role::Window);
    root.set_language(&*app.tr.code);
    root.set_label("Silune");
    let mut focus = ROOT;
    let mut nodes = Vec::with_capacity(frame.controls.len() + 1);
    if let Some((text, warn, _)) = &app.notice {
        let key = id("accessible.notice");
        let mut label = Node::new(Role::Label);
        label.set_label(text.as_str());
        label.set_live(if *warn {
            accesskit::Live::Assertive
        } else {
            accesskit::Live::Polite
        });
        root.push_child(key);
        nodes.push((key, label));
    }
    for c in &frame.controls {
        let key = id(&c.id);
        if app.focus() == c.id {
            focus = key;
        }
        root.push_child(key);
        nodes.push((key, node(c, frame.scale)));
    }
    nodes.push((ROOT, root));
    TreeUpdate {
        nodes,
        tree: first.then(|| TreeInfo::new(ROOT)),
        tree_id: TreeId::ROOT,
        focus,
    }
}
struct Initial(Option<TreeUpdate>);
impl ActivationHandler for Initial {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.0.take()
    }
}
pub struct Access {
    adapter: Adapter,
    rx: Receiver<ActionRequest>,
}
impl Access {
    pub fn new(window: HWND, wake: u32) -> Self {
        let (tx, rx) = sync_channel(128);
        Self {
            adapter: Adapter::new(
                window,
                false,
                Dispatch {
                    window: window.0 as isize,
                    wake,
                    tx,
                },
            ),
            rx,
        }
    }
    pub fn update(&mut self, app: &App, frame: &Frame) -> Option<QueuedEvents> {
        self.adapter.update_if_active(|| tree(app, frame, false))
    }
    pub fn window_focus(&mut self, on: bool) -> Option<QueuedEvents> {
        self.adapter.update_window_focus_state(on)
    }
    pub fn object(
        &mut self,
        wp: WPARAM,
        lp: LPARAM,
        app: &App,
        frame: &Frame,
    ) -> Option<impl Into<LRESULT> + use<>> {
        self.adapter
            .handle_wm_getobject(wp, lp, &mut Initial(Some(tree(app, frame, true))))
    }
    pub fn dispatch(&mut self, app: &mut App, frame: &Frame) {
        while let Ok(req) = self.rx.try_recv() {
            let Some(c) = frame
                .controls
                .iter()
                .find(|c| id(&c.id) == req.target_node && c.enabled)
            else {
                continue;
            };
            app.input.keyboard = true;
            match req.action {
                Action::Click => app.activate(c),
                Action::Focus => {
                    app.focus_control(c, false);
                    app.make_visible(frame, c);
                }
                Action::ScrollIntoView => app.make_visible(frame, c),
                Action::SetValue => match req.data {
                    Some(ActionData::Value(v)) => app.field_set(c, &v),
                    Some(ActionData::NumericValue(v)) if v.is_finite() => {
                        app.field_set(c, &v.to_string())
                    }
                    _ => {}
                },
                Action::Increment | Action::Decrement => {
                    app.step_value(c, req.action == Action::Increment)
                }
                _ => {}
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_control_keys_and_switch_semantics() {
        let mut app = App::new(false, "ru");
        let f = app.layout(888, 576, 96);
        let u = tree(&app, &f, true);
        let mut keys = std::collections::BTreeSet::new();
        for (id, _) in &u.nodes {
            assert!(keys.insert(*id));
        }
        let first = keys.contains(&id("page.Settings"));
        assert!(first);
        let mic = u.nodes.iter().find(|(k, _)| *k == id("home.mic")).unwrap();
        assert_eq!(mic.1.toggled(), Some(Toggled::False));
        assert!(mic.1.supports_action(Action::Click));
    }
}
