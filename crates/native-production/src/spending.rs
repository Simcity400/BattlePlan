use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, ParamSpec, Shape, Shown, parts};
use dataset::rows::{Population, reason};
use replay_data::rows::{EquipmentDomain, OutputPurpose, ProductionCoverageRow, ProductionTotalRow, TableId};
use widget_data::model::{CodecError, Paint, Reader, Writer};
use widget_data::{Bound, Fixed, Value};

use crate::tree::{self, CategoryPalette, Id, Part, Tree, Whole, ic, not_recorded};
use crate::construction::missed_of;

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

pub(crate) static SPENDING: Descriptor = Descriptor {
    name: "production.spending",
    version: 10,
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
    stored: Stored::Nothing,
    seed: Seed::RunCarried,
    series: false,
    open: |instance, facts| {
        let scope = Scope::of(instance.params.get(SCOPE.name).unwrap_or(SCOPE.default));
        let refits = scope.purposed() || instance.params.get(REFITS.name) == Some("with");
        fold::lent(Spending::new(scope, refits, Arc::clone(&facts.names), Arc::clone(&facts.definitions), instance.rows().map(str::to_owned)), facts, DATASET.inputs)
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

struct SlotNode {
    id: Id,
    sum: tree::Sum,
    value: Value,
}

struct SlotLedger {
    country_id: u32,
    nodes: Vec<SlotNode>,
    leaves: HashMap<(u64, Option<OutputPurpose>), ([u32; 4], Value)>,
}

impl SlotLedger {
    fn from_tree(slot: u32, country_id: u32, tree: Tree, leaf_paths: Vec<((u64, Option<OutputPurpose>), [u64; 3], Value)>) -> Option<Self> {
        if tree.is_empty() || leaf_paths.is_empty() {
            return None;
        }
        let sums = tree.into_sums(slot);
        let mut nodes = Vec::with_capacity(sums.len());
        let mut at_id: HashMap<Id, u32> = HashMap::with_capacity(sums.len());
        for (id, sum, _) in sums {
            let value = sum.value();
            if !tree::small(&value) {
                return None;
            }
            let idx = u32::try_from(nodes.len()).ok()?;
            at_id.insert(id, idx);
            nodes.push(SlotNode { id, sum, value });
        }
        let mut leaves = HashMap::with_capacity(leaf_paths.len());
        for (key, codes, val) in leaf_paths {
            if !tree::small(&val) {
                return None;
            }
            let n0 = *at_id.get(&(slot, 0, 0, 0))?;
            let n1 = *at_id.get(&(slot, codes[0], 0, 0))?;
            let n2 = *at_id.get(&(slot, codes[0], codes[1], 0))?;
            let n3 = *at_id.get(&(slot, codes[0], codes[1], codes[2]))?;
            leaves.insert(key, ([n0, n1, n2, n3], val));
        }
        Some(SlotLedger { country_id, nodes, leaves })
    }

    fn update(&mut self, key: &(u64, Option<OutputPurpose>), next_val: Value, shown: &mut Shown<Id>, value_col: usize) -> bool {
        let Some((node_idxs, old_val)) = self.leaves.get_mut(key) else {
            return false;
        };
        if *old_val == next_val {
            return true;
        }
        if !tree::small(&next_val) || matches!(*old_val, Value::Zero) || matches!(next_val, Value::Zero) {
            return false;
        }
        for &idx in node_idxs.iter() {
            if !self.nodes[idx as usize].sum.shift(old_val, &next_val) {
                return false;
            }
        }
        *old_val = next_val;
        for &idx in node_idxs.iter() {
            let node = &mut self.nodes[idx as usize];
            let next = node.sum.value();
            if next != node.value {
                shown.set_cell(node.id, value_col, widget_data::model::Cell::Value(next.clone()));
                node.value = next;
            }
        }
        true
    }
}

pub struct Spending {
    scope: Scope,
    refits: bool,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    palette: Arc<CategoryPalette>,
    designs: Designs,
    kinds: Kinds,
    targets: crate::rework::Targets,
    targeted_parts: HashMap<u32, Arc<Part>>,
    design_parts: HashMap<u64, Arc<Part>>,
    unresolved_part: Arc<Part>,
    domain_parts: [Arc<Part>; 3],
    purpose_parts: HashMap<(bool, u8), Arc<Part>>,
    fields: Fields,
    shown: Shown<Id>,
    keyed: Keyed,
    held: Kept<(u32, u64, u8), Line>,
    held_countries: Kept<u32, Option<i64>>,
    banked: Kept<(u32, u64, u8), Line>,
    banked_countries: Kept<u32, Option<i64>>,
    missed: Kept<u8, ()>,
    uncounted: dataset::uncounted::Uncounted,
    unplaced: BTreeSet<u32>,
    linked: BTreeMap<u32, u32>,
    slot_ledgers: HashMap<u32, SlotLedger>,
    id_to_slot: HashMap<u32, u32>,
    value_col: usize,
    lines_unknown: Option<&'static str>,
    next_unknown_wake: Option<i32>,
    refused: bool,
    reread: bool,
    kept_held: bool,
    pruned: bool,
    only_prefix: Option<String>,
}

impl Spending {
    fn new(scope: Scope, refits: bool, names: Arc<Names>, definitions: Arc<Definitions>, only_prefix: Option<String>) -> Self {
        let palette = Arc::new(CategoryPalette::new(&names));
        Spending {
            scope,
            refits,
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            definitions,
            names,
            palette,
            kinds: Kinds::new(),
            targets: crate::rework::Targets::default(),
            targeted_parts: HashMap::new(),
            design_parts: HashMap::new(),
            unresolved_part: Arc::new(unresolved()),
            domain_parts: [
                Arc::new(top(1, "land", "Land", true)),
                Arc::new(top(2, "air", "Air", true)),
                Arc::new(top(1, "naval", "Naval", true)),
            ],
            purpose_parts: HashMap::new(),
            fields: Fields::new(),
            shown: Shown::compact(tree::columns(&COLUMNS)),
            keyed: Keyed::default(),
            held: Kept::new(),
            held_countries: Kept::new(),
            banked: Kept::new(),
            banked_countries: Kept::new(),
            missed: Kept::new(),
            uncounted: dataset::uncounted::Uncounted::new(),
            unplaced: BTreeSet::new(),
            linked: BTreeMap::new(),
            slot_ledgers: HashMap::new(),
            id_to_slot: HashMap::new(),
            value_col: COLUMNS.iter().position(|c| c.key == parts::VALUE).expect("spending has a value column"),
            lines_unknown: None,
            next_unknown_wake: None,
            refused: true,
            reread: false,
            kept_held: false,
            pruned: false,
            only_prefix,
        }
    }

    fn has_lines(&self, id: u32) -> bool {
        self.held.range((id, 0, 0)..=(id, u64::MAX, u8::MAX)).next().is_some()
            || self.banked.range((id, 0, 0)..=(id, u64::MAX, u8::MAX)).next().is_some()
    }

    fn purpose_shared(&mut self, purpose: OutputPurpose, nested: bool) -> Arc<Part> {
        let key = (nested, purpose.raw());
        let scope = self.scope;
        Arc::clone(self.purpose_parts.entry(key).or_insert_with(|| Arc::new(purpose_part(scope, purpose, nested))))
    }

    fn targeted_part(&mut self, lexical: &In<'_>, token: u32) -> Arc<Part> {
        if let Some(part) = self.targeted_parts.get(&token) {
            return Arc::clone(part);
        }
        let mut kind = self.kinds.part(&self.names, &self.definitions, lexical, token);
        if let Some(shared) = kind.named.as_ref() {
            match shared.key() {
                NameKey::List(mut keys) if matches!(keys.as_slice(), [_, NameKey::Spelling(_)]) => {
                    keys.push(self.targets.key(&keys[1]));
                    let full_key = NameKey::List(keys);
                    kind.reworks = Some(tree::reworks_cell(&self.definitions, &full_key));
                    kind.named = Some(dataset::keyed::SharedKey::new(full_key));
                }
                other => {
                    kind.reworks = Some(tree::reworks_cell(&self.definitions, &other));
                }
            }
        } else {
            kind.reworks = Some(widget_data::model::Cell::Empty);
        }
        let part = Arc::new(kind);
        self.targeted_parts.insert(token, Arc::clone(&part));
        part
    }

    fn line(&self, id: u32, variant: u64, purpose: u8) -> Option<Line> {
        let now = self.held.get(&(id, variant, purpose));
        match (self.banked.get(&(id, variant, purpose)), now) {
            (None, None) => None,
            (Some(before), None) => Some(Line { variant, purpose: OutputPurpose::from_raw(purpose).unwrap_or_default(), ..before.clone() }),
            (None, Some(now)) => Some(Line { variant, purpose: OutputPurpose::from_raw(purpose).unwrap_or_default(), ..now.clone() }),
            (Some(before), Some(now)) => Some(Line {
                variant,
                purpose: OutputPurpose::from_raw(purpose).unwrap_or_default(),
                spent: sum_spent(before.spent, now.spent),
                code: if now.spent.is_none() { now.code } else { before.code },
                unproven: before.unproven || now.unproven,
                archetype: now.archetype.max(before.archetype),
            }),
        }
    }

    fn lines_of(&self, id: u32) -> Vec<Line> {
        let mut keys: BTreeSet<(u64, u8)> = self.held.range((id, 0, 0)..=(id, u64::MAX, u8::MAX)).map(|(&(_, variant, purpose), _)| (variant, purpose)).collect();
        keys.extend(self.banked.range((id, 0, 0)..=(id, u64::MAX, u8::MAX)).map(|(&(_, variant, purpose), _)| (variant, purpose)));
        keys.into_iter().filter_map(|(variant, purpose)| self.line(id, variant, purpose)).collect()
    }

    fn country(&self, id: u32) -> Option<Option<i64>> {
        match (self.banked_countries.get(&id), self.held_countries.get(&id)) {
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
        self.held.range((id, 0, 0)..=(id, u64::MAX, u8::MAX)).next().is_some()
            || self.held_countries.contains_key(&id)
            || self.banked_countries.contains_key(&id)
            || self.banked.range((id, 0, 0)..=(id, u64::MAX, u8::MAX)).next().is_some()
    }

    fn refuse_read(&mut self, why: widget_data::missing::Missing) {
        self.missed.insert(STALE, ());
        self.refuse(why);
    }

    fn holds_unread(&self) -> bool {
        self.missed.contains_key(&STALE) || self.missed.contains_key(&UNREAD)
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.keyed.clear();
        self.unplaced.clear();
        self.linked.clear();
        self.slot_ledgers.clear();
        self.id_to_slot.clear();
        self.lines_unknown = None;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.designs.forget();
        self.design_parts.clear();
        self.kinds.forget();
        self.targeted_parts.clear();
        self.pruned = true;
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

    fn read_lines_unknown(&mut self, at: &Hour<'_>) -> Option<&'static str> {
        self.next_unknown_wake = None;
        let f = &self.fields;
        let coverage = at.input(COVERAGE);
        let run = u128::from(ProductionCoverageRow::RUN) << 8;
        let slot = coverage.find(run | u128::from(ProductionCoverageRow::LINES))?;
        let from = coverage.number(f.unknown_from, slot)?;
        if from > i64::from(at.hour) {
            if let Ok(h) = i32::try_from(from) {
                self.next_unknown_wake = Some(h);
            }
            return None;
        }
        Some(unknown(coverage.number(f.unknown_reason, slot).and_then(|c| u8::try_from(c).ok()).unwrap_or(0)))
    }

    fn leaf_value(&self, id: u32, variant: u64, purpose_opt: Option<OutputPurpose>) -> Option<Value> {
        let row = self.country(id);
        let context = match (row, self.lines_unknown) {
            (None, _) => Context::NotShown,
            (Some(_), Some(why)) => Context::Unknown(why),
            (Some(_), None) => Context::Known,
        };
        if context.amount(Some(row.flatten()), UNAVAILABLE).is_err() {
            return None;
        }
        let mut acc = Acc::default();
        if self.banked.is_empty() {
            for (&(_, _, purpose_raw), line) in self.held.range((id, variant, 0)..=(id, variant, u8::MAX)) {
                let line_purpose = OutputPurpose::from_raw(purpose_raw).unwrap_or_default();
                if !self.refits && line_purpose == OutputPurpose::Refit {
                    continue;
                }
                if purpose_opt.is_some_and(|want| want != line_purpose) {
                    continue;
                }
                acc.add(context.amount(Some(line.spent), unknown(line.code)));
            }
        } else {
            let mut purposes: BTreeSet<u8> = BTreeSet::new();
            for &(_, _, p) in self.held.range((id, variant, 0)..=(id, variant, u8::MAX)).map(|(k, _)| k) {
                purposes.insert(p);
            }
            for &(_, _, p) in self.banked.range((id, variant, 0)..=(id, variant, u8::MAX)).map(|(k, _)| k) {
                purposes.insert(p);
            }
            for purpose_raw in purposes {
                let Some(line) = self.line(id, variant, purpose_raw) else { continue };
                if !self.refits && line.purpose == OutputPurpose::Refit {
                    continue;
                }
                if purpose_opt.is_some_and(|want| want != line.purpose) {
                    continue;
                }
                acc.add(context.amount(Some(line.spent), unknown(line.code)));
            }
        }
        acc.value()
    }

    fn build(&mut self, at: &Hour<'_>, holders: &Holders, ids: &[u32]) -> (Whole, Tree, Option<Vec<((u64, Option<OutputPurpose>), [u64; 3], Value)>>) {
        let definitions = at.input(DEFINITIONS);
        let lexical = at.input(LEXICAL);
        let scope = self.scope;
        let mut tree = Tree::moved_with(Arc::clone(&self.palette), Arc::clone(&self.definitions));
        let mut equipment: Result<(), &'static str> = Ok(());
        let mut unproven = false;
        let mut leaves: BTreeMap<(u64, Option<OutputPurpose>), (Acc, u32)> = BTreeMap::new();
        let no_banked = self.banked.is_empty();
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
            if no_banked {
                for (&(_, variant, purpose_raw), line) in self.held.range((id, 0, 0)..=(id, u64::MAX, u8::MAX)) {
                    let line_purpose = OutputPurpose::from_raw(purpose_raw).unwrap_or_default();
                    if !self.refits && line_purpose == OutputPurpose::Refit {
                        continue;
                    }
                    if !scope.holds(self.kinds.domain(&definitions, variant)) {
                        continue;
                    }
                    let purpose = scope.purposed().then_some(line_purpose);
                    let entry = leaves.entry((variant, purpose)).or_default();
                    entry.0.add(context.amount(Some(line.spent), unknown(line.code)));
                    entry.1 = entry.1.max(line.archetype);
                    unproven |= scope.purposed() && line_purpose == OutputPurpose::Unknown && line.unproven;
                }
            } else {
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
            }
        }
        if let Err(why) = equipment
            && scope != Scope::DockyardPurposes
        {
            return (Whole { value: not_recorded(why), composition: Some(why.to_owned()) }, tree, None);
        }
        let mut unassigned = false;
        let track_leaves = ids.len() == 1 && equipment.is_ok() && !unproven && !self.missed.contains_key(&JOINED);
        let mut leaf_paths = if track_leaves { Vec::with_capacity(leaves.len()) } else { Vec::new() };
        match equipment {
            Err(why) if scope == Scope::DockyardPurposes => {
                for purpose in [OutputPurpose::New, OutputPurpose::Refit] {
                    let part = self.purpose_shared(purpose, false);
                    tree.add_shared(&[&part], &not_recorded(why));
                }
            }
            Err(why) => tree.add(&[top(4, "~equipment", "Military factories", false)], &not_recorded(why)),
            Ok(()) => {
                for (&(variant, purpose), (acc, archetype)) in &leaves {
                    let Some(value) = acc.value() else { continue };
                    let domain = self.kinds.domain(&definitions, variant);
                    let design = if let Some(part) = self.design_parts.get(&variant) {
                        Arc::clone(part)
                    } else {
                        let part = Arc::new(design_part(&mut self.designs, at, holders, variant));
                        self.design_parts.insert(variant, Arc::clone(&part));
                        part
                    };
                    let token = self.kinds.archetype(&definitions, *archetype, variant);
                    let kind = self.targeted_part(&lexical, token);
                    let codes = match (domain, purpose) {
                        (None, Some(purpose)) => {
                            let p = self.purpose_shared(purpose, true);
                            tree.add_shared(&[&self.unresolved_part, &p, &design], &value);
                            [self.unresolved_part.code, p.code, design.code]
                        }
                        (None, None) => {
                            tree.add_shared(&[&self.unresolved_part, &kind, &design], &value);
                            [self.unresolved_part.code, kind.code, design.code]
                        }
                        (Some(_), Some(purpose)) => {
                            let p = self.purpose_shared(purpose, false);
                            tree.add_shared(&[&p, &kind, &design], &value);
                            [p.code, kind.code, design.code]
                        }
                        (Some(EquipmentDomain::Land), None) => {
                            tree.add_shared(&[&self.domain_parts[0], &kind, &design], &value);
                            [self.domain_parts[0].code, kind.code, design.code]
                        }
                        (Some(EquipmentDomain::Air), None) => {
                            tree.add_shared(&[&self.domain_parts[1], &kind, &design], &value);
                            [self.domain_parts[1].code, kind.code, design.code]
                        }
                        (Some(EquipmentDomain::Naval), None) => {
                            tree.add_shared(&[&self.domain_parts[2], &kind, &design], &value);
                            [self.domain_parts[2].code, kind.code, design.code]
                        }
                    };
                    if track_leaves {
                        leaf_paths.push(((variant, purpose), codes, value));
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
        let recorded_paths = (track_leaves && !unassigned).then_some(leaf_paths);
        (whole, tree, recorded_paths)
    }

    fn emit_slot(&mut self, at: &Hour<'_>, holders: &Holders, slot: u32) -> Vec<Id> {
        if let Some(old_ledger) = self.slot_ledgers.remove(&slot) {
            self.id_to_slot.remove(&old_ledger.country_id);
        }
        let old = {
            let all = self.shown.ids_slice();
            let lo = all.partition_point(|id| id.0 < slot);
            let hi = all.partition_point(|id| id.0 <= slot);
            all[lo..hi].to_vec()
        };
        let Some(country) = holders.country(slot) else {
            if !old.is_empty() {
                self.pruned = true;
            }
            for id in old {
                self.shown.remove(id);
            }
            return Vec::new();
        };
        let linked = self.linked.iter().filter(|&(_, &at)| at == slot).map(|(&id, _)| id);
        let held: Vec<u32> = holders.holding().ids_of_slot(slot).chain(linked).filter(|&id| self.spends(id)).collect();
        if held.is_empty() {
            if !old.is_empty() {
                self.pruned = true;
            }
            for id in old {
                self.shown.remove(id);
            }
            return Vec::new();
        }
        let (whole, tree, leaf_paths) = self.build(at, holders, &held);
        let mut ids = Vec::new();
        tree::emit(&mut self.shown, slot, country, whole, &tree, &mut ids, Some(&mut self.keyed));
        if let Some(paths) = leaf_paths
            && held.len() == 1
            && let Some(ledger) = SlotLedger::from_tree(slot, held[0], tree, paths)
        {
            self.id_to_slot.insert(held[0], slot);
            self.slot_ledgers.insert(slot, ledger);
        }
        if !old.is_empty() {
            ids.sort_unstable();
            let mut j = 0;
            for id in old {
                while j < ids.len() && ids[j] < id {
                    j += 1;
                }
                if j >= ids.len() || ids[j] != id {
                    self.shown.remove(id);
                    self.pruned = true;
                }
            }
        }
        ids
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
        if slots.is_empty() && self.has_lines(id) && !holders.placeholder(id) {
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
        self.unplaced.clear();
        self.linked.clear();
        self.slot_ledgers.clear();
        self.id_to_slot.clear();
        let links = at.input(LINKS);
        let before: Vec<Id> = self.shown.ids().collect();
        self.lines_unknown = self.read_lines_unknown(at);
        let mut next_lines: BTreeMap<(u32, u64, u8), Line> = BTreeMap::new();
        for (slot, key) in totals.rows() {
            let id = (key >> 72) as u32;
            let line = self.read_line(&totals, slot, key);
            next_lines.insert((id, line.variant, key as u8), Line { variant: 0, purpose: OutputPurpose::default(), ..line });
        }
        self.held.retain(|key, _| next_lines.contains_key(key));
        for (key, line) in next_lines {
            self.held.insert(key, line);
        }
        let spent_col = if self.refits { self.fields.country_spent } else { self.fields.without_refits };
        let mut next_countries: BTreeMap<u32, Option<i64>> = BTreeMap::new();
        for (slot, key) in countries.rows() {
            next_countries.insert(key as u32, countries.number(spent_col, slot));
        }
        self.held_countries.retain(|id, _| next_countries.contains_key(id));
        for (id, spent) in next_countries {
            self.held_countries.insert(id, spent);
        }
        let mut slots: BTreeSet<u32> = BTreeSet::new();
        let mut all_ids: BTreeSet<u32> = self.held.keys().map(|&(id, _, _)| id).chain(self.held_countries.keys().copied()).collect();
        self.missed.remove(&STALE);
        self.missed.remove(&UNREAD);
        all_ids.extend(self.banked.keys().map(|&(id, _, _)| id).chain(self.banked_countries.keys().copied()));
        for id in all_ids {
            slots.extend(self.place(holders, &links, id));
        }
        let mut shown: HashSet<Id> = HashSet::new();
        for slot in slots {
            if let Some(ref prefix) = self.only_prefix {
                let matched = holders.country(slot).is_some_and(|c| c.key.as_str().starts_with(prefix.as_str()));
                if !matched {
                    continue;
                }
            }
            shown.extend(self.emit_slot(at, holders, slot));
        }
        for id in before.into_iter().filter(|id| !shown.contains(id)) {
            self.shown.remove(id);
            self.pruned = true;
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
            return self.refuse_read(why);
        }
        for input in [TOTALS, COUNTRIES, COVERAGE] {
            let read = at.input(input);
            if !read.complete() {
                let why = read.refusal();
                return self.refuse_read(why);
            }
        }
        let (totals, countries, coverage) = (at.input(TOTALS), at.input(COUNTRIES), at.input(COVERAGE));
        let targets_changed = self.targets.refresh(&at.input(DEFINITIONS), &at.input(LEXICAL), at.fresh || self.refused);
        let (kinds_all, kinds_variants) = self.kinds.touched(&at.input(DEFINITIONS), &at.input(LEXICAL));
        if targets_changed || kinds_all || self.refused || at.fresh || self.reread {
            self.targeted_parts.clear();
        }
        if changed.all || holders.whole() || holders.renamed() || self.refused || at.fresh || self.reread {
            self.design_parts.clear();
        } else {
            for &v in &changed.variants {
                self.design_parts.remove(&v);
            }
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
        let mut fast_updates: Vec<(u32, u64, Option<OutputPurpose>)> = Vec::new();
        if !totals.quiet() {
            let definitions = at.input(DEFINITIONS);
            for &(_, key) in totals.deleted() {
                let id = (key >> 72) as u32;
                let variant = (key >> 8) as u64;
                let purpose = key as u8;
                if self.held.remove(&(id, variant, purpose)).is_some() {
                    let relevant = (self.refits || OutputPurpose::from_raw(purpose).unwrap_or_default() != OutputPurpose::Refit)
                        && self.scope.holds(self.kinds.domain(&definitions, variant));
                    if relevant || self.unplaced.contains(&id) || !self.spends(id) {
                        dirty_ids.insert(id);
                    }
                }
            }
            for (slot, key) in totals.touched() {
                let id = (key >> 72) as u32;
                let line = self.read_line(&totals, slot, key);
                let purpose = key as u8;
                let held_key = (id, line.variant, purpose);
                let stored = Line { variant: 0, purpose: OutputPurpose::default(), ..line };
                let prev = self.held.get(&held_key).cloned();
                if prev.as_ref() != Some(&stored) {
                    let had_country = self.held_countries.contains_key(&id);
                    self.held.insert(held_key, stored.clone());
                    let line_purpose = OutputPurpose::from_raw(purpose).unwrap_or_default();
                    let relevant = (self.refits || line_purpose != OutputPurpose::Refit)
                        && self.scope.holds(self.kinds.domain(&definitions, line.variant));
                    if relevant || !had_country || self.unplaced.contains(&id) || holders.holding().slots_of_id(id).next().is_none() {
                        let can_fast = relevant
                            && had_country
                            && self.lines_unknown.is_none()
                            && !self.unplaced.contains(&id)
                            && self.id_to_slot.contains_key(&id)
                            && prev.as_ref().is_some_and(|p| p.code == stored.code && p.unproven == stored.unproven && p.archetype == stored.archetype);
                        if can_fast {
                            fast_updates.push((id, line.variant, self.scope.purposed().then_some(line_purpose)));
                        } else {
                            dirty_ids.insert(id);
                        }
                    }
                }
            }
        }
        if !countries.quiet() {
            let spent_col = if self.refits { self.fields.country_spent } else { self.fields.without_refits };
            for &(_, key) in countries.deleted() {
                let id = key as u32;
                if self.held_countries.remove(&id).is_some() {
                    dirty_ids.insert(id);
                }
            }
            for (slot, key) in countries.touched() {
                let id = key as u32;
                let next = countries.number(spent_col, slot);
                if self.held_countries.get(&id).copied() != Some(next) {
                    let prev_status = self.country(id).map(|v| v.is_some());
                    self.held_countries.insert(id, next);
                    let next_status = self.country(id).map(|v| v.is_some());
                    if prev_status != next_status {
                        dirty_ids.insert(id);
                    }
                }
            }
        }
        if !changed.variants.is_empty() || !kinds_variants.is_empty() {
            let vset: HashSet<u64> = changed.variants.iter().chain(&kinds_variants).copied().collect();
            for &(id, v, _) in self.held.keys() {
                if vset.contains(&v) {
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
        if dirty_ids.is_empty() && dirty_slots.is_empty() && fast_updates.is_empty() {
            return;
        }
        self.missed.remove(&STALE);
        self.missed.remove(&UNREAD);
        if !fast_updates.is_empty() {
            fast_updates.sort_unstable_by_key(|&(id, v, p)| (id, v, p.map(|x| x as u8)));
            fast_updates.dedup();
            for (id, variant, purpose_opt) in fast_updates {
                if dirty_ids.contains(&id) {
                    continue;
                }
                let Some(&slot) = self.id_to_slot.get(&id) else {
                    dirty_ids.insert(id);
                    continue;
                };
                if dirty_slots.contains(&slot) {
                    continue;
                }
                let Some(next_val) = self.leaf_value(id, variant, purpose_opt) else {
                    dirty_ids.insert(id);
                    continue;
                };
                let ok = self
                    .slot_ledgers
                    .get_mut(&slot)
                    .is_some_and(|ledger| ledger.country_id == id && ledger.update(&(variant, purpose_opt), next_val, &mut self.shown, self.value_col));
                if !ok {
                    dirty_ids.insert(id);
                }
            }
        }
        if dirty_ids.is_empty() && dirty_slots.is_empty() {
            return;
        }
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
        self.held.clear();
        self.held_countries.clear();
        self.slot_ledgers.clear();
        self.id_to_slot.clear();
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
        self.refused = self.shown.is_missing();
        self.kept_held = self.holds_unread();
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
        self.targeted_parts.clear();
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

    fn shed(&mut self) {
        self.shown.shrink_excess();
        self.targeted_parts.clear();
        self.targeted_parts.shrink_to_fit();
        self.design_parts.clear();
        self.design_parts.shrink_to_fit();
        self.slot_ledgers.clear();
        self.slot_ledgers.shrink_to_fit();
        self.id_to_slot.clear();
        self.id_to_slot.shrink_to_fit();
    }

    fn next_wake(&self) -> Option<i32> {
        if self.refused || self.reread {
            Some(i32::MIN)
        } else {
            self.next_unknown_wake
        }
    }

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }

    fn direct_snapshot(&self) -> bool {
        true
    }

    fn pure_snapshot(&self) -> bool {
        self.next_unknown_wake.is_none()
    }
}
