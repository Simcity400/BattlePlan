use dataset::fold::{self, In, Input};
use dataset::handover::Kept;
use replay_data::rows::{LandCombatEdgesRow, TableId, TagHolderRow};
use widget_data::model::{CodecError, Reader, Writer};

const EDGE_FIELDS: [&str; 4] = ["kind", "division", "side", "withheld"];
const OWNER_FIELDS: [&str; 2] = ["roster_owner", "expeditionary_owner"];

pub const EDGES: Input = Input { table: TableId::LandCombatEdges, columns: &EDGE_FIELDS, keyed: false };
pub const OWNERS: Input = Input { table: TableId::Divisions, columns: &OWNER_FIELDS, keyed: true };

const UNREADABLE: u8 = LandCombatEdgesRow::COMBAT_UNREADABLE;
const ROW_WITHHELD: u8 = LandCombatEdgesRow::DIVISION_UNREADABLE | LandCombatEdgesRow::SIDE_UNKNOWN;

pub struct Columns {
    kind: usize,
    division: usize,
    side: usize,
    withheld: usize,
    roster_owner: usize,
    expeditionary_owner: usize,
}

impl Columns {
    pub fn new() -> Self {
        let edge = |name| fold::column(TableId::LandCombatEdges, name);
        let owner = |name| fold::column(TableId::Divisions, name);
        Self {
            kind: edge("kind"),
            division: edge("division"),
            side: edge("side"),
            withheld: edge("withheld"),
            roster_owner: owner("roster_owner"),
            expeditionary_owner: owner("expeditionary_owner"),
        }
    }
}

impl Default for Columns {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Roster {
    opened: bool,
    opening_whole: bool,
    withheld: bool,
    replaced: Option<i32>,
    start: [Vec<u64>; 2],
    exited: [Vec<u64>; 2],
    countries: [Vec<u32>; 2],
    unknown: [bool; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    MostAtOnce(u32),
    AtStart(u32),
    StartUnseen,
}

pub struct Side<'a> {
    pub countries: &'a [u32],
    pub unknown: bool,
    pub divisions: Count,
}

fn put_sorted<T: Ord>(list: &mut Vec<T>, item: T) {
    if let Err(at) = list.binary_search(&item) {
        list.insert(at, item);
    }
}

impl Roster {
    pub fn side(&self, side: usize) -> Side<'_> {
        let divisions = if !self.opened || !self.opening_whole {
            Count::StartUnseen
        } else if !self.withheld && self.exited[side] == self.start[side] {
            Count::MostAtOnce(u32::try_from(self.start[side].len()).unwrap_or(u32::MAX))
        } else {
            Count::AtStart(u32::try_from(self.start[side].len()).unwrap_or(u32::MAX))
        };
        Side { countries: &self.countries[side], unknown: self.unknown[side], divisions }
    }

    fn put(&self, w: &mut Writer) {
        w.bool(self.opened);
        w.bool(self.opening_whole);
        w.bool(self.withheld);
        w.opt(&self.replaced, |w, hour| w.i64(i64::from(*hour)));
        for side in 0..2 {
            w.list(&self.start[side], |w, division| w.u64(*division));
            w.list(&self.exited[side], |w, division| w.u64(*division));
            w.list(&self.countries[side], |w, slot| w.u64(u64::from(*slot)));
            w.bool(self.unknown[side]);
        }
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let mut roster = Roster { opened: r.bool()?, opening_whole: r.bool()?, withheld: r.bool()?, ..Roster::default() };
        roster.replaced = r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?;
        for side in 0..2 {
            roster.start[side] = r.list(Reader::u64)?;
            roster.exited[side] = r.list(Reader::u64)?;
            roster.countries[side] = r.list(|r| u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber))?;
            roster.unknown[side] = r.bool()?;
        }
        Ok(roster)
    }
}

