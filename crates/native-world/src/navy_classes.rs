use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::catalogue::PART;
use dataset::definitions::Definitions;
use dataset::factories::columns;
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{ART, COMPOSITION, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, PAINT, ParamSpec, Shape, Shown, State, TAG};
use replay_data::rows::TableId;
use views::{Family, OptionKind, OptionSpec, Options, Param, Program, Read, View};
use widget_models::bars::{Bind, Parts};
use widget_data::model::{Cell, Column, Paint};
use widget_data::{Fixed, Format, NumberFormat, Reason, TextValue, Value};

use crate::air_force_parts::{Part, localised_label, sort_parts, split};

pub const SHIPS: ColumnSpec = ColumnSpec::new("ships", CellKind::Value, "The chosen navy measure, ships or current hull strength (HP, in hundred-thousandths), counted for the chosen country: the one holding the fleet, or the one the fleet is assigned to").label("Ships").unit("Ships");

pub const GROUPING_PARAM: ParamSpec = ParamSpec {
    name: "grouping",
    choices: &["class", "type"],
    default: "class",
    meaning: "Whether a part is one ship class or one role, the recorded content's unit categories of the class",
};

pub const GROUPING: OptionSpec = OptionSpec {
    name: "grouping",
    label: "Group By",
    kind: OptionKind::Choice { choices: &[("class", "Ship Class"), ("type", "Role")], default: "class" },
};

const MIX_PARAMS: &[(&str, Param)] = &[crate::navy::PARAMS[0], crate::navy::PARAMS[1], (GROUPING_PARAM.name, Param::Option(GROUPING.name))];
const MIX_OPTIONS: &[OptionSpec] = &[crate::navy::MEASURE, crate::navy::OWNERSHIP, GROUPING, views::common::TOP, views::common::FOLLOW, views::common::COUNTRIES, views::chart::MIX_CHART[0], views::chart::MIX_CHART[1], views::chart::LEGEND, views::chart::HIDDEN];

pub static NAVY_CLASSES: Descriptor = Descriptor {
    name: "naval.navy-classes",
    version: 1,
    title: "Navy mix by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every slot holding a tag that the recording holds navy totals for at the hour",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        SHIPS,
        COMPOSITION,
        ColumnSpec::new(PART, CellKind::Value, "The chosen measure for one ship class, or for one role (the classes sharing the recorded content's unit categories, named by each category joined with \" / \"), labelled from the recording's own localisation; classes without a recorded spelling, and classes whose role the content does not give, remain separate; columns are ordered by the recording's sub-unit content order")
            .unit("Ships")
            .family()
            .words(part_words),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[crate::navy::MEASURE_PARAM, crate::navy::OWNERSHIP_PARAM, GROUPING_PARAM],
    missing: "A ship count the recording does not hold is not recorded, never zero; a country whose class breakdown is absent, incomplete or does not reconcile with its total keeps its total and holds why in its composition cell; a class token without a recorded spelling stays separate; the hour is refused, naming why, while NavyTotals is not complete or who holds each tag is not known",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &NAVY_CLASSES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::NavyTotals, columns: &["roster_ships", "roster_strength_raw", "logical_ships", "logical_strength_raw"], keyed: false },
        Input { table: TableId::NavyClasses, columns: &["ships", "strength_raw"], keyed: false },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |instance, facts| {
        let strength = instance.params.get(crate::navy::MEASURE_PARAM.name) == Some("strength");
        let logical = instance.params.get(crate::navy::OWNERSHIP_PARAM.name) == Some("logical");
        let by_role = instance.params.get(GROUPING_PARAM.name) == Some("type");
        fold::lent(NavyClasses::new(facts, strength, u8::from(logical), by_role), facts, DATASET.inputs)
    },
};

pub static MIX: View = View {
    kind: "navy-size",
    view: "mix",
    title: "Navy Size",
    group: "Navy",
    label: "Mix",
    family: Family::Bars,
    reads: &[Read { dataset: &NAVY_CLASSES, params: MIX_PARAMS }],
    options: MIX_OPTIONS,
    choose: None,
    program: Program::Bars(mix),
};

fn mix(o: &Options) -> Bind {
    let m = crate::navy::measured(o);
    Bind { summed: true, detail: Some(Arc::from(crate::navy::DETAIL)), label: Some(Arc::from(m.label)), unit: Some(Arc::from(m.unit)), ..views::common::mixed(Bind::shares(SHIPS.key, Parts::Prefix(PART.into())), o) }
}

