use app_shell::access::{self, Frame, MapTree, Node, Spoken};
use app_shell::chrome::Act;
use app_state::layout::PlacementId;
use egui::accesskit::{Action, ActionRequest, NodeId, Role, Tree, TreeId, TreeUpdate};
use scene_marks::{Key, Rect, Role as Mark};

fn pass(ctx: &egui::Context, events: Vec<egui::Event>, draw: impl FnMut(&mut egui::Ui, &mut Vec<Act>)) -> (TreeUpdate, Vec<Act>) {
    let mut draw = draw;
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0))), events, ..Default::default() };
    let mut acts = Vec::new();
    let mut output = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| draw(ui, &mut acts));
    });
    output.textures_delta.clear();
    (output.platform_output.accesskit_update.expect("accessibility is on"), acts)
}

fn joined(published: &mut access::Published, frames: &[Frame], events: Vec<egui::Event>) -> (TreeUpdate, Vec<Act>) {
    let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0));
    let mut acts = Vec::new();
    published.acts(frames, area, 1.0, &events, &mut acts);
    let patch = published.publish(frames, area, 1.0);
    (TreeUpdate { nodes: patch.nodes, tree: None, tree_id: TreeId::ROOT, focus: NodeId(0) }, acts)
}

fn context() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx
}

fn find<'a>(update: &'a TreeUpdate, label: &str) -> Option<(NodeId, &'a egui::accesskit::Node)> {
    update.nodes.iter().find(|(_, node)| node.label() == Some(label)).map(|(id, node)| (*id, node))
}

fn request(target_node: NodeId, action: Action) -> egui::Event {
    egui::Event::AccessKitActionRequest(ActionRequest { action, target_tree: TreeId::ROOT, target_node, data: None })
}

fn row(key: Key, name: &str, y0: f32) -> Node {
    Node { key, parent: None, role: Role::Row, actionable: access::actionable(Mark::Row), name: name.to_owned(), value: None, bounds: Rect::new(0.0, y0, 300.0, y0 + 30.0) }
}

fn widget(placement: u32, stamp: u64, nodes: Vec<Node>) -> Frame {
    static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let revision = REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Frame { placement, stamp, revision, title: "Forces".to_owned(), rect: egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(400.0, 100.0)), spoken: vec![Spoken::default(); nodes.len()], nodes }
}

#[test]
fn a_row_that_moves_keeps_its_node_id_so_an_activation_reaches_it_and_not_the_row_now_in_its_place() {
    app_shell::install();
    let mut published = access::Published::default();
    let (alpha, beta) = (Key::of(("row", "alpha")), Key::of(("row", "beta")));
    let (first, _) = joined(&mut published, &[widget(7, 1, vec![row(alpha, "Alpha", 10.0), row(beta, "Beta", 50.0)])], Vec::new());
    let (alpha_id, beta_id) = (find(&first, "Alpha").expect("Alpha").0, find(&first, "Beta").expect("Beta").0);
    assert_ne!(alpha_id, beta_id);
    let (moved, acts) = joined(&mut published, &[widget(7, 1, vec![row(beta, "Beta", 10.0), row(alpha, "Alpha", 50.0)])], vec![request(alpha_id, Action::Click)]);
    assert_eq!((find(&moved, "Alpha").expect("Alpha").0, find(&moved, "Beta").expect("Beta").0), (alpha_id, beta_id), "each row keeps its id when the two swap places");
    assert_eq!(acts, [Act::ActivateWidget { placement: PlacementId(7), key: alpha, stamp: 1 }], "the id Alpha was published with activates Alpha");
}

#[test]
fn an_activation_of_a_node_published_from_a_page_that_has_changed_since_is_refused() {
    app_shell::install();
    let mut published = access::Published::default();
    let alpha = Key::of(("row", "alpha"));
    let (first, _) = joined(&mut published, &[widget(7, 1, vec![row(alpha, "Alpha", 10.0)])], Vec::new());
    let alpha_id = find(&first, "Alpha").expect("Alpha").0;
    let (_, acts) = joined(&mut published, &[widget(7, 2, vec![row(alpha, "Alpha", 10.0)])], vec![request(alpha_id, Action::Click)]);
    assert_eq!(acts, [Act::StaleActivation], "the stamp the reader saw is not the page's stamp now");
    let (_, acts) = joined(&mut published, &[widget(7, 2, vec![row(alpha, "Alpha", 10.0)])], vec![request(alpha_id, Action::Click)]);
    assert_eq!(acts, [Act::ActivateWidget { placement: PlacementId(7), key: alpha, stamp: 2 }], "once read again from the new page it activates");
}

