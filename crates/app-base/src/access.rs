use std::collections::{HashMap, HashSet};

use app_state::layout::PlacementId;
use egui::accesskit::{Action, ActionRequest, NodeId, Role, TreeUpdate};
use scene_marks::Role as Mark;

pub const DASHBOARD: &str = "Dashboard";
pub const MAP: &str = "Map";
pub const STALE: &str = "That item belonged to a page that has changed since, so it wasn’t activated. Try again.";

#[derive(Clone, Debug, PartialEq)]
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
    pub revision: u64,
    pub title: String,
    pub rect: egui::Rect,
    pub nodes: Vec<Node>,
    pub spoken: Vec<Spoken>,
}

impl Frame {
    pub fn same(&self, other: &Frame) -> bool {
        self.placement == other.placement && self.title == other.title && self.rect == other.rect && self.nodes == other.nodes && self.spoken == other.spoken
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spoken {
    pub description: Option<String>,
    pub position: Option<(usize, usize)>,
    pub toggled: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    ListBox,
    Region,
    Grid,
    Lanes,
}

pub fn body(family: views::Family) -> Option<Body> {
    match family {
        views::Family::Bars | views::Family::Meter | views::Family::Breakdown | views::Family::Card | views::Family::Flow | views::Family::Timeline | views::Family::Upgrades => Some(Body::ListBox),
        views::Family::TimeChart => Some(Body::Region),
        views::Family::HeatMatrix => Some(Body::Grid),
        views::Family::HeatLanes => Some(Body::Lanes),
        views::Family::Table => None,
    }
}

pub fn widget(semantics: &[scene_marks::Node], family: Option<views::Family>, label: &str) -> (Vec<Node>, Vec<Spoken>) {
    let mut nodes = nodes(semantics);
    let marks: Vec<Mark> = semantics.iter().map(|node| node.role).collect();
    let mut spoken = match family.and_then(body) {
        Some(shape) => shaped(&mut nodes, &marks, shape, label),
        None => vec![Spoken::default(); nodes.len()],
    };
    for (said, node) in spoken.iter_mut().zip(semantics) {
        said.toggled = node.pressed;
    }
    (nodes, spoken)
}

pub fn shaped(nodes: &mut [Node], marks: &[Mark], shape: Body, label: &str) -> Vec<Spoken> {
    let mut spoken = vec![Spoken::default(); nodes.len()];
    let root = match shape {
        Body::ListBox | Body::Lanes => Mark::List,
        Body::Region => Mark::Chart,
        Body::Grid => Mark::Table,
    };
    let Some(at) = marks.iter().position(|mark| *mark == root) else { return spoken };
    nodes[at].role = match shape {
        Body::ListBox => Role::ListBox,
        Body::Region => Role::Region,
        Body::Grid => Role::Grid,
        Body::Lanes => Role::Table,
    };
    let own = std::mem::replace(&mut nodes[at].name, label.to_owned());
    spoken[at].description = (!own.trim().is_empty() && own != label).then_some(own);
    let within = |index: usize| {
        let mut up = nodes[index].parent;
        while let Some(parent) = up {
            if parent == at {
                return true;
            }
            up = nodes[parent].parent.filter(|above| *above < parent);
        }
        false
    };
    let items: Vec<usize> = (at + 1..nodes.len()).filter(|&index| marks[index] == Mark::ListItem && nodes[index].parent == Some(at)).collect();
    let cells: Vec<usize> = (at + 1..nodes.len()).filter(|&index| marks[index] == Mark::Cell && within(index)).collect();
    for (position, &index) in items.iter().enumerate() {
        match shape {
            Body::ListBox => {
                nodes[index].role = Role::ListBoxOption;
                spoken[index].position = Some((position + 1, items.len()));
            }
            Body::Lanes => nodes[index].role = Role::Row,
            Body::Region | Body::Grid => {}
        }
    }
    if shape == Body::Grid {
        for index in cells {
            nodes[index].role = Role::GridCell;
        }
    }
    spoken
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

const AREA: &str = "dashboard area";

pub fn join(ui: &mut egui::Ui, editing: bool) {
    let area = ui.max_rect();
    let region = ui.new_child(egui::UiBuilder::new().id(region()).max_rect(area));
    labelled(&region, Role::Region, DASHBOARD, None, area, false);
    if !editing {
        ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new(AREA), area));
    }
}

pub fn joined(ctx: &egui::Context) -> Option<egui::Rect> {
    ctx.data_mut(|data| {
        let area = data.get_temp::<egui::Rect>(egui::Id::new(AREA));
        data.remove::<egui::Rect>(egui::Id::new(AREA));
        area
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Sent {
    revision: u64,
    rect: egui::Rect,
    area: egui::Rect,
    ppp: f32,
}

#[derive(Default)]
pub struct Published {
    sent: HashMap<u32, (Sent, Vec<egui::Id>)>,
    nodes: HashMap<u32, HashMap<NodeId, egui::accesskit::Node>>,
    groups: Vec<NodeId>,
    seen: HashMap<egui::Id, u32>,
    stamps: HashMap<u32, u64>,
}

#[derive(Default)]
pub struct Patch {
    pub nodes: Vec<(NodeId, egui::accesskit::Node)>,
    pub groups: Option<Vec<NodeId>>,
}

fn visible(frame: &Frame, rect: egui::Rect, ppp: f32) -> Vec<(usize, egui::Id, Option<usize>, egui::Rect)> {
    let mut out = Vec::with_capacity(frame.nodes.len());
    let mut ids: Vec<Option<usize>> = Vec::with_capacity(frame.nodes.len());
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
                    Some(index) => break Some(index),
                    None => up = frame.nodes[parent].parent.filter(|above| *above < parent),
                },
                None => break None,
            }
        };
        let repeat = repeats.entry(node.key).or_default();
        let id = egui::Id::new((DASHBOARD, frame.placement, node.key, *repeat));
        *repeat += 1;
        ids.push(Some(out.len()));
        out.push((at, id, parent, child_rect));
    }
    out
}

