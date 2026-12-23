use std::collections::{HashMap, HashSet};

pub use app_base::access::*;
use app_base::ui_types::Act;
use egui::accesskit::{Action, ActionRequest, NodeId, Role};

const DETAILS_PUBLISHED: &str = "detail access published";
const DETAILS_COVER: &str = "details cover";

fn labelled(ui: &egui::Ui, role: Role, label: &str, value: Option<&str>, bounds: egui::Rect, actionable: bool) {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
        node.set_role(role);
        node.set_bounds(rect(bounds));
        if !label.is_empty() {
            node.set_label(label);
        }
        if let Some(value) = value {
            node.set_value(value);
        }
        if actionable {
            node.add_action(Action::Click);
            node.add_action(Action::Focus);
        }
    });
}

fn controlled(ui: &egui::Ui, control: &Control, actionable: bool) {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
        if let Some(pressed) = control.pressed {
            node.set_toggled(if pressed { egui::accesskit::Toggled::True } else { egui::accesskit::Toggled::False });
        }
        if let Some(selected) = control.selected {
            node.set_selected(selected);
        }
        if let Some(range) = control.range {
            node.set_numeric_value(range.value);
            node.set_min_numeric_value(range.low);
            node.set_max_numeric_value(range.high);
            node.set_numeric_value_step(range.step);
            if actionable {
                node.add_action(Action::Increment);
                node.add_action(Action::Decrement);
            }
        }
    });
}

fn requested(ui: &egui::Ui, id: egui::Id, action: Action) -> bool {
    ui.input(|input| input.has_accesskit_action_request(id, action))
}

pub fn join(ui: &mut egui::Ui, editing: bool) {
    let area = ui.max_rect();
    let region = ui.new_child(egui::UiBuilder::new().id(region()).max_rect(area));
    labelled(&region, Role::Region, DASHBOARD, None, area, false);
    if !editing {
        ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new(AREA), area));
    }
}

pub(crate) fn edit_node(ui: &egui::Ui, label: &str, value: Option<&str>, stepped: bool) {
    let bounds = ui.max_rect();
    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
        node.set_role(Role::Button);
        node.set_bounds(rect(bounds));
        node.set_label(label);
        if let Some(value) = value {
            node.set_value(value);
        }
        node.add_action(Action::Click);
        node.add_action(Action::Focus);
        if stepped {
            node.add_action(Action::Increment);
            node.add_action(Action::Decrement);
        }
    });
}

pub fn stepped(ui: &egui::Ui, id: egui::Id) -> Option<i32> {
    if requested(ui, id, Action::Increment) {
        Some(1)
    } else if requested(ui, id, Action::Decrement) {
        Some(-1)
    } else {
        None
    }
}

pub fn windows(ui: &mut egui::Ui, windows: &[Window], ppp: f32, acts: &mut Vec<Act>) {
    if windows.is_empty() {
        return;
    }
    let area = ui.max_rect();
    let seen: HashMap<egui::Id, u64> = ui.ctx().data(|data| data.get_temp(egui::Id::new(DETAILS_PUBLISHED))).unwrap_or_default();
    let mut published = HashMap::with_capacity(seen.len());
    let mut region = ui.new_child(egui::UiBuilder::new().id(egui::Id::new(DETAILS)).max_rect(area));
    labelled(&region, Role::Region, DETAILS, None, area, false);
    for window in windows {
        let id = window.id;
        let rect = window.rect.intersect(area);
        let mut held = region.new_child(egui::UiBuilder::new().id(egui::Id::new((DETAILS, id.0))).max_rect(rect).accessibility_parent(region.unique_id()));
        labelled(&held, Role::Dialog, &window.title, None, rect, false);
        let cover = held.interact(rect, egui::Id::new((DETAILS_COVER, id.0)), egui::Sense::CLICK | egui::Sense::DRAG);
        ui.ctx().accesskit_node_builder(cover.id, |node| node.set_role(Role::GenericContainer));
        if requested(ui, held.unique_id(), Action::Focus) {
            acts.push(Act::FocusDetail { id });
        }
        let mut repeats: HashMap<scene_marks::Key, u32> = HashMap::new();
        for node in &window.nodes {
            let Some(child_rect) = node_rect(window.rect, rect, node.bounds, ppp) else { continue };
            let repeat = repeats.entry(node.key).or_default();
            let node_id = egui::Id::new((DETAILS, id.0, node.key, *repeat));
            *repeat += 1;
            let child = held.new_child(egui::UiBuilder::new().id(node_id).max_rect(child_rect).accessibility_parent(held.unique_id()));
            labelled(&child, node.role, &node.name, node.value.as_deref(), child_rect, node.actionable);
            if let Some(control) = window.controls.iter().find(|control| control.key == node.key) {
                controlled(&child, control, node.actionable);
                if let Some(by) = control.range.filter(|_| node.actionable).and_then(|_| chrome_controls::access::stepped(ui.ctx(), node_id)) {
                    acts.push(Act::StepDetail { id, key: node.key, by });
                }
            }
            published.insert(node_id, window.stamp);
            if node.actionable && requested(ui, node_id, Action::Click) {
                acts.push(match seen.get(&node_id) {
                    Some(stamp) if *stamp == window.stamp => Act::ActivateDetail { id, key: node.key },
                    _ => Act::StaleActivation,
                });
            }
            if requested(ui, node_id, Action::Focus) {
                acts.push(Act::FocusDetail { id });
            }
        }
    }
    ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new(DETAILS_PUBLISHED), published));
}

