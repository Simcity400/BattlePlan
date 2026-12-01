use egui::accesskit::Role;
use scene_marks::Role as Mark;

pub const DASHBOARD: &str = "Dashboard";

pub struct Node {
    pub parent: Option<usize>,
    pub role: Role,
    pub name: String,
    pub value: Option<String>,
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
            parent: node.parent.map(|parent| parent.0 as usize).filter(|parent| *parent < semantics.len()),
            role: role(node.role),
            name: node.name.clone(),
            value: node.value.as_ref().map(|value| value.spoken.clone()),
        })
        .collect()
}

pub fn reading_order(frames: &mut [Frame]) {
    frames.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y).then(a.rect.min.x.total_cmp(&b.rect.min.x)));
}

fn labelled(ui: &egui::Ui, role: Role, label: &str, value: Option<&str>) {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
        node.set_role(role);
        if !label.is_empty() {
            node.set_label(label);
        }
        if let Some(value) = value {
            node.set_value(value);
        }
    });
}

pub fn join(ui: &mut egui::Ui, frames: &[Frame]) {
    let area = ui.max_rect();
    let mut region = ui.new_child(egui::UiBuilder::new().id_salt(DASHBOARD).max_rect(area));
    labelled(&region, Role::Region, DASHBOARD, None);
    for frame in frames {
        let rect = frame.rect.intersect(area);
        let mut held = region.new_child(egui::UiBuilder::new().id_salt(("widget", frame.placement)).max_rect(rect).accessibility_parent(region.unique_id()));
        labelled(&held, Role::Group, &frame.title, None);
        let mut ids: Vec<egui::Id> = Vec::with_capacity(frame.nodes.len());
        for (at, node) in frame.nodes.iter().enumerate() {
            let parent = node.parent.filter(|parent| *parent < at).map_or(held.unique_id(), |parent| ids[parent]);
            let child = held.new_child(egui::UiBuilder::new().id_salt(("semantics", frame.placement, at)).max_rect(rect).accessibility_parent(parent));
            labelled(&child, node.role, &node.name, node.value.as_deref());
            ids.push(child.unique_id());
        }
    }
}
