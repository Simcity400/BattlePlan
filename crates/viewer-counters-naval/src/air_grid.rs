use replay_data::rows::AirWingRow;
mod prepared;
mod windows;
pub use prepared::Census;
pub(crate) use prepared::PreparedItem;
pub use windows::{Composed, View};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wing<'a> {
    pub row: &'a AirWingRow,
    pub selected: bool,
    pub archetype: Option<usize>,
    pub group: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub members: Vec<u64>,
    pub selected: bool,
    pub archetype: Option<usize>,
    pub group: u64,
    pub planes: i32,
}

impl Item {
    fn new(wing: Wing<'_>) -> Self {
        Self {
            members: vec![wing.row.id],
            selected: wing.selected,
            archetype: wing.archetype,
            group: wing.group,
            planes: wing.row.planes,
        }
    }

    fn admits(&self, wing: Wing<'_>, separate_selected: bool) -> bool {
        !(separate_selected && (self.selected || wing.selected))
            && self.selected == wing.selected
            && self.group == wing.group
            && self.archetype == wing.archetype
    }

    fn append(&mut self, wing: Wing<'_>) {
        self.members.push(wing.row.id);
        self.planes = self.planes.wrapping_add(wing.row.planes);
    }
}

pub fn items<'a>(
    wings: impl IntoIterator<Item = Wing<'a>>,
    separate_selected: bool,
) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    for wing in wings {
        if let Some(item) = items
            .iter_mut()
            .find(|item| item.admits(wing, separate_selected))
        {
            item.append(wing);
        } else {
            items.push(Item::new(wing));
        }
    }
    items
}
