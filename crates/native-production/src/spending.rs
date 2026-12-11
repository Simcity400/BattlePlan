use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::parts;
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, ParamSpec, Shape, Shown, State};
use replay_data::rows::{EquipmentDomain, OutputPurpose, ProductionCoverageRow, ProductionTotalRow, TableId};
use widget_data::model::{CodecError, Paint, Reader, Writer};
use widget_data::{Bound, Fixed, Value};

use crate::tree::{self, Id, Part, Tree, Whole, ic, not_recorded};

pub const SCOPE: ParamSpec = ParamSpec {
    name: "scope",
    choices: &["military", "dockyards", "air", "land", "dockyard-purposes"],
    default: "military",
    meaning: "Which spending to split: military factories by source (land, air), equipment type and design; dockyards by equipment type and design, without refits; military factories on air or on land equipment by purpose, equipment type and design; or dockyards by purpose (new ships, refits), equipment type and design",
};

pub const REFITS: ParamSpec = ParamSpec {
    name: "refits",
    choices: &["without", "with"],
    default: "without",
    meaning: "Whether the military factories and dockyards scopes count refits and conversions: with them, refit lines sit under their equipment type and design and the whole is all IC spent; the purpose scopes always show refits as their own purpose",
};

const SPENT: ColumnSpec = ColumnSpec::new(parts::VALUE, CellKind::Value, "IC spent since the branch began, across loads: ProductionTotals.spent of this run added to what earlier runs of the branch handed over at each carried join, five decimals")
    .label("Used")
    .decimals(5)
    .unit("IC");

const COLUMNS: [ColumnSpec; 13] = {
    let [owner, part, parent, name, paint, art, value, composition, factory, category, category_art, category_key] = tree::categorised(SPENT);
    [owner, part, parent, name, paint, art, value, composition, factory, category, category_art, category_key, tree::REWORKS]
};

pub static SPENDING: Descriptor = Descriptor {
    name: "production.spending",
    version: 7,
    title: "Production spending",
    shape: Shape::Table,
    key: "A parts table: the owner's whole (TAG#slot), its first level (TAG#slot/source or purpose), the equipment type under it (TAG#slot/first/type) and the design under that (TAG#slot/first/type/design)",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[SCOPE, REFITS],
    missing: "The hour is refused, naming the table, while who holds each tag, ProductionTotals, ProductionCountryTotals or ProductionCoverage is not complete. A country whose production totals are not recorded, or whose spending the recording marks unknown from an hour, is not recorded with that reason; a design whose spending is not recorded is not recorded with the recorded reason, and its parents are lower bounds. A design whose equipment type is not recorded sits under \"Type not resolved\", and then which factories spent the whole is not recorded. Names the recording cannot give are partial or not recorded with their reason. The recorder's totals restart at each run; a carried join hands this fold the branch's totals so far and they are added to the new run's, at least, naming the hours, when the join missed hours or the run's first hour",
};

const DEFINITION_FIELDS: [&str; 5] = ["classifier_flags", "archetype_token", "equipment_token", "origin_link", "design"];
const TOTAL_FIELDS: [&str; 4] = ["spent", "spent_reason", "unproven", "archetype"];
const COUNTRY_FIELDS: [&str; 2] = ["spent", "spent_without_refits"];
const COVERAGE_FIELDS: [&str; 2] = ["spending_unknown_from", "spending_reason"];

pub(crate) const FIRST: usize = HOLDER_TABLES.len();
pub(crate) const LEXICAL: usize = FIRST + 1;
pub(crate) const LINKS: usize = FIRST + designs::LINKS;
pub(crate) const DEFINITIONS: usize = FIRST + designs::INPUTS.len();
const TOTALS: usize = DEFINITIONS + 1;
const COUNTRIES: usize = DEFINITIONS + 2;
const COVERAGE: usize = DEFINITIONS + 3;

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
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |instance, facts| {
        let scope = Scope::of(instance.params.get(SCOPE.name).unwrap_or(SCOPE.default));
        let refits = scope.purposed() || instance.params.get(REFITS.name) == Some("with");
        fold::lent(Spending::new(scope, refits, Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs)
    },
};

pub(crate) const NOT_RECORDED: &str = "Spending was not recorded";
const UNAVAILABLE: &str = "Spending is unavailable at this time";
const UNASSIGNED: &str = "Some designs\u{2019} equipment types are not recorded at this hour, so which factories spent their IC is not known";
pub(crate) const NOTHING: &str = "Nothing spent yet";
const UNPLACED: &str = "Some production spending could not be placed on a country because no tag holds its country at this hour";
const TYPE_NOT_RECORDED: &str = "Equipment Type Not Recorded";
pub const MISSED_AT_LOAD: &str = "Spending in hours the recording missed at a load is not counted";

