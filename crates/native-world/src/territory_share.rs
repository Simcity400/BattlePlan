use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, Input, Seed, Stored};
use dataset::parts::{self, Row, VALUE};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::{TableId, TerritoryTotalRow};
use views::breakdown::{self, Look, Part, Setup};
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::{Beside, Family, OptionSpec, Options, Param, Program, Read, Side, View};
use widget_models::breakdown::{BreakdownModel, Form, Who};
use widget_data::model::{Cell, Column, Valid};
use widget_data::{Fixed, Format, TextValue, Value};

use crate::territory::{ALL_TOTAL_COLUMNS, MEASURE, MEASURE_PARAM, MeasureInfo, RULE, RULE_PARAM, info};
use crate::territory_breakdown::TERRITORY_REGIONS;

pub const WORLD: &str = "world";
pub const UNHELD: &str = "unheld";
pub(crate) const REST_OF_WORLD: &str = "~rest";
const WORLD_SLOT: u32 = TerritoryTotalRow::WORLD;

const STATES: ColumnSpec = ColumnSpec::new(VALUE, CellKind::Value, "Territory measure: by the country on a part, by the whole world on the whole").label("States Controlled").unit("States");

const COLUMNS: [ColumnSpec; 8] = parts::columns(STATES);

pub(crate) static TERRITORY_SHARE: Descriptor = Descriptor {
    name: "world.territory-share",
    version: 1,
    title: "Territory share of the world",
    shape: Shape::Table,
    key: "A parts table with one owner, the world (owner world): its whole is the recording's whole-world row, and each part is one country by its holder slot (part TAG#slot, or #slot while no tag names the slot)",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[MEASURE_PARAM, RULE_PARAM],
    missing: "A count the recording does not hold is not recorded, the world's as well as a country's; a country without a row has no part, never zero; a slot no tag names keeps its part with the reason it has no name; the hour is refused, naming why, while TerritoryTotals is not complete",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &TERRITORY_SHARE,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::TerritoryTotals, columns: &ALL_TOTAL_COLUMNS, keyed: false }],
    stored: Stored::Nothing,
    seed: Seed::HourBefore,
    series: false,
    open: |instance, facts| {
        let measure = instance.params.get(MEASURE_PARAM.name).unwrap_or("states");
        let rule = instance.params.get(RULE_PARAM.name).unwrap_or("controlled");
        fold::lent(TerritoryShare::for_measure(measure, rule), facts, DATASET.inputs)
    },
};

pub const NO_TAG: &str = "No tag names this country at this hour";
const TAGS_UNKNOWN: &str = "Country tags are not known at this hour";
const NO_WORLD: &str = "Territory for the whole world was not recorded at this hour";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Id {
    World,
    Country(u32),
}

pub(crate) struct TerritoryShare {
    shown: Shown<Id>,
    values: BTreeMap<u32, Option<i64>>,
    field: usize,
    meta: MeasureInfo,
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

fn count_value(value: Option<i64>, missing: &str) -> Value {
    value.map_or_else(|| Value::NotRecorded(reason(missing)), |v| Value::known(Fixed::integer(i128::from(v))))
}

impl TerritoryShare {
    pub fn new() -> Self {
        Self::for_measure("states", "controlled")
    }

