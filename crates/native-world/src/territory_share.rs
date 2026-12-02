use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, Input, Seed, Stored};
use dataset::parts::{self, Row, VALUE};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::{TableId, TerritoryTotalRow};
use views::breakdown::{self, Look, Part};
use views::{Beside, Family, Options, Program, Read, View};
use widget_breakdown::{BreakdownModel, Form, Who};
use widget_core::model::{Cell, Column, Valid};
use widget_core::{Fixed, Format, TextValue, Value};

pub const WORLD: &str = "world";
pub const UNHELD: &str = "unheld";
const WORLD_SLOT: u32 = TerritoryTotalRow::WORLD;

const STATES: ColumnSpec = ColumnSpec::new(VALUE, CellKind::Value, "States controlled: by the country on a part, by the whole world on the whole").label("States controlled").unit("states");

const COLUMNS: [ColumnSpec; 8] = parts::columns(STATES);

pub static TERRITORY_SHARE: Descriptor = Descriptor {
    name: "world.territory-share",
    version: 1,
    title: "Territory share of the world",
    shape: Shape::Table,
    key: "A parts table with one owner, the world (owner world): its whole is the recording's whole-world row, and each part is one country by its holder slot (part TAG#slot, or #slot while no tag names the slot)",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A count the recording does not hold is not recorded, the world's as well as a country's; a country without a row has no part, never zero; a slot no tag names keeps its part with the reason it has no name; the hour is refused, naming why, while TerritoryTotals is not complete",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &TERRITORY_SHARE,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::TerritoryTotals, columns: &["controlled_states"], keyed: false }],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(TerritoryShare::new(), facts, DATASET.inputs),
};

pub const NO_TAG: &str = "No tag names this country at this hour";
const TAGS_UNKNOWN: &str = "Country tags are not known at this hour";
const NOT_RECORDED: &str = "The count of states controlled was not recorded at this hour";
const WORLD_NOT_RECORDED: &str = "The world's count of states controlled was not recorded at this hour";
const NO_WORLD: &str = "TerritoryTotals holds no whole-world row at this hour";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Id {
    World,
    Country(u32),
}

pub struct TerritoryShare {
    shown: Shown<Id>,
    values: BTreeMap<u32, Option<i64>>,
    field: usize,
    seen: u64,
    names: Names,
    refused: bool,
}

#[derive(Clone, Default, PartialEq)]
struct Names {
    blind: Option<String>,
    unknown: Option<String>,
}

impl Default for TerritoryShare {
    fn default() -> Self {
        Self::new()
    }
}

fn states(value: Option<i64>, missing: &str) -> Value {
    value.map_or_else(|| Value::NotRecorded(reason(missing)), |v| Value::known(Fixed::integer(i128::from(v))))
}

