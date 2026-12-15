use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, label, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{DivisionEquipmentCountRow, TableId};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Format, Value};

use crate::equipment::{UNRESOLVED, coverage};
use crate::template::{self, count, partial, share};

pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country whose divisions these are, as world.countries shows it; expeditionary divisions count for the country that sent them").label("Country");
pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The template's name: its recorded name, or else its localisation key named through the recording's localisation, the owner's own key first").label("Template");
pub const COUNTER: ColumnSpec = ColumnSpec::new("counter", CellKind::Art, "The template's counter: its custom icon, or else its priority unit's icon, drawn from the installed game; empty when the recording names neither");
pub const DIVISIONS: ColumnSpec = ColumnSpec::new("divisions", CellKind::Value, "Divisions of the template the recorder counted for the country (DivisionEquipmentByTemplate.divisions)").label("Divisions").unit("Divisions");
pub const MANPOWER: ColumnSpec = ColumnSpec::new("manpower", CellKind::Value, "The divisions' manpower as a share of the manpower their template requires, in percentage points, five decimals").label("Manpower").unit("%").decimals(5);
pub const STRENGTH: ColumnSpec = ColumnSpec::new("strength", CellKind::Value, "The divisions' strength as a share of their maximum, in percentage points, five decimals").label("Strength").unit("%").decimals(5);
pub const FILL: ColumnSpec = ColumnSpec::new("fill", CellKind::Value, "Equipment the divisions hold of the types their template needs, each division capped at its own need, as a share of that need in percentage points, five decimals; partial while some divisions' equipment was not recorded").label("Equipment Fill").unit("%").decimals(5);
pub const SHORT: ColumnSpec = ColumnSpec::new("short", CellKind::Value, "Equipment types the divisions are short of; partial while some divisions' equipment was not recorded").label("Types Short").unit("Types");

pub const UNKNOWN: ColumnSpec = ColumnSpec::new("unknown", CellKind::Value, "Divisions of the template whose equipment was not read at the hour (DivisionEquipmentByTemplate.unknown)").label("Divisions Not Recorded").unit("Divisions");

pub const COLUMNS: [ColumnSpec; 9] = [COUNTRY, NAME, COUNTER, DIVISIONS, MANPOWER, STRENGTH, FILL, SHORT, UNKNOWN];

pub static TEMPLATE_EQUIPMENT: Descriptor = Descriptor {
    name: "land.template-equipment",
    version: 2,
    title: "Division equipment by template",
    shape: Shape::Table,
    key: "s<slot>/<template id>: one row for every template of which the recorder counted divisions for a country a slot holds; counted for the owner, expeditionary divisions for the country that sent them",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A figure the recording does not hold is not recorded with its reason, never zero; equipment fill and types short are partial while some divisions' equipment was not recorded or some division's country has no recorded link. A country no slot holds is counted as not placed; the hour is refused, naming why, while DivisionEquipmentCounts or DivisionEquipmentByTemplate is not complete or who holds each tag is not known",
};

const ROSTER: usize = 2;
const ICONS: usize = 3;
const COUNTS: usize = 4;
const BY_TEMPLATE: usize = 5;

const NO_UNKNOWN: &str = "Divisions whose equipment was not read were not counted";
const ROW_FIELDS: [&str; 10] = ["divisions", "unknown", "types_short", "manpower", "required", "hp", "hp_max", "needed", "held", "need_missing"];

pub static DATASET: Dataset = Dataset {
    descriptor: &TEMPLATE_EQUIPMENT,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::DivisionTemplates, columns: &template::NAME_FIELDS, keyed: true },
        Input { table: TableId::DivisionTemplateIcons, columns: &template::ICON_FIELDS, keyed: true },
        Input { table: TableId::DivisionEquipmentCounts, columns: &["unresolved"], keyed: true },
        Input { table: TableId::DivisionEquipmentByTemplate, columns: &ROW_FIELDS, keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(TemplateEquipment::new(Arc::clone(&facts.names)), facts, DATASET.inputs),
};

pub const UNPLACED: &str = "Some templates' division equipment is not listed because their country is not known at this hour";
const NO_DIVISIONS: &str = "Divisions not recorded";
const NO_MANPOWER: &str = "Manpower not recorded";
const NO_STRENGTH: &str = "Strength not recorded";
const NO_FILL: &str = "Equipment fill not recorded";
const NO_SHORT: &str = "Types short not recorded";

fn owned(key: u128) -> Option<(u32, u64)> {
    (((key >> 64) & 0xff) as u8 == DivisionEquipmentCountRow::OWNER).then_some(((key >> 72) as u32, key as u64))
}

pub struct TemplateEquipment {
    names: Arc<Names>,
    shown: Shown<u128>,
    by_slot: HashMap<u32, BTreeSet<u128>>,
    by_template: HashMap<u64, BTreeSet<u128>>,
    unplaced: BTreeSet<u128>,
    look: template::Look,
    unresolved: usize,
    figures: [usize; 10],
    refused: bool,
    seen: u64,
}

impl TemplateEquipment {
    pub fn new(names: Arc<Names>) -> Self {
        let columns = COLUMNS.iter().map(|c| match c.key {
            "manpower" | "strength" | "fill" => Column::new(c.key, c.label).format(Format::Progress),
            _ if matches!(c.kind, CellKind::Value) => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        });
        Self {
            names,
            shown: Shown::new(columns.collect()),
            by_slot: HashMap::new(),
            by_template: HashMap::new(),
            unplaced: BTreeSet::new(),
            look: template::Look::default(),
            unresolved: fold::column(TableId::DivisionEquipmentCounts, "unresolved"),
            figures: ROW_FIELDS.map(|f| fold::column(TableId::DivisionEquipmentByTemplate, f)),
            refused: false,
            seen: u64::MAX,
        }
    }