fn built(frame: &Frame, area: egui::Rect, ppp: f32) -> (Vec<(NodeId, egui::accesskit::Node)>, Vec<egui::Id>) {
    let shown = visible(frame, area, ppp);
    let mut group = egui::accesskit::Node::new(Role::Group);
    group.set_bounds(rect(area));
    if !frame.title.is_empty() {
        group.set_label(frame.title.as_str());
    }
    let mut nodes: Vec<egui::accesskit::Node> = Vec::with_capacity(shown.len());
    let mut under: Vec<NodeId> = Vec::new();
    for (at, id, parent, child_rect) in &shown {
        let node = &frame.nodes[*at];
        let mut built = egui::accesskit::Node::new(node.role);
        built.set_bounds(rect(*child_rect));
        if !node.name.is_empty() {
            built.set_label(node.name.as_str());
        }
        if let Some(value) = &node.value {
            built.set_value(value.as_str());
        }
        if node.actionable {
            built.add_action(Action::Click);
            built.add_action(Action::Focus);
        }
        if let Some(pressed) = frame.spoken.get(*at).and_then(|spoken| spoken.toggled) {
            built.set_toggled(if pressed { egui::accesskit::Toggled::True } else { egui::accesskit::Toggled::False });
        }
        if let Some(spoken) = frame.spoken.get(*at).filter(|spoken| spoken.description.is_some() || spoken.position.is_some()) {
            if let Some(description) = &spoken.description {
                built.set_description(description.as_str());
            }
            if let Some((position, size)) = spoken.position {
                built.set_position_in_set(position);
                built.set_size_of_set(size);
            }
        }
        match parent {
            Some(index) => nodes[*index].push_child(id.accesskit_id()),
            None => under.push(id.accesskit_id()),
        }
        nodes.push(built);
    }
    group.set_children(under);
    let group_id = egui::Id::new((DASHBOARD, frame.placement));
    let mut out = Vec::with_capacity(nodes.len() + 1);
    out.push((group_id.accesskit_id(), group));
    out.extend(shown.iter().zip(nodes).map(|((_, id, _, _), node)| (id.accesskit_id(), node)));
    (out, shown.into_iter().map(|(_, id, _, _)| id).collect())
}

impl Published {
    pub fn clear(&mut self) {
        *self = Published::default();
    }

    pub fn acts(&self, frames: &[Frame], area: egui::Rect, ppp: f32, events: &[egui::Event], acts: &mut Vec<crate::ui_types::Act>) {
        let requests: Vec<&ActionRequest> = events
            .iter()
            .filter_map(|event| match event {
                egui::Event::AccessKitActionRequest(request) => Some(request),
                _ => None,
            })
            .collect();
        if requests.is_empty() {
            return;
        }
        let asked = |id: egui::Id, action: Action| requests.iter().any(|request| request.action == action && request.target_node == id.accesskit_id());
        for frame in frames {
            let placement = PlacementId(frame.placement);
            for (at, id, _, _) in visible(frame, frame.rect.intersect(area), ppp) {
                let node = &frame.nodes[at];
                if !node.actionable {
                    continue;
                }
                if asked(id, Action::Click) {
                    let seen = self.seen.get(&id) == Some(&frame.placement) && self.stamps.get(&frame.placement) == Some(&frame.stamp);
                    acts.push(if seen { crate::ui_types::Act::ActivateWidget { placement, key: node.key, stamp: frame.stamp } } else { crate::ui_types::Act::StaleActivation });
                }
                if asked(id, Action::Focus) {
                    acts.push(crate::ui_types::Act::FocusWidget { placement });
                }
            }
        }
    }

