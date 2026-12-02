use std::collections::{HashMap, HashSet};

use app_state::layout::PlacementId;
use egui::accesskit::{Action, ActionRequest, NodeId, Role, TreeUpdate};
use scene_marks::Role as Mark;

pub const DASHBOARD: &str = "Dashboard";
pub const MAP: &str = "Map";
pub const STALE: &str = "That item belonged to a page that has changed since, so it wasn’t activated. Try again.";

const PUBLISHED: &str = "access published";

pub struct Node {
    pub key: scene_marks::Key,
    pub parent: Option<usize>,
    pub role: Role,
    pub actionable: bool,
    pub name: String,
    pub value: Option<String>,
    pub bounds: scene_marks::Rect,
}

pub struct Frame {
    pub placement: u32,
    pub stamp: u64,
    pub title: String,
    pub rect: egui::Rect,
    pub nodes: Vec<Node>,
}

pub struct MapTree<'a> {
    pub tree: &'a TreeUpdate,
    pub scale: f32,
}

pub fn role(mark: Mark) -> Role {
    match mark {
        Mark::Table => Role::Table,
        Mark::Row => Role::Row,
        Mark::Cell => Role::Cell,
        Mark::ColumnHeader => Role::ColumnHeader,
        Mark::List => Role::List,
        Mark::ListItem => Role::ListItem,
        Mark::Chart => Role::Figure,
        Mark::Series => Role::Group,
        Mark::Point => Role::GenericContainer,
        Mark::Group => Role::Group,
        Mark::Label => Role::Label,
        Mark::Image => Role::Image,
        Mark::Button => Role::Button,
        Mark::Region => Role::Region,
        Mark::Status => Role::Status,
        Mark::Alert => Role::Alert,
    }
}

pub fn actionable(mark: Mark) -> bool {
    match mark {
        Mark::Button | Mark::Row | Mark::Cell | Mark::ColumnHeader | Mark::ListItem | Mark::Point => true,
        Mark::Table | Mark::List | Mark::Chart | Mark::Series | Mark::Group | Mark::Label | Mark::Image | Mark::Region | Mark::Status | Mark::Alert => false,
    }
}

pub fn nodes(semantics: &[scene_marks::Node]) -> Vec<Node> {
    semantics
        .iter()
        .map(|node| Node {
            key: node.key,
            parent: node.parent.map(|parent| parent.0 as usize).filter(|parent| *parent < semantics.len()),
            role: role(node.role),
            actionable: actionable(node.role),
            name: node.name.clone(),
            value: node.value.as_ref().map(|value| value.spoken.clone()),
            bounds: node.bounds,
        })
        .collect()
}

pub fn reading_order(frames: &mut [Frame]) {
    frames.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y).then(a.rect.min.x.total_cmp(&b.rect.min.x)));
}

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

fn rect(bounds: egui::Rect) -> egui::accesskit::Rect {
    egui::accesskit::Rect { x0: f64::from(bounds.min.x), y0: f64::from(bounds.min.y), x1: f64::from(bounds.max.x), y1: f64::from(bounds.max.y) }
}

fn node_rect(frame: egui::Rect, clip: egui::Rect, bounds: scene_marks::Rect, ppp: f32) -> Option<egui::Rect> {
    let mapped = egui::Rect::from_min_max(
        egui::pos2(frame.min.x + bounds.x0 / ppp, frame.min.y + bounds.y0 / ppp),
        egui::pos2(frame.min.x + bounds.x1 / ppp, frame.min.y + bounds.y1 / ppp),
    )
    .intersect(clip);
    (mapped.width() > 0.0 && mapped.height() > 0.0).then_some(mapped)
}

fn requested(ui: &egui::Ui, id: egui::Id, action: Action) -> bool {
    ui.input(|input| input.has_accesskit_action_request(id, action))
}

