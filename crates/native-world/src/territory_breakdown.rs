use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, Input, Seed, Stored};
use dataset::parts::{self, Row, VALUE};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{TableId, TerritoryRegionTotalRow, TerritoryTotalRow};
use views::breakdown::{self, Look, NAMES_IN_RING, Part};
use views::common::COUNTRIES;
use views::{Beside, Family, OptionKind, OptionSpec, Options, Param, Program, Read, View};
use widget_breakdown::{BreakdownModel, Form};
use widget_core::model::{Cell, Column, Valid};
use widget_core::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

use crate::territory::{BREAKDOWN_RULE, BREAKDOWN_RULE_PARAM, MEASURE, MEASURE_PARAM, info};

pub const WORLD: &str = "world";
pub const UNHELD: &str = "~unheld";
pub const REGION_UNKNOWN: &str = "~region";
pub const UNREAD: &str = "~unread";

const NO_COUNTRY: u32 = TerritoryRegionTotalRow::NO_COUNTRY;
const NO_REGION: u32 = TerritoryRegionTotalRow::NO_REGION;
const WORLD_SLOT: u32 = TerritoryTotalRow::WORLD;

const STATES: ColumnSpec = ColumnSpec::new(VALUE, CellKind::Value, "States controlled, split across strategic regions by exact share of each state")
    .label("States controlled")
    .decimals(2)
    .unit("states");

const COLUMNS: [ColumnSpec; 8] = parts::columns(STATES);

pub static TERRITORY_REGIONS: Descriptor = Descriptor {
    name: "world.territory-regions",
    version: 1,
    title: "Territory by strategic region",
    shape: Shape::Table,
    key: "A parts table with one owner, the world (owner world): its whole is the world's territory, level 1 is each country by its holder slot (TAG#slot, #slot while unnamed, or ~unheld for land no country holds), and level 2 is each strategic region id (or ~region when unrecorded, or ~unread when reconciled from TerritoryTotals)",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[MEASURE_PARAM, BREAKDOWN_RULE_PARAM],
    missing: "The hour is refused, naming why, while TerritoryRegionTotals is not complete. Zero-territory regions are omitted. A state share that is not an exact decimal is shown to six decimals as partial. An unrecorded region count is reconciled against TerritoryTotals when complete, or else kept as not recorded with the country total as a lower bound. A region absent from the recording's definitions or localisation is named partial with its reason; an unnamed holder slot keeps its territory with the reason it has no name",
};

const REGION_COLUMNS: [&str; 10] = [
    "controlled_provinces",
    "controlled_victory_points",
    "controlled_area",
    "controlled_states",
    "controlled_states_denominator",
    "owned_provinces",
    "owned_victory_points",
    "owned_area",
    "owned_states",
    "owned_states_denominator",
];

const TOTAL_COLUMNS: [&str; 8] = [
    "controlled_states",
    "owned_states",
    "controlled_provinces",
    "owned_provinces",
    "controlled_victory_points",
    "owned_victory_points",
    "controlled_area",
    "owned_area",
];

pub static DATASET: Dataset = Dataset {
    descriptor: &TERRITORY_REGIONS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::TerritoryRegionTotals, columns: &REGION_COLUMNS, keyed: false },
        Input { table: TableId::TerritoryTotals, columns: &TOTAL_COLUMNS, keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |instance, facts| {
        let measure = instance.params.get(MEASURE_PARAM.name).unwrap_or("states");
        let rule = instance.params.get(BREAKDOWN_RULE_PARAM.name).unwrap_or("controlled");
        fold::lent(TerritoryRegions::for_measure(Arc::clone(&facts.names), Arc::clone(&facts.definitions), measure, rule), facts, DATASET.inputs)
    },
};

