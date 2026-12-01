use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, State, TAG};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, RowKey, Table};
use widget_core::{Bound, Text, TextValue};

pub const FACTION: ColumnSpec = ColumnSpec::new("faction", CellKind::Text, "The key of the faction the country belongs to at the hour (faction#id, the recorded faction's id); the faction datasets file each faction's rows under this key");
pub const FACTION_NAME: ColumnSpec = ColumnSpec::new("faction-name", CellKind::Text, "The faction's name: the name the game stored for it; a faction the game names only through its content template is shown by its recorded id, marked as not named").label("Faction");

pub static FACTIONS: Descriptor = Descriptor {
    name: "wars.factions",
    version: 1,
    title: "Faction members",
    shape: Shape::Table,
    key: "The member country's TAG#slot; one row for every country a faction holds at the hour",
    columns: &[NAME, PAINT, ART, TAG, FACTION, FACTION_NAME],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A member whose country link or holder the recording does not give is not shown and is counted, and the table says so; the hour is refused, naming why, while FactionMembers, CountryLinks or Factions is not complete or who holds each tag is not known",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &FACTIONS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::FactionMembers, columns: &["faction"], keyed: false },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
        Input { table: TableId::Factions, columns: &["name"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Factions::new(), facts, DATASET.inputs),
};

const MEMBERS_AT: usize = 2;
const LINKS_AT: usize = 3;
const FACTIONS_AT: usize = 4;
pub const UNNAMED: &str = "The game names this faction only through its content template, which the recording's facts do not hold, so it is shown by its id";
const NO_ROW: &str = "Factions holds no row for this faction at this hour, so it is shown by its id";
const NOT_TEXT: &str = "The faction's recorded name is not text";

pub fn key(faction: u64) -> String {
    format!("faction#{faction}")
}

pub fn faction_name(faction: u64, stored: Option<&[u8]>, row: bool) -> TextValue {
    let shown = |why: &str| match Text::new(format!("Faction {faction}")) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    };
    match stored.filter(|name| !name.is_empty()) {
        Some(name) => std::str::from_utf8(name).ok().and_then(|name| Text::new(name).ok()).map_or_else(|| shown(NOT_TEXT), TextValue::Known),
        None if row => shown(UNNAMED),
        None => shown(NO_ROW),
    }
}

pub fn text(key: &str) -> Cell {
    Text::new(key).map_or(Cell::Empty, |text| Cell::Text(TextValue::Known(text)))
}

pub fn unplaced(count: usize) -> Population {
    let refused = match count {
        0 => None,
        1 => Some(reason("1 faction member is not shown: the recording gives no country link or holder for it at this hour")),
        n => Some(reason(&format!("{n} faction members are not shown: the recording gives no country link or holder for them at this hour"))),
    };
    Population { refused, unplaced: 0, breakdown: None }
}

pub fn columns(descriptor: &Descriptor) -> Vec<Column> {
    descriptor.columns.iter().map(|c| Column::new(c.key, c.label)).collect()
}

pub fn link(links: &In<'_>, canonical: usize, raw: u32) -> Option<u32> {
    let row = links.find(u128::from(raw)).filter(|_| raw != 0)?;
    links.number(canonical, row).and_then(|slot| u32::try_from(slot).ok())
}

pub struct Factions {
    shown: Shown<u32>,
    faction: usize,
    canonical: usize,
    name: usize,
    refused: bool,
}

impl Default for Factions {
    fn default() -> Self {
        Self::new()
    }
}

