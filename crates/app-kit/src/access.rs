use egui::accesskit::Role;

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

pub const DETAILS: &str = "Details";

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