pub const NO_TAG: &str = "No tag names this country at this hour";
const TAGS_UNKNOWN: &str = "Country tags are not known at this hour";
const STATES_NOT_RECORDED: &str = "States were not recorded here at this hour";
const SOME_UNREAD: &str = "States were not recorded in some strategic regions at this hour";
const UNSUMMED: &str = "This country's regional amounts cannot be added exactly, so its recorded total is shown whole";
const ROUNDED: &str = "Shown to six decimal places: this state share is not an exact decimal";
const NO_TERRITORY: &str = "No territory recorded at this hour";
const NO_WORLD: &str = "Territory by strategic region holds no whole-world row at this hour";
const UNHELD_NAME: &str = "Held by no country";
const NO_REGION_NAME: &str = "Region not recorded";
const UNREAD_NAME: &str = "Regions not read";
const UNSUMMED_NAME: &str = "Regions not added up";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ratio {
    num: i128,
    den: i128,
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

impl Ratio {
    const ZERO: Self = Self { num: 0, den: 1 };

    fn whole(n: i64) -> Option<Self> {
        (n >= 0).then(|| Self { num: i128::from(n), den: 1 })
    }

    fn new(num: i64, den: i64) -> Option<Self> {
        if den <= 0 || num < 0 {
            return None;
        }
        let n = i128::from(num);
        let d = i128::from(den);
        let g = gcd(n, d);
        Some(Self { num: n / g, den: d / g })
    }

    fn add(self, other: Self) -> Option<Self> {
        let g = gcd(self.den, other.den);
        let a = self.num.checked_mul(other.den / g)?;
        let b = other.num.checked_mul(self.den / g)?;
        let num = a.checked_add(b)?;
        let den = (self.den / g).checked_mul(other.den)?;
        let g2 = gcd(num, den);
        Some(Self { num: num / g2, den: den / g2 })
    }

    fn sub(self, other: Self) -> Option<Self> {
        let g = gcd(self.den, other.den);
        let a = self.num.checked_mul(other.den / g)?;
        let b = other.num.checked_mul(self.den / g)?;
        let num = a.checked_sub(b)?;
        if num < 0 {
            return None;
        }
        let den = (self.den / g).checked_mul(other.den)?;
        let g2 = gcd(num, den);
        Some(Self { num: num / g2, den: den / g2 })
    }

    fn rounded_six(self) -> Option<Fixed> {
        let scaled = self.num.checked_mul(2_000_000)?.checked_add(self.den)?;
        let denom = self.den.checked_mul(2)?;
        Fixed::new(scaled / denom, 6).ok()
    }

    fn to_value(self) -> Value {
        if self.num == 0 {
            return Value::Zero;
        }
        if let Some(fixed) = Fixed::from_ratio(self.num, self.den) {
            return Value::known(fixed);
        }
        self.rounded_six()
            .map_or_else(|| Value::NotRecorded(reason("The state share is too large to show")), |fixed| Value::partial(fixed, reason(ROUNDED), Bound::Partial))
    }

    fn to_at_least(self, why: &str) -> Value {
        let fixed = Fixed::from_ratio(self.num, self.den).or_else(|| self.rounded_six());
        fixed.map_or_else(|| Value::NotRecorded(reason(why)), |f| Value::partial(f, reason(why), Bound::AtLeast))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum HolderKey {
    Country(u32),
    Unheld,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Id {
    World,
    Holder(HolderKey),
    Region(HolderKey, u32),
    NoRegion(HolderKey),
    Unread(HolderKey),
}

#[derive(Clone, Default, PartialEq)]
struct HolderNames {
    blind: Option<String>,
    unknown: Option<String>,
}

fn known_text(text: &str) -> TextValue {
    TextValue::from_option(Some(text), reason(NO_WORLD))
}

fn partial_region_name(region: u32, why: &str) -> TextValue {
    let why = reason(why);
    match Text::new(format!("Region {region}")) {
        Ok(text) => TextValue::Partial { text, reason: why, bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(why),
    }
}

fn resolve_region_name(region: u32, names: &Names, definitions: &Definitions) -> TextValue {
    match definitions.strategic_region(region) {
        Ok(Some(def)) => match names.text(&def.name_key) {
            TextValue::Known(text) => TextValue::Known(text),
            TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason) => partial_region_name(region, reason.as_str()),
        },
        Ok(None) => partial_region_name(region, &format!("Strategic region {region} is absent from the recording's content definitions")),
        Err(why) => partial_region_name(region, &why),
    }
}

pub struct TerritoryRegions {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    region_names: HashMap<u32, TextValue>,
    shown: Shown<Id>,
    emitted: BTreeSet<Id>,
    regions: BTreeMap<(u32, u32), Option<Ratio>>,
    totals: Option<BTreeMap<u32, Option<i64>>>,
    num_field: usize,
    den_field: Option<usize>,
    total_field: usize,
    seen: u64,
    holder_names: HolderNames,
    refusal: Option<String>,
}

impl TerritoryRegions {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self::for_measure(names, definitions, "states", "controlled")
    }

    pub fn for_measure(names: Arc<Names>, definitions: Arc<Definitions>, measure: &str, rule: &str) -> Self {
        let owned = rule == "owned";
        let meta = info(measure, if owned { "owned" } else { "controlled" });
        let (den_name, format) = if measure == "states" {
            (Some(if owned { "owned_states_denominator" } else { "controlled_states_denominator" }), Format::Number(NumberFormat::new(2)))
        } else {
            (None, Format::Integer)
        };
        let columns = COLUMNS.iter().map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, meta.label).format(format.clone()),
            _ => Column::new(c.key, c.label),
        });
        Self {
            names,
            definitions,
            region_names: HashMap::new(),
            shown: Shown::new(columns.collect()),
            emitted: BTreeSet::new(),
            regions: BTreeMap::new(),
            totals: None,
            num_field: fold::column(TableId::TerritoryRegionTotals, meta.field),
            den_field: den_name.map(|name| fold::column(TableId::TerritoryRegionTotals, name)),
            total_field: fold::column(TableId::TerritoryTotals, meta.field),
            seen: u64::MAX,
            holder_names: HolderNames::default(),
            refusal: None,
        }
    }

    fn region_name(&mut self, region: u32) -> TextValue {
        if let Some(cached) = self.region_names.get(&region) {
            return cached.clone();
        }
        let resolved = resolve_region_name(region, &self.names, &self.definitions);
        self.region_names.insert(region, resolved.clone());
        resolved
    }

    fn refuse(&mut self, why: &str) {
        self.regions.clear();
        self.totals = None;
        self.shown.clear();
        self.emitted.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refusal = Some(why.to_owned());
    }

    fn rebuild(&mut self, held: &Holders) {
        let mut next: BTreeSet<Id> = BTreeSet::new();
        let mut put = |shown: &mut Shown<Id>, id: Id, row: Row<'_>| {
            shown.set(id, row.key(), row.cells());
            next.insert(id);
        };

        let mut by_holder: BTreeMap<HolderKey, Vec<(u32, Option<Ratio>)>> = BTreeMap::new();
        for (&(holder, region), &ratio) in &self.regions {
            if ratio.is_some_and(|r| r.num == 0) {
                continue;
            }
            let key = if holder == NO_COUNTRY { HolderKey::Unheld } else { HolderKey::Country(holder) };
            by_holder.entry(key).or_default().push((region, ratio));
        }

        let mut world_sum: Option<Ratio> = Some(Ratio::ZERO);
        let mut world_incomplete = false;
        let mut any_holder = false;

        for (holder_key, entries) in by_holder {
            let mut seen: Option<Ratio> = Some(Ratio::ZERO);
            let mut known_regions: Vec<(u32, Ratio)> = Vec::new();
            let mut unread_regions: Vec<u32> = Vec::new();
            for (region, ratio) in entries {
                match ratio {
                    Some(r) => {
                        seen = seen.and_then(|s| s.add(r));
                        known_regions.push((region, r));
                    }
                    None => unread_regions.push(region),
                }
            }
            if known_regions.is_empty() && unread_regions.is_empty() {
                continue;
            }
            any_holder = true;

            let (part_key, holder_name, holder_paint, holder_art) = match holder_key {
                HolderKey::Unheld => (UNHELD.to_owned(), known_text(UNHELD_NAME), None, None),
                HolderKey::Country(slot) => {
                    let country = self.holder_names.blind.is_none().then(|| held.country(slot)).flatten();
                    match country {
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
                        None => (
                            format!("#{slot}"),
                            TextValue::NotRecorded(reason(self.holder_names.blind.as_deref().or(self.holder_names.unknown.as_deref()).unwrap_or(NO_TAG))),
                            None,
                            None,
                        ),
                    }
                }
            };

            let country_total = match holder_key {
                HolderKey::Country(slot) => self.totals.as_ref().and_then(|m| m.get(&slot).copied().flatten()).and_then(Ratio::whole),
                HolderKey::Unheld => None,
            };

            let holder_value = if unread_regions.is_empty()
                && let Some(sum) = seen
            {
                world_sum = world_sum.and_then(|w| w.add(sum));
                for (region, ratio) in known_regions {
                    let (id, part, name) = if region == NO_REGION {
                        (Id::NoRegion(holder_key), REGION_UNKNOWN.to_owned(), known_text(NO_REGION_NAME))
                    } else {
                        (Id::Region(holder_key, region), region.to_string(), self.region_name(region))
                    };
                    let row = Row { owner: WORLD, parent: Some(&part_key), part: Some(&part), name, paint: None, art: None, value: ratio.to_value(), composition: None };
                    put(&mut self.shown, id, row);
                }
                sum.to_value()
            } else if let Some(total) = country_total {
                world_sum = world_sum.and_then(|w| w.add(total));
                match seen.and_then(|s| total.sub(s)) {
                    Some(left) => {
                        for (region, ratio) in known_regions {
                            let (id, part, name) = if region == NO_REGION {
                                (Id::NoRegion(holder_key), REGION_UNKNOWN.to_owned(), known_text(NO_REGION_NAME))
                            } else {
                                (Id::Region(holder_key, region), region.to_string(), self.region_name(region))
                            };
                            let row = Row { owner: WORLD, parent: Some(&part_key), part: Some(&part), name, paint: None, art: None, value: ratio.to_value(), composition: None };
                            put(&mut self.shown, id, row);
                        }
                        if left.num > 0 {
                            let row = Row {
                                owner: WORLD,
                                parent: Some(&part_key),
                                part: Some(UNREAD),
                                name: known_text(UNREAD_NAME),
                                paint: None,
                                art: None,
                                value: left.to_value(),
                                composition: Some(known_text(SOME_UNREAD)),
                            };
                            put(&mut self.shown, Id::Unread(holder_key), row);
                        }
                    }
                    None => {
                        let row = Row {
                            owner: WORLD,
                            parent: Some(&part_key),
                            part: Some(UNREAD),
                            name: known_text(UNSUMMED_NAME),
                            paint: None,
                            art: None,
                            value: total.to_value(),
                            composition: Some(known_text(UNSUMMED)),
                        };
                        put(&mut self.shown, Id::Unread(holder_key), row);
                    }
                }
                total.to_value()
            } else {
                world_incomplete = true;
                if let Some(s) = seen {
                    world_sum = world_sum.and_then(|w| w.add(s));
                } else {
                    world_sum = None;
                }
                for (region, ratio) in known_regions {
                    let (id, part, name) = if region == NO_REGION {
                        (Id::NoRegion(holder_key), REGION_UNKNOWN.to_owned(), known_text(NO_REGION_NAME))
                    } else {
                        (Id::Region(holder_key, region), region.to_string(), self.region_name(region))
                    };
                    let row = Row { owner: WORLD, parent: Some(&part_key), part: Some(&part), name, paint: None, art: None, value: ratio.to_value(), composition: None };
                    put(&mut self.shown, id, row);
                }
                for region in unread_regions {
                    let (id, part, name) = if region == NO_REGION {
                        (Id::NoRegion(holder_key), REGION_UNKNOWN.to_owned(), known_text(NO_REGION_NAME))
                    } else {
                        (Id::Region(holder_key, region), region.to_string(), self.region_name(region))
                    };
                    let row = Row {
                        owner: WORLD,
                        parent: Some(&part_key),
                        part: Some(&part),
                        name,
                        paint: None,
                        art: None,
                        value: Value::NotRecorded(reason(STATES_NOT_RECORDED)),
                        composition: None,
                    };
                    put(&mut self.shown, id, row);
                }
                match seen {
                    Some(s) if s.num > 0 => s.to_at_least(SOME_UNREAD),
                    _ => Value::NotRecorded(reason(STATES_NOT_RECORDED)),
                }
            };

            let holder_row = Row {
                owner: WORLD,
                parent: None,
                part: Some(&part_key),
                name: holder_name,
                paint: holder_paint,
                art: holder_art,
                value: holder_value,
                composition: None,
            };
            put(&mut self.shown, Id::Holder(holder_key), holder_row);
        }

        let (whole_value, whole_comp) = if !any_holder {
            (Value::Zero, Some(known_text(NO_TERRITORY)))
        } else if !world_incomplete
            && let Some(w) = world_sum
        {
            (w.to_value(), None)
        } else if let Some(world_total) = self.totals.as_ref().and_then(|m| m.get(&WORLD_SLOT).copied().flatten()).and_then(Ratio::whole) {
            (world_total.to_value(), None)
        } else if let Some(w) = world_sum
            && w.num > 0
        {
            (w.to_at_least(SOME_UNREAD), None)
        } else {
            (Value::NotRecorded(reason(STATES_NOT_RECORDED)), None)
        };

        let world_row = Row { owner: WORLD, parent: None, part: None, name: known_text("World"), paint: None, art: None, value: whole_value, composition: whole_comp };
        put(&mut self.shown, Id::World, world_row);

        for old in &self.emitted {
            if !next.contains(old) {
                self.shown.remove(*old);
            }
        }
        self.emitted = next;
    }
}