    pub(crate) fn for_measure(measure: &str, rule: &str) -> Self {
        let meta = info(measure, rule);
        let columns = COLUMNS.iter().map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, meta.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        });
        Self {
            shown: Shown::new(columns.collect()),
            values: BTreeMap::new(),
            field: fold::column(TableId::TerritoryTotals, meta.field),
            meta,
            seen: u64::MAX,
            names: Names::default(),
            refused: false,
        }
    }

    fn row(&mut self, slot: u32, held: &Holders) {
        if slot == WORLD_SLOT {
            let value = match self.values.get(&WORLD_SLOT) {
                Some(&value) => count_value(value, self.meta.world_not_recorded),
                None => Value::NotRecorded(reason(NO_WORLD)),
            };
            let row = Row { owner: WORLD, parent: None, part: None, name: TextValue::from_option(Some("World"), reason(NO_WORLD)), paint: None, art: None, value, composition: None };
            self.shown.set(Id::World, row.key(), row.cells());
            return;
        }
        let Some(&value) = self.values.get(&slot).filter(|_| !held.vacant(slot)) else {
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
        let row = Row { owner: WORLD, parent: None, part: Some(&part), name, paint, art, value: count_value(value, self.meta.not_recorded), composition: None };
        self.shown.set(Id::Country(slot), row.key(), row.cells());
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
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
                self.refuse(&table.refused("Territory totals are"));
            }
            return;
        }
        let names = Names { blind: holding.refused().cloned().map(String::from), unknown: holding.unresolved().map(|why| format!("{TAGS_UNKNOWN}: {why}")) };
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

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }
}

const UNHELD_NAME: &str = "Held By No Country";
const REST_NAME: &str = "Rest Of The World";
const SHARE_OPTIONS: &[OptionSpec] = &[MEASURE, RULE, TOP, COUNTRIES, FOLLOW, breakdown::LABELS_ON_BAR];
const RING_OPTIONS: &[OptionSpec] = &[MEASURE, RULE, TOP, COUNTRIES, FOLLOW, breakdown::LABELS_ON_RING, breakdown::SHOW_LEGEND, views::chart::HIDDEN];
const MOSAIC_OPTIONS: &[OptionSpec] = &[MEASURE, RULE, TOP, COUNTRIES, FOLLOW, views::chart::LEGEND, views::chart::HIDDEN];
pub const TITLE: &str = "Territory";
pub const TERRITORY: &str = "Territory";

fn matches_chosen(part_key: &str, chosen: &[Arc<str>]) -> bool {
    chosen.iter().any(|want| part_key == &**want || part_key.split_once('#').is_some_and(|(tag, _)| tag == &**want))
}

fn neutral_part(key: &str, label: &str, value: Fixed) -> Part {
    let mut p = Part::new(key, Who::unpainted(TextValue::from_option(Some(label), reason(NO_WORLD))), Value::known(value));
    p.rest = true;
    p
}

pub fn share(state: &State, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    share_with(&Options::defaults(SHARE_OPTIONS), state, &Beside::NONE, hour)
}

fn regions(options: &Options, beside: &Beside<'_>) -> HashMap<String, Vec<Part>> {
    if options.choice(RULE.name) == "occupied" {
        return HashMap::new();
    }
    let Some(Side::Read(state)) = beside.of(&TERRITORY_REGIONS) else { return HashMap::new() };
    let meta = info(options.choice(MEASURE.name), options.choice(RULE.name));
    let look = Look::world(TITLE, meta.verb, NO_WORLD).unit(meta.unit);
    let Ok(read) = breakdown::read(&look, &Options::defaults(&[]), state) else { return HashMap::new() };
    read.parts.into_iter().map(|c| (c.key, c.children)).collect()
}

pub(crate) fn share_with(options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    project(Form::Parts, options, state, beside, hour)
}