impl Factions {
    pub fn new() -> Self {
        Self {
            shown: Shown::new(columns(&FACTIONS)),
            faction: fold::column(TableId::FactionMembers, "faction"),
            canonical: fold::column(TableId::CountryLinks, "canonical_slot"),
            name: fold::column(TableId::Factions, "name"),
            refused: false,
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

impl Fold for Factions {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let (members, links, factions) = (at.input(MEMBERS_AT), at.input(LINKS_AT), at.input(FACTIONS_AT));
        let inputs = [(&members, TableId::FactionMembers), (&links, TableId::CountryLinks), (&factions, TableId::Factions)];
        if let Some((table, id)) = inputs.iter().find(|(table, _)| !table.complete()) {
            if !self.refused || inputs.iter().any(|(table, _)| table.moved) {
                self.refuse(&format!("Faction memberships are not known at this hour: {}", table.refusal(*id)));
            }
            return;
        }
        if let Some(why) = held.holding().refused() {
            let why = format!("Faction memberships are not known at this hour: {why}");
            if self.shown.shown().missing.as_deref() != Some(why.as_str()) {
                self.refuse(&why);
            }
            return;
        }
        let quiet = inputs.iter().all(|(table, _)| table.quiet() && !table.moved) && !held.whole() && !held.renamed() && held.changed().is_empty();
        if quiet && !self.refused {
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        let mut rows: BTreeMap<u32, (RowKey, Vec<Cell>)> = BTreeMap::new();
        let mut lost = 0usize;
        for (row, raw) in members.rows() {
            let Some(faction) = members.number(self.faction, row).map(|id| id as u64).filter(|&id| id != 0) else { continue };
            let Some(country) = link(&links, self.canonical, raw as u32).and_then(|slot| Some((slot, held.country(slot)?))) else {
                lost += 1;
                continue;
            };
            let (slot, country) = country;
            let named = factions.find(u128::from(faction));
            let name = faction_name(faction, named.and_then(|at| factions.text(self.name, at)), named.is_some());
            let mut cells: Vec<Cell> = country.cells.to_vec();
            cells.extend([text(&key(faction)), Cell::Text(name)]);
            rows.insert(slot, (country.key.clone(), cells));
        }
        let gone: Vec<u32> = self.shown.ids().filter(|slot| !rows.contains_key(slot)).collect();
        for slot in gone {
            self.shown.remove(slot);
        }
        for (slot, (key, cells)) in rows {
            self.shown.set(slot, key, cells);
        }
        self.shown.populate(unplaced(lost));
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }
}

pub struct Membership<'s> {
    pub faction: String,
    pub name: TextValue,
    state: &'s State,
}

impl Membership<'_> {
    pub fn rows(&self) -> impl Iterator<Item = usize> + '_ {
        let t = &self.state.table;
        let column = t.column(FACTION.key);
        (0..t.len()).filter(move |&row| matches!(column.map(|c| t.cell(row, c)), Some(Cell::Text(TextValue::Known(k))) if k.as_str() == self.faction))
    }
}

pub fn of_country<'s>(members: &'s State, tag: &str) -> Result<Option<Membership<'s>>, String> {
    if let Some(why) = &members.missing {
        return Err(why.to_string());
    }
    let t = &members.table;
    let Some(row) = dataset::rows::holder(t, tag)? else {
        return match &members.population.refused {
            Some(why) => Err(format!("Whether {tag} is in a faction is not known at this hour: {}", why.as_str())),
            None => Ok(None),
        };
    };
    let cell = |key: &str| t.column(key).map(|c| t.cell(row, c));
    let Some(Cell::Text(TextValue::Known(faction))) = cell(FACTION.key) else {
        return Err("The faction members dataset holds no faction for this country".to_owned());
    };
    let name = match cell(FACTION_NAME.key) {
        Some(Cell::Text(name)) => name.clone(),
        _ => TextValue::NotRecorded(reason(NO_ROW)),
    };
    Ok(Some(Membership { faction: faction.as_str().to_owned(), name, state: members }))
}

pub fn labels(members: &State) -> Arc<State> {
    let t = &members.table;
    let mut out = Table::new(vec![Column::new(NAME.key, NAME.label)]);
    if let Some(why) = &members.missing {
        return Arc::new(State::with_missing(out, Arc::clone(why)));
    }
    let (faction, name) = (t.column(FACTION.key), t.column(FACTION_NAME.key));
    let mut seen: BTreeMap<String, Cell> = BTreeMap::new();
    for row in 0..t.len() {
        if let (Some(Cell::Text(TextValue::Known(key))), Some(name)) = (faction.map(|c| t.cell(row, c)), name.map(|c| t.cell(row, c))) {
            seen.entry(key.as_str().to_owned()).or_insert_with(|| name.clone());
        }
    }
    for (key, name) in seen {
        let _ = out.push(RowKey::new(key), vec![name]);
    }
    Arc::new(State::new(out))
}