fn grafted(foreign: NodeId) -> egui::Id {
    egui::Id::new((MAP, foreign.0))
}

fn scaled(bounds: egui::accesskit::Rect, scale: f32) -> egui::Rect {
    let scale = f64::from(scale);
    egui::Rect::from_min_max(egui::pos2((bounds.x0 * scale) as f32, (bounds.y0 * scale) as f32), egui::pos2((bounds.x1 * scale) as f32, (bounds.y1 * scale) as f32))
}

fn remapped(foreign: &egui::accesskit::Node, scale: f32, area: egui::Rect) -> egui::accesskit::Node {
    let mut node = foreign.clone();
    node.clear_children();
    node.clear_transform();
    let ids = |list: &[NodeId]| list.iter().map(|id| grafted(*id).accesskit_id()).collect::<Vec<_>>();
    node.set_controls(ids(foreign.controls()));
    node.set_details(ids(foreign.details()));
    node.set_described_by(ids(foreign.described_by()));
    node.set_flow_to(ids(foreign.flow_to()));
    node.set_labelled_by(ids(foreign.labelled_by()));
    node.set_owns(ids(foreign.owns()));
    node.set_radio_group(ids(foreign.radio_group()));
    let one = |id: Option<NodeId>| id.map(|id| grafted(id).accesskit_id());
    let singles: [(Option<NodeId>, fn(&mut egui::accesskit::Node, NodeId), fn(&mut egui::accesskit::Node)); 7] = [
        (foreign.active_descendant(), egui::accesskit::Node::set_active_descendant, egui::accesskit::Node::clear_active_descendant),
        (foreign.error_message(), egui::accesskit::Node::set_error_message, egui::accesskit::Node::clear_error_message),
        (foreign.in_page_link_target(), egui::accesskit::Node::set_in_page_link_target, egui::accesskit::Node::clear_in_page_link_target),
        (foreign.member_of(), egui::accesskit::Node::set_member_of, egui::accesskit::Node::clear_member_of),
        (foreign.next_on_line(), egui::accesskit::Node::set_next_on_line, egui::accesskit::Node::clear_next_on_line),
        (foreign.previous_on_line(), egui::accesskit::Node::set_previous_on_line, egui::accesskit::Node::clear_previous_on_line),
        (foreign.popup_for(), egui::accesskit::Node::set_popup_for, egui::accesskit::Node::clear_popup_for),
    ];
    for (id, set, clear) in singles {
        match one(id) {
            Some(id) => set(&mut node, id),
            None => clear(&mut node),
        }
    }
    match foreign.bounds() {
        Some(bounds) => node.set_bounds(rect(scaled(bounds, scale).intersect(area))),
        None => node.clear_bounds(),
    }
    node
}

pub fn graft(ui: &mut egui::Ui, map: Option<&MapTree<'_>>, acts: &mut Vec<Act>) {
    let area = ui.max_rect();
    let mut region = ui.new_child(egui::UiBuilder::new().id(egui::Id::new((MAP, "region"))).max_rect(area));
    labelled(&region, Role::Region, MAP, None, area, false);
    let Some(MapTree { tree, scale }) = map else { return };
    let Some(root) = tree.tree.as_ref().map(|tree| tree.root) else { return };
    let held: HashMap<NodeId, &egui::accesskit::Node> = tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let mut placed: HashMap<egui::accesskit::NodeId, NodeId> = HashMap::new();
    let mut visited: HashSet<NodeId> = HashSet::from([root]);
    let mut children: Vec<(egui::Id, Vec<egui::accesskit::NodeId>)> = Vec::new();
    let mut stack: Vec<(NodeId, egui::Id)> = held.get(&root).map(|node| node.children().iter().rev().map(|child| (*child, region.unique_id())).collect()).unwrap_or_default();
    while let Some((foreign, parent)) = stack.pop() {
        let Some(node) = held.get(&foreign).filter(|_| visited.insert(foreign)) else { continue };
        let bounds = node.bounds().map(|bounds| scaled(bounds, *scale).intersect(area));
        if bounds.is_some_and(|bounds| bounds.width() <= 0.0 || bounds.height() <= 0.0) {
            continue;
        }
        let id = grafted(foreign);
        drop(region.new_child(egui::UiBuilder::new().id(id).max_rect(bounds.unwrap_or(area)).accessibility_parent(parent)));
        ui.ctx().accesskit_node_builder(id, |built| *built = remapped(node, *scale, area));
        placed.insert(id.accesskit_id(), foreign);
        if let Some((_, under)) = children.iter_mut().find(|(owner, _)| *owner == parent) {
            under.push(id.accesskit_id());
        }
        children.push((id, Vec::new()));
        stack.extend(node.children().iter().rev().map(|child| (*child, id)));
    }
    for (owner, under) in children {
        ui.ctx().accesskit_node_builder(owner, |built| built.set_children(under));
    }
    let requests: Vec<ActionRequest> = ui.input(|input| {
        input
            .events
            .iter()
            .filter_map(|event| match event {
                egui::Event::AccessKitActionRequest(request) => placed.get(&request.target_node).map(|foreign| ActionRequest { target_node: *foreign, ..request.clone() }),
                _ => None,
            })
            .collect()
    });
    acts.extend(requests.into_iter().map(Act::MapAccess));
}
