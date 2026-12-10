use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::catalogue::PART;
use dataset::definitions::Definitions;
use dataset::factories::columns;
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{ART, COMPOSITION, Cadence, CellKind, ColumnSpec, Descriptor, Instance, NAME, Names, PAINT, ParamSpec, Shape, Shown, State, TAG};
use replay_data::rows::{COMBAT_LOG_VARIANT_TYPE, TableId};
use views::{Family, Program, Read, View};
use widget_models::bars::{Bind, Parts};
use widget_data::model::{Cell, Column, Paint};
use widget_data::{Fixed, Format, Reason, TextValue, Value};

use crate::air_force::{OWNERSHIP_PARAM, PARAMS, TOTAL_COLUMNS, counted, counted_by};

pub const PLANES: ColumnSpec = ColumnSpec::new(
    "planes",
    CellKind::Value,
    "The measure the measure param names, counted for the roster owner or for the country the wings fight for as the ownership param says: aircraft in the country's air wings, its air wings, the manpower its air wings hold (CountryDeployedManpower.air, recorded for the roster owner), or the IC value of its aircraft (the aircraft of each design times that design's recorded IC cost at the hour, in hundred-thousandths)",
)
.label("Aircraft")
.unit("Aircraft");

pub const MEASURE_PARAM: ParamSpec = ParamSpec {
    name: "measure",
    choices: &["planes", "wings", "manpower", "equipment"],
    default: "planes",
    meaning: "Whether the count is of aircraft in air wings, of air wings, of the air force's manpower, or the IC value of its aircraft",
};

pub const VALUE_DECIMALS: u8 = 5;

pub static AIR_FORCE_PARTS: Descriptor = Descriptor {
    name: "air.force-parts",
    version: 1,
    title: "Air force mix by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every slot holding a tag that the recording holds air force totals for at the hour; the companion series keys the measure by slot << 32, and each part the slot holds of it by (slot << 32) | the series id of the part column's key (2^31 and above)",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        PLANES,
        COMPOSITION,
        ColumnSpec::new(PART, CellKind::Value, "Aircraft of one equipment archetype, their IC value, or air wings whose recorded composition is of one archetype (a wing of several archetypes is a Mixed types part), labelled from the recording's own localisation; unidentified aircraft, unresolved variants and unresolved wing compositions remain separate; columns are ordered by the recording's sub-unit content order; manpower has no parts")
            .unit("Aircraft")
            .family()
            .words(part_words),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[MEASURE_PARAM, OWNERSHIP_PARAM],
    missing: "A count the recording does not hold is not recorded with its reason, never zero; the IC value is not recorded while any aircraft's design is not identified or its cost is not recorded, or the breakdown does not reconcile with the total; manpower is not recorded for the country the wings fight for, nor on recordings without CountryDeployedManpower; a country whose breakdown is absent, incomplete or does not reconcile with its total keeps its total and holds why in its composition cell; a variant without a recorded archetype or spelling stays separate; the hour is refused, naming why, while AirForceTotals is not complete or who holds each tag is not known",
};

const COST: &str = "values[9]";