    pub fn publish(&mut self, frames: &[Frame], area: egui::Rect, ppp: f32) -> Patch {
        let mut patch = Patch::default();
        let mut groups = Vec::with_capacity(frames.len());
        let mut live = HashSet::with_capacity(frames.len());
        for frame in frames {
            let shown = frame.rect.intersect(area);
            groups.push(egui::Id::new((DASHBOARD, frame.placement)).accesskit_id());
            live.insert(frame.placement);
            self.stamps.insert(frame.placement, frame.stamp);
            let fresh = Sent { revision: frame.revision, rect: shown, area, ppp };
            if self.sent.get(&frame.placement).is_some_and(|(sent, _)| *sent == fresh) {
                continue;
            }
            if let Some((_, ids)) = self.sent.remove(&frame.placement) {
                for id in ids {
                    self.seen.remove(&id);
                }
            }
            let (nodes, ids) = built(frame, shown, ppp);
            for id in &ids {
                self.seen.insert(*id, frame.placement);
            }
            let held = self.nodes.entry(frame.placement).or_default();
            let mut kept = HashMap::with_capacity(nodes.len());
            for (id, node) in nodes {
                if held.get(&id) != Some(&node) {
                    patch.nodes.push((id, node.clone()));
                }
                kept.insert(id, node);
            }
            *held = kept;
            self.sent.insert(frame.placement, (fresh, ids));
        }
        let gone: Vec<u32> = self.sent.keys().copied().filter(|placement| !live.contains(placement)).collect();
        for placement in gone {
            if let Some((_, ids)) = self.sent.remove(&placement) {
                for id in ids {
                    self.seen.remove(&id);
                }
            }
            self.stamps.remove(&placement);
            self.nodes.remove(&placement);
        }
        if groups != self.groups {
            self.groups.clone_from(&groups);
            patch.groups = Some(groups);
        }
        patch
    }

    pub fn groups(&self) -> &[NodeId] {
        &self.groups
    }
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
    pub controls: Vec<Control>,
}

pub use chrome_controls::access::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Control {
    pub key: scene_marks::Key,
    pub pressed: Option<bool>,
    pub selected: Option<bool>,
    pub range: Option<Range>,
}

impl Control {
    pub fn pressed(key: scene_marks::Key, pressed: bool) -> Self {
        Self { key, pressed: Some(pressed), selected: None, range: None }
    }

    pub fn selected(key: scene_marks::Key, selected: bool) -> Self {
        Self { key, pressed: None, selected: Some(selected), range: None }
    }

    pub fn range(key: scene_marks::Key, range: Range) -> Self {
        Self { key, pressed: None, selected: None, range: Some(range) }
    }
}

