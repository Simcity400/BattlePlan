use crate::layout::{Ctl, LIBRARY, Laid, PAGES, Zone};
use crate::paint::State;
use crate::timeline;
use accesskit::{Action, AriaCurrent, Node, NodeId, Role, Tree, TreeId, TreeUpdate};

const ROOT: NodeId = NodeId(1);
const SIDEBAR: NodeId = NodeId(2);
const TOOLBAR: NodeId = NodeId(3);
const TITLE: NodeId = NodeId(4);
const MAP: NodeId = NodeId(5);

fn id_of(ctl: Ctl) -> NodeId {
    NodeId(scene_marks::Key::of(("access", format!("{ctl:?}"))).0 | 1 << 40)
}

fn bounds(r: scene_marks::Rect, s: f32) -> accesskit::Rect {
    accesskit::Rect { x0: f64::from(r.x0 * s), y0: f64::from(r.y0 * s), x1: f64::from(r.x1 * s), y1: f64::from(r.y1 * s) }
}

fn control(ctl: Ctl, state: &State, speed: &str) -> Node {
    let (role, label): (Role, String) = match ctl {
        Ctl::Campaign => (Role::Button, "Switch campaign".into()),
        Ctl::Map => (Role::Link, "Campaign map".into()),
        Ctl::Analytics => (Role::Button, "Analytics".into()),
        Ctl::Page(i) => (Role::Link, PAGES[i].1.into()),
        Ctl::AddFolder => (Role::Button, "Add a recordings folder".into()),
        Ctl::Lib(i) => (Role::Link, LIBRARY[i].1.into()),
        Ctl::Archive => (Role::Button, "Archive".into()),
        Ctl::Settings => (Role::Link, "Settings".into()),
        Ctl::SidebarToggle => (Role::Button, "Hide sidebar".into()),
        Ctl::Country => (Role::ComboBox, "Choose the country to follow".into()),
        Ctl::Play => (Role::Button, "Play".into()),
        Ctl::Speed => (Role::ComboBox, "Playback speed".into()),
        Ctl::ZoomOut => (Role::Button, "Zoom out".into()),
        Ctl::Zoom => (Role::Slider, "Zoom".into()),
        Ctl::ZoomIn => (Role::Button, "Zoom in".into()),
        Ctl::Timeline => (Role::Slider, "Timeline".into()),
        Ctl::Minimise => (Role::Button, "Minimise".into()),
        Ctl::Maximise => (Role::Button, "Maximise".into()),
        Ctl::Close => (Role::Button, "Close".into()),
    };
    let mut n = Node::new(role);
    n.set_label(label);
    n.add_action(Action::Focus);
    match ctl {
        Ctl::Zoom => {
            n.set_numeric_value(timeline::zoom_position(state.view.span()));
            n.set_min_numeric_value(0.0);
            n.set_max_numeric_value(1.0);
            n.set_value(timeline::span_label(state.view.span()));
            n.add_action(Action::Increment);
            n.add_action(Action::Decrement);
        }
        Ctl::Timeline => {
            let d = timeline::date_at(state.view.playhead);
            n.set_numeric_value(state.view.playhead);
            n.set_min_numeric_value(0.0);
            n.set_max_numeric_value(timeline::total());
            n.set_value(format!("{} {} {}", d.day, timeline::MONTHS[d.month0], d.year));
            n.add_action(Action::Increment);
            n.add_action(Action::Decrement);
            n.add_action(Action::SetValue);
        }
        Ctl::Country => {
            n.set_value("Germany");
            n.set_expanded(false);
            n.add_action(Action::Click);
        }
        Ctl::Speed => {
            n.set_value(speed.to_owned());
            n.set_expanded(false);
            n.add_action(Action::Click);
        }
        Ctl::Campaign => {
            n.set_value("Germany 1936, 7 mods");
            n.add_action(Action::Click);
        }
        Ctl::Map => {
            n.set_aria_current(AriaCurrent::Page);
            n.add_action(Action::Click);
        }
        Ctl::Analytics => {
            n.set_expanded(true);
            n.add_action(Action::Click);
        }
        Ctl::Archive => {
            n.set_expanded(false);
            n.set_description("3 recordings");
            n.add_action(Action::Click);
        }
        Ctl::Page(i) => {
            n.set_description(format!("{} widgets", PAGES[i].2));
            n.add_action(Action::Click);
        }
        Ctl::Lib(i) => {
            n.set_selected(i == 0);
            n.add_action(Action::Click);
        }
        _ => n.add_action(Action::Click),
    }
    n
}

pub fn tree(laid: &Laid, state: &State, s: f32, speed: &str, focus: Option<Ctl>) -> TreeUpdate {
    let mut nodes: Vec<(NodeId, Node)> = Vec::new();
    let mut groups: [(NodeId, Role, &str, Zone, Vec<NodeId>); 3] = [
        (SIDEBAR, Role::Navigation, "Sidebar", Zone::Side, Vec::new()),
        (TOOLBAR, Role::Toolbar, "Playback", Zone::Bar, Vec::new()),
        (TITLE, Role::TitleBar, "Window", Zone::Caption, Vec::new()),
    ];
    for (i, ctl, _, rect) in laid.controls() {
        let id = id_of(ctl);
        let mut n = control(ctl, state, speed);
        n.set_bounds(bounds(rect, s));
        nodes.push((id, n));
        if let Some(g) = groups.iter_mut().find(|g| g.3 == laid.items[i].zone) {
            g.4.push(id);
        }
    }
    let mut children = Vec::new();
    for (id, role, label, zone, kids) in groups {
        let mut n = Node::new(role);
        n.set_label(label);
        let r = if zone == Zone::Bar { Some(laid.bar()) } else { laid.items.iter().filter(|p| p.zone == zone && p.parent == Some(0)).map(|p| p.rect).reduce(|a, b| a.union(&b)) };
        if let Some(r) = r {
            n.set_bounds(bounds(r, s));
        }
        n.set_children(kids);
        nodes.push((id, n));
        children.push(id);
    }
    let mut map = Node::new(Role::Pane);
    map.set_label("Campaign map");
    map.set_bounds(bounds(laid.pane(), s));
    nodes.push((MAP, map));
    children.insert(1, MAP);
    let mut root = Node::new(Role::Window);
    root.set_label("BattlePlan");
    root.set_bounds(bounds(scene_marks::Rect::new(0.0, 0.0, laid.size.0, laid.size.1), s));
    root.set_children(children);
    nodes.push((ROOT, root));
    TreeUpdate { nodes, tree: Some(Tree::new(ROOT)), tree_id: TreeId::ROOT, focus: focus.map_or(ROOT, id_of) }
}

pub fn report(update: TreeUpdate) -> String {
    let count = update.nodes.len();
    let tree = accesskit_consumer::Tree::new(update, true);
    let state = tree.state();
    let mut out = format!("nodes\t{count}\nfocus\t{:?}\n", state.focus().map(|n| (n.role(), n.label())));
    let mut pending = vec![(state.root(), 0)];
    while let Some((n, depth)) = pending.pop() {
        let b = n.bounding_box().map_or(String::from("-"), |r| format!("{:.0},{:.0} {:.0}x{:.0}", r.x0, r.y0, r.width(), r.height()));
        out.push_str(&format!("{}{:?}\t{}\t{}\t{}\n", "  ".repeat(depth), n.role(), n.label().unwrap_or_default(), n.value().unwrap_or_default(), b));
        let children = n.children().collect::<Vec<_>>();
        pending.extend(children.into_iter().rev().map(|child| (child, depth + 1)));
    }
    out
}