pub struct Owners<'a, 'b> {
    pub divisions: &'b In<'a>,
    pub links: &'b In<'a>,
    pub link: usize,
}

impl Owners<'_, '_> {
    fn slot(&self, division: u64, columns: &Columns) -> Option<u32> {
        if !self.divisions.complete() || !self.links.complete() {
            return None;
        }
        let row = self.divisions.find(u128::from(division))?;
        let lent = self.divisions.number(columns.expeditionary_owner, row).filter(|&owner| owner > 0);
        let owner = lent.or_else(|| self.divisions.number(columns.roster_owner, row))?;
        let link = self.links.find(u128::try_from(owner).ok()?)?;
        self.links.number(self.link, link).and_then(|slot| u32::try_from(slot).ok()).filter(|&slot| slot != TagHolderRow::NONE)
    }
}

#[derive(Default)]
pub struct Rosters {
    kept: Kept<u64, Roster>,
}

impl Rosters {
    pub fn clear(&mut self) {
        self.kept.clear();
    }

    pub fn read(&mut self, hour: i32, edges: &In<'_>, owners: &Owners<'_, '_>, columns: &Columns) {
        if !edges.complete() {
            self.kept.clear();
            return;
        }
        let mut rows = if edges.whole && !edges.resumed { edges.rows() } else { edges.touched() };
        rows.sort_unstable_by_key(|&(_, key)| key);
        if rows.iter().any(|&(slot, _)| edges.number(columns.withheld, slot).is_some_and(|bits| bits & i64::from(UNREADABLE) != 0)) {
            self.kept.clear();
            return;
        }
        for (slot, key) in rows {
            let combat = (key >> 64) as u64;
            let opening = match edges.number(columns.kind, slot).and_then(|kind| u8::try_from(kind).ok()) {
                Some(LandCombatEdgesRow::OPENED) => true,
                Some(LandCombatEdgesRow::EXITED) => false,
                _ => {
                    if let Some(roster) = self.kept.get_mut(&combat) {
                        roster.withheld = true;
                    }
                    continue;
                }
            };
            let withheld = edges.number(columns.withheld, slot).is_none_or(|bits| bits & i64::from(ROW_WITHHELD) != 0);
            let side = edges.number(columns.side, slot).and_then(|side| usize::try_from(side).ok()).filter(|&side| side < 2);
            let division = edges.number(columns.division, slot).and_then(|division| u64::try_from(division).ok());
            let roster = self.kept.get_or_insert_with(combat, Roster::default);
            if opening && roster.exited.iter().any(|left| !left.is_empty()) {
                *roster = Roster { replaced: Some(hour), ..Roster::default() };
            }
            if opening && !roster.opened {
                roster.opened = true;
                roster.opening_whole = true;
            }
            let empty_opening = opening && side.is_none() && division.is_none() && !withheld;
            let (Some(side), Some(division), false) = (side, division, withheld) else {
                if !empty_opening {
                    roster.withheld = true;
                    if opening {
                        roster.opening_whole = false;
                    }
                }
                continue;
            };
            put_sorted(if opening { &mut roster.start[side] } else { &mut roster.exited[side] }, division);
            match owners.slot(division, columns) {
                Some(country) => put_sorted(&mut roster.countries[side], country),
                None => roster.unknown[side] = true,
            }
        }
    }

    pub fn drop(&mut self, combat: u64) {
        self.kept.remove(&combat);
    }

    pub fn ended(&mut self, combat: u64, hour: i32) -> Option<Roster> {
        if self.kept.get(&combat)?.replaced == Some(hour) {
            return None;
        }
        self.kept.remove(&combat)
    }

    pub fn settle(&mut self) {
        self.kept.settle();
    }

    pub fn export(&self, part: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.kept.export(part, out, Roster::put)
    }

    pub fn import(&mut self, part: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.kept.import(part, records, Roster::take)
    }

    pub fn changed(&mut self, part: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.kept.changed(part, out, Roster::put)
    }
}
