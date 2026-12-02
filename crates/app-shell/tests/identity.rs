use app_shell::access::{self, Frame, Node};
use app_shell::chrome::Act;
use app_state::layout::PlacementId;
use egui::accesskit::{Action, ActionRequest, NodeId, Role, TreeId};
use scene_marks::{Key, Rect, Role as Mark};

fn run_access_frame(
    ctx: &egui::Context,
    frames: &[Frame],
    editing: bool,
    events: Vec<egui::Event>,
) -> (egui::accesskit::TreeUpdate, Vec<Act>) {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0));
    let raw = egui::RawInput {
        screen_rect: Some(screen),
        events,
        ..Default::default()
    };
    let mut acts = Vec::new();
    let mut output = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            access::join(ui, frames, 1.0, editing, &mut acts);
        });
    });
    output.textures_delta.clear();
    let update = output.platform_output.accesskit_update.expect("accesskit enabled");
    (update, acts)
}

fn find_node<'a>(update: &'a egui::accesskit::TreeUpdate, label: &str) -> Option<(NodeId, &'a egui::accesskit::Node)> {
    update.nodes.iter().find(|(_, node)| node.label() == Some(label)).map(|(id, node)| (*id, node))
}

#[test]
fn reordering_rows_keeps_each_rows_accesskit_id_and_click_target() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let alpha = Key::of(("row", "alpha"));
    let beta = Key::of(("row", "beta"));
    let make_row = |key: Key, name: &str, y0: f32| Node {
        key,
        parent: None,
        role: Role::Button,
        name: name.to_owned(),
        value: None,
        bounds: Rect::new(0.0, y0, 300.0, y0 + 30.0),
    };
    let frame1 = [Frame {
        placement: 7,
        title: "Forces".to_owned(),
        rect: egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(400.0, 200.0)),
        nodes: vec![make_row(alpha, "Alpha", 10.0), make_row(beta, "Beta", 50.0)],
    }];
    let (update1, _) = run_access_frame(&ctx, &frame1, false, Vec::new());
    let (alpha_id_1, _) = find_node(&update1, "Alpha").expect("Alpha in frame 1");
    let (beta_id_1, _) = find_node(&update1, "Beta").expect("Beta in frame 1");
    assert_ne!(alpha_id_1, beta_id_1);

    let frame2 = [Frame {
        placement: 7,
        title: "Forces".to_owned(),
        rect: egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(400.0, 200.0)),
        nodes: vec![make_row(beta, "Beta", 10.0), make_row(alpha, "Alpha", 50.0)],
    }];
    let click_alpha = egui::Event::AccessKitActionRequest(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: alpha_id_1,
        data: None,
    });
    let (update2, acts) = run_access_frame(&ctx, &frame2, false, vec![click_alpha]);
    let (alpha_id_2, _) = find_node(&update2, "Alpha").expect("Alpha in frame 2");
    let (beta_id_2, _) = find_node(&update2, "Beta").expect("Beta in frame 2");
    assert_eq!(alpha_id_2, alpha_id_1, "Alpha keeps its NodeId after moving from row 0 to row 1");
    assert_eq!(beta_id_2, beta_id_1, "Beta keeps its NodeId after moving from row 1 to row 0");
    assert_eq!(
        acts,
        vec![Act::ActivateWidget { placement: PlacementId(7), key: alpha }],
        "clicking Alpha's NodeId after reorder must activate Alpha, not Beta"
    );
}

#[test]
fn a_fully_clipped_row_has_no_accesskit_node() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let frame = [Frame {
        placement: 3,
        title: "Factories".to_owned(),
        rect: egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(300.0, 100.0)),
        nodes: vec![
            Node {
                key: Key::of("visible"),
                parent: None,
                role: Role::Row,
                name: "Visible row".to_owned(),
                value: None,
                bounds: Rect::new(0.0, 10.0, 300.0, 40.0),
            },
            Node {
                key: Key::of("below"),
                parent: None,
                role: Role::Row,
                name: "Clipped below".to_owned(),
                value: None,
                bounds: Rect::new(0.0, 140.0, 300.0, 170.0),
            },
            Node {
                key: Key::of("empty"),
                parent: None,
                role: Role::Row,
                name: "Clipped empty".to_owned(),
                value: None,
                bounds: Rect::new(0.0, 100.0, 300.0, 100.0),
            },
        ],
    }];
    let (update, _) = run_access_frame(&ctx, &frame, false, Vec::new());
    assert!(find_node(&update, "Visible row").is_some(), "visible row is published");
    assert!(find_node(&update, "Clipped below").is_none(), "fully clipped row outside frame must be omitted");
    assert!(find_node(&update, "Clipped empty").is_none(), "zero-height clipped row must be omitted");
}

#[test]
fn every_actionable_role_exposes_click_and_focus_while_containers_do_not() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let make = |tag: &str, mark: Mark, y0: f32| Node {
        key: Key::of(tag),
        parent: None,
        role: access::role(mark),
        name: tag.to_owned(),
        value: None,
        bounds: Rect::new(0.0, y0, 200.0, y0 + 10.0),
    };
    let frame = [Frame {
        placement: 5,
        title: "Mixed".to_owned(),
        rect: egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(300.0, 200.0)),
        nodes: vec![
            make("button", Mark::Button, 0.0),
            make("row", Mark::Row, 10.0),
            make("list-item", Mark::ListItem, 20.0),
            make("cell", Mark::Cell, 30.0),
            make("column-header", Mark::ColumnHeader, 40.0),
            make("point", Mark::Point, 50.0),
            make("label", Mark::Label, 60.0),
            make("table", Mark::Table, 70.0),
            make("status", Mark::Status, 80.0),
        ],
    }];
    let (update, _) = run_access_frame(&ctx, &frame, false, Vec::new());
    for name in ["button", "row", "list-item", "cell", "column-header", "point"] {
        let (_, node) = find_node(&update, name).unwrap_or_else(|| panic!("{name} present"));
        assert!(node.supports_action(Action::Click), "{name} should expose Click");
        assert!(node.supports_action(Action::Focus), "{name} should expose Focus");
    }
    for name in ["label", "table", "status"] {
        let (_, node) = find_node(&update, name).unwrap_or_else(|| panic!("{name} present"));
        assert!(!node.supports_action(Action::Click), "{name} should not expose Click");
        assert!(!node.supports_action(Action::Focus), "{name} should not expose Focus");
    }
}