pub fn windows(ui: &mut egui::Ui, windows: &[Window], ppp: f32, acts: &mut Vec<crate::ui_types::Act>) {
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
            acts.push(crate::ui_types::Act::FocusDetail { id });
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
                    acts.push(crate::ui_types::Act::StepDetail { id, key: node.key, by });
                }
            }
            published.insert(node_id, window.stamp);
            if node.actionable && requested(ui, node_id, Action::Click) {
                acts.push(match seen.get(&node_id) {
                    Some(stamp) if *stamp == window.stamp => crate::ui_types::Act::ActivateDetail { id, key: node.key },
                    _ => crate::ui_types::Act::StaleActivation,
                });
            }
            if requested(ui, node_id, Action::Focus) {
                acts.push(crate::ui_types::Act::FocusDetail { id });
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

pub fn graft(ui: &mut egui::Ui, map: Option<&MapTree<'_>>, acts: &mut Vec<crate::ui_types::Act>) {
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
    acts.extend(requests.into_iter().map(crate::ui_types::Act::MapAccess));
}

#[cfg(test)]
mod tests {
    use egui::accesskit::Role;
    use scene_marks::Role as Mark;

    use super::{Body, Node, Spoken, body, shaped};

    fn node(key: &str, parent: Option<usize>, role: Role, name: &str) -> Node {
        Node { key: scene_marks::Key::of(key), parent, role, actionable: false, name: name.to_owned(), value: None, bounds: scene_marks::Rect::new(0.0, 0.0, 10.0, 10.0) }
    }

    fn tree(body_mark: Mark, body_role: Role, body_name: &str, children: &[(Mark, Role, Option<usize>)]) -> (Vec<Node>, Vec<Mark>) {
        let mut nodes = vec![node("frame", None, Role::Region, "My army"), node("gear", Some(0), Role::Button, "Widget Settings"), node("body", Some(0), body_role, body_name)];
        let mut marks = vec![Mark::Region, Mark::Button, body_mark];
        for (at, (mark, role, parent)) in children.iter().enumerate() {
            nodes.push(node(&format!("child {at}"), *parent, *role, &format!("child {at}")));
            marks.push(*mark);
        }
        (nodes, marks)
    }

    #[test]
    fn each_family_s_body_takes_the_old_app_s_role_and_the_view_s_name_and_keeps_its_own_reading_as_its_summary() {
        let families = [
            (views::Family::Bars, Some(Body::ListBox)),
            (views::Family::Meter, Some(Body::ListBox)),
            (views::Family::Breakdown, Some(Body::ListBox)),
            (views::Family::Card, Some(Body::ListBox)),
            (views::Family::Flow, Some(Body::ListBox)),
            (views::Family::Timeline, Some(Body::ListBox)),
            (views::Family::Upgrades, Some(Body::ListBox)),
            (views::Family::TimeChart, Some(Body::Region)),
            (views::Family::HeatMatrix, Some(Body::Grid)),
            (views::Family::HeatLanes, Some(Body::Lanes)),
            (views::Family::Table, None),
        ];
        for (family, shape) in families {
            assert_eq!(body(family), shape, "{family:?}");
        }

        let items = [(Mark::ListItem, Role::ListItem, Some(2)), (Mark::ListItem, Role::ListItem, Some(2)), (Mark::ListItem, Role::ListItem, Some(2))];
        let (mut nodes, marks) = tree(Mark::List, Role::List, "", &items);
        let spoken = shaped(&mut nodes, &marks, Body::ListBox, "Army Size");
        assert_eq!((nodes[2].role, nodes[2].name.as_str()), (Role::ListBox, "Army Size"), "the bars body is a listbox named by the widget, as the old host named it");
        assert_eq!(spoken[2], Spoken::default(), "a body with no reading of its own has no summary");
        assert_eq!(nodes[3..].iter().map(|node| node.role).collect::<Vec<_>>(), [Role::ListBoxOption; 3]);
        assert_eq!(spoken[3..].iter().map(|spoken| spoken.position).collect::<Vec<_>>(), [Some((1, 3)), Some((2, 3)), Some((3, 3))], "each option gives its place in the list");
        assert_eq!(nodes[0].role, Role::Region, "the frame is untouched");

        let (mut nodes, marks) = tree(Mark::Chart, Role::Figure, "Battalions, 4 series, 1 Jan 1936 – 1 Jan 1940", &[(Mark::Series, Role::Group, Some(2)), (Mark::Point, Role::GenericContainer, Some(3))]);
        let spoken = shaped(&mut nodes, &marks, Body::Region, "Army Size");
        assert_eq!((nodes[2].role, nodes[2].name.as_str()), (Role::Region, "Army Size"), "the chart is a named region with its points inside");
        assert_eq!(spoken[2].description.as_deref(), Some("Battalions, 4 series, 1 Jan 1936 – 1 Jan 1940"), "the chart's own reading becomes its summary");
        assert_eq!((nodes[3].role, nodes[4].role), (Role::Group, Role::GenericContainer));

        let cells = [(Mark::Row, Role::Row, Some(2)), (Mark::Cell, Role::Cell, Some(3)), (Mark::Cell, Role::Cell, Some(3))];
        let (mut nodes, marks) = tree(Mark::Table, Role::Table, "Casualties Between Countries", &cells);
        let spoken = shaped(&mut nodes, &marks, Body::Grid, "Casualties Between Countries");
        assert_eq!(nodes[2].role, Role::Grid, "the matrix is a named grid");
        assert_eq!(spoken[2].description, None, "a reading equal to the name is not repeated");
        assert_eq!(nodes[3..].iter().map(|node| node.role).collect::<Vec<_>>(), [Role::Row, Role::GridCell, Role::GridCell]);

        let (mut nodes, marks) = tree(Mark::List, Role::List, "", &[(Mark::ListItem, Role::ListItem, Some(2))]);
        let spoken = shaped(&mut nodes, &marks, Body::Lanes, "Weather By Region");
        assert_eq!((nodes[2].role, nodes[2].name.as_str(), nodes[3].role), (Role::Table, "Weather By Region", Role::Row), "lanes read as the old app's table of lanes");
        assert_eq!(spoken[3].position, None);
    }
}