impl Fold for TerritoryRegions {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let reg = at.input(2);
        let tot = at.input(3);
        if !reg.complete() {
            let why = format!("Territory by strategic region is not known at this hour: {}", reg.refusal(TableId::TerritoryRegionTotals));
            if self.refusal.as_deref() != Some(why.as_str()) {
                self.refuse(&why);
            }
            return;
        }

        let was_refused = self.refusal.is_some();
        let names = HolderNames { blind: holding.refused().map(str::to_owned), unknown: holding.unresolved().map(|why| format!("{TAGS_UNKNOWN}: {why}")) };
        let mut changed = was_refused || held.renamed() || holding.version() != self.seen || names != self.holder_names;
        self.seen = holding.version();
        self.holder_names = names;

        let (num_field, den_field) = (self.num_field, self.den_field);
        let read_ratio = |slot: u32| -> Option<Ratio> {
            let num = reg.number(num_field, slot)?;
            match den_field {
                Some(den_field) => Ratio::new(num, reg.number(den_field, slot)?),
                None => Ratio::whole(num),
            }
        };
        if was_refused || reg.whole || reg.moved {
            self.regions = reg.rows().into_iter().map(|(slot, key)| (((key >> 32) as u32, key as u32), read_ratio(slot))).collect();
            changed = true;
        } else {
            for &(_, key) in reg.deleted() {
                if self.regions.remove(&((key >> 32) as u32, key as u32)).is_some() {
                    changed = true;
                }
            }
            for (slot, key) in reg.touched() {
                let ratio = read_ratio(slot);
                if self.regions.insert(((key >> 32) as u32, key as u32), ratio) != Some(ratio) {
                    changed = true;
                }
            }
        }

