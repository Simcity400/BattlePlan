use replay_data::rows::{TemplateCell, TemplateGrid, TemplateLayout};
use serde::{Deserialize, Serialize};

pub const LINE: u8 = 0;
pub const SUPPORT: u8 = 1;
pub const REGIMENTAL: u8 = 2;

pub type Slot = (u8, u8, u8);
pub type Unit = (u32, u8);

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Menu {
    Equipment(Vec<u32>),
    Symbols,
    Niches,
    Names,
    Models { expanded: bool },
    Templates,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Edit {
    #[serde(default, rename = "e", skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<(Slot, Option<Unit>)>,
    #[serde(default, rename = "o", skip_serializing_if = "Option::is_none")]
    pub open: Option<(Slot, Option<u32>)>,
    #[serde(default, rename = "f", skip_serializing_if = "std::ops::Not::not")]
    pub fill: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu: Option<Menu>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub niche: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    // None inherits the recording. A zero mask explicitly restores Automatic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_category: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_new: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_foreign: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excluded: Option<Vec<u64>>,
}

impl Edit {
    pub fn of(view: Option<&str>) -> Result<Self, String> {
        match view {
            None => Ok(Self::default()),
            Some(view) => serde_json::from_str(view).map_err(|why| format!("The division designer's view string is malformed ({why})")),
        }
    }

    pub fn view(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn edited(&self) -> bool {
        self.closed() != Self::default()
    }

    pub fn opened(&self, slot: Slot, group: Option<u32>) -> Self {
        Self { open: Some((slot, group)), menu: None, ..self.clone() }
    }

    pub fn filling(&self, slot: Slot) -> Self {
        Self { open: Some((slot, None)), menu: None, fill: true, ..self.clone() }
    }

    pub fn closed(&self) -> Self {
        Self { open: None, menu: None, fill: false, ..self.clone() }
    }

    pub fn picked(&self, slot: Slot, unit: Option<Unit>) -> Self {
        let mut next = self.closed();
        next.changes.push((slot, unit));
        next
    }

    pub fn filled(&self, (kind, column, from): Slot, unit: Unit, rows: u32, addable: impl Fn(&Self, u8) -> bool) -> Self {
        let mut edit = self.closed();
        for row in u32::from(from)..rows.min(u32::from(u8::MAX) + 1) {
            let row = row as u8;
            if addable(&edit, row) {
                edit = edit.picked((kind, column, row), Some(unit));
            }
        }
        edit
    }

    pub fn regiment_removed(&self, layout: &TemplateLayout, column: u8) -> Self {
        let mut edit = self.closed();
        for row in (0..layout.regiments.rows).rev() {
            if cell(&layout.regiments, u32::from(column), row).is_some() {
                edit = edit.picked((LINE, column, row as u8), None);
            }
        }
        edit
    }

    pub fn layout(&self, recorded: &TemplateLayout) -> TemplateLayout {
        self.layout_settled(recorded, |_| {}, |_| {})
    }

    pub fn layout_settled(&self, recorded: &TemplateLayout, picked_line: impl Fn(&mut TemplateGrid), settle: impl Fn(&mut TemplateLayout)) -> TemplateLayout {
        let mut layout = recorded.clone();
        for &((kind, column, row), unit) in &self.changes {
            let Some(grid) = grid_mut(&mut layout, kind) else { continue };
            change(grid, u32::from(column), u32::from(row), unit);
            if kind == LINE && unit.is_some() {
                picked_line(grid);
            }
            settle(&mut layout);
        }
        layout
    }
}

pub fn normalize(grid: &mut TemplateGrid, hq: bool, group: impl Fn(&TemplateCell) -> Option<u32>) {
    for column in 0..grid.columns {
        let Some(first) = cell(grid, column, 0).cloned() else { continue };
        let kept = group(&first);
        for row in (1..grid.rows).rev() {
            let Some(other) = cell(grid, column, row).cloned() else { continue };
            let regrouped = matches!((kept, group(&other)), (Some(kept), Some(theirs)) if kept != theirs);
            let differs = hq && (other.token, other.local) != (first.token, first.local);
            if regrouped || differs {
                change(grid, column, row, Some((first.token, first.local)));
            }
        }
    }
}

pub fn copy_source(layout: &TemplateLayout, (kind, column, row): Slot) -> Option<Unit> {
    if kind != LINE {
        return None;
    }
    let (column, row) = (u32::from(column), u32::from(row));
    let source = if row > 0 { cell(&layout.regiments, column, row - 1) } else { column.checked_sub(1).and_then(|left| cell(&layout.regiments, left, 0)) };
    source.map(|cell| (cell.token, cell.local))
}

fn grid_mut(layout: &mut TemplateLayout, grid: u8) -> Option<&mut TemplateGrid> {
    match grid {
        LINE => Some(&mut layout.regiments),
        SUPPORT => Some(&mut layout.support),
        REGIMENTAL => Some(&mut layout.regimental_support),
        _ => None,
    }
}

pub fn grid(layout: &TemplateLayout, grid: u8) -> Option<&TemplateGrid> {
    match grid {
        LINE => Some(&layout.regiments),
        SUPPORT => Some(&layout.support),
        REGIMENTAL => Some(&layout.regimental_support),
        _ => None,
    }
}

fn index(grid: &TemplateGrid, column: u32, row: u32) -> Option<usize> {
    (column < grid.columns && row < grid.rows).then(|| usize::try_from(grid.rows * column + row).ok()).flatten()
}

pub fn cell(grid: &TemplateGrid, column: u32, row: u32) -> Option<&TemplateCell> {
    index(grid, column, row).and_then(|at| grid.cells.get(at)).filter(|cell| cell.occupied && cell.token != 0)
}

fn change(grid: &mut TemplateGrid, column: u32, row: u32, unit: Option<Unit>) {
    let Some(at) = index(grid, column, row).filter(|&at| at < grid.cells.len()) else { return };
    match unit {
        Some((token, local)) => grid.cells[at] = TemplateCell { token, local, occupied: true },
        None => {
            let end = index(grid, column, grid.rows - 1).map_or(at, |end| end.min(grid.cells.len() - 1));
            grid.cells[at..=end].rotate_left(1);
            grid.cells[end] = TemplateCell::default();
        }
    }
}

pub fn count(grid: &TemplateGrid, column: u32) -> u32 {
    (0..grid.rows).filter(|&row| cell(grid, column, row).is_some()).count() as u32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    Filled,
    Addable,
    Locked,
    Blocked,
    Empty,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Limits {
    pub editable: bool,
    pub hq: bool,
    pub brigade_rows: [u32; 2],
    pub regimental: Option<Vec<u32>>,
}

fn state_at(grid: &TemplateGrid, line: bool, column: u32, row: u32, limit: u32, limits: &Limits) -> State {
    let fallback = if limits.hq { State::Locked } else { State::Empty };
    let counted = count(grid, column);
    if line && counted < 1 && column != 0 && count(grid, column - 1) < 1 {
        return match (row, limit) {
            (0, 0) => State::Blocked,
            (0, _) => State::Locked,
            _ => fallback,
        };
    }
    if row < counted {
        return State::Filled;
    }
    if row == counted {
        return if row == limit {
            State::Blocked
        } else if limits.editable {
            State::Addable
        } else {
            State::Locked
        };
    }
    if limits.editable && row == counted + 1 {
        return if limit <= row { State::Blocked } else { State::Locked };
    }
    fallback
}

pub fn state(layout: &TemplateLayout, kind: u8, column: u32, row: u32, limits: &Limits) -> State {
    let Some(grid) = grid(layout, kind) else { return State::Unknown };
    if index(grid, column, row).is_none() {
        return State::Unknown;
    }
    match kind {
        LINE if !limits.hq => {
            let [low, high] = limits.brigade_rows;
            let (least, most) = (state_at(grid, true, column, row, low, limits), state_at(grid, true, column, row, high, limits));
            if least == most { least } else { State::Unknown }
        }
        LINE => state_at(grid, true, column, row, grid.rows, limits),
        SUPPORT => state_at(grid, false, column, row, grid.rows, limits),
        REGIMENTAL => match &limits.regimental {
            Some(required) => state_at(grid, false, column, row, regimental_rows(required, count(&layout.regiments, column)), limits),
            None => State::Unknown,
        },
        _ => State::Unknown,
    }
}

pub fn regimental_rows(required: &[u32], battalions: u32) -> u32 {
    required.iter().filter(|&&needed| needed <= battalions).count() as u32
}

pub fn settle(layout: &mut TemplateLayout, required: Option<&[u32]>, keeps: impl Fn(&TemplateLayout, &TemplateCell, u32) -> bool) {
    let grid = &layout.regimental_support;
    let mut dropped = Vec::new();
    for column in (0..grid.columns).rev() {
        for row in (0..grid.rows).rev() {
            if let Some(cell) = cell(grid, column, row)
                && !keeps(layout, cell, column)
            {
                dropped.push((column, row));
            }
        }
    }
    for (column, row) in dropped {
        change(&mut layout.regimental_support, column, row, None);
    }
    let Some(required) = required else { return };
    for column in 0..layout.regimental_support.columns {
        let battalions = count(&layout.regiments, column);
        if battalions == 0 {
            continue;
        }
        let grid = &mut layout.regimental_support;
        for row in regimental_rows(required, battalions)..grid.rows {
            if let Some(at) = index(grid, column, row).filter(|&at| at < grid.cells.len()) {
                grid.cells[at] = TemplateCell::default();
            }
        }
    }
}

pub fn brigade_rows(recorded: &TemplateLayout, least: u32, most: u32) -> [u32; 2] {
    let deepest = (0..recorded.regiments.columns).map(|column| count(&recorded.regiments, column)).max().unwrap_or(0);
    [least.max(deepest).min(most), most]
}