#[test]
fn a_fully_clipped_row_has_no_node_and_its_visible_child_moves_up_to_the_widget() {
    app_shell::install();
    let mut published = access::Published::default();
    let mut child = row(Key::of("child"), "Visible child", 20.0);
    child.parent = Some(1);
    let nodes = vec![row(Key::of("visible"), "Visible row", 10.0), row(Key::of("below"), "Clipped below", 140.0), child, row(Key::of("empty"), "Clipped empty", 100.0)];
    let mut flat = nodes;
    flat[3].bounds = Rect::new(0.0, 100.0, 300.0, 100.0);
    let (update, _) = joined(&mut published, &[widget(3, 1, flat)], Vec::new());
    assert!(find(&update, "Clipped below").is_none() && find(&update, "Clipped empty").is_none(), "rows wholly outside the widget, or empty, are not published");
    let (_, group) = find(&update, "Forces").expect("the widget's group");
    let (visible, _) = find(&update, "Visible row").expect("visible row");
    let (orphan, _) = find(&update, "Visible child").expect("visible child");
    assert_eq!(group.children(), [visible, orphan], "nothing stands in for the clipped row, and its shown child hangs from the widget");
}

#[test]
fn every_actionable_role_offers_click_and_focus_and_focus_moves_to_the_widget() {
    app_shell::install();
    let mut published = access::Published::default();
    let marks = [Mark::Button, Mark::Row, Mark::ListItem, Mark::Cell, Mark::ColumnHeader, Mark::Point, Mark::Label, Mark::Table, Mark::Status];
    let nodes = marks.iter().enumerate().map(|(at, mark)| Node { key: Key::of(("mark", at as u32)), parent: None, role: access::role(*mark), actionable: access::actionable(*mark), name: format!("{mark:?}"), value: None, bounds: Rect::new(0.0, at as f32 * 10.0, 200.0, at as f32 * 10.0 + 10.0) }).collect();
    let frames = [widget(5, 1, nodes)];
    let (update, _) = joined(&mut published, &frames, Vec::new());
    for mark in marks {
        let (_, node) = find(&update, &format!("{mark:?}")).unwrap_or_else(|| panic!("{mark:?}"));
        let offered = (node.supports_action(Action::Click), node.supports_action(Action::Focus));
        assert_eq!(offered, if access::actionable(mark) { (true, true) } else { (false, false) }, "{mark:?}");
    }
    let (row_id, _) = find(&update, "Row").expect("row");
    let (_, acts) = joined(&mut published, &frames, vec![request(row_id, Action::Focus)]);
    assert_eq!(acts, [Act::FocusWidget { placement: PlacementId(5) }]);
}

#[test]
fn the_map_viewers_tree_is_grafted_under_the_map_region_and_its_actions_go_back_to_the_viewer() {
    app_shell::install();
    let ctx = context();
    let mut root = egui::accesskit::Node::new(Role::Window);
    root.set_children(vec![NodeId(2)]);
    let mut group = egui::accesskit::Node::new(Role::Group);
    group.set_children(vec![NodeId(3), NodeId(4)]);
    let mut fly = egui::accesskit::Node::new(Role::Button);
    fly.set_label("Fly");
    fly.set_bounds(egui::accesskit::Rect { x0: 100.0, y0: 100.0, x1: 200.0, y1: 150.0 });
    fly.set_labelled_by(vec![NodeId(4)]);
    fly.add_action(Action::Click);
    let mut speed = egui::accesskit::Node::new(Role::Label);
    speed.set_label("Speed");
    let tree = TreeUpdate { nodes: vec![(NodeId(1), root), (NodeId(2), group), (NodeId(3), fly), (NodeId(4), speed)], tree: Some(Tree::new(NodeId(1))), tree_id: TreeId::ROOT, focus: NodeId(1) };
    let map = MapTree { tree: &tree, scale: 0.5 };
    let (update, _) = pass(&ctx, Vec::new(), |ui, acts| access::graft(ui, Some(&map), acts));
    let (region_id, region) = find(&update, access::MAP).expect("the Map region");
    assert_eq!(region.role(), Role::Region);
    let (fly_id, fly) = find(&update, "Fly").expect("the viewer's button");
    let (speed_id, _) = find(&update, "Speed").expect("the viewer's label");
    let group_id = region.children()[0];
    assert_eq!(update.nodes.iter().find(|(id, _)| *id == group_id).map(|(_, node)| node.children().to_vec()), Some(vec![fly_id, speed_id]), "the viewer's own nesting is kept under the region");
    assert!(![NodeId(2), NodeId(3), NodeId(4)].contains(&fly_id), "grafted nodes take ids of their own");
    assert_eq!(fly.bounds(), Some(egui::accesskit::Rect { x0: 50.0, y0: 50.0, x1: 100.0, y1: 75.0 }), "bounds move from the viewer's points to the app's");
    assert_eq!(fly.labelled_by(), [speed_id], "relations point at the grafted nodes");
    assert_ne!(region_id, fly_id);
    let (_, acts) = pass(&ctx, vec![request(fly_id, Action::Click)], |ui, acts| access::graft(ui, Some(&map), acts));
    assert_eq!(acts, [Act::MapAccess(ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node: NodeId(3), data: None })], "the viewer is asked with its own id");
}
