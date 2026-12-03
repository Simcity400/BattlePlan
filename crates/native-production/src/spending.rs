use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::parts;
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, ParamSpec, Shape, Shown, State};
use replay_data::rows::{EquipmentDomain, OutputPurpose, ProductionCoverageRow, ProductionTotalRow, TableId};
use widget_core::model::Paint;
use widget_core::{Bound, Fixed, Text, TextValue, Value};

use crate::tree::{self, Id, Part, Tree, Whole, ic, not_recorded};

pub const SCOPE: ParamSpec = ParamSpec {
    name: "scope",
    choices: &["military", "dockyards", "air", "land", "dockyard-purposes"],
    default: "military",
    meaning: "Which spending to split: military factories by source (land, air, rocket sites), equipment type and design; dockyards by equipment type and design, without refits; military factories on air or on land equipment by purpose, equipment type and design; or dockyards by purpose (new ships, refits), equipment type and design",
};

const SPENT: ColumnSpec = ColumnSpec::new(parts::VALUE, CellKind::Value, "IC spent since the recording began counting the country's production (ProductionTotals.spent), five decimals")
    .label("Used")
    .decimals(5)
    .unit("IC");

const COLUMNS: [ColumnSpec; 8] = parts::columns(SPENT);

pub static SPENDING: Descriptor = Descriptor {
    name: "production.spending",
    version: 2,
    title: "Production spending",
    shape: Shape::Table,
    key: "A parts table: the owner's whole (TAG#slot), its first level (TAG#slot/source or purpose), the equipment type under it (TAG#slot/first/type) and the design under that (TAG#slot/first/type/design)",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[SCOPE],
    missing: "The hour is refused, naming the table, while who holds each tag, ProductionTotals, ProductionCountryTotals or ProductionCoverage is not complete. A country whose production totals are not recorded, or whose spending the recording marks unknown from an hour, is not recorded with that reason; a design whose spending is not recorded is not recorded with the recorded reason, and its parents are lower bounds. A design whose equipment type is not recorded sits under \"Type not resolved\", and then which factories spent the whole is not recorded. Rocket sites are not recorded while RocketProductionOutput is not, or its coverage says so. Names the recording cannot give are partial or not recorded with their reason",
};

const DEFINITION_FIELDS: [&str; 2] = ["classifier_flags", "archetype_token"];
const TOTAL_FIELDS: [&str; 4] = ["spent", "spent_reason", "unproven", "archetype"];
const COUNTRY_FIELDS: [&str; 2] = ["spent", "spent_without_refits"];
const COVERAGE_FIELDS: [&str; 3] = ["observation_since", "spending_unknown_from", "spending_reason"];
const ROCKET_FIELDS: [&str; 1] = ["spent_raw"];

pub(crate) const FIRST: usize = HOLDER_TABLES.len();
pub(crate) const LEXICAL: usize = FIRST + 1;
pub(crate) const DEFINITIONS: usize = FIRST + designs::INPUTS.len();
const TOTALS: usize = DEFINITIONS + 1;
const COUNTRIES: usize = DEFINITIONS + 2;
const COVERAGE: usize = DEFINITIONS + 3;
const ROCKETS: usize = DEFINITIONS + 4;

pub(crate) const DEFINITIONS_INPUT: Input = Input { table: TableId::VariantDefinitions, columns: &DEFINITION_FIELDS, keyed: true };