const HELD: u8 = handover::OWN;
const HELD_COUNTRIES: u8 = handover::OWN + 1;
const BANKED: u8 = handover::OWN + 2;
const BANKED_COUNTRIES: u8 = handover::OWN + 3;
const MISSED: u8 = handover::OWN + 4;
const UNCOUNTED: u8 = handover::OWN + 5;
const JOINED: u8 = 0;
const STALE: u8 = 1;
const UNREAD: u8 = 2;

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let key = key?;
    let mut cells = tree::categorised_cells(facts, key)?;
    cells.push(tree::reworks_cell(&facts.definitions, key));
    Some(Named::Cells(cells))
}

pub(crate) fn put_spent(spent: &Option<i64>, w: &mut Writer) {
    w.opt(spent, |w, spent| w.i64(*spent));
}

pub(crate) fn spent_of(r: &mut Reader<'_>) -> Result<Option<i64>, CodecError> {
    r.opt(|r| r.i64())
}

pub(crate) fn sum_spent(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    a?.checked_add(b?)
}

fn put_line(line: &Line, w: &mut Writer) {
    put_spent(&line.spent, w);
    w.u8(line.code);
    w.bool(line.unproven);
    w.u64(u64::from(line.archetype));
}

fn line_of(r: &mut Reader<'_>) -> Result<Line, CodecError> {
    Ok(Line { variant: 0, purpose: OutputPurpose::default(), spent: spent_of(r)?, code: r.u8()?, unproven: r.bool()?, archetype: u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)? })
}

fn put_missed(_: &(), _: &mut Writer) {}

fn missed_of(_: &mut Reader<'_>) -> Result<(), CodecError> {
    Ok(())
}

pub(crate) fn unknown(code: u8) -> &'static str {
    match code {
        ProductionTotalRow::NOT_RECORDED => NOT_RECORDED,
        ProductionTotalRow::LOST_OUTPUT => "Final production output was not recorded",
        ProductionTotalRow::MISSED_PUBLICATION => "Production spending publication was missed",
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    variant: u64,
    purpose: OutputPurpose,
    spent: Option<i64>,
    code: u8,
    unproven: bool,
    archetype: u32,
}

struct Fields {
    spent: usize,
    reason: usize,
    unproven: usize,
    archetype: usize,
    country_spent: usize,
    without_refits: usize,
    unknown_from: usize,
    unknown_reason: usize,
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
            unknown_from: c(TableId::ProductionCoverage, "spending_unknown_from"),
            unknown_reason: c(TableId::ProductionCoverage, "spending_reason"),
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
    used_variants: RefCell<HashSet<u64>>,
    used_tokens: RefCell<HashSet<u32>>,
    domains: RefCell<HashMap<u64, Option<EquipmentDomain>>>,
    archetypes: RefCell<HashMap<u64, u32>>,
    parts: RefCell<HashMap<u32, Part>>,
}

