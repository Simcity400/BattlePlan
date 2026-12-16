use replay_data::rows::{TemplateCell, TemplateGrid, TemplateLayout};
use serde::{Deserialize, Serialize};

pub const LINE: u8 = 0;
pub const SUPPORT: u8 = 1;
pub const REGIMENTAL: u8 = 2;

pub type Slot = (u8, u8, u8);
pub type Unit = (u32, u8);

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Edit {
    #[serde(default, rename = "e", skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<(Slot, Option<Unit>)>,
    #[serde(default, rename = "o", skip_serializing_if = "Option::is_none")]
    pub open: Option<(Slot, Option<u32>)>,
    #[serde(default, rename = "f", skip_serializing_if = "std::ops::Not::not")]
    pub fill: bool,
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
        !self.changes.is_empty()
    }

    pub fn opened(&self, slot: Slot, group: Option<u32>) -> Self {
        Self { changes: self.changes.clone(), open: Some((slot, group)), fill: self.fill }
    }

    pub fn filling(&self, slot: Slot) -> Self {
        Self { changes: self.changes.clone(), open: Some((slot, None)), fill: true }
    }

    pub fn closed(&self) -> Self {
        Self { changes: self.changes.clone(), open: None, fill: false }
    }

    pub fn picked(&self, slot: Slot, unit: Option<Unit>) -> Self {
        let mut changes = self.changes.clone();
        changes.push((slot, unit));
        Self { changes, open: None, fill: false }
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
        self.layout_with(recorded, |_| {})
    }

    pub fn layout_with(&self, recorded: &TemplateLayout, picked_line: impl Fn(&mut TemplateGrid)) -> TemplateLayout {
        self.layout_settled(recorded, picked_line, |_| {})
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

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(columns: u32, rows: u32, filled: &[(u32, u32, u32)]) -> TemplateGrid {
        let mut cells = vec![TemplateCell::default(); (columns * rows) as usize];
        for &(column, row, token) in filled {
            cells[(rows * column + row) as usize] = TemplateCell { token, local: 0, occupied: true };
        }
        TemplateGrid { columns, rows, cells }
    }

    fn layout() -> TemplateLayout {
        TemplateLayout { regiments: grid(5, 5, &[(0, 0, 7), (0, 1, 7), (0, 2, 8), (1, 0, 9)]), support: grid(1, 5, &[(0, 0, 3)]), regimental_support: grid(5, 1, &[]) }
    }

    #[test]
    fn an_edit_rides_the_view_string_and_rebuilds_the_layout_without_touching_the_recorded_one() {
        assert_eq!(Edit::of(None), Ok(Edit::default()), "an unedited window reads no edit");
        let edit = Edit::default().opened((LINE, 0, 3), None).picked((LINE, 0, 3), Some((7, 1))).picked((LINE, 0, 0), None).opened((SUPPORT, 0, 1), Some(21));
        let view = edit.view();
        assert!(view.len() < 64, "the edit is a small string: {view}");
        assert_eq!(Edit::of(Some(&view)), Ok(edit.clone()), "and reads back as it was");
        assert_eq!(Edit::of(Some(&Edit::default().view())), Ok(Edit::default()), "a closed picker with no change is the unedited window");
        assert!(Edit::of(Some("not an edit")).is_err());
        let recorded = layout();
        let edited = edit.layout(&recorded);
        assert_eq!(recorded, layout(), "the recorded layout is never changed");
        let tokens: Vec<u32> = (0..5).map(|row| cell(&edited.regiments, 0, row).map_or(0, |cell| cell.token)).collect();
        assert_eq!(tokens, [7, 8, 7, 0, 0], "a battalion added below the column, then the top one removed, closes the column up as the game keeps it");
        assert_eq!(cell(&edited.regiments, 0, 2).map(|cell| cell.local), Some(1), "a pick from the country's own list is its own clone");
        assert_eq!(edit.closed().open, None);
    }

    #[test]
    fn slots_take_the_game_s_edit_states_and_a_row_limit_the_recording_lacks_is_not_guessed() {
        let recorded = layout();
        let limits = Limits { editable: true, hq: false, brigade_rows: brigade_rows(&recorded, 4, 5), regimental: Some(vec![3]) };
        assert_eq!(limits.brigade_rows, [4, 5], "the deepest recorded column proves only the define's least");
        let at = |kind, column, row| state(&recorded, kind, column, row, &limits);
        assert_eq!(at(LINE, 0, 0), State::Filled);
        assert_eq!(at(LINE, 0, 3), State::Addable, "the row under a column's last battalion takes a new one");
        assert_eq!(at(LINE, 1, 1), State::Addable);
        assert_eq!(at(LINE, 1, 2), State::Locked, "the row after that is locked");
        assert_eq!(at(LINE, 2, 0), State::Addable, "the column after the last filled one opens a new group");
        assert_eq!(at(LINE, 3, 0), State::Locked, "a column after an empty one is locked");
        assert_eq!(at(LINE, 3, 1), State::Empty);
        assert_eq!(at(LINE, 0, 4), State::Unknown, "a fifth row depends on a country modifier the recording does not hold");
        assert_eq!(at(SUPPORT, 0, 1), State::Addable);
        assert_eq!(at(SUPPORT, 0, 2), State::Locked);
        assert_eq!(at(REGIMENTAL, 0, 0), State::Addable, "a column of three battalions takes a regimental support company");
        assert_eq!(at(REGIMENTAL, 1, 0), State::Blocked, "a column short of REGIMENTAL_SUPPORT_REQUIRED_BATTALIONS takes none");
        assert_eq!(regimental_rows(&[3, 5], 4), 1, "each row needs its own count of battalions");
        let unknown = Limits { regimental: None, ..limits.clone() };
        assert_eq!(state(&recorded, REGIMENTAL, 0, 0, &unknown), State::Unknown, "without the define the regimental rows are not guessed");
        let deep = Edit::default().picked((LINE, 1, 1), Some((9, 0))).picked((LINE, 1, 2), Some((9, 0))).picked((LINE, 1, 3), Some((9, 0))).picked((LINE, 1, 4), Some((9, 0))).layout(&recorded);
        assert_eq!(brigade_rows(&deep, 4, 5), [5, 5], "a recorded column of five proves the fifth row");
        let locked = Limits { editable: false, ..limits.clone() };
        assert_eq!(state(&recorded, LINE, 0, 3, &locked), State::Locked, "a locked template takes no new battalion");
        let headquarters = TemplateLayout { regiments: grid(1, 4, &[(0, 0, 7), (0, 1, 7)]), support: grid(1, 4, &[(0, 0, 3)]), regimental_support: grid(0, 0, &[]) };
        let hq = Limits { hq: true, ..limits };
        assert_eq!(state(&headquarters, LINE, 0, 1, &hq), State::Filled);
        assert_eq!(state(&headquarters, LINE, 0, 2, &hq), State::Addable, "an army headquarters takes battalions down its one column");
        assert_eq!(state(&headquarters, LINE, 0, 3, &hq), State::Locked);
        assert_eq!(state(&headquarters, SUPPORT, 0, 1, &hq), State::Addable, "and support companies below its first");
    }

    #[test]
    fn regimental_support_follows_its_column_as_the_game_rebuilds_the_template() {
        let mut recorded = layout();
        recorded.regimental_support = grid(5, 1, &[(0, 0, 50), (2, 0, 51)]);
        let removed = Edit::default().picked((LINE, 0, 2), None).layout(&recorded);
        let mut settled = removed.clone();
        settle(&mut settled, Some(&[3][..]), |_, _, _| true);
        assert_eq!(cell(&settled.regimental_support, 0, 0), None, "a column that falls below three battalions loses its regimental support company");
        assert_eq!(cell(&settled.regimental_support, 2, 0).map(|cell| cell.token), Some(51), "a column with no battalions is left as the game leaves it");
        let mut grouped = recorded;
        settle(&mut grouped, Some(&[3][..]), |_, cell, column| !(cell.token == 50 && column == 0));
        assert_eq!(cell(&grouped.regimental_support, 0, 0), None, "a company whose battalion groups the column no longer holds is dropped");
        let mut unknown = removed;
        settle(&mut unknown, None, |_, _, _| true);
        assert_eq!(cell(&unknown.regimental_support, 0, 0).map(|cell| cell.token), Some(50), "without the define nothing is truncated");
        let back = Edit::default().picked((LINE, 0, 2), None).picked((LINE, 0, 2), Some((8, 1)));
        let replayed = back.layout_settled(&recorded_with_support(), |_| {}, |layout| settle(layout, Some(&[3][..]), |_, _, _| true));
        assert_eq!(cell(&replayed.regimental_support, 0, 0), None, "a company dropped by one edit stays dropped when a later edit restores the battalions, as the game settles after each edit");
    }

    fn recorded_with_support() -> TemplateLayout {
        let mut recorded = layout();
        recorded.regimental_support = grid(5, 1, &[(0, 0, 50), (2, 0, 51)]);
        recorded
    }

    #[test]
    fn a_new_first_battalion_turns_the_column_s_other_group_into_copies_of_it_as_the_game_normalises_a_pick() {
        let group = |cell: &TemplateCell| Some(if cell.token == 20 { 2 } else { 1 });
        let tokens = |layout: &TemplateLayout, column| (0..5).map(|row| cell(&layout.regiments, column, row).map_or(0, |cell| cell.token)).collect::<Vec<_>>();
        let recorded = layout();
        let regroup = |grid: &mut TemplateGrid| normalize(grid, false, group);
        let changed = Edit::default().picked((LINE, 0, 0), Some((20, 0))).layout_with(&recorded, regroup);
        assert_eq!(tokens(&changed, 0), [20, 20, 20, 0, 0], "battalions of the old group below a new first battalion become copies of it");
        assert_eq!(tokens(&changed, 1), [9, 0, 0, 0, 0], "other columns are left alone");
        assert_eq!(tokens(&Edit::default().picked((LINE, 0, 0), Some((20, 0))).layout(&recorded), 0), [20, 7, 8, 0, 0], "the plain layout is the edit without the game's rebuild");
        let same = Edit::default().picked((LINE, 0, 0), Some((9, 0))).layout_with(&recorded, regroup);
        assert_eq!(tokens(&same, 0), [9, 7, 8, 0, 0], "a first battalion of the same group keeps the column's other battalions");
        let mut mixed = layout();
        mixed.regiments = grid(5, 5, &[(0, 0, 7), (0, 1, 20), (0, 2, 8)]);
        let removed = Edit::default().picked((LINE, 0, 2), None).layout_with(&mixed, regroup);
        assert_eq!(tokens(&removed, 0), [7, 20, 0, 0, 0], "a removal is not normalised, as the game's removal does not rebuild the column");
        let mut headquarters = recorded.regiments;
        normalize(&mut headquarters, true, group);
        assert_eq!((0..5).map(|row| cell(&headquarters, 0, row).map_or(0, |cell| cell.token)).collect::<Vec<_>>(), [7, 7, 7, 0, 0], "an army headquarters' column holds copies of its first battalion");
    }

    #[test]
    fn ctrl_click_fills_a_regiment_down_to_its_limit_and_on_a_filled_first_row_removes_the_whole_regiment() {
        let recorded = layout();
        let limits = Limits { editable: true, hq: false, brigade_rows: [5, 5], regimental: Some(vec![3]) };
        let addable = |edit: &Edit, row: u8| state(&edit.layout(&recorded), LINE, 0, u32::from(row), &limits) == State::Addable;
        let tokens = |edit: &Edit| (0..5).map(|row| cell(&edit.layout(&recorded).regiments, 0, row).map_or(0, |cell| cell.token)).collect::<Vec<_>>();
        let filled = Edit::default().filled((LINE, 0, 3), (8, 0), 5, addable);
        assert_eq!(tokens(&filled), [7, 7, 8, 8, 8], "Ctrl+Click below a column copies the battalion above into every row it may still take");
        let short = Limits { brigade_rows: [4, 4], ..limits.clone() };
        let stops = Edit::default().filled((LINE, 0, 3), (8, 0), 5, |edit, row| state(&edit.layout(&recorded), LINE, 0, u32::from(row), &short) == State::Addable);
        assert_eq!(tokens(&stops), [7, 7, 8, 8, 0], "a fill stops where the column's row limit blocks the next row");
        let picked = Edit::default().filling((LINE, 2, 0));
        assert!(picked.fill && Edit::of(Some(&picked.view())) == Ok(picked.clone()), "a picker opened by Ctrl+Click fills the column with the pick, and says so in its view");
        assert!(picked.opened((LINE, 2, 0), Some(20)).fill, "choosing a group keeps the fill");
        assert!(!picked.closed().fill && !picked.picked((LINE, 2, 0), Some((9, 0))).fill, "closing or picking ends it");
        let removed = Edit::default().regiment_removed(&recorded, 0);
        assert_eq!(tokens(&removed), [0, 0, 0, 0, 0], "Ctrl+Click on a regiment's first battalion removes every battalion in it");
        assert_eq!(cell(&removed.layout(&recorded).regiments, 1, 0).map(|cell| cell.token), Some(9), "and no other regiment");
        assert_eq!(removed.changes.iter().map(|&((_, _, row), _)| row).collect::<Vec<_>>(), [2, 1, 0], "from its last battalion up, as the game removes them");
    }

    #[test]
    fn shift_click_on_an_empty_line_slot_copies_the_battalion_above_or_the_first_of_the_column_to_its_left() {
        let recorded = layout();
        assert_eq!(copy_source(&recorded, (LINE, 0, 3)), Some((8, 0)), "the slot below a column's last battalion copies it");
        assert_eq!(copy_source(&recorded, (LINE, 2, 0)), Some((9, 0)), "a new column copies the first battalion of the column to its left");
        assert_eq!(copy_source(&recorded, (LINE, 0, 0)), None, "the first column has no column to its left");
        assert_eq!(copy_source(&recorded, (SUPPORT, 0, 1)), None, "support companies are never copied");
    }
}