pub static DATASET: Dataset = Dataset {
    descriptor: &AIR_FORCE_PARTS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::AirForceTotals, columns: &TOTAL_COLUMNS, keyed: false },
        Input { table: TableId::AirForceParts, columns: &["planes"], keyed: false },
        Input { table: TableId::VariantDefinitions, columns: &["archetype_token"], keyed: true },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
        Input { table: TableId::AirForceWingKinds, columns: &["wings"], keyed: false },
        Input { table: TableId::AirForceWingSignatures, columns: &["variants"], keyed: true },
        Input { table: TableId::CountryDeployedManpower, columns: &["air"], keyed: true },
        Input { table: TableId::VariantStats, columns: &[COST], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: true,
    open: |instance, facts| fold::lent(AirForceParts::new(facts, instance), facts, DATASET.inputs),
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Measured {
    Planes,
    Wings,
    Manpower,
    Value,
}

impl Measured {
    fn of(measure: &str) -> Measured {
        match measure {
            "wings" => Measured::Wings,
            "manpower" => Measured::Manpower,
            "equipment" => Measured::Value,
            _ => Measured::Planes,
        }
    }
}

pub static MIX: View = View {
    kind: "air-force-size",
    view: "mix",
    title: "Air Force Size",
    group: "Air",
    label: "Mix",
    family: Family::Bars,
    reads: &[Read { dataset: &AIR_FORCE_PARTS, params: PARAMS }],
    options: crate::air_force::MIX_OPTIONS,
    choose: None,
    program: Program::Bars(mix),
};

pub const NO_PARTS: &str = "Manpower has no breakdown: it is recorded as one figure for the whole air force, not per aircraft type.";

fn mix(o: &views::Options) -> Bind {
    let nothing = (!crate::air_force::WITH_PARTS.contains(&o.choice(crate::air_force::MEASURE.name))).then(|| Arc::from(NO_PARTS));
    Bind { nothing, summed: true, unit: Some(Arc::from(counted_by(o).unit)), ..views::common::mixed(Bind::shares(PLANES.key, Parts::Prefix(PART.into())), o) }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Part {
    pub(crate) key: String,
    pub(crate) label: String,
    pub(crate) order: Option<u32>,
}

pub(crate) fn sort_parts(parts: &mut [Arc<Part>]) {
    parts.sort_by(|a, b| (a.key.starts_with(':'), a.order.is_none(), a.order, &a.key).cmp(&(b.key.starts_with(':'), b.order.is_none(), b.order, &b.key)));
}

pub(crate) const NOT_SPLIT: &str = "Part breakdown was not recorded at this hour";
pub(crate) const NOT_RECONCILED: &str = "Part breakdown does not reconcile with the recorded total at this hour";
const NOT_COUNTED: &str = "The aircraft of a type were not recorded at this hour";
const NO_TOTAL: &str = "The aircraft count was not recorded at this hour";
const UNPLACED_WHY: &str = "Some air force totals could not be placed on a country because who holds a tag is not known at this hour";
pub(crate) const UNAVAILABLE: &str = "Aircraft type name unavailable";
pub(crate) const UNIDENTIFIED_KEY: &str = ":not-identified";
pub(crate) const UNIDENTIFIED_LABEL: &str = "Other / not identified";
pub(crate) const MIXED_KEY: &str = ":mixed/";
pub(crate) const MIXED_LABEL: &str = "Mixed types: ";

fn part_words(key: &str) -> Option<String> {
    let part = key.strip_prefix(PART)?;
    let words = if part == UNIDENTIFIED_KEY {
        UNIDENTIFIED_LABEL
    } else if part.starts_with(":variant/") || part.starts_with(":composition/") {
        UNAVAILABLE
    } else {
        return None;
    };
    Some(words.to_owned())
}
pub const MANPOWER_FIGHTS_FOR: &str = "Air force manpower is recorded for the country whose roster holds the wings, not for the country they fight for";
pub const MANPOWER_PARTS: &str = "Air force manpower is recorded per country, not per aircraft type, so it has no parts";
const NO_MANPOWER_ROW: &str = "CountryDeployedManpower holds no row for this country at this hour";
const NO_MANPOWER: &str = "Air force manpower was not recorded at this hour";
pub const UNIDENTIFIED_DESIGN: &str = "An aircraft in a wing has no identified design, so its IC cost is not known";
const TOO_LARGE: &str = "The IC value does not fit a number the table can show";
const FIGURES: usize = 4;

struct Lookups<'a> {
    definitions: In<'a>,
    tokens: In<'a>,
    signatures: In<'a>,
    deployed: In<'a>,
}

fn design_id(variant: u64) -> u64 {
    if variant as u32 == COMBAT_LOG_VARIANT_TYPE { variant >> 32 } else { variant }
}

pub(crate) fn split(total: Option<i64>, held: &[(usize, Option<i64>)], groups: usize, not_counted: &'static str) -> (Vec<Option<i64>>, Option<&'static str>) {
    if held.is_empty() && total != Some(0) {
        return (vec![None; groups], Some(NOT_SPLIT));
    }
    let mut out = vec![Some(0i64); groups];
    let mut missing = false;
    for &(group, value) in held {
        if value.is_none() {
            missing = true;
        }
        out[group] = out[group].zip(value).and_then(|(sum, value)| sum.checked_add(value));
    }
    if missing || out.iter().any(Option::is_none) {
        return (out, Some(not_counted));
    }
    let known: i128 = out.iter().flatten().map(|&value| i128::from(value)).sum();
    if total.is_some_and(|total| known != i128::from(total)) {
        return (vec![None; groups], Some(NOT_RECONCILED));
    }
    (out, None)
}

fn decode_part_key(key: u128) -> (u32, u8, Option<u64>) {
    let slot = (key >> 73) as u32;
    let ownership = (key >> 65) as u8;
    let variant = ((key >> 64) & 1 == 1).then_some(key as u64);
    (slot, ownership, variant)
}

fn decode_wing_key(key: u128) -> (u32, u8, Option<u64>) {
    ((key >> 40) as u32, (key >> 32) as u8, Some(u64::from(key as u32)))
}

pub(crate) fn localised_label(names: &Names, key: &str, unavailable: &str) -> String {
    match names.text(key) {
        TextValue::Known(name) => name.as_str().to_owned(),
        _ => unavailable.to_owned(),
    }
}

pub struct AirForceParts {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    seen: u64,
    shown: Shown<u32>,
    totals: HashMap<u32, Option<i64>>,
    mix: HashMap<u32, BTreeMap<Option<u64>, Option<i64>>>,
    resolved: HashMap<Option<u64>, Arc<Part>>,
    variants: HashMap<Option<u64>, Arc<Part>>,
    used_variants: HashSet<u64>,
    used_tokens: HashSet<u32>,
    prices: HashMap<u64, i64>,
    prices_loaded: bool,
    parts: Vec<Arc<Part>>,
    index: HashMap<String, usize>,
    total: usize,
    planes: usize,
    archetype: usize,
    literal: usize,
    wing_count: usize,
    signature: usize,
    manpower: usize,
    cost: usize,
    owner: u8,
    measured: Measured,
    wings: bool,
    refused: bool,
    mix_refused: Option<String>,
    deployed_refused: Option<Arc<str>>,
    stats_refused: Option<Arc<str>>,
    unplaced: Option<(u32, Option<Reason>)>,
    incomplete: BTreeMap<u32, Arc<str>>,
    series: dataset::stream_out::SeriesOut,
}

impl AirForceParts {
    pub fn new(facts: &Facts, instance: &Instance) -> Self {
        let measure = instance.params.get(MEASURE_PARAM.name).unwrap_or(MEASURE_PARAM.default);
        let ownership = instance.params.get(OWNERSHIP_PARAM.name).unwrap_or(OWNERSHIP_PARAM.default);
        Self::with_facts(Arc::clone(&facts.names), Arc::clone(&facts.definitions), Measured::of(measure), ownership == "effective")
    }

    fn with_facts(names: Arc<Names>, definitions: Arc<Definitions>, measured: Measured, effective: bool) -> Self {
        let wings = measured == Measured::Wings;
        Self {
            names,
            definitions,
            seen: u64::MAX,
            shown: Shown::compact(columns(&AIR_FORCE_PARTS)),
            totals: HashMap::new(),
            mix: HashMap::new(),
            resolved: HashMap::new(),
            variants: HashMap::new(),
            used_variants: HashSet::new(),
            used_tokens: HashSet::new(),
            prices: HashMap::new(),
            prices_loaded: false,
            parts: Vec::new(),
            index: HashMap::new(),
            total: fold::column(TableId::AirForceTotals, counted(if wings { "wings" } else { "planes" }, if effective { "effective" } else { "roster" }).field),
            planes: fold::column(TableId::AirForceParts, "planes"),
            archetype: fold::column(TableId::VariantDefinitions, "archetype_token"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            wing_count: fold::column(TableId::AirForceWingKinds, "wings"),
            signature: fold::column(TableId::AirForceWingSignatures, "variants"),
            manpower: fold::column(TableId::CountryDeployedManpower, "air"),
            cost: fold::column(TableId::VariantStats, COST),
            owner: u8::from(effective),
            measured,
            wings,
            refused: false,
            mix_refused: None,
            deployed_refused: None,
            stats_refused: None,
            unplaced: None,
            incomplete: BTreeMap::new(),
            series: dataset::stream_out::SeriesOut::new(crate::air_force::ABSENT),
        }
    }

    fn decimals(&self) -> u8 {
        if self.measured == Measured::Value { VALUE_DECIMALS } else { 0 }
    }

    fn manpower_of(&self, slot: u32, deployed: &In<'_>) -> Result<i128, Arc<str>> {
        if self.owner != 0 {
            return Err(Arc::from(MANPOWER_FIGHTS_FOR));
        }
        if let Some(why) = &self.deployed_refused {
            return Err(Arc::clone(why));
        }
        let row = deployed.find(u128::from(slot)).ok_or_else(|| Arc::from(NO_MANPOWER_ROW))?;
        deployed.number(self.manpower, row).map(i128::from).ok_or_else(|| Arc::from(NO_MANPOWER))
    }

    fn priced(&self, slot: u32) -> Result<Vec<(Option<u64>, i128)>, Arc<str>> {
        if let Some(why) = &self.mix_refused {
            return Err(Arc::from(why.as_str()));
        }
        if let Some(why) = &self.stats_refused {
            return Err(Arc::clone(why));
        }
        let total = self.totals.get(&slot).copied().flatten().ok_or_else(|| Arc::from(NO_TOTAL))?;
        let entries: Vec<(Option<u64>, Option<i64>)> = self.mix.get(&slot).into_iter().flatten().map(|(&variant, &planes)| (variant, planes)).collect();
        if entries.is_empty() && total != 0 {
            return Err(Arc::from(NOT_SPLIT));
        }
        let mut held: i128 = 0;
        for &(_, planes) in &entries {
            held += i128::from(planes.ok_or_else(|| Arc::from(NOT_COUNTED))?);
        }
        if held != i128::from(total) {
            return Err(Arc::from(NOT_RECONCILED));
        }
        let mut out = Vec::with_capacity(entries.len());
        for (variant, planes) in entries {
            let id = variant.ok_or_else(|| Arc::from(UNIDENTIFIED_DESIGN))?;
            let price = self.prices.get(&id).copied().ok_or_else(|| Arc::from(format!("The IC cost of design {} is not recorded at this hour", design_id(id))))?;
            let value = i128::from(planes.unwrap_or(0)).checked_mul(i128::from(price)).ok_or_else(|| Arc::from(TOO_LARGE))?;
            out.push((variant, value));
        }
        Ok(out)
    }

    fn measure_of(&self, slot: u32, lookups: &Lookups<'_>) -> Result<i128, Arc<str>> {
        match self.measured {
            Measured::Planes | Measured::Wings => self.totals.get(&slot).copied().flatten().map(i128::from).ok_or_else(|| Arc::from(NO_TOTAL)),
            Measured::Manpower => self.manpower_of(slot, &lookups.deployed),
            Measured::Value => self.priced(slot).map(|values| values.iter().map(|(_, value)| value).sum()),
        }
    }

    fn counted_parts(&mut self, slot: u32, lookups: &Lookups<'_>) -> Result<BTreeMap<String, Result<i128, Arc<str>>>, Arc<str>> {
        let mut out: BTreeMap<String, Result<i128, Arc<str>>> = BTreeMap::new();
        if self.measured == Measured::Value {
            for (variant, value) in self.priced(slot)? {
                let part = self.part(variant, lookups);
                let sum = out.entry(part.key.clone()).or_insert(Ok(0));
                *sum = sum.clone().and_then(|sum| sum.checked_add(value).ok_or_else(|| Arc::from(TOO_LARGE)));
            }
            return Ok(out);
        }
        if let Some(why) = &self.mix_refused {
            return Err(Arc::from(why.as_str()));
        }
        let total = self.totals.get(&slot).copied().flatten();
        let entries: Vec<(Option<u64>, Option<i64>)> = self.mix.get(&slot).into_iter().flatten().map(|(&unit, &value)| (unit, value)).collect();
        if entries.is_empty() && total != Some(0) {
            return Err(Arc::from(NOT_SPLIT));
        }
        let mut known: i128 = 0;
        let mut counted = true;
        for (unit, value) in entries {
            let part = self.part(unit, lookups);
            let sum = out.entry(part.key.clone()).or_insert(Ok(0));
            match value {
                Some(value) => {
                    known += i128::from(value);
                    *sum = sum.clone().map(|sum| sum + i128::from(value));
                }
                None => {
                    counted = false;
                    *sum = Err(Arc::from(NOT_COUNTED));
                }
            }
        }
        if counted && total.is_some_and(|total| known != i128::from(total)) {
            return Err(Arc::from(NOT_RECONCILED));
        }
        Ok(out)
    }

    fn series_hour(&mut self, totals: &In<'_>, lookups: &Lookups<'_>, touched: &BTreeSet<u32>, all: bool) {
        if !totals.complete() {
            self.series.dark(dataset::stream::Dark::Blind(Arc::from(totals.refusal(TableId::AirForceTotals))));
            return;
        }
        let relist = self.series.lit() || all;
        if relist {
            let gone: Vec<u64> = self.series.keys().filter(|key| !self.totals.contains_key(&((key >> 32) as u32))).collect();
            for key in gone {
                self.series.gone(key);
            }
        }
        let slots: BTreeSet<u32> = if relist { self.totals.keys().copied().collect() } else { touched.clone() };
        for slot in slots {
            if !self.totals.contains_key(&slot) {
                self.series.gone(u64::from(slot) << 32);
                self.series.parts(slot, Ok(Vec::new()));
                continue;
            }
            let reading = match self.measure_of(slot, lookups).and_then(|value| i64::try_from(value).map_err(|_| Arc::from(TOO_LARGE))) {
                Ok(value) => dataset::stream::Reading::Value(value),
                Err(why) => dataset::stream::Reading::Missing(why),
            };
            self.series.set(u64::from(slot) << 32, reading);
            let parts = if self.measured == Measured::Manpower { Ok(BTreeMap::new()) } else { self.counted_parts(slot, lookups) };
            let readings = parts.as_ref().map_err(Arc::clone).map(|parts| {
                parts
                    .iter()
                    .map(|(key, value)| {
                        let reading = match value.clone().and_then(|value| i64::try_from(value).map_err(|_| Arc::from(TOO_LARGE))) {
                            Ok(value) => dataset::stream::Reading::Value(value),
                            Err(why) => dataset::stream::Reading::Missing(why),
                        };
                        (key.as_str(), reading)
                    })
                    .collect()
            });
            self.series.parts(slot, readings);
        }
    }

    fn part(&mut self, unit: Option<u64>, inputs: &Lookups<'_>) -> Arc<Part> {
        if let Some(part) = self.resolved.get(&unit) {
            return Arc::clone(part);
        }
        let part = match (self.wings, unit) {
            (true, Some(signature)) => self.wing_part(signature, inputs),
            _ => self.variant_part(unit, &inputs.definitions, &inputs.tokens),
        };
        self.resolved.insert(unit, Arc::clone(&part));
        part
    }

    fn wing_part(&mut self, signature: u64, inputs: &Lookups<'_>) -> Arc<Part> {
        let listed = inputs.signatures.find(u128::from(signature)).and_then(|slot| inputs.signatures.text(self.signature, slot));
        let Some(bytes) = listed.filter(|bytes| bytes.len() % 8 == 0) else {
            return Arc::new(Part { key: format!(":composition/{signature}"), label: UNAVAILABLE.to_owned(), order: None });
        };
        let mut kinds: BTreeMap<String, Arc<Part>> = BTreeMap::new();
        for chunk in bytes.chunks_exact(8) {
            let mut word = [0_u8; 8];
            word.copy_from_slice(chunk);
            let part = self.variant_part(Some(u64::from_le_bytes(word)), &inputs.definitions, &inputs.tokens);
            kinds.entry(part.key.clone()).or_insert(part);
        }
        let mut kinds: Vec<Arc<Part>> = kinds.into_values().collect();
        match kinds.len() {
            0 => self.variant_part(None, &inputs.definitions, &inputs.tokens),
            1 => kinds.remove(0),
            _ => {
                sort_parts(&mut kinds);
                let key = format!("{MIXED_KEY}{}", kinds.iter().map(|kind| kind.key.as_str()).collect::<Vec<_>>().join("+"));
                let label = format!("{MIXED_LABEL}{}", kinds.iter().map(|kind| kind.label.as_str()).collect::<Vec<_>>().join(" / "));
                Arc::new(Part { key, label, order: None })
            }
        }
    }

    fn variant_part(&mut self, variant: Option<u64>, definitions: &In<'_>, tokens: &In<'_>) -> Arc<Part> {
        if let Some(part) = self.variants.get(&variant) {
            return Arc::clone(part);
        }
        let part = match variant {
            None => Part { key: UNIDENTIFIED_KEY.to_owned(), label: UNIDENTIFIED_LABEL.to_owned(), order: None },
            Some(id) => {
                self.used_variants.insert(id);
                let token = definitions
                    .find(u128::from(id))
                    .and_then(|slot| definitions.number(self.archetype, slot))
                    .and_then(|token| u32::try_from(token).ok())
                    .filter(|&token| token > 0);
                if let Some(tok) = token {
                    self.used_tokens.insert(tok);
                }
                let spelling = token
                    .and_then(|token| tokens.find(u128::from(token)))
                    .and_then(|slot| tokens.text(self.literal, slot))
                    .filter(|bytes| !bytes.is_empty())
                    .and_then(|bytes| std::str::from_utf8(bytes).ok())
                    .filter(|spelling| !spelling.starts_with(':'));
                match spelling {
                    Some(spelling) => Part {
                        key: spelling.to_owned(),
                        label: localised_label(&self.names, spelling, UNAVAILABLE),
                        order: self.definitions.air_archetype_order(spelling).ok().flatten(),
                    },
                    None => Part { key: format!(":variant/{id}"), label: UNAVAILABLE.to_owned(), order: None },
                }
            }
        };
        let part = Arc::new(part);
        self.variants.insert(variant, Arc::clone(&part));
        part
    }

    fn part_set(&mut self, holders: &Holders, inputs: &Lookups<'_>) -> Vec<Arc<Part>> {
        if self.measured == Measured::Manpower {
            return Vec::new();
        }
        let variants: Vec<Option<u64>> = self
            .mix
            .iter()
            .filter(|(slot, _)| self.totals.contains_key(slot) && holders.holding().held(**slot))
            .flat_map(|(_, held)| held.keys().copied())
            .collect();
        let mut keys: BTreeMap<String, Arc<Part>> = BTreeMap::new();
        for variant in variants {
            let part = self.part(variant, inputs);
            keys.entry(part.key.clone()).or_insert(part);
        }
        let mut out: Vec<Arc<Part>> = keys.into_values().collect();
        sort_parts(&mut out);
        out
    }

    fn columns(&self) -> Vec<Column> {
        let mut out = columns(&AIR_FORCE_PARTS);
        for (i, part) in self.parts.iter().enumerate() {
            let slot = part.order.unwrap_or(i as u32);
            out.push(Column::new(format!("{PART}{}", part.key), part.label.as_str()).format(Format::Integer).paint(Paint::Series(u8::try_from(slot % 256).unwrap_or(0))));
        }
        out
    }

    fn unplaced(&self, holders: &Holders) -> (u32, Option<Reason>) {
        let count = u32::try_from(self.totals.keys().filter(|&&slot| !holders.holding().held(slot)).count()).unwrap_or(u32::MAX);
        (count, holders.holding().unresolved().map(|_| reason(UNPLACED_WHY)))
    }

    fn population(&self) -> Population {
        let (unplaced, refused) = self.unplaced.clone().unwrap_or_default();
        let split_refused = match self.measured {
            Measured::Manpower => Some(MANPOWER_PARTS),
            _ => self.mix_refused.as_deref(),
        };
        let breakdown = match (split_refused, self.parts.is_empty()) {
            (Some(why), _) => Some(reason(why)),
            (None, true) => self.incomplete.values().next().map(|why| reason(why)),
            (None, false) => None,
        };
        Population { refused, unplaced, breakdown }
    }

    fn valued_row(&mut self, slot: u32, inputs: &Lookups<'_>) -> (Cell, Vec<Option<i128>>, Option<Arc<str>>) {
        let groups = self.parts.len();
        let decimals = self.decimals();
        let cell = |value: &Result<i128, Arc<str>>| {
            Cell::Value(match value {
                Ok(raw) => Fixed::new(*raw, decimals).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known),
                Err(why) => Value::NotRecorded(reason(why)),
            })
        };
        if self.measured == Measured::Manpower {
            let value = self.manpower_of(slot, &inputs.deployed);
            return (cell(&value), Vec::new(), Some(Arc::from(MANPOWER_PARTS)));
        }
        match self.priced(slot) {
            Err(why) => (cell(&Err(Arc::clone(&why))), vec![None; groups], Some(why)),
            Ok(priced) => {
                let mut values = vec![Some(0_i128); groups];
                let mut total = 0_i128;
                for (variant, value) in priced {
                    total += value;
                    let part = self.part(variant, inputs);
                    if let Some(&at) = self.index.get(&part.key) {
                        values[at] = values[at].map(|sum| sum + value);
                    }
                }
                (cell(&Ok(total)), values, None)
            }
        }
    }

    fn row(&mut self, slot: u32, whole: bool, holders: &Holders, inputs: &Lookups<'_>) {
        let total = self.totals.get(&slot).copied();
        let (Some(total), Some(country)) = (total, holders.country(slot)) else {
            self.shown.remove(slot);
            self.incomplete.remove(&slot);
            return;
        };
        let missing = total.is_none().then_some(NO_TOTAL);
        let groups = self.parts.len();
        let decimals = self.decimals();
        let (first, values, parts_missing): (Cell, Vec<Option<i128>>, Option<Arc<str>>) = match (self.measured, &self.mix_refused) {
            (Measured::Manpower | Measured::Value, _) => self.valued_row(slot, inputs),
            (_, Some(why)) => (count(total, missing, None), Vec::new(), total.map(|_| Arc::from(why.as_str()))),
            (_, None) => {
                let mix: Vec<(Option<u64>, Option<i64>)> = self.mix.get(&slot).into_iter().flatten().map(|(&variant, &value)| (variant, value)).collect();
                let mut held = Vec::with_capacity(mix.len());
                for (variant, value) in mix {
                    let part = self.part(variant, inputs);
                    if let Some(&at) = self.index.get(&part.key) {
                        held.push((at, value));
                    }
                }
                let (values, why) = split(total, &held, groups, NOT_COUNTED);
                (count(total, missing, None), values.into_iter().map(|value| value.map(i128::from)).collect(), why.map(Arc::from))
            }
        };
        let mut cells: Vec<Cell> = Vec::with_capacity(FIGURES + 2 + groups);
        cells.push(first);
        cells.push(parts_missing.as_ref().map_or(Cell::Empty, |why| Cell::Text(TextValue::NotRecorded(reason(why)))));
        for i in 0..groups {
            cells.push(Cell::Value(match values.get(i).copied().flatten() {
                Some(raw) => Fixed::new(raw, decimals).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known),
                None => Value::NotRecorded(reason(parts_missing.as_deref().or(missing).unwrap_or(NOT_SPLIT))),
            }));
        }
        match parts_missing {
            Some(why) => {
                self.incomplete.insert(slot, why);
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

impl Fold for AirForceParts {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let (totals, definitions, tokens, signatures) = (at.input(2), at.input(4), at.input(5), at.input(7));
        let (parts_in, parts_table, decode, value_at) = if self.wings {
            (at.input(6), TableId::AirForceWingKinds, decode_wing_key as fn(u128) -> (u32, u8, Option<u64>), self.wing_count)
        } else {
            (at.input(3), TableId::AirForceParts, decode_part_key as fn(u128) -> (u32, u8, Option<u64>), self.planes)
        };
        let owner = self.owner;
        let rekeyed = held.changed();
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        let holders_moved = held.holding().version() != self.seen;
        self.seen = held.holding().version();
        let mut all = totals.whole || parts_in.whole || totals.moved || parts_in.moved || held.renamed();
        let mut shape = holders_moved || totals.whole || parts_in.whole || totals.moved || parts_in.moved;
        if totals.complete() {
            if self.refused || totals.whole || totals.moved {
                self.totals = totals.rows().into_iter().map(|(slot, key)| (key as u32, totals.number(self.total, slot))).collect();
                all = true;
                shape = true;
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
        if parts_in.complete() {
            if self.refused || self.mix_refused.is_some() || parts_in.whole || parts_in.moved {
                self.mix.clear();
                for (slot, key) in parts_in.rows() {
                    let (holder, ownership, unit) = decode(key);
                    if ownership != owner {
                        continue;
                    }
                    let value = parts_in.number(value_at, slot);
                    self.mix.entry(holder).or_default().insert(unit, value);
                }
            } else {
                for &(_, key) in parts_in.deleted() {
                    let (holder, ownership, unit) = decode(key);
                    if ownership != owner {
                        continue;
                    }
                    if let Some(entries) = self.mix.get_mut(&holder) {
                        entries.remove(&unit);
                        if entries.is_empty() {
                            self.mix.remove(&holder);
                        }
                    }
                    touched.insert(holder);
                    shape = true;
                }
                for (slot, key) in parts_in.touched() {
                    let (holder, ownership, unit) = decode(key);
                    if ownership != owner {
                        continue;
                    }
                    let value = parts_in.number(value_at, slot);
                    match self.mix.entry(holder).or_default().insert(unit, value) {
                        Some(old) if old == value => continue,
                        None => shape = true,
                        Some(_) => {}
                    }
                    touched.insert(holder);
                }
            }
        }
        let defs_dirty = definitions.whole
            || definitions.moved
            || (!definitions.quiet()
                && definitions
                    .deleted()
                    .iter()
                    .copied()
                    .chain(definitions.touched())
                    .any(|(_, key)| u64::try_from(key).is_ok_and(|id| self.used_variants.contains(&id))));
        let tokens_dirty = tokens.whole
            || tokens.moved
            || (!tokens.quiet()
                && tokens
                    .deleted()
                    .iter()
                    .copied()
                    .chain(tokens.touched())
                    .any(|(_, key)| u32::try_from(key).is_ok_and(|tok| self.used_tokens.contains(&tok))));
        if defs_dirty || tokens_dirty {
            self.resolved.clear();
            self.variants.clear();
            self.used_variants.clear();
            self.used_tokens.clear();
            shape = true;
            all = true;
        }
        if self.wings && (signatures.whole || signatures.moved || !signatures.quiet()) {
            self.resolved.clear();
            shape = true;
            all = true;
        }
        let (deployed, stats) = (at.input(8), at.input(9));
        if self.measured == Measured::Manpower {
            if deployed.whole || deployed.moved {
                all = true;
            } else {
                touched.extend(deployed.deleted().iter().copied().chain(deployed.touched()).map(|(_, key)| key as u32));
            }
        }
        if self.measured == Measured::Value {
            if !stats.complete() {
                self.prices.clear();
                self.prices_loaded = false;
            } else if !self.prices_loaded || stats.whole || stats.moved {
                self.prices.clear();
                for (row, key) in stats.rows() {
                    if let (Ok(id), Some(price)) = (u64::try_from(key), stats.number(self.cost, row)) {
                        self.prices.insert(id, price);
                    }
                }
                self.prices_loaded = true;
                all = true;
            } else if !stats.quiet() {
                for &(_, key) in stats.deleted() {
                    if let Ok(id) = u64::try_from(key)
                        && self.prices.remove(&id).is_some()
                        && self.mix.values().any(|m| m.contains_key(&Some(id)))
                    {
                        all = true;
                    }
                }
                for (row, key) in stats.touched() {
                    if let Ok(id) = u64::try_from(key) {
                        let next = stats.number(self.cost, row);
                        let changed = match next {
                            Some(price) => self.prices.insert(id, price) != Some(price),
                            None => self.prices.remove(&id).is_some(),
                        };
                        if changed && self.mix.values().any(|m| m.contains_key(&Some(id))) {
                            all = true;
                        }
                    }
                }
            }
        }
        let deployed_refused = (self.measured == Measured::Manpower && !deployed.complete()).then(|| Arc::from(format!("Air force manpower is not recorded at this hour: {}", deployed.refusal(TableId::CountryDeployedManpower))));
        let stats_refused = (self.measured == Measured::Value && !stats.complete()).then(|| Arc::from(format!("Design costs were not recorded at this hour: {}", stats.refusal(TableId::VariantStats))));
        if (&deployed_refused, &stats_refused) != (&self.deployed_refused, &self.stats_refused) {
            self.deployed_refused = deployed_refused;
            self.stats_refused = stats_refused;
            all = true;
        }
        let mix_refused = (!parts_in.complete())
            .then(|| parts_in.refusal(parts_table))
            .or_else(|| (self.wings && !signatures.complete()).then(|| signatures.refusal(TableId::AirForceWingSignatures)))
            .or_else(|| (!definitions.complete()).then(|| definitions.refusal(TableId::VariantDefinitions)))
            .or_else(|| (!tokens.complete()).then(|| tokens.refusal(TableId::LexicalTokens)));
        let lookups = Lookups { definitions, tokens, signatures, deployed };
        if mix_refused != self.mix_refused {
            self.mix_refused = mix_refused;
            all = true;
            shape = true;
        }
        self.series.begin(at.hour);
        self.series_hour(&totals, &lookups, &touched, all);
        let why = held.holding().refused().map(str::to_owned).or_else(|| (!totals.complete()).then(|| format!("Air force totals are not known at this hour: {}", totals.refusal(TableId::AirForceTotals))));
        if let Some(why) = why {
            if !self.refused || self.shown.missing() != Some(why.as_str()) {
                self.shown.clear();
                self.shown.reset(columns(&AIR_FORCE_PARTS));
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
        if shape {
            let parts = if self.mix_refused.is_some() { Vec::new() } else { self.part_set(held, &lookups) };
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
            self.row(slot, all || rekeyed.contains(&slot), held, &lookups);
        }
        let population = self.population();
        self.shown.populate(population);
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        let mut series = std::mem::replace(&mut self.series, dataset::stream_out::SeriesOut::new(crate::air_force::ABSENT));
        self.gap(why);
        series.begin(hour);
        series.dark(dataset::stream::Dark::Gap(Arc::from(why)));
        self.series = series;
    }

    fn series(&mut self) -> Option<&mut dataset::stream_out::SeriesOut> {
        Some(&mut self.series)
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = AirForceParts::with_facts(Arc::clone(&self.names), Arc::clone(&self.definitions), self.measured, self.owner == 1);
        shown.clear();
        shown.reset(columns(&AIR_FORCE_PARTS));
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