const NOT_COUNTED: &str = "The ships of a class were not recorded at this hour";
const NO_TOTAL: &str = "The ship count was not recorded at this hour";
const NO_STRENGTH: &str = "The hull strength was not recorded at this hour";
const TOO_LARGE: &str = "The hull strength is too large to show";
const UNPLACED_WHY: &str = "Some navy totals could not be placed on a country because who holds a tag is not known at this hour";
pub(crate) const UNAVAILABLE: &str = "Ship class name unavailable";

fn part_words(key: &str) -> Option<String> {
    let part = key.strip_prefix(PART)?;
    (part.starts_with(":role/") || part.starts_with(":ship/")).then(|| UNAVAILABLE.to_owned())
}
pub(crate) const ROLE_JOIN: &str = " / ";
const FIGURES: usize = 4;

fn role_label(names: &Names, keys: &[String]) -> String {
    let named: Vec<String> = keys
        .iter()
        .map(|key| match names.get(key) {
            Ok(Some(name)) if !name.is_empty() => name,
            Ok(_) => key.clone(),
            Err(_) => UNAVAILABLE.to_owned(),
        })
        .collect();
    named.join(ROLE_JOIN)
}

fn decode_class_key(key: u128) -> (u32, u8, u32) {
    ((key >> 40) as u32, (key >> 32) as u8, key as u32)
}

fn format(strength: bool) -> Format {
    if strength { Format::Number(NumberFormat::new(2)) } else { Format::Integer }
}

fn head(strength: bool) -> Vec<Column> {
    columns(&NAVY_CLASSES).into_iter().map(|c| if &*c.key == SHIPS.key { c.format(format(strength)) } else { c }).collect()
}

pub struct NavyClasses {
    strength: bool,
    by_role: bool,
    side: u8,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    seen: u64,
    shown: Shown<u32>,
    totals: HashMap<u32, Option<i64>>,
    mix: HashMap<u32, BTreeMap<u32, Option<i64>>>,
    resolved: HashMap<u32, Arc<Part>>,
    parts: Vec<Arc<Part>>,
    index: HashMap<String, usize>,
    total: usize,
    ships: usize,
    literal: usize,
    refused: bool,
    mix_refused: Option<String>,
    unplaced: Option<(u32, Option<Reason>)>,
    incomplete: BTreeMap<u32, Arc<str>>,
}

impl NavyClasses {
    pub fn new(facts: &Facts, strength: bool, side: u8, by_role: bool) -> Self {
        Self::with_facts(Arc::clone(&facts.names), Arc::clone(&facts.definitions), strength, side, by_role)
    }

    fn with_facts(names: Arc<Names>, definitions: Arc<Definitions>, strength: bool, side: u8, by_role: bool) -> Self {
        let total = match (strength, side) {
            (false, 0) => "roster_ships",
            (true, 0) => "roster_strength_raw",
            (false, _) => "logical_ships",
            (true, _) => "logical_strength_raw",
        };
        Self {
            strength,
            by_role,
            side,
            names,
            definitions,
            seen: u64::MAX,
            shown: Shown::compact(head(strength)),
            totals: HashMap::new(),
            mix: HashMap::new(),
            resolved: HashMap::new(),
            parts: Vec::new(),
            index: HashMap::new(),
            total: fold::column(TableId::NavyTotals, total),
            ships: fold::column(TableId::NavyClasses, if strength { "strength_raw" } else { "ships" }),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            refused: false,
            mix_refused: None,
            unplaced: None,
            incomplete: BTreeMap::new(),
        }
    }

    fn part(&mut self, token: u32, tokens: &In<'_>) -> Arc<Part> {
        if let Some(part) = self.resolved.get(&token) {
            return Arc::clone(part);
        }
        let spelling = tokens
            .find(u128::from(token))
            .and_then(|slot| tokens.text(self.literal, slot))
            .filter(|bytes| !bytes.is_empty())
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .filter(|spelling| !spelling.starts_with(':'));
        let part = Arc::new(match spelling {
            Some(spelling) => {
                let unit = self.definitions.sub_unit(spelling).ok().flatten().filter(|unit| unit.naval == Ok(true));
                let order = unit.as_ref().and_then(|unit| unit.naval_order);
                match (self.by_role, unit.map(|unit| unit.role)) {
                    (false, _) => Part { key: format!("class:{spelling}"), label: localised_label(&self.names, spelling, UNAVAILABLE), order },
                    (true, Some(Ok(role))) => Part { key: format!("type:{}", role.mask), label: role_label(&self.names, &role.names), order },
                    (true, _) => Part { key: format!(":role/{spelling}"), label: UNAVAILABLE.to_owned(), order: None },
                }
            }
            None => Part { key: format!(":ship/{token}"), label: UNAVAILABLE.to_owned(), order: None },
        });
        self.resolved.insert(token, Arc::clone(&part));
        part
    }