impl Kinds {
    pub(crate) fn new() -> Self {
        Kinds {
            flags: fold::column(TableId::VariantDefinitions, "classifier_flags"),
            archetype: fold::column(TableId::VariantDefinitions, "archetype_token"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            used_variants: RefCell::new(HashSet::new()),
            used_tokens: RefCell::new(HashSet::new()),
            domains: RefCell::new(HashMap::new()),
            archetypes: RefCell::new(HashMap::new()),
            parts: RefCell::new(HashMap::new()),
        }
    }

    pub(crate) fn forget(&self) {
        self.used_variants.borrow_mut().clear();
        self.used_tokens.borrow_mut().clear();
        self.domains.borrow_mut().clear();
        self.archetypes.borrow_mut().clear();
        self.parts.borrow_mut().clear();
    }

    pub(crate) fn touched_definitions(&self, definitions: &In<'_>) -> Vec<u64> {
        if definitions.whole || definitions.moved {
            self.domains.borrow_mut().clear();
            self.archetypes.borrow_mut().clear();
            return Vec::new();
        }
        let mut variants = Vec::new();
        if !definitions.quiet() {
            let used = self.used_variants.borrow();
            let mut domains = self.domains.borrow_mut();
            let mut archetypes = self.archetypes.borrow_mut();
            for (_, key) in definitions.deleted().iter().copied().chain(definitions.touched()) {
                if let Ok(id) = u64::try_from(key) {
                    domains.remove(&id);
                    archetypes.remove(&id);
                    if used.contains(&id) {
                        variants.push(id);
                    }
                }
            }
        }
        variants
    }

    pub(crate) fn touched(&self, definitions: &In<'_>, lexical: &In<'_>) -> (bool, Vec<u64>) {
        let lex = lexical.whole
            || lexical.moved
            || (!lexical.quiet() && {
                let used = self.used_tokens.borrow();
                lexical.deleted().iter().copied().chain(lexical.touched()).any(|(_, key)| u32::try_from(key).is_ok_and(|tok| used.contains(&tok)))
            });
        if lex {
            self.parts.borrow_mut().clear();
        }
        let variants = self.touched_definitions(definitions);
        if lex || definitions.whole || definitions.moved {
            return (true, Vec::new());
        }
        (false, variants)
    }

    pub(crate) fn domain(&self, definitions: &In<'_>, variant: u64) -> Option<EquipmentDomain> {
        if let Some(&cached) = self.domains.borrow().get(&variant) {
            return cached;
        }
        self.used_variants.borrow_mut().insert(variant);
        if !definitions.complete() {
            return None;
        }
        let domain = definitions.find(u128::from(variant)).and_then(|slot| definitions.number(self.flags, slot)).map(|flags| EquipmentDomain::of(flags as u64));
        self.domains.borrow_mut().insert(variant, domain);
        domain
    }

    pub(crate) fn archetype(&self, definitions: &In<'_>, recorded: u32, variant: u64) -> u32 {
        if recorded > 0 {
            return recorded;
        }
        if let Some(&cached) = self.archetypes.borrow().get(&variant) {
            return cached;
        }
        self.used_variants.borrow_mut().insert(variant);
        if !definitions.complete() {
            return recorded;
        }
        let arch = definitions.find(u128::from(variant)).and_then(|slot| definitions.number(self.archetype, slot)).and_then(|t| u32::try_from(t).ok()).unwrap_or(0);
        self.archetypes.borrow_mut().insert(variant, arch);
        arch
    }

    pub(crate) fn part(&self, names: &Names, definitions: &Definitions, lexical: &In<'_>, token: u32) -> Part {
        if token == 0 {
            return Part::named(MID_NO_TYPE, "~type", TYPE_NOT_RECORDED, None);
        }
        if let Some(cached) = self.parts.borrow().get(&token) {
            return cached.clone();
        }
        self.used_tokens.borrow_mut().insert(token);
        let (code, key) = (MID_TYPE | u64::from(token), format!("t{token}"));
        let part = if !lexical.complete() {
            Part::missing(code, key, &lexical.refusal())
        } else {
            match lexical.find(u128::from(token)).and_then(|slot| lexical.text(self.literal, slot)).filter(|t| !t.is_empty()).map(std::str::from_utf8) {
                Some(Ok(spelling)) => Part::looked(code, key, names, definitions, spelling),
                Some(Err(_)) => Part::missing(code, key, "This equipment type's name could not be read from the recording"),
                None => Part::missing(code, key, "This equipment type's name was not recorded"),
            }
        };
        self.parts.borrow_mut().insert(token, part.clone());
        part
    }
}

pub(crate) fn design_part(designs: &mut Designs, at: &Hour<'_>, holders: &Holders, variant: u64) -> Part {
    Part::designed(variant.saturating_add(1), format!("v{variant}"), designs.design_keyed(at, holders, variant))
}

pub struct Spending {
    scope: Scope,
    refits: bool,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    palette: Arc<tree::CategoryPalette>,
    designs: Designs,
    kinds: Kinds,
    targets: crate::rework::Targets,
    fields: Fields,
    shown: Shown<Id>,
    keyed: Keyed,
    lines: HashMap<u32, HashMap<(u64, u8), Line>>,
    country_spent: HashMap<u32, Option<i64>>,
    held: Kept<(u32, u64, u8), Line>,
    held_countries: Kept<u32, Option<i64>>,
    banked: Kept<(u32, u64, u8), Line>,
    banked_countries: Kept<u32, Option<i64>>,
    missed: Kept<u8, ()>,
    uncounted: dataset::uncounted::Uncounted,
    emitted: HashMap<u32, Vec<Id>>,
    unplaced: BTreeSet<u32>,
    linked: BTreeMap<u32, u32>,
    lines_unknown: Option<&'static str>,
    refused: bool,
    reread: bool,
    kept_held: bool,
    pruned: bool,
    design_parts: HashMap<u64, Arc<Part>>,
    kind_parts: HashMap<u32, Arc<Part>>,
    fixed_parts: FixedParts,
}

struct FixedParts {
    land: Arc<Part>,
    air: Arc<Part>,
    naval: Arc<Part>,
    unresolved: Arc<Part>,
    purposes: HashMap<(u8, bool), Arc<Part>>,
}

impl FixedParts {
    fn new(scope: Scope) -> Self {
        let mut purposes = HashMap::new();
        for purpose in [OutputPurpose::New, OutputPurpose::Refit, OutputPurpose::Converted, OutputPurpose::Unknown] {
            purposes.insert((purpose.raw(), false), Arc::new(purpose_part(scope, purpose, false)));
            purposes.insert((purpose.raw(), true), Arc::new(purpose_part(scope, purpose, true)));
        }
        Self {
            land: Arc::new(top(1, "land", "Land", true)),
            air: Arc::new(top(2, "air", "Air", true)),
            naval: Arc::new(top(1, "naval", "Naval", true)),
            unresolved: Arc::new(unresolved()),
            purposes,
        }
    }