        if !tot.complete() {
            if self.totals.take().is_some() {
                changed = true;
            }
        } else if was_refused || self.totals.is_none() || tot.whole || tot.moved {
            self.totals = Some(tot.rows().into_iter().map(|(row, key)| (key as u32, tot.number(self.total_field, row))).collect());
            changed = true;
        } else if let Some(totals) = self.totals.as_mut() {
            for &(_, key) in tot.deleted() {
                if totals.remove(&(key as u32)).is_some() {
                    changed = true;
                }
            }
            for (row, key) in tot.touched() {
                let val = tot.number(self.total_field, row);
                if totals.insert(key as u32, val) != Some(val) {
                    changed = true;
                }
            }
        }

        if was_refused {
            self.shown.refuse(None);
            self.refusal = None;
            changed = true;
        }
        if changed {
            self.rebuild(held);
        }
    }

    fn gap(&mut self, why: &str) {
        self.regions.clear();
        self.totals = None;
        self.seen = u64::MAX;
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}

pub const FORM: OptionSpec = OptionSpec {
    name: "form",
    label: "Layout",
    kind: OptionKind::Choice { choices: &[("parts", "Parts"), ("ring", "Ring"), ("mosaic", "Mosaic")], default: "parts" },
};

const BREAKDOWN_OPTIONS: &[OptionSpec] = &[FORM, NAMES_IN_RING, MEASURE, BREAKDOWN_RULE, COUNTRIES];
const NO_CHOSEN_TERRITORY: &str = "None of the chosen countries hold territory at this hour.";