impl TerritoryShare {
    pub fn new() -> Self {
        let columns = COLUMNS.iter().map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        });
        Self { shown: Shown::new(columns.collect()), values: BTreeMap::new(), field: fold::column(TableId::TerritoryTotals, "controlled_states"), seen: u64::MAX, names: Names::default(), refused: false }
    }

    fn row(&mut self, slot: u32, held: &Holders) {
        if slot == WORLD_SLOT {
            let value = match self.values.get(&WORLD_SLOT) {
                Some(&value) => states(value, WORLD_NOT_RECORDED),
                None => Value::NotRecorded(reason(NO_WORLD)),
            };
            let row = Row { owner: WORLD, parent: None, part: None, name: TextValue::from_option(Some("World"), reason(NO_WORLD)), paint: None, art: None, value, composition: None };
            self.shown.set(Id::World, row.key(), row.cells());
            return;
        }
        let Some(&value) = self.values.get(&slot) else {
            self.shown.remove(Id::Country(slot));
            return;
        };
        let country = self.names.blind.is_none().then(|| held.country(slot)).flatten();
        let (part, name, paint, art) = match country {
            Some(country) => {
                let name = match &country.cells[0] {
                    Cell::Text(name) => name.clone(),
                    _ => TextValue::NotRecorded(reason(NO_TAG)),
                };
                let paint = match country.cells[1] {
                    Cell::Paint(paint) => Some(paint),
                    _ => None,
                };
                let art = match &country.cells[2] {
                    Cell::Art(art) => Some(art.clone()),
                    _ => None,
                };
                (country.key.as_str().to_owned(), name, paint, art)
            }
            None => (format!("#{slot}"), TextValue::NotRecorded(reason(self.names.blind.as_deref().or(self.names.unknown.as_deref()).unwrap_or(NO_TAG))), None, None),
        };
        let row = Row { owner: WORLD, parent: None, part: Some(&part), name, paint, art, value: states(value, NOT_RECORDED), composition: None };
        self.shown.set(Id::Country(slot), row.key(), row.cells());
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

impl Fold for TerritoryShare {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let table = at.input(2);
        if !table.complete() {
            if !self.refused || table.moved {
                self.refuse(&format!("Territory totals are not known at this hour: {}", table.refusal(TableId::TerritoryTotals)));
            }
            return;
        }
        let names = Names { blind: holding.refused().map(str::to_owned), unknown: holding.unresolved().map(|why| format!("{TAGS_UNKNOWN}: {why}")) };
        let all = self.refused || table.whole || table.moved || held.renamed() || holding.version() != self.seen || names != self.names;
        self.seen = holding.version();
        self.names = names;
        let mut slots: BTreeSet<u32> = BTreeSet::new();
        if self.refused || table.whole || table.moved {
            self.values = table.rows().into_iter().map(|(row, key)| (key as u32, table.number(self.field, row))).collect();
        } else {
            for &(_, key) in table.deleted() {
                self.values.remove(&(key as u32));
                slots.insert(key as u32);
            }
            for (row, key) in table.touched() {
                let value = table.number(self.field, row);
                if self.values.insert(key as u32, value) != Some(value) {
                    slots.insert(key as u32);
                }
            }
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if all {
            let gone: Vec<Id> = self.shown.ids().filter(|id| matches!(id, Id::Country(slot) if !self.values.contains_key(slot))).collect();
            for id in gone {
                self.shown.remove(id);
            }
            slots.extend(self.values.keys().copied());
            slots.insert(WORLD_SLOT);
        }
        for slot in slots {
            self.row(slot, held);
        }
    }

    fn gap(&mut self, why: &str) {
        self.values.clear();
        self.seen = u64::MAX;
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

const UNHELD_NAME: &str = "Held by no country";
const SHARE_LOOK: Look = Look::world("Controlled", NO_WORLD).unit("states");

pub fn share(state: &State, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let mut parts = breakdown::read(&SHARE_LOOK, &Options::defaults(&[]), state)?;
    let mut known: Vec<(Fixed, usize, Part)> = Vec::new();
    let mut unread: Vec<Part> = Vec::new();
    for (at, part) in parts.parts.into_iter().enumerate() {
        match part.value.exact() {
            Some(n) if n.is_zero() => {}
            Some(n) => known.push((n, at, part)),
            None => unread.push(part),
        }
    }
    known.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut held = Fixed::integer(0);
    let mut ordered = Vec::with_capacity(known.len() + unread.len() + 1);
    for (n, _, part) in known {
        held = held.checked_add(n).map_err(|_| "The territory held does not fit a number the breakdown can show".to_owned())?;
        ordered.push(part);
    }
    if let (Some(world), true) = (parts.whole.exact(), unread.is_empty()) {
        let left = world.checked_sub(held).map_err(|_| "The territory no country holds does not fit a number the breakdown can show".to_owned())?;
        if left > Fixed::integer(0) {
            ordered.push(Part {
                key: UNHELD.to_owned(),
                who: Who::unpainted(TextValue::from_option(Some(UNHELD_NAME), reason(NO_WORLD))),
                value: Value::known(left),
                note: None,
                children: Vec::new(),
            });
        }
    }
    ordered.extend(unread);
    parts.parts = ordered;
    breakdown::build(&SHARE_LOOK, Form::Parts, parts, hour)
}

fn project(_: &Options, state: &State, _: &views::Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    share(state, hour)
}

pub static SHARE: View = View {
    kind: "territory",
    view: "share",
    title: "Territory",
    group: "World",
    label: "Share",
    family: Family::Breakdown,
    reads: &[Read { dataset: &TERRITORY_SHARE, params: &[] }],
    options: &[],
    choose: None,
    program: Program::Breakdown(project),
};