    fn purpose(&self, purpose: OutputPurpose, nested: bool) -> &Arc<Part> {
        &self.purposes[&(purpose.raw(), nested)]
    }
}

impl Spending {
    fn new(scope: Scope, refits: bool, names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let palette = Arc::new(tree::CategoryPalette::new(&names));
        Spending {
            scope,
            refits,
            palette,
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            definitions,
            names,
            kinds: Kinds::new(),
            targets: crate::rework::Targets::default(),
            fields: Fields::new(),
            shown: Shown::new(tree::columns(&COLUMNS)),
            keyed: Keyed::default(),
            lines: HashMap::new(),
            country_spent: HashMap::new(),
            held: Kept::new(),
            held_countries: Kept::new(),
            banked: Kept::new(),
            banked_countries: Kept::new(),
            missed: Kept::new(),
            uncounted: dataset::uncounted::Uncounted::new(),
            emitted: HashMap::new(),
            unplaced: BTreeSet::new(),
            linked: BTreeMap::new(),
            lines_unknown: None,
            refused: true,
            reread: false,
            kept_held: false,
            pruned: false,
            design_parts: HashMap::new(),
            kind_parts: HashMap::new(),
            fixed_parts: FixedParts::new(scope),
        }
    }

    fn mirror(&mut self) {
        let mut lines: BTreeMap<(u32, u64, u8), Line> = BTreeMap::new();
        for (&id, held) in &self.lines {
            for (&(variant, purpose), line) in held {
                lines.insert((id, variant, purpose), Line { variant: 0, purpose: OutputPurpose::default(), ..line.clone() });
            }
        }
        self.held.retain(|key, _| lines.contains_key(key));
        for (key, line) in lines {
            self.held.insert(key, line);
        }
        self.held_countries.retain(|id, _| self.country_spent.contains_key(id));
        for (&id, &spent) in &self.country_spent {
            self.held_countries.insert(id, spent);
        }
    }

    fn line(&self, id: u32, variant: u64, purpose: u8) -> Option<Line> {
        let now = self.lines.get(&id).and_then(|lines| lines.get(&(variant, purpose)));
        match (self.banked.get(&(id, variant, purpose)), now) {
            (None, None) => None,
            (Some(before), None) => Some(Line { variant, purpose: OutputPurpose::from_raw(purpose).unwrap_or_default(), ..before.clone() }),
            (None, Some(now)) => Some(now.clone()),
            (Some(before), Some(now)) => Some(Line {
                spent: sum_spent(before.spent, now.spent),
                code: if now.spent.is_none() { now.code } else { before.code },
                unproven: before.unproven || now.unproven,
                archetype: now.archetype.max(before.archetype),
                ..now.clone()
            }),
        }
    }

    fn lines_of(&self, id: u32) -> Vec<Line> {
        let mut keys: BTreeSet<(u64, u8)> = self.lines.get(&id).map(|lines| lines.keys().copied().collect()).unwrap_or_default();
        keys.extend(self.banked.range((id, 0, 0)..=(id, u64::MAX, u8::MAX)).map(|(&(_, variant, purpose), _)| (variant, purpose)));
        keys.into_iter().filter_map(|(variant, purpose)| self.line(id, variant, purpose)).collect()
    }

    fn country(&self, id: u32) -> Option<Option<i64>> {
        match (self.banked_countries.get(&id), self.country_spent.get(&id)) {
            (None, None) => None,
            (Some(&before), None) => Some(before),
            (None, Some(&now)) => Some(now),
            (Some(&before), Some(&now)) => Some(sum_spent(before, now)),
        }
    }

    fn settle_kept(&mut self) {
        if std::mem::take(&mut self.pruned) || self.shown.fault().is_some() {
            tree::kept_to_shown(&mut self.keyed, &self.shown);
        }
        self.keyed.settle();
        self.held.settle();
        self.held_countries.settle();
        self.banked.settle();
        self.banked_countries.settle();
        self.missed.settle();
        self.uncounted.settle();
    }

    fn spends(&self, id: u32) -> bool {
        self.lines.contains_key(&id) || self.country_spent.contains_key(&id) || self.banked_countries.contains_key(&id) || self.banked.range((id, 0, 0)..=(id, u64::MAX, u8::MAX)).next().is_some()
    }

    fn refuse_read(&mut self, why: &str) {
        self.missed.insert(STALE, ());
        self.refuse(why);
    }

    fn holds_unread(&self) -> bool {
        self.missed.contains_key(&STALE) || self.missed.contains_key(&UNREAD)
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.keyed.clear();
        self.lines.clear();
        self.country_spent.clear();
        self.emitted.clear();
        self.unplaced.clear();
        self.linked.clear();
        self.lines_unknown = None;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.designs.forget();
        self.kinds.forget();
        self.design_parts.clear();
        self.kind_parts.clear();
        self.pruned = false;
        self.refused = true;
    }

    fn read_line(&self, totals: &In<'_>, slot: u32, key: u128) -> Line {
        let f = &self.fields;
        Line {
            variant: (key >> 8) as u64,
            purpose: OutputPurpose::from_raw(key as u8).unwrap_or_default(),
            spent: totals.number(f.spent, slot),
            code: totals.number(f.reason, slot).and_then(|c| u8::try_from(c).ok()).unwrap_or(0),
            unproven: totals.number(f.unproven, slot).is_some_and(|u| u != 0),
            archetype: totals.number(f.archetype, slot).and_then(|t| u32::try_from(t).ok()).unwrap_or(0),
        }
    }