fn project(form: Form, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    let meta = info(options.choice(MEASURE.name), options.choice(RULE.name));
    let look = Look::world(TITLE, meta.verb, NO_WORLD).unit(meta.unit);
    let mut parts = breakdown::read(&look, &Options::defaults(&[]), state)?;
    let mut by_region = regions(options, beside);

    let chosen = options.countries(COUNTRIES.name);
    let top = chosen.is_empty().then(|| options.count(TOP.name)).flatten();
    let mut known: Vec<(Fixed, usize, Part)> = Vec::new();
    let mut unread: Vec<Part> = Vec::new();
    for (at, mut part) in parts.parts.into_iter().enumerate() {
        if !chosen.is_empty() && !matches_chosen(&part.key, chosen) {
            continue;
        }
        if let Some(name) = part.who.name.text() {
            part.title = Some(format!("{} {TERRITORY}", name.as_str()));
        }
        part.children = by_region.remove(&part.key).unwrap_or_default();
        match part.value.exact() {
            Some(n) if n.is_zero() => {}
            Some(n) => known.push((n, at, part)),
            None => unread.push(part),
        }
    }
    known.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut ordered = Vec::with_capacity(known.len() + unread.len() + 1);
    if let Some(limit) = top {
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        let mut countries: Vec<(Fixed, usize, Part)> = known.into_iter().filter(|(_, _, p)| !p.key.starts_with('#')).collect();
        let follow = options.country(FOLLOW.name).map(Arc::<str>::from);
        let outside = follow.and_then(|tag| countries.iter().position(|(_, _, p)| matches_chosen(&p.key, std::slice::from_ref(&tag)))).filter(|&at| at >= limit);
        let held = outside.map(|at| countries.remove(at));
        let mut shown = Fixed::integer(0);
        for (n, _, part) in countries.into_iter().take(limit).chain(held) {
            shown = shown.checked_add(n).map_err(|_| "The territory held does not fit a number the breakdown can show".to_owned()).map_err(views::not_recorded)?;
            ordered.push(part);
        }
        match parts.whole.exact() {
            Some(world) => {
                let left = world.checked_sub(shown).map_err(|_| "The rest of the world does not fit a number the breakdown can show".to_owned()).map_err(views::not_recorded)?;
                if left > Fixed::integer(0) {
                    ordered.push(neutral_part(REST_OF_WORLD, REST_NAME, left));
                }
            }
            None => ordered.extend(unread),
        }
    } else {
        let mut held = Fixed::integer(0);
        for (n, _, part) in known {
            held = held.checked_add(n).map_err(|_| "The territory held does not fit a number the breakdown can show".to_owned()).map_err(views::not_recorded)?;
            ordered.push(part);
        }
        if let (Some(world), true) = (parts.whole.exact(), unread.is_empty()) {
            let left = world.checked_sub(held).map_err(|_| "The territory no country holds is too large to show".to_owned()).map_err(views::not_recorded)?;
            if left > Fixed::integer(0) {
                let (key, label) = if chosen.is_empty() { (UNHELD, UNHELD_NAME) } else { (REST_OF_WORLD, REST_NAME) };
                ordered.push(neutral_part(key, label, left));
            }
        }
        ordered.extend(unread);
    }
    parts.parts = ordered;
    let basis = format!("{}:{}:{:?}:{}", options.choice(MEASURE.name), options.choice(RULE.name), top, chosen.join(","));
    breakdown::build(&look, &Setup { form, basis: &basis, hierarchy: "country" }, options, parts, hour)
}

const BASE: View = View {
    kind: "territory",
    view: "share",
    title: "Territory",
    label: "Share",
    family: Family::Breakdown,
    reads: &[
        Read { dataset: &TERRITORY_SHARE, params: &[("measure", Param::Option("measure")), ("rule", Param::Option("rule"))] },
        Read { dataset: &TERRITORY_REGIONS, params: &[("measure", Param::Option("measure")), ("rule", Param::Choice { option: "rule", map: &[("owned", "owned")], otherwise: "controlled" })] },
    ],
    options: SHARE_OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Breakdown(|o, s, _, b, h| share_with(o, s, b, h))),
};

pub static SHARE: View = BASE;

pub static RING: View = View {
    view: "ring",
    label: "Ring",
    options: RING_OPTIONS,
    program: Program::Stamped(views::Stamped::Breakdown(|o, s, _, b, h| project(Form::Ring, o, s, b, h))),
    ..BASE
};

pub static MOSAIC: View = View {
    view: "mosaic",
    label: "Mosaic",
    options: MOSAIC_OPTIONS,
    program: Program::Stamped(views::Stamped::Breakdown(|o, s, _, b, h| project(Form::Mosaic, o, s, b, h))),
    ..BASE
};