pub static DATASET: Dataset = Dataset {
    descriptor: &SPENDING,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        designs::INPUTS[0],
        designs::INPUTS[1],
        designs::INPUTS[2],
        designs::INPUTS[3],
        designs::INPUTS[4],
        designs::INPUTS[5],
        designs::INPUTS[6],
        designs::INPUTS[7],
        designs::INPUTS[8],
        designs::INPUTS[9],
        designs::INPUTS[10],
        designs::INPUTS[11],
        DEFINITIONS_INPUT,
        Input { table: TableId::ProductionTotals, columns: &TOTAL_FIELDS, keyed: false },
        Input { table: TableId::ProductionCountryTotals, columns: &COUNTRY_FIELDS, keyed: true },
        Input { table: TableId::ProductionCoverage, columns: &COVERAGE_FIELDS, keyed: true },
        Input { table: TableId::RocketProductionOutput, columns: &ROCKET_FIELDS, keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |instance, facts| {
        let scope = Scope::of(instance.params.get(SCOPE.name).unwrap_or(SCOPE.default));
        fold::lent(Spending::new(scope, Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs)
    },
};

pub(crate) const NOT_RECORDED: &str = "Spending was not recorded";
const UNAVAILABLE: &str = "Spending is unavailable at this time";
const ROCKETS_NOT_RECORDED: &str = "Rocket spending was not recorded";
const UNASSIGNED: &str = "Some designs\u{2019} equipment types are not recorded at this hour, so which factories spent their IC is not known";
const MISMATCH: &str = "Factory and rocket site spending are counted from different hours";
pub(crate) const NOTHING: &str = "Nothing spent yet";
const UNPLACED: &str = "Some production spending could not be placed on a country because no tag holds its country at this hour";
const TYPE_NOT_RECORDED: &str = "Equipment type not recorded";

pub(crate) fn unknown(code: u8) -> &'static str {
    match code {
        ProductionTotalRow::NOT_RECORDED => NOT_RECORDED,
        ProductionTotalRow::LOST_OUTPUT => "Final production output was not recorded",
        ProductionTotalRow::MISSED_PUBLICATION => "Production spending publication was missed",
        ProductionTotalRow::ROCKET_INPUT_INEXACT => "Rocket spending total was not recorded exactly",
        ProductionTotalRow::ROCKET_OWNER_UNREADABLE => "Rocket producer was not recorded",
        _ => UNAVAILABLE,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Military,
    Dockyards,
    Air,
    Land,
    DockyardPurposes,
}

impl Scope {
    fn of(name: &str) -> Scope {
        match name {
            "dockyards" => Scope::Dockyards,
            "air" => Scope::Air,
            "land" => Scope::Land,
            "dockyard-purposes" => Scope::DockyardPurposes,
            _ => Scope::Military,
        }
    }

    fn purposed(self) -> bool {
        matches!(self, Scope::Air | Scope::Land | Scope::DockyardPurposes)
    }

    fn holds(self, domain: Option<EquipmentDomain>) -> bool {
        match (self, domain) {
            (_, None) => true,
            (Scope::Military, Some(d)) => d != EquipmentDomain::Naval,
            (Scope::Dockyards | Scope::DockyardPurposes, Some(d)) => d == EquipmentDomain::Naval,
            (Scope::Air, Some(d)) => d == EquipmentDomain::Air,
            (Scope::Land, Some(d)) => d == EquipmentDomain::Land,
        }
    }

    fn unproven(self) -> &'static str {
        if self == Scope::DockyardPurposes { "Whether some of it was refits was not recorded" } else { "Whether some of it was converted was not recorded" }
    }
}

const TOP_UNRESOLVED: u64 = 9;
const MID_TYPE: u64 = 1 << 40;
const MID_NO_TYPE: u64 = 2 << 40;
const MID_PURPOSE: u64 = 3 << 40;

pub(crate) fn top(code: u64, key: &str, name: &str, painted: bool) -> Part {
    Part::named(code, key, name, painted.then(|| Paint::Series(u8::try_from(code - 1).unwrap_or(0))))
}

fn unresolved() -> Part {
    top(TOP_UNRESOLVED, "~unresolved", "Type not resolved", false)
}

fn purpose_part(scope: Scope, purpose: OutputPurpose, nested: bool) -> Part {
    let raw = u64::from(purpose.raw());
    let (code, key, name, painted) = match (scope, purpose) {
        (Scope::DockyardPurposes, OutputPurpose::New) => (1, "new", "New ships", true),
        (Scope::DockyardPurposes, OutputPurpose::Refit) => (2, "refit", "Refits", true),
        (Scope::DockyardPurposes, OutputPurpose::Unknown) => (4, "purpose-unrecorded", "Purpose not recorded", false),
        (Scope::DockyardPurposes, OutputPurpose::Converted) => (5, "other-purpose", "Other purposes", false),
        (_, OutputPurpose::New) => (1, "new", "New", true),
        (_, OutputPurpose::Converted) => (2, "converted", "Converted", true),
        (_, OutputPurpose::Unknown) => (3, "purpose-unrecorded", "Purpose not recorded", false),
        (_, OutputPurpose::Refit) => (4, "other-purpose", "Other purposes", false),
    };
    if nested { Part::named(MID_PURPOSE | raw, key, name, None) } else { top(code, key, name, painted) }
}

#[derive(Clone, Copy)]
enum Context {
    NotShown,
    Unknown(&'static str),
    Known,
}

impl Context {
    fn amount(self, row: Option<Option<i64>>, why: &'static str) -> Result<i64, &'static str> {
        match self {
            Context::NotShown => Err(NOT_RECORDED),
            Context::Unknown(why) => Err(why),
            Context::Known => match row {
                None => Ok(0),
                Some(Some(value)) => Ok(value),
                Some(None) => Err(why),
            },
        }
    }
}

#[derive(Default)]
struct Acc {
    sum: i128,
    why: Option<&'static str>,
}

impl Acc {
    fn add(&mut self, amount: Result<i64, &'static str>) {
        match amount {
            Ok(v) => self.sum += i128::from(v),
            Err(why) => {
                self.why.get_or_insert(why);
            }
        }
    }

    fn value(&self) -> Option<Value> {
        match (self.sum, self.why) {
            (0, None) => None,
            (sum, None) => Some(ic(sum)),
            (0, Some(why)) => Some(not_recorded(why)),
            (sum, Some(why)) => Some(match Fixed::new(sum, tree::SCALE) {
                Ok(fixed) => Value::partial(fixed, reason(why), Bound::Partial),
                Err(_) => not_recorded(why),
            }),
        }
    }
}

struct Line {
    variant: u64,
    purpose: OutputPurpose,
    spent: Option<i64>,
    code: u8,
    unproven: bool,
    archetype: u32,
}

#[derive(Default)]
struct Country {
    lines: Vec<Line>,
    rockets: Vec<(u64, i64)>,
    equipment: Option<Result<i64, &'static str>>,
    context: Option<Context>,
    rocket: Option<Context>,
    observed: Option<i64>,
    rocket_observed: Option<i64>,
}

struct Fields {
    spent: usize,
    reason: usize,
    unproven: usize,
    archetype: usize,
    country_spent: usize,
    without_refits: usize,
    observed: usize,
    unknown_from: usize,
    unknown_reason: usize,
    rocket: usize,
}

impl Fields {
    fn new() -> Self {
        let c = fold::column;
        Fields {
            spent: c(TableId::ProductionTotals, "spent"),
            reason: c(TableId::ProductionTotals, "spent_reason"),
            unproven: c(TableId::ProductionTotals, "unproven"),
            archetype: c(TableId::ProductionTotals, "archetype"),
            country_spent: c(TableId::ProductionCountryTotals, "spent"),
            without_refits: c(TableId::ProductionCountryTotals, "spent_without_refits"),
            observed: c(TableId::ProductionCoverage, "observation_since"),
            unknown_from: c(TableId::ProductionCoverage, "spending_unknown_from"),
            unknown_reason: c(TableId::ProductionCoverage, "spending_reason"),
            rocket: c(TableId::RocketProductionOutput, "spent_raw"),
        }
    }
}

pub(crate) fn stirred(input: &In<'_>) -> bool {
    input.whole || input.moved || !input.quiet()
}

pub(crate) struct Kinds {
    flags: usize,
    archetype: usize,
    literal: usize,
}

impl Kinds {
    pub(crate) fn new() -> Self {
        Kinds { flags: fold::column(TableId::VariantDefinitions, "classifier_flags"), archetype: fold::column(TableId::VariantDefinitions, "archetype_token"), literal: fold::column(TableId::LexicalTokens, "literal") }
    }

    pub(crate) fn domain(&self, definitions: &In<'_>, variant: u64) -> Option<EquipmentDomain> {
        if !definitions.complete() {
            return None;
        }
        let slot = definitions.find(u128::from(variant))?;
        definitions.number(self.flags, slot).map(|flags| EquipmentDomain::of(flags as u64))
    }

    pub(crate) fn archetype(&self, definitions: &In<'_>, recorded: u32, variant: u64) -> u32 {
        if recorded > 0 || !definitions.complete() {
            return recorded;
        }
        definitions.find(u128::from(variant)).and_then(|slot| definitions.number(self.archetype, slot)).and_then(|t| u32::try_from(t).ok()).unwrap_or(0)
    }

    pub(crate) fn part(&self, names: &Names, lexical: &In<'_>, token: u32) -> Part {
        if token == 0 {
            return Part::named(MID_NO_TYPE, "~type", TYPE_NOT_RECORDED, None);
        }
        let name = if !lexical.complete() {
            TextValue::NotRecorded(reason(&lexical.refusal(TableId::LexicalTokens)))
        } else {
            match lexical.find(u128::from(token)).and_then(|slot| lexical.text(self.literal, slot)).filter(|t| !t.is_empty()).map(std::str::from_utf8) {
                Some(Ok(spelling)) => names.text(spelling),
                Some(Err(_)) => TextValue::NotRecorded(reason("The equipment type token is not UTF-8")),
                None => TextValue::NotRecorded(reason(&format!("Lexical tokens lack equipment type token {token}"))),
            }
        };
        Part { code: MID_TYPE | u64::from(token), key: format!("t{token}"), name, paint: None, art: None }
    }
}

pub(crate) fn design_part(designs: &mut Designs, at: &Hour<'_>, holders: &Holders, variant: u64) -> Part {
    let design = designs.design(at, holders, variant);
    Part { code: variant.saturating_add(1), key: format!("v{variant}"), name: design.name, paint: None, art: Some(design.art) }
}

pub struct Spending {
    scope: Scope,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    designs: Designs,
    kinds: Kinds,
    fields: Fields,
    shown: Shown<Id>,
    refused: bool,
}

impl Spending {
    fn new(scope: Scope, names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Spending { scope, designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST), names, definitions, kinds: Kinds::new(), fields: Fields::new(), shown: Shown::new(tree::columns(&COLUMNS)), refused: true }
    }

    fn rocket_name(&self) -> TextValue {
        let partial = |why: &str| TextValue::Partial { text: Text::new("Rocket sites").expect("non-empty fallback"), reason: reason(why), bound: Bound::Partial };
        match self.definitions.rocket_building() {
            Ok(Some(building)) => match self.names.get(&building.name_key) {
                Ok(Some(name)) => match Text::new(name.as_str()) {
                    Ok(text) => TextValue::Known(text),
                    Err(_) => partial(&format!("The recording holds an empty localised name for {}", building.name_key)),
                },
                Ok(None) => partial(&format!("The recording holds no localised name for {}", building.name_key)),
                Err(why) => partial(&why),
            },
            Ok(None) => partial("No rocket building is defined in the recorded content"),
            Err(why) => partial(&why),
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.designs.forget();
        self.refused = true;
    }

    fn countries(&self, at: &Hour<'_>) -> BTreeMap<u32, Country> {
        let f = &self.fields;
        let (totals, countries, coverage, rockets) = (at.input(TOTALS), at.input(COUNTRIES), at.input(COVERAGE), at.input(ROCKETS));
        let unknown_from = |key: u128| {
            let slot = coverage.find(key)?;
            let from = coverage.number(f.unknown_from, slot)?;
            (from <= i64::from(at.hour)).then(|| unknown(coverage.number(f.unknown_reason, slot).and_then(|c| u8::try_from(c).ok()).unwrap_or(0)))
        };
        let observed = |key: u128| coverage.find(key).and_then(|slot| coverage.number(f.observed, slot));
        let run = u128::from(ProductionCoverageRow::RUN) << 8;
        let lines_unknown = unknown_from(run | u128::from(ProductionCoverageRow::LINES));
        let run_rocket = unknown_from(run | u128::from(ProductionCoverageRow::ROCKET));
        let lines_observed = observed(run | u128::from(ProductionCoverageRow::LINES));
        let rocket_run_observed = observed(run | u128::from(ProductionCoverageRow::ROCKET));
        let mut out: BTreeMap<u32, Country> = BTreeMap::new();
        for (slot, key) in totals.rows() {
            let line = Line {
                variant: (key >> 8) as u64,
                purpose: OutputPurpose::from_raw(key as u8).unwrap_or_default(),
                spent: totals.number(f.spent, slot),
                code: totals.number(f.reason, slot).and_then(|c| u8::try_from(c).ok()).unwrap_or(0),
                unproven: totals.number(f.unproven, slot).is_some_and(|u| u != 0),
                archetype: totals.number(f.archetype, slot).and_then(|t| u32::try_from(t).ok()).unwrap_or(0),
            };
            out.entry((key >> 72) as u32).or_default().lines.push(line);
        }
        for (_, key) in countries.rows() {
            out.entry(key as u32).or_default();
        }
        let world = rockets.complete() && rockets.find(0).is_some();
        if self.scope == Scope::Military && world {
            for (slot, key) in rockets.rows() {
                if key != 0 {
                    out.entry((key >> 64) as u32).or_default().rockets.push((key as u64, rockets.number(f.rocket, slot).unwrap_or(0)));
                }
            }
        }
        let refits = self.scope.purposed();
        for (&id, country) in &mut out {
            let row = countries.find(u128::from(id));
            let context = match (row, lines_unknown) {
                (None, _) => Context::NotShown,
                (Some(_), Some(why)) => Context::Unknown(why),
                (Some(_), None) => Context::Known,
            };
            let spent = row.map(|slot| countries.number(if refits { f.country_spent } else { f.without_refits }, slot));
            country.equipment = Some(context.amount(Some(spent.flatten()), UNAVAILABLE));
            country.context = Some(context);
            let own = unknown_from(u128::from(id) << 8 | u128::from(ProductionCoverageRow::ROCKET));
            country.rocket = Some(match (world, run_rocket.or(own)) {
                (false, _) => Context::Unknown(ROCKETS_NOT_RECORDED),
                (true, Some(why)) => Context::Unknown(why),
                (true, None) => Context::Known,
            });
            country.observed = lines_observed;
            country.rocket_observed = observed(u128::from(id) << 8 | u128::from(ProductionCoverageRow::ROCKET)).or(rocket_run_observed);
        }
        out
    }

    fn build(&mut self, at: &Hour<'_>, holders: &Holders, ids: &[&Country]) -> (Whole, Tree) {
        let definitions = at.input(DEFINITIONS);
        let lexical = at.input(LEXICAL);
        let scope = self.scope;
        let mut tree = Tree::default();
        let mut equipment: Result<(), &'static str> = Ok(());
        let mut rocket_total = Ok(0_i64);
        let mut mismatch = false;
        let mut unproven = false;
        let mut leaves: BTreeMap<(u64, Option<OutputPurpose>), (Acc, u32)> = BTreeMap::new();
        let mut rocket_leaves: BTreeMap<u64, Acc> = BTreeMap::new();
        for country in ids {
            if let (Ok(()), Some(Err(why))) = (equipment, country.equipment) {
                equipment = Err(why);
            }
            let context = country.context.unwrap_or(Context::NotShown);
            for line in &country.lines {
                if !scope.purposed() && line.purpose == OutputPurpose::Refit {
                    continue;
                }
                if !scope.holds(self.kinds.domain(&definitions, line.variant)) {
                    continue;
                }
                let purpose = scope.purposed().then_some(line.purpose);
                let entry = leaves.entry((line.variant, purpose)).or_default();
                entry.0.add(context.amount(Some(line.spent), unknown(line.code)));
                entry.1 = entry.1.max(line.archetype);
                unproven |= scope.purposed() && line.purpose == OutputPurpose::Unknown && line.unproven;
            }
            if scope == Scope::Military {
                let rocket = country.rocket.unwrap_or(Context::Unknown(ROCKETS_NOT_RECORDED));
                if let Context::Unknown(why) = rocket {
                    rocket_total = Err(why);
                }
                for &(variant, spent) in &country.rockets {
                    let amount = rocket.amount(Some(Some(spent)), UNAVAILABLE);
                    if let (Ok(total), Ok(v)) = (&mut rocket_total, amount) {
                        *total += v;
                    }
                    rocket_leaves.entry(variant).or_default().add(amount);
                }
                mismatch |= !country.rockets.is_empty() && matches!((country.observed, country.rocket_observed), (Some(a), Some(b)) if a != b);
            }
        }
        if let Err(why) = equipment {
            let without_rockets = scope != Scope::Military || matches!(rocket_total, Err(_) | Ok(0));
            if without_rockets && scope != Scope::DockyardPurposes {
                return (Whole { value: not_recorded(why), composition: Some(why.to_owned()) }, tree);
            }
        }
        let mut unassigned = false;
        match equipment {
            Err(why) if scope == Scope::DockyardPurposes => {
                for purpose in [OutputPurpose::New, OutputPurpose::Refit] {
                    tree.add(&[purpose_part(scope, purpose, false)], &not_recorded(why));
                }
            }
            Err(why) => tree.add(&[top(4, "~equipment", "Military factories", false)], &not_recorded(why)),
            Ok(()) => {
                for (&(variant, purpose), (acc, archetype)) in &leaves {
                    let Some(value) = acc.value() else { continue };
                    let domain = self.kinds.domain(&definitions, variant);
                    let design = design_part(&mut self.designs, at, holders, variant);
                    let kind = self.kinds.part(&self.names, &lexical, self.kinds.archetype(&definitions, *archetype, variant));
                    let path = match (domain, purpose) {
                        (None, Some(purpose)) => [unresolved(), purpose_part(scope, purpose, true), design],
                        (None, None) => [unresolved(), kind, design],
                        (Some(_), Some(purpose)) => [purpose_part(scope, purpose, false), kind, design],
                        (Some(EquipmentDomain::Land), None) => [top(1, "land", "Land", true), kind, design],
                        (Some(EquipmentDomain::Air), None) => [top(2, "air", "Air", true), kind, design],
                        (Some(EquipmentDomain::Naval), None) => [top(1, "naval", "Naval", true), kind, design],
                    };
                    unassigned |= domain.is_none();
                    tree.add(&path, &value);
                }
            }
        }
        if scope == Scope::Military {
            let rocket = Part { code: 3, key: "rocket".to_owned(), name: self.rocket_name(), paint: Some(Paint::Series(2)), art: None };
            match rocket_total {
                Err(why) => tree.add(&[rocket], &not_recorded(why)),
                Ok(_) => {
                    for (&variant, acc) in &rocket_leaves {
                        let Some(value) = acc.value() else { continue };
                        let kind = self.kinds.part(&self.names, &lexical, self.kinds.archetype(&definitions, 0, variant));
                        let design = design_part(&mut self.designs, at, holders, variant);
                        tree.add(&[rocket.clone(), kind, design], &value);
                    }
                }
            }
        }
        if unproven {
            tree.qualify(scope.unproven());
        }
        if mismatch {
            tree.qualify(MISMATCH);
        }
        let whole = if unassigned { Whole { value: not_recorded(UNASSIGNED), composition: None } } else { tree::whole_of(&tree, NOTHING) };
        (whole, tree)
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let countries = self.countries(at);
        let mut by_slot: BTreeMap<u32, Vec<&Country>> = BTreeMap::new();
        let mut unplaced = BTreeSet::new();
        for (&id, country) in &countries {
            let mut placed = false;
            for slot in holders.holding().slots_of_id(id) {
                if holders.country(slot).is_some() {
                    by_slot.entry(slot).or_default().push(country);
                    placed = true;
                }
            }
            if !placed && (!country.lines.is_empty() || !country.rockets.is_empty()) {
                unplaced.insert(id);
            }
        }
        self.shown.clear();
        let mut ids = Vec::new();
        for (&slot, held) in &by_slot {
            let Some(country) = holders.country(slot) else { continue };
            let (whole, tree) = self.build(at, holders, held);
            tree::emit(&mut self.shown, slot, country, whole, &tree, &mut ids);
        }
        let unplaced = u32::try_from(unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }
}

impl Fold for Spending {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let changed = self.designs.changes(at, held);
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            return self.refuse(&why);
        }
        for (input, table) in [(TOTALS, TableId::ProductionTotals), (COUNTRIES, TableId::ProductionCountryTotals), (COVERAGE, TableId::ProductionCoverage)] {
            let read = at.input(input);
            if !read.complete() {
                let why = read.refusal(table);
                return self.refuse(&why);
            }
        }
        let moved = [DEFINITIONS, LEXICAL, TOTALS, COUNTRIES, COVERAGE, ROCKETS].iter().any(|&i| stirred(&at.input(i)));
        if !(self.refused || at.fresh || held || changed.all || !changed.variants.is_empty() || moved) {
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        self.rebuild(at);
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