    fn part_set(&mut self, holders: &Holders, tokens: &In<'_>) -> Vec<Arc<Part>> {
        let class_tokens: Vec<u32> = self
            .mix
            .iter()
            .filter(|(slot, _)| self.totals.contains_key(slot) && holders.holding().held(**slot))
            .flat_map(|(_, held)| held.keys().copied())
            .collect();
        let mut keys: BTreeMap<String, Arc<Part>> = BTreeMap::new();
        for token in class_tokens {
            let part = self.part(token, tokens);
            match keys.get(&part.key) {
                Some(held) if part.order.is_none_or(|order| held.order.is_some_and(|first| first <= order)) => {}
                _ => {
                    keys.insert(part.key.clone(), part);
                }
            }
        }
        let mut out: Vec<Arc<Part>> = keys.into_values().collect();
        sort_parts(&mut out);
        out
    }

    fn format(&self) -> Format {
        format(self.strength)
    }

    fn head(&self) -> Vec<Column> {
        head(self.strength)
    }

    fn columns(&self) -> Vec<Column> {
        let mut out = self.head();
        for (i, part) in self.parts.iter().enumerate() {
            let slot = part.order.unwrap_or(i as u32);
            out.push(Column::new(format!("{PART}{}", part.key), part.label.as_str()).format(self.format()).paint(Paint::Series(u8::try_from(slot % 256).unwrap_or(0))));
        }
        out
    }

    fn figure(&self, value: Option<i64>, missing: Option<&str>) -> Cell {
        if !self.strength {
            return count(value, missing, None);
        }
        match value.map(|raw| Fixed::from_i64(raw, crate::navy::DECIMALS)) {
            Some(Ok(fixed)) => Cell::Value(Value::known(fixed)),
            Some(Err(_)) => Cell::Value(Value::NotRecorded(reason(TOO_LARGE))),
            None => Cell::Value(Value::NotRecorded(reason(missing.unwrap_or(NO_STRENGTH)))),
        }
    }

    fn unplaced(&self, holders: &Holders) -> (u32, Option<Reason>) {
        let count = u32::try_from(self.totals.keys().filter(|&&slot| !holders.holding().held(slot)).count()).unwrap_or(u32::MAX);
        (count, holders.holding().unresolved().map(|_| reason(UNPLACED_WHY)))
    }

    fn population(&self) -> Population {
        let (unplaced, refused) = self.unplaced.clone().unwrap_or_default();
        let breakdown = match (&self.mix_refused, self.parts.is_empty()) {
            (Some(why), _) => Some(reason(why)),
            (None, true) => self.incomplete.values().next().map(|why| reason(why)),
            (None, false) => None,
        };
        Population { refused, unplaced, breakdown }
    }

    fn row(&mut self, slot: u32, whole: bool, holders: &Holders, tokens: &In<'_>) {
        let total = self.totals.get(&slot).copied();
        let (Some(total), Some(country)) = (total, holders.country(slot)) else {
            self.shown.remove(slot);
            self.incomplete.remove(&slot);
            return;
        };
        let missing = total.is_none().then_some(if self.strength { NO_STRENGTH } else { NO_TOTAL });
        let groups = self.parts.len();
        let (values, parts_missing): (Vec<Option<i64>>, Option<&str>) = match &self.mix_refused {
            Some(why) => (Vec::new(), total.map(|_| why.as_str())),
            None => {
                let mix: Vec<(u32, Option<i64>)> = self.mix.get(&slot).into_iter().flatten().map(|(&token, &value)| (token, value)).collect();
                let mut held = Vec::with_capacity(mix.len());
                for (token, value) in mix {
                    let part = self.part(token, tokens);
                    if let Some(&at) = self.index.get(&part.key) {
                        held.push((at, value));
                    }
                }
                split(total, &held, groups, NOT_COUNTED)
            }
        };
        let mut cells: Vec<Cell> = Vec::with_capacity(FIGURES + 2 + groups);
        cells.push(self.figure(total, missing));
        cells.push(parts_missing.map_or(Cell::Empty, |why| Cell::Text(TextValue::NotRecorded(reason(why)))));
        for i in 0..groups {
            cells.push(self.figure(values.get(i).copied().flatten(), parts_missing.or(missing)));
        }
        match parts_missing {
            Some(why) => {
                self.incomplete.insert(slot, Arc::from(why));
            }
            None => {
                self.incomplete.remove(&slot);
            }
        }
        if whole || !self.shown.has(slot) {
            cells.splice(0..0, country.cells.iter().cloned());
            self.shown.set(slot, country.key.clone(), cells);
        } else {
            for (column, cell) in (FIGURES..).zip(cells) {
                self.shown.set_cell(slot, column, cell);
            }
        }
    }
}