    fn index(&mut self, key: u128, present: bool) {
        let Some((slot, template)) = owned(key) else { return };
        if present {
            self.by_slot.entry(slot).or_default().insert(key);
            self.by_template.entry(template).or_default().insert(key);
            return;
        }
        drop_from(&mut self.by_slot, slot, key);
        drop_from(&mut self.by_template, template, key);
    }

    fn row(&mut self, key: u128, held: &Holders, at: &Hour<'_>) {
        let Some((slot, template)) = owned(key) else { return };
        let by = at.input(BY_TEMPLATE);
        let Some(row) = by.find(key) else {
            self.unplaced.remove(&key);
            return self.shown.remove(key);
        };
        let Some(country) = held.holding().held(slot).then(|| held.country(slot)).flatten() else {
            self.unplaced.insert(key);
            return self.shown.remove(key);
        };
        self.unplaced.remove(&key);
        let (roster, icons, counts) = (at.input(ROSTER), at.input(ICONS), at.input(COUNTS));
        let number = |at: usize| by.number(self.figures[at], row);
        let unresolved = counts.find(super::templates::count_key(slot, replay_data::rows::DivisionEquipmentCountRow::OWNER)).and_then(|row| counts.number(self.unresolved, row)).unwrap_or(0) != 0;
        let why = coverage(number(1)).or_else(|| unresolved.then(|| UNRESOLVED.to_owned()));
        let need_missing = by.text(self.figures[9], row).filter(|bytes| !bytes.is_empty()).map(|bytes| String::from_utf8_lossy(bytes).into_owned());
        let needed = number(7);
        let fill = share(number(8), needed, reason(need_missing.as_deref().unwrap_or(NO_FILL)));
        let short = if needed.is_some() { count(number(2), reason(NO_SHORT)) } else { Value::NotRecorded(reason(need_missing.as_deref().unwrap_or(NO_SHORT))) };
        let divisions = partial(count(number(0), label(NO_DIVISIONS)), unresolved.then_some(UNRESOLVED));
        let name = self.look.name(&self.names, template::tag(held, slot), &roster, template);
        let counter = self.look.counter(&icons, template);
        let cells = vec![
            country.cells[3].clone(),
            Cell::Text(name),
            counter.map_or(Cell::Empty, Cell::Art),
            Cell::Value(divisions),
            Cell::Value(share(number(3), number(4), label(NO_MANPOWER))),
            Cell::Value(share(number(5), number(6), label(NO_STRENGTH))),
            Cell::Value(partial(fill, why.as_deref())),
            Cell::Value(partial(short, why.as_deref())),
            Cell::Value(count(number(1), reason(NO_UNKNOWN))),
        ];
        self.shown.set(key, RowKey::new(format!("s{slot}/{template}")), cells);
    }

    fn population(&self) -> Population {
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        Population { refused: (unplaced > 0).then(|| reason(UNPLACED)), unplaced, breakdown: None }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.unplaced.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

fn drop_from<K: std::hash::Hash + Eq>(map: &mut HashMap<K, BTreeSet<u128>>, at: K, key: u128) {
    if let Some(set) = map.get_mut(&at) {
        set.remove(&key);
        if set.is_empty() {
            map.remove(&at);
        }
    }
}

fn keys(input: &In<'_>) -> impl Iterator<Item = u128> {
    input.touched().into_iter().chain(input.deleted().iter().copied()).map(|(_, key)| key)
}

impl Fold for TemplateEquipment {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, counts, by) = (at.input(0), at.input(COUNTS), at.input(BY_TEMPLATE));
        let mut dirty: BTreeSet<u128> = BTreeSet::new();
        if by.whole {
            self.by_slot.clear();
            self.by_template.clear();
            for (_, key) in by.rows() {
                self.index(key, true);
            }
        } else {
            for &(_, key) in by.deleted() {
                self.index(key, false);
                dirty.insert(key);
            }
            for (_, key) in by.touched() {
                self.index(key, true);
                dirty.insert(key);
            }
        }
        let why = holding.refused().cloned().or_else(|| {
            [(counts, TableId::DivisionEquipmentCounts), (by, TableId::DivisionEquipmentByTemplate)].into_iter().find(|(table, _)| !table.complete()).map(|(table, _)| table.refused("Division equipment was"))
        });
        if let Some(why) = why {
            if !self.refused || counts.moved || by.moved || holders.moved {
                self.refuse(&why);
            }
            return;
        }
        let moved = |input: usize| {
            let table = at.input(input);
            table.whole || table.moved
        };
        let all = self.refused || [ROSTER, ICONS, COUNTS, BY_TEMPLATE].into_iter().any(moved) || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if all {
            dirty.extend(self.by_slot.values().flatten().copied());
            dirty.extend(self.shown.ids());
            dirty.extend(self.unplaced.iter().copied());
        } else {
            for template in keys(&at.input(ROSTER)).chain(keys(&at.input(ICONS))) {
                dirty.extend(self.by_template.get(&(template as u64)).into_iter().flatten().copied());
            }
            for key in keys(&counts) {
                if (key & 0xff) as u8 == DivisionEquipmentCountRow::OWNER {
                    dirty.extend(self.by_slot.get(&((key >> 8) as u32)).into_iter().flatten().copied());
                }
            }
        }
        for key in dirty {
            self.row(key, held, at);
        }
        let population = self.population();
        self.shown.populate(population);
    }

    fn gap(&mut self, why: &str) {
        self.seen = u64::MAX;
        self.by_slot.clear();
        self.by_template.clear();
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
