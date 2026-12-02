use app_state::layout::PlacementId;
use egui::accesskit::{Action, Role};
use scene_marks::Role as Mark;

pub const DASHBOARD: &str = "Dashboard";

pub struct Node {
    pub key: scene_marks::Key,
    pub parent: Option<usize>,
    pub role: Role,
    pub name: String,
    pub value: Option<String>,
    pub bounds: scene_marks::Rect,
}

pub struct Frame {
    pub placement: u32,
    pub title: String,
    pub rect: egui::Rect,
    pub nodes: Vec<Node>,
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

pub fn nodes(semantics: &[scene_marks::Node]) -> Vec<Node> {
    semantics
        .iter()
        .map(|node| Node {
            key: node.key,
            parent: node.parent.map(|parent| parent.0 as usize).filter(|parent| *parent < semantics.len()),
            role: role(node.role),
            name: node.name.clone(),
            value: node.value.as_ref().map(|value| value.spoken.clone()),
            bounds: node.bounds,
        })
        .collect()
}

pub fn reading_order(frames: &mut [Frame]) {
    frames.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y).then(a.rect.min.x.total_cmp(&b.rect.min.x)));
}

fn labelled(ui: &egui::Ui, role: Role, label: &str, value: Option<&str>, bounds: egui::Rect, clickable: bool) {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
        node.set_role(role);
        node.set_bounds(egui::accesskit::Rect {
            x0: f64::from(bounds.min.x),
            y0: f64::from(bounds.min.y),
            x1: f64::from(bounds.max.x),
            y1: f64::from(bounds.max.y),
        });
        if !label.is_empty() {
            node.set_label(label);
        }
        if let Some(value) = value {
            node.set_value(value);
        }
        if clickable {
            node.add_action(Action::Click);
            node.add_action(Action::Focus);
        }
    });
}

fn node_rect(frame: egui::Rect, clip: egui::Rect, bounds: scene_marks::Rect, ppp: f32) -> egui::Rect {
    let mapped = egui::Rect::from_min_max(
        egui::pos2(frame.min.x + bounds.x0 / ppp, frame.min.y + bounds.y0 / ppp),
        egui::pos2(frame.min.x + bounds.x1 / ppp, frame.min.y + bounds.y1 / ppp),
    )
    .intersect(clip);
    if mapped.width() > 0.0 && mapped.height() > 0.0 { mapped } else { clip }
}

pub fn join(ui: &mut egui::Ui, frames: &[Frame], ppp: f32, editing: bool, acts: &mut Vec<crate::chrome::Act>) {
    let area = ui.max_rect();
    let mut region = ui.new_child(egui::UiBuilder::new().id_salt(DASHBOARD).max_rect(area));
    labelled(&region, Role::Region, DASHBOARD, None, area, false);
    for frame in frames {
        let rect = frame.rect.intersect(area);
        let mut held = region.new_child(egui::UiBuilder::new().id_salt(("widget", frame.placement)).max_rect(rect).accessibility_parent(region.unique_id()));
        labelled(&held, Role::Group, &frame.title, None, rect, false);
        let mut ids: Vec<egui::Id> = Vec::with_capacity(frame.nodes.len());
        for (at, node) in frame.nodes.iter().enumerate() {
            let parent = node.parent.filter(|parent| *parent < at).map_or(held.unique_id(), |parent| ids[parent]);
            let child_rect = if editing { rect } else { node_rect(frame.rect, rect, node.bounds, ppp) };
            let child = held.new_child(egui::UiBuilder::new().id_salt(("semantics", frame.placement, at)).max_rect(child_rect).accessibility_parent(parent));
            let clickable = !editing && node.role == Role::Button;
            labelled(&child, node.role, &node.name, node.value.as_deref(), child_rect, clickable);
            if clickable && ui.input(|input| input.has_accesskit_action_request(child.unique_id(), Action::Click)) {
                acts.push(crate::chrome::Act::ActivateWidget { placement: PlacementId(frame.placement), key: node.key });
            }
            ids.push(child.unique_id());
        }
    }
}