fn matches_chosen(part_key: &str, chosen: &[Arc<str>]) -> bool {
    chosen.iter().any(|want| part_key == &**want || part_key.split_once('#').is_some_and(|(tag, _)| tag == &**want))
}

fn sum_parts(kept: &[Part]) -> Value {
    let mut total = Fixed::ZERO;
    let mut any_measured = false;
    let mut bound: Option<(widget_core::Reason, Bound)> = None;
    let mut missing: Option<widget_core::Reason> = None;
    for part in kept {
        match &part.value {
            Value::Known(n) => {
                any_measured = true;
                match total.checked_add(n.get()) {
                    Ok(next) => total = next,
                    Err(_) => return Value::NotRecorded(reason("The chosen countries' territory does not fit a number the breakdown can show")),
                }
            }
            Value::Zero => {
                any_measured = true;
            }
            Value::Partial { value, reason: why, bound: b } => {
                any_measured = true;
                match total.checked_add(*value) {
                    Ok(next) => total = next,
                    Err(_) => return Value::NotRecorded(reason("The chosen countries' territory does not fit a number the breakdown can show")),
                }
                if bound.as_ref().is_none_or(|(_, held)| *held == Bound::Partial && *b == Bound::AtLeast) {
                    bound = Some((why.clone(), *b));
                }
            }
            Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why) => {
                if missing.is_none() {
                    missing = Some(why.clone());
                }
            }
        }
    }
    match (missing, bound, any_measured) {
        (Some(why), _, true) if !total.is_zero() => Value::partial(total, why, Bound::AtLeast),
        (Some(why), _, _) => Value::NotRecorded(why),
        (None, Some((why, b)), _) => Value::partial(total, why, b),
        (None, None, true) => Value::known(total),
        (None, None, false) => Value::Zero,
    }
}

