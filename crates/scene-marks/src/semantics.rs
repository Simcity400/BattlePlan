use crate::{Key, Rect};

pub(crate) const CLOCK: i32 = i32::MIN;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NodeId(pub u32, pub(crate) u32);

impl NodeId {
    pub(crate) fn listed(index: u32) -> Self {
        NodeId(index, u32::MAX)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Role {
    Table,
    Row,
    Cell,
    ColumnHeader,
    List,
    ListItem,
    Chart,
    Series,
    Point,
    Group,
    Label,
    Image,
    Button,
    Region,
    Status,
    Alert,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SpokenValue {
    pub printed: String,
    pub spoken: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Grid {
    Table { rows: u32, columns: u32, tree: bool },
    Row { index: u32, level: Option<u32>, expanded: Option<bool> },
}

#[derive(Clone, PartialEq, Debug)]
pub struct Node {
    pub key: Key,
    pub parent: Option<NodeId>,
    pub role: Role,
    pub name: String,
    pub value: Option<SpokenValue>,
    pub hour: Option<i32>,
    pub bounds: Rect,
    pub grid: Option<Grid>,
    pub pressed: Option<bool>,
    pub label: Option<String>,
}

impl Node {
    pub fn new(key: Key, role: Role, bounds: Rect) -> Self {
        Self { key, parent: None, role, name: String::new(), value: None, hour: None, bounds, grid: None, pressed: None, label: None }
    }

    pub fn label(self, label: impl Into<String>) -> Self {
        Self { label: Some(label.into()), ..self }
    }

    pub fn pressed(self, pressed: bool) -> Self {
        Self { pressed: Some(pressed), ..self }
    }

    pub fn parent(self, parent: NodeId) -> Self {
        Self { parent: Some(parent), ..self }
    }

    pub fn name(self, name: impl Into<String>) -> Self {
        Self { name: name.into(), ..self }
    }

    pub fn value(self, printed: impl Into<String>, spoken: impl Into<String>) -> Self {
        Self { value: Some(SpokenValue { printed: printed.into(), spoken: spoken.into() }), ..self }
    }

    pub fn hour(self, hour: i32) -> Self {
        Self { hour: Some(hour), ..self }
    }

    pub fn grid(self, grid: Grid) -> Self {
        Self { grid: Some(grid), ..self }
    }

    pub fn clocked(self) -> Self {
        Self { hour: Some(CLOCK), ..self }
    }

    pub fn spoken(self) -> Self {
        let said = |text: String| match crate::text::spoken(&text) {
            std::borrow::Cow::Borrowed(_) => text,
            std::borrow::Cow::Owned(said) => said,
        };
        Self {
            name: said(self.name),
            label: self.label.map(said),
            value: self.value.map(|v| SpokenValue { spoken: said(v.spoken), ..v }),
            ..self
        }
    }
}