pub fn join(ui: &mut egui::Ui, frames: &[Frame], ppp: f32, editing: bool, acts: &mut Vec<crate::chrome::Act>) {
    let area = ui.max_rect();
    let seen: HashMap<egui::Id, u64> = ui.ctx().data(|data| data.get_temp(egui::Id::new(PUBLISHED))).unwrap_or_default();
    let mut published = HashMap::with_capacity(seen.len());
    let mut region = ui.new_child(egui::UiBuilder::new().id(region()).max_rect(area));
    labelled(&region, Role::Region, DASHBOARD, None, area, false);
    if editing {
        ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new(PUBLISHED), published));
        return;
    }
    for frame in frames {
        let rect = frame.rect.intersect(area);
        let placement = PlacementId(frame.placement);
        let mut held = region.new_child(egui::UiBuilder::new().id(egui::Id::new((DASHBOARD, frame.placement))).max_rect(rect).accessibility_parent(region.unique_id()));
        labelled(&held, Role::Group, &frame.title, None, rect, false);
        let mut ids: Vec<Option<egui::Id>> = Vec::with_capacity(frame.nodes.len());
        let mut repeats: HashMap<scene_marks::Key, u32> = HashMap::new();
        for (at, node) in frame.nodes.iter().enumerate() {
            let Some(child_rect) = node_rect(frame.rect, rect, node.bounds, ppp) else {
                ids.push(None);
                continue;
            };
            let mut up = node.parent.filter(|parent| *parent < at);
            let parent = loop {
                match up {
                    Some(parent) => match ids[parent] {
                        Some(id) => break id,
                        None => up = frame.nodes[parent].parent.filter(|above| *above < parent),
                    },
                    None => break held.unique_id(),
                }
            };
            let repeat = repeats.entry(node.key).or_default();
            let id = egui::Id::new((DASHBOARD, frame.placement, node.key, *repeat));
            *repeat += 1;
            let child = held.new_child(egui::UiBuilder::new().id(id).max_rect(child_rect).accessibility_parent(parent));
            let actionable = node.actionable;
            labelled(&child, node.role, &node.name, node.value.as_deref(), child_rect, actionable);
            published.insert(id, frame.stamp);
            if actionable && requested(ui, id, Action::Click) {
                acts.push(match seen.get(&id) {
                    Some(stamp) if *stamp == frame.stamp => crate::chrome::Act::ActivateWidget { placement, key: node.key, stamp: *stamp },
                    _ => crate::chrome::Act::StaleActivation,
                });
            }
            if actionable && requested(ui, id, Action::Focus) {
                acts.push(crate::chrome::Act::FocusWidget { placement });
            }
            ids.push(Some(id));
        }
    }
    ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new(PUBLISHED), published));
}

pub fn region() -> egui::Id {
    egui::Id::new(DASHBOARD)
}

pub fn edit_node(ui: &egui::Ui, label: &str, value: Option<&str>, stepped: bool) {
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

pub const DETAILS: &str = "Details";
const DETAILS_PUBLISHED: &str = "detail access published";

pub struct Window {
    pub id: app_state::details::DetailId,
    pub stamp: u64,
    pub title: String,
    pub rect: egui::Rect,
    pub nodes: Vec<Node>,
}

pub fn windows(ui: &mut egui::Ui, windows: &[Window], ppp: f32, acts: &mut Vec<crate::chrome::Act>) {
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
        if requested(ui, held.unique_id(), Action::Focus) {
            acts.push(crate::chrome::Act::FocusDetail { id });
        }
        let mut repeats: HashMap<scene_marks::Key, u32> = HashMap::new();
        for node in &window.nodes {
            let Some(child_rect) = node_rect(window.rect, rect, node.bounds, ppp) else { continue };
            let repeat = repeats.entry(node.key).or_default();
            let node_id = egui::Id::new((DETAILS, id.0, node.key, *repeat));
            *repeat += 1;
            let child = held.new_child(egui::UiBuilder::new().id(node_id).max_rect(child_rect).accessibility_parent(held.unique_id()));
            labelled(&child, node.role, &node.name, node.value.as_deref(), child_rect, node.actionable);
            published.insert(node_id, window.stamp);
            if node.actionable && requested(ui, node_id, Action::Click) {
                acts.push(match seen.get(&node_id) {
                    Some(stamp) if *stamp == window.stamp => crate::chrome::Act::ActivateDetail { id, key: node.key },
                    _ => crate::chrome::Act::StaleActivation,
                });
            }
            if requested(ui, node_id, Action::Focus) {
                acts.push(crate::chrome::Act::FocusDetail { id });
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

pub fn graft(ui: &mut egui::Ui, map: Option<&MapTree<'_>>, acts: &mut Vec<crate::chrome::Act>) {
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
    acts.extend(requests.into_iter().map(crate::chrome::Act::MapAccess));
}