    fn read_lines_unknown(&self, at: &Hour<'_>) -> Option<&'static str> {
        let f = &self.fields;
        let coverage = at.input(COVERAGE);
        let run = u128::from(ProductionCoverageRow::RUN) << 8;
        let slot = coverage.find(run | u128::from(ProductionCoverageRow::LINES))?;
        let from = coverage.number(f.unknown_from, slot)?;
        (from <= i64::from(at.hour)).then(|| unknown(coverage.number(f.unknown_reason, slot).and_then(|c| u8::try_from(c).ok()).unwrap_or(0)))
    }

    fn cached_design_part(&mut self, at: &Hour<'_>, holders: &Holders, variant: u64) -> Arc<Part> {
        if let Some(part) = self.design_parts.get(&variant) {
            return Arc::clone(part);
        }
        let part = Arc::new(design_part(&mut self.designs, at, holders, variant));
        self.design_parts.insert(variant, Arc::clone(&part));
        part
    }

    fn cached_kind_part(&mut self, lexical: &In<'_>, token: u32) -> Arc<Part> {
        if let Some(part) = self.kind_parts.get(&token) {
            return Arc::clone(part);
        }
        let mut kind = self.kinds.part(&self.names, &self.definitions, lexical, token);
        let targeted = kind.named.as_ref().and_then(|shared| match shared.key() {
            NameKey::List(keys) if matches!(keys.as_slice(), [_, NameKey::Spelling(_)]) => {
                let mut keys = keys.clone();
                keys.push(self.targets.key(&keys[1]));
                Some(dataset::keyed::SharedKey::new(NameKey::List(keys)))
            }
            _ => None,
        });
        if targeted.is_some() {
            kind.named = targeted;
        }
        let part = Arc::new(kind);
        self.kind_parts.insert(token, Arc::clone(&part));
        part
    }

    fn build(&mut self, at: &Hour<'_>, holders: &Holders, ids: &[u32]) -> (Whole, Tree) {
        let definitions = at.input(DEFINITIONS);
        let lexical = at.input(LEXICAL);
        let scope = self.scope;
        let mut tree = Tree::moved_with(Arc::clone(&self.palette), Arc::clone(&self.definitions));
        let mut equipment: Result<(), &'static str> = Ok(());
        let mut unproven = false;
        let mut leaves: BTreeMap<(u64, Option<OutputPurpose>), (Acc, u32)> = BTreeMap::new();
        for &id in ids {
            let row = self.country(id);
            let context = match (row, self.lines_unknown) {
                (None, _) => Context::NotShown,
                (Some(_), Some(why)) => Context::Unknown(why),
                (Some(_), None) => Context::Known,
            };
            if let (Ok(()), Err(why)) = (equipment, context.amount(Some(row.flatten()), UNAVAILABLE)) {
                equipment = Err(why);
            }
            let has_banked = self.banked.range((id, 0, 0)..=(id, u64::MAX, u8::MAX)).next().is_some();
            if has_banked {
                for line in &self.lines_of(id) {
                    if !self.refits && line.purpose == OutputPurpose::Refit {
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
            } else if let Some(lines) = self.lines.get(&id) {
                for line in lines.values() {
                    if !self.refits && line.purpose == OutputPurpose::Refit {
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
            }
        }
        if let Err(why) = equipment
            && scope != Scope::DockyardPurposes
        {
            return (Whole { value: not_recorded(why), composition: Some(why.to_owned()) }, tree);
        }
        let mut unassigned = false;
        match equipment {
            Err(why) if scope == Scope::DockyardPurposes => {
                for purpose in [OutputPurpose::New, OutputPurpose::Refit] {
                    tree.add_shared(&[self.fixed_parts.purpose(purpose, false)], &not_recorded(why));
                }
            }
            Err(why) => tree.add(&[top(4, "~equipment", "Military factories", false)], &not_recorded(why)),
            Ok(()) => {
                for (&(variant, purpose), (acc, archetype)) in &leaves {
                    let Some(value) = acc.value() else { continue };
                    let domain = self.kinds.domain(&definitions, variant);
                    let design = self.cached_design_part(at, holders, variant);
                    let token = self.kinds.archetype(&definitions, *archetype, variant);
                    let kind = self.cached_kind_part(&lexical, token);
                    match (domain, purpose) {
                        (None, Some(purpose)) => tree.add_shared(&[&self.fixed_parts.unresolved, self.fixed_parts.purpose(purpose, true), &design], &value),
                        (None, None) => tree.add_shared(&[&self.fixed_parts.unresolved, &kind, &design], &value),
                        (Some(_), Some(purpose)) => tree.add_shared(&[self.fixed_parts.purpose(purpose, false), &kind, &design], &value),
                        (Some(EquipmentDomain::Land), None) => tree.add_shared(&[&self.fixed_parts.land, &kind, &design], &value),
                        (Some(EquipmentDomain::Air), None) => tree.add_shared(&[&self.fixed_parts.air, &kind, &design], &value),
                        (Some(EquipmentDomain::Naval), None) => tree.add_shared(&[&self.fixed_parts.naval, &kind, &design], &value),
                    }
                    unassigned |= domain.is_none();
                }
            }
        }
        if unproven {
            tree.qualify(scope.unproven());
        }
        if self.missed.contains_key(&JOINED) {
            tree.at_least(&self.uncounted.reason().unwrap_or_else(|| MISSED_AT_LOAD.to_owned()));
        }
        let whole = if unassigned { Whole { value: not_recorded(UNASSIGNED), composition: None } } else { tree::whole_of(&tree, NOTHING) };
        (whole, tree)
    }

    fn emit_slot(&mut self, at: &Hour<'_>, holders: &Holders, slot: u32) {
        let old = self.emitted.remove(&slot);
        let Some(country) = holders.country(slot) else {
            if let Some(old) = old {
                for id in old {
                    self.shown.remove(id);
                    self.pruned = true;
                }
            }
            return;
        };
        let linked = self.linked.iter().filter(|&(_, &at)| at == slot).map(|(&id, _)| id);
        let held: Vec<u32> = holders.holding().ids_of_slot(slot).chain(linked).filter(|&id| self.spends(id)).collect();
        if held.is_empty() {
            if let Some(old) = old {
                for id in old {
                    self.shown.remove(id);
                    self.pruned = true;
                }
            }
            return;
        }
        let (whole, tree) = self.build(at, holders, &held);
        let mut ids = Vec::new();
        tree::emit(&mut self.shown, slot, country, whole, &tree, &mut ids, Some(&mut self.keyed));
        if let Some(old) = old
            && old != ids
        {
            let keep: HashSet<Id> = ids.iter().copied().collect();
            for id in old {
                if !keep.contains(&id) {
                    self.shown.remove(id);
                    self.pruned = true;
                }
            }
        }
        self.emitted.insert(slot, ids);
    }

    fn place(&mut self, holders: &Holders, links: &In<'_>, id: u32) -> Vec<u32> {
        let mut slots: Vec<u32> = holders.holding().slots_of_id(id).filter(|&slot| holders.country(slot).is_some()).collect();
        let was = self.linked.remove(&id);
        if slots.is_empty()
            && let Some(slot) = holders.country_of(links, id)
        {
            self.linked.insert(id, slot);
            slots.push(slot);
        }
        if slots.is_empty() && !self.lines_of(id).is_empty() && !holders.placeholder(id) {
            self.unplaced.insert(id);
        } else {
            self.unplaced.remove(&id);
        }
        slots.extend(was);
        slots
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (totals, countries) = (at.input(TOTALS), at.input(COUNTRIES));
        self.lines.clear();
        self.country_spent.clear();
        self.emitted.clear();
        self.unplaced.clear();
        self.linked.clear();
        let links = at.input(LINKS);
        let before: Vec<Id> = self.shown.ids().collect();
        self.lines_unknown = self.read_lines_unknown(at);
        for (slot, key) in totals.rows() {
            let id = (key >> 72) as u32;
            let line = self.read_line(&totals, slot, key);
            self.lines.entry(id).or_default().insert((line.variant, key as u8), line);
        }
        let spent_col = if self.refits { self.fields.country_spent } else { self.fields.without_refits };
        for (slot, key) in countries.rows() {
            self.country_spent.insert(key as u32, countries.number(spent_col, slot));
        }
        self.mirror();
        let mut slots: BTreeSet<u32> = BTreeSet::new();
        let mut all_ids: BTreeSet<u32> = self.lines.keys().chain(self.country_spent.keys()).copied().collect();
        self.missed.remove(&STALE);
        self.missed.remove(&UNREAD);
        all_ids.extend(self.banked.keys().map(|&(id, _, _)| id).chain(self.banked_countries.keys().copied()));
        for id in all_ids {
            slots.extend(self.place(holders, &links, id));
        }
        for slot in slots {
            self.emit_slot(at, holders, slot);
        }
        let shown: HashSet<Id> = self.emitted.values().flatten().copied().collect();
        for id in before.into_iter().filter(|id| !shown.contains(id)) {
            self.shown.remove(id);
        }
        self.pruned = true;
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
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
            return self.refuse_read(&why);
        }
        for input in [TOTALS, COUNTRIES, COVERAGE] {
            let read = at.input(input);
            if !read.complete() {
                let why = read.refusal();
                return self.refuse_read(&why);
            }
        }
        let (totals, countries, coverage) = (at.input(TOTALS), at.input(COUNTRIES), at.input(COVERAGE));
        let targets_changed = self.targets.refresh(&at.input(DEFINITIONS), &at.input(LEXICAL), at.fresh || self.refused);
        let (kinds_all, kinds_variants) = self.kinds.touched(&at.input(DEFINITIONS), &at.input(LEXICAL));
        if changed.all || holders.whole() || holders.renamed() {
            self.design_parts.clear();
        } else {
            for &v in &changed.variants {
                self.design_parts.remove(&v);
            }
        }
        if kinds_all || targets_changed {
            self.kind_parts.clear();
        }
        let next_unknown = self.read_lines_unknown(at);
        let unknown_changed = next_unknown != self.lines_unknown;
        let rebuild_all = self.refused
            || std::mem::take(&mut self.reread)
            || at.fresh
            || holders.whole()
            || holders.renamed()
            || changed.all
            || kinds_all
            || targets_changed
            || unknown_changed
            || totals.whole
            || totals.moved
            || countries.whole
            || countries.moved
            || coverage.whole
            || coverage.moved;
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if rebuild_all {
            self.rebuild(at);
            return;
        }
        let mut dirty_ids: BTreeSet<u32> = BTreeSet::new();
        let mut dirty_slots: BTreeSet<u32> = BTreeSet::new();
        if !totals.quiet() {
            for &(_, key) in totals.deleted() {
                let id = (key >> 72) as u32;
                let variant = (key >> 8) as u64;
                let purpose = key as u8;
                if let Some(map) = self.lines.get_mut(&id) {
                    map.remove(&(variant, purpose));
                    if map.is_empty() {
                        self.lines.remove(&id);
                    }
                    self.held.remove(&(id, variant, purpose));
                    dirty_ids.insert(id);
                }
            }
            let definitions = at.input(DEFINITIONS);
            for (slot, key) in totals.touched() {
                let id = (key >> 72) as u32;
                let line = self.read_line(&totals, slot, key);
                let purpose = key as u8;
                let map = self.lines.entry(id).or_default();
                let entry_key = (line.variant, purpose);
                if map.get(&entry_key) != Some(&line) {
                    let existed = map.contains_key(&entry_key);
                    let affects = !existed
                        || ((self.refits || line.purpose != OutputPurpose::Refit) && self.scope.holds(self.kinds.domain(&definitions, line.variant)));
                    self.held.insert((id, line.variant, purpose), Line { variant: 0, purpose: OutputPurpose::default(), ..line });
                    map.insert(entry_key, line);
                    if affects {
                        dirty_ids.insert(id);
                    }
                }
            }
        }
        if !countries.quiet() {
            let spent_col = if self.refits { self.fields.country_spent } else { self.fields.without_refits };
            for &(_, key) in countries.deleted() {
                let id = key as u32;
                if self.country_spent.remove(&id).is_some() {
                    self.held_countries.remove(&id);
                    dirty_ids.insert(id);
                }
            }
            for (slot, key) in countries.touched() {
                let id = key as u32;
                let next = countries.number(spent_col, slot);
                let was_state = self.country(id).map(|o| o.is_some());
                if self.country_spent.insert(id, next) != Some(next) {
                    self.held_countries.insert(id, next);
                    if self.country(id).map(|o| o.is_some()) != was_state {
                        dirty_ids.insert(id);
                    }
                }
            }
        }
        if !changed.variants.is_empty() || !kinds_variants.is_empty() {
            let vset: HashSet<u64> = changed.variants.iter().chain(&kinds_variants).copied().collect();
            for (&id, map) in &self.lines {
                if map.keys().any(|&(v, _)| vset.contains(&v)) {
                    dirty_ids.insert(id);
                }
            }
        }
        for &slot in holders.changed() {
            dirty_slots.insert(slot);
            for id in holders.holding().ids_of_slot(slot) {
                dirty_ids.insert(id);
            }
        }
        if !holders.changed().is_empty() {
            let check: Vec<u32> = self.unplaced.iter().copied().collect();
            for id in check {
                dirty_ids.insert(id);
            }
        }
        if dirty_ids.is_empty() && dirty_slots.is_empty() {
            return;
        }
        self.missed.remove(&STALE);
        self.missed.remove(&UNREAD);
        let links = at.input(LINKS);
        for id in dirty_ids {
            dirty_slots.extend(self.place(holders, &links, id));
            dirty_slots.extend(holders.holding().slots_of_id(id));
        }
        for slot in dirty_slots {
            self.emit_slot(at, holders, slot);
        }
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }

    fn gap(&mut self, why: &str) {
        self.missed.insert(UNREAD, ());
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let taken = self.shown.take(out);
        self.settle_kept();
        taken
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        let taken = self.shown.take_changed(out);
        self.settle_kept();
        taken
    }

    fn settle(&mut self) -> bool {
        let settled = self.shown.settle();
        self.settle_kept();
        settled
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        for (key, line) in self.held.iter().map(|(key, line)| (*key, line.clone())).collect::<Vec<_>>() {
            let banked = match self.banked.get(&key) {
                Some(before) => Line { spent: sum_spent(before.spent, line.spent), code: if line.spent.is_none() { line.code } else { before.code }, unproven: before.unproven || line.unproven, archetype: line.archetype.max(before.archetype), ..line },
                None => line,
            };
            self.banked.insert(key, banked);
        }
        for (id, spent) in self.held_countries.iter().map(|(id, spent)| (*id, *spent)).collect::<Vec<_>>() {
            let banked = self.banked_countries.get(&id).map_or(spent, |&before| sum_spent(before, spent));
            self.banked_countries.insert(id, banked);
        }
        let stale = self.missed.remove(&STALE).is_some();
        self.missed.remove(&UNREAD);
        if self.uncounted.restarted(seam, stale) {
            self.missed.insert(JOINED, ());
        }
        self.lines.clear();
        self.country_spent.clear();
        self.mirror();
        self.reread = true;
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.shown.export(handover::SHOWN, out)
            && self.held.export(HELD, out, put_line)
            && self.held_countries.export(HELD_COUNTRIES, out, put_spent)
            && self.banked.export(BANKED, out, put_line)
            && self.banked_countries.export(BANKED_COUNTRIES, out, put_spent)
            && self.missed.export(MISSED, out, put_missed) && self.uncounted.export(UNCOUNTED, out)
            && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, HELD, HELD_COUNTRIES, BANKED, BANKED_COUNTRIES, MISSED, UNCOUNTED, UNCOUNTED + 1, handover::KEYS])?;
        self.shown.import(handover::SHOWN, records)?;
        self.held.import(HELD, records, line_of)?;
        self.held_countries.import(HELD_COUNTRIES, records, spent_of)?;
        self.banked.import(BANKED, records, line_of)?;
        self.banked_countries.import(BANKED_COUNTRIES, records, spent_of)?;
        self.missed.import(MISSED, records, missed_of)?;
        self.uncounted.import(UNCOUNTED, records)?;
        self.keyed.import(records)?;
        self.lines.clear();
        for (&(id, variant, purpose), line) in self.held.iter() {
            self.lines.entry(id).or_default().insert((variant, purpose), Line { variant, purpose: OutputPurpose::from_raw(purpose).unwrap_or_default(), ..line.clone() });
        }
        self.country_spent = self.held_countries.iter().map(|(&id, &spent)| (id, spent)).collect();
        self.design_parts.clear();
        self.kind_parts.clear();
        self.pruned = true;
        self.refused = self.shown.shown().missing.is_some();
        self.reread = true;
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let shown = self.shown.changed(handover::SHOWN, out);
        let held = self.held.changed(HELD, out, put_line);
        let countries = self.held_countries.changed(HELD_COUNTRIES, out, put_spent);
        let banked = self.banked.changed(BANKED, out, put_line);
        let banked_countries = self.banked_countries.changed(BANKED_COUNTRIES, out, put_spent);
        let missed = self.missed.changed(MISSED, out, put_missed) & self.uncounted.changed(UNCOUNTED, out);
        let keyed = self.keyed.changed(out);
        shown && held && countries && banked && banked_countries && missed && keyed
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let held = !self.holds_unread() || (self.held.export_packed(HELD, out, put_line) && self.held_countries.export_packed(HELD_COUNTRIES, out, put_spent));
        held && self.banked.export_packed(BANKED, out, put_line) && self.banked_countries.export_packed(BANKED_COUNTRIES, out, put_spent) && self.missed.export_packed(MISSED, out, put_missed) && self.uncounted.export_packed(UNCOUNTED, out)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[HELD, HELD_COUNTRIES, BANKED, BANKED_COUNTRIES, MISSED, UNCOUNTED, UNCOUNTED + 1])?;
        self.held.import_packed(HELD, records, line_of)?;
        self.held_countries.import_packed(HELD_COUNTRIES, records, spent_of)?;
        self.banked.import_packed(BANKED, records, line_of)?;
        self.banked_countries.import_packed(BANKED_COUNTRIES, records, spent_of)?;
        self.missed.import_packed(MISSED, records, missed_of)?;
        self.uncounted.import_packed(UNCOUNTED, records)?;
        self.design_parts.clear();
        self.kind_parts.clear();
        self.pruned = true;
        self.kept_held = self.holds_unread();
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let banked = self.banked.changed_packed(BANKED, out, put_line);
        let banked_countries = self.banked_countries.changed_packed(BANKED_COUNTRIES, out, put_spent);
        let missed = self.missed.changed_packed(MISSED, out, put_missed) & self.uncounted.changed_packed(UNCOUNTED, out);
        let held = self.holds_unread();
        let was = std::mem::replace(&mut self.kept_held, held);
        if !(banked && banked_countries && missed) {
            return false;
        }
        if held {
            let mut lines = None;
            let mut countries = None;
            if !self.held.export_packed(HELD, &mut |_, b| lines = Some(b.to_vec()), put_line) || !self.held_countries.export_packed(HELD_COUNTRIES, &mut |_, b| countries = Some(b.to_vec()), put_spent) {
                return false;
            }
            out(handover::key(HELD, 0), lines.as_deref());
            out(handover::key(HELD_COUNTRIES, 0), countries.as_deref());
        } else if was {
            out(handover::key(HELD, 0), None);
            out(handover::key(HELD_COUNTRIES, 0), None);
        }
        true
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