fn project(options: &Options, state: &State, _: &views::Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let meta = info(options.choice(MEASURE.name), options.choice(BREAKDOWN_RULE.name));
    let look = Look::world(meta.verb, NO_WORLD).unit(meta.unit);
    let form = match options.choice(FORM.name) {
        "ring" => Form::Ring,
        "mosaic" => Form::Mosaic,
        _ => Form::Parts,
    };
    let mut parts = breakdown::read(&look, options, state)?;
    let chosen = options.countries(COUNTRIES.name);
    if !chosen.is_empty() {
        parts.parts.retain(|part| matches_chosen(&part.key, chosen));
        if parts.parts.is_empty() {
            parts.whole = Value::Zero;
            parts.unsplit = Some(NO_CHOSEN_TERRITORY.to_owned());
        } else {
            parts.whole = sum_parts(&parts.parts);
            parts.unsplit = None;
        }
    }
    breakdown::build_named(&look, form, form != Form::Ring || options.toggle(NAMES_IN_RING.name), parts, hour)
}

pub static DEFAULT: View = View {
    kind: "territory-breakdown",
    view: "default",
    title: "Territory breakdown",
    group: "Diplomacy",
    label: "Parts",
    family: Family::Breakdown,
    reads: &[Read { dataset: &TERRITORY_REGIONS, params: &[("measure", Param::Option("measure")), ("rule", Param::Option("rule"))] }],
    options: BREAKDOWN_OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Breakdown(project)),
};