impl Fold for NavyClasses {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let (totals, classes_in, tokens) = (at.input(2), at.input(3), at.input(4));
        let rekeyed = held.changed();
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        let holders_moved = held.holding().version() != self.seen;
        self.seen = held.holding().version();
        let mut all = totals.whole || classes_in.whole || totals.moved || classes_in.moved || held.renamed();
        let mut shape = holders_moved || totals.whole || classes_in.whole || totals.moved || classes_in.moved;
        if totals.complete() {
            if self.refused || totals.whole || totals.moved {
                self.totals = totals.rows().into_iter().map(|(slot, key)| (key as u32, totals.number(self.total, slot))).collect();
            } else {
                for &(_, key) in totals.deleted() {
                    self.totals.remove(&(key as u32));
                    touched.insert(key as u32);
                    shape = true;
                }
                for (slot, key) in totals.touched() {
                    let value = totals.number(self.total, slot);
                    match self.totals.insert(key as u32, value) {
                        Some(old) if old == value => continue,
                        None => shape = true,
                        Some(_) => {}
                    }
                    touched.insert(key as u32);
                }
            }
        }
        if classes_in.complete() {
            if self.refused || self.mix_refused.is_some() || classes_in.whole || classes_in.moved {
                self.mix.clear();
                for (slot, key) in classes_in.rows() {
                    let (owner, ownership, class) = decode_class_key(key);
                    if ownership != self.side {
                        continue;
                    }
                    let value = classes_in.number(self.ships, slot);
                    self.mix.entry(owner).or_default().insert(class, value);
                }
            } else {
                for &(_, key) in classes_in.deleted() {
                    let (owner, ownership, class) = decode_class_key(key);
                    if ownership != self.side {
                        continue;
                    }
                    if let Some(entries) = self.mix.get_mut(&owner) {
                        entries.remove(&class);
                        if entries.is_empty() {
                            self.mix.remove(&owner);
                        }
                    }
                    touched.insert(owner);
                    shape = true;
                }
                for (slot, key) in classes_in.touched() {
                    let (owner, ownership, class) = decode_class_key(key);
                    if ownership != self.side {
                        continue;
                    }
                    let value = classes_in.number(self.ships, slot);
                    match self.mix.entry(owner).or_default().insert(class, value) {
                        Some(old) if old == value => continue,
                        None => shape = true,
                        Some(_) => {}
                    }
                    touched.insert(owner);
                }
            }
        }
        if tokens.whole || tokens.moved || !tokens.quiet() {
            self.resolved.clear();
            shape = true;
            all = true;
        }
        let why = held.holding().refused().map(str::to_owned).or_else(|| (!totals.complete()).then(|| format!("Navy totals are not known at this hour: {}", totals.refusal(TableId::NavyTotals))));
        if let Some(why) = why {
            if !self.refused || self.shown.missing() != Some(why.as_str()) {
                self.shown.clear();
                let head = self.head();
                self.shown.reset(head);
                self.shown.populate(Population::default());
                self.parts.clear();
                self.index.clear();
                self.incomplete.clear();
                self.unplaced = None;
                self.shown.refuse(Some(Arc::from(why)));
                self.refused = true;
            }
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            all = true;
            shape = true;
        }
        let mix_refused = (!classes_in.complete()).then(|| classes_in.refusal(TableId::NavyClasses)).or_else(|| (!tokens.complete()).then(|| tokens.refusal(TableId::LexicalTokens)));
        if mix_refused != self.mix_refused {
            self.mix_refused = mix_refused;
            all = true;
            shape = true;
        }
        if shape {
            let parts = if self.mix_refused.is_some() { Vec::new() } else { self.part_set(held, &tokens) };
            if parts != self.parts {
                self.index = parts.iter().enumerate().map(|(i, p)| (p.key.clone(), i)).collect();
                self.parts = parts;
                self.shown.clear();
                self.shown.reset(self.columns());
                all = true;
            }
        }
        if shape || holders_moved || self.unplaced.is_none() {
            self.unplaced = Some(self.unplaced(held));
        }
        if all {
            touched.extend(self.shown.ids());
            touched.extend(self.totals.keys().copied());
        }
        touched.extend(rekeyed);
        for slot in touched {
            self.row(slot, all || rekeyed.contains(&slot), held, &tokens);
        }
        let population = self.population();
        self.shown.populate(population);
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = NavyClasses::with_facts(Arc::clone(&self.names), Arc::clone(&self.definitions), self.strength, self.side, self.by_role);
        shown.clear();
        shown.reset(self.head());
        shown.populate(Population::default());
        shown.refuse(Some(Arc::from(why)));
        self.shown = shown;
        self.refused = true;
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
