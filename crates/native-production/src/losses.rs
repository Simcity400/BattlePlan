use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::banked::Banked;
use dataset::categories::Category;
use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::keyed::{Keyed, NameKey, Named, SharedKey};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, ParamSpec, Shape, Shown, handover};
use dataset::parts;
use dataset::rows::{Population, reason};
use dataset::uncounted::{Hole, Uncounted};
use replay_data::rows::{
    EQUIPMENT_DESTRUCTION_PARTIAL_REASON, EquipmentDestructionCause, EquipmentDomain, EquipmentLossCoverageRow, EquipmentLossTotalRow, ShipLossRow, TableId,
};
use widget_data::model::{Cell, CodecError, Column, Paint, Reader, Writer};
use widget_data::{Bound, Fixed, Format, NumberFormat, TextValue, Value};

use crate::design_costs::{self, DesignCosts, priced};
use crate::organisations::{known_text, spell_token};
use crate::priced::{Entry, Leaf, Ledger, Price};
use crate::tree::{self, CategoryPalette, Id, Part, Tree};

pub use crate::design_costs::NO_COST;

pub const SOURCE: ParamSpec = ParamSpec {
    name: "source",
    choices: &["destruction", "combat-log"],
    default: "destruction",
    meaning: "Which source supplies land equipment losses: every recorded equipment destruction event (destruction) or the game's Combat Log (combat-log)",
};

const LOST: ColumnSpec = ColumnSpec::new(parts::VALUE, CellKind::Value, "Equipment units lost since the branch began, across loads (EquipmentLossTotals.total of this run added to what earlier runs handed over at each carried join, and every ShipLosses.count the branch read), five decimals")
    .label("Lost")
    .decimals(5)
    .unit("Units");

pub const IC: ColumnSpec = ColumnSpec::new(
    "ic",
    CellKind::Value,
    "The production cost of what was lost: each design's lost units times its average production cost so far, the IC every country spent on New Production of the design (ProductionTotals.spent, purpose New) divided by the units it produced, from the branch's start to the hour and across loads; sunk convoys at that average over every convoy design. A design with no New Production in the recording (held from the start, captured or received) is priced at its own build cost, VariantStats.build_cost_ic as the branch first recorded it. Five decimals. Losses with no design or no available cost are unpriced, with the reason recorded. When a total includes unpriced losses, the priced IC is a lower bound unless a contributing average cost is partial. In that case the total is a partial estimate",
)
.label("IC")
.decimals(5)
.unit("IC");

const COLUMNS: [ColumnSpec; 13] = {
    let [owner, part, parent, name, paint, art, value, composition, factory, category, category_art, category_key] = tree::categorised(LOST);
    [owner, part, parent, name, paint, art, value, composition, factory, category, category_art, category_key, IC]
};

pub static LOSSES: Descriptor = Descriptor {
    name: "production.losses",
    version: 14,
    title: "Equipment losses",
    shape: Shape::Table,
    key: "A parts table: the owner's whole (TAG#slot), the loss cause (TAG#slot/cause), the equipment type under it (TAG#slot/cause/type) and the design under that (TAG#slot/cause/type/design)",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[SOURCE],
    missing: "The hour is refused, naming the table, while who holds each tag or EquipmentLossTotals is not complete. EquipmentLossCoverage marks destruction, combat-log, ship, convoy or lend-lease losses partial or not recorded with the recorded reason when unread, withheld or incomplete. In combat-log mode, missing or zero NGame.COMBAT_LOG_MAX_MONTHS marks Combat Log causes not recorded by name. ShipLosses rows live one hour and are accumulated over the branch. The recorder counts EquipmentLossTotals from zero at each run; a carried join hands this fold the branch's totals so far and they are added to the new run's. Hours the fold could not count, at a gap or in a run's first hour at a load whose run was not handed the parent's reading of that hour, make the totals and every row holding a measured figure at least the sum, naming those hours, and a drain the collector could not count (its first interval after an attach or a load) leaves the destruction part partial; both are said from the hours the fold could not count, each cause with its dates, a load whose run starts at its parent's last hour (the pause there alone when the run is handed the parent's reading of that hour) included. Land combat and attrition are named by the combat log's In Combat and By Attrition headings from recorded localisation; the game's sunk convoy and lend-lease texts are templates for a count and a date, so those causes take plain labels; equipment types and designs come from LexicalTokens, dataset::designs and recorded localisation. IC prices each lost design from ProductionTotals, banked across loads like the losses, or, for a design never produced in the recording, from the first VariantStats build cost the branch recorded, kept across loads: an incomplete ProductionTotals leaves every IC not recorded with the table's reason, and production with no recorded IC, inexact units, hours the production totals could not count at a join (a gap, or the run's first hour when the run was not handed the parent's reading of it), named with their dates, or unread ProductionCoverage mark the average partial, and an IC priced at a partial average stays partial, never at least",
};

const FIRST: usize = HOLDER_TABLES.len();
const LINKS: usize = FIRST + designs::LINKS;
const LEXICAL: usize = FIRST + 1;
const EXTRA_DEFS: usize = FIRST + designs::INPUTS.len();
const TOTALS: usize = EXTRA_DEFS + 1;
const COVERAGE: usize = EXTRA_DEFS + 2;
const SHIPS: usize = EXTRA_DEFS + 3;
const PRODUCTION: usize = EXTRA_DEFS + 4;
const PRODUCTION_COVERAGE: usize = EXTRA_DEFS + 5;
const BUILD_COSTS: usize = EXTRA_DEFS + 6;
const CAMPAIGN: usize = EXTRA_DEFS + 7;

const EXTRA_DEF_FIELDS: [&str; 2] = ["classifier_flags", "archetype_token"];
const TOTAL_FIELDS: [&str; 2] = ["total", "incomplete_from"];
const COVERAGE_FIELDS: [&str; 8] = ["land", "ungrouped", "drain", "unread", "counted_from", "withheld_from", "ended_from", "drain_state"];
const SHIP_FIELDS: [&str; 4] = ["sink_hour", "variant", "count", "check"];

const INPUTS: [Input; 22] = [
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
    Input { table: TableId::VariantDefinitions, columns: &EXTRA_DEF_FIELDS, keyed: true },
    Input { table: TableId::EquipmentLossTotals, columns: &TOTAL_FIELDS, keyed: false },
    Input { table: TableId::EquipmentLossCoverage, columns: &COVERAGE_FIELDS, keyed: false },
    Input { table: TableId::ShipLosses, columns: &SHIP_FIELDS, keyed: false },
    design_costs::TOTALS,
    design_costs::COVERAGE,
    design_costs::STATS,
    dataset::campaign::INPUT,
];

pub static DATASET: Dataset = Dataset {
    descriptor: &LOSSES,
    inputs: &INPUTS,
    stored: Stored::Nothing,
    seed: Seed::RunCarried,
    series: false,
    open: |instance, facts| {
        let mode = Mode::of(instance.params.get(SOURCE.name).unwrap_or(SOURCE.default));
        fold::lent(Losses::new(mode, Arc::clone(&facts.names), Arc::clone(&facts.definitions), instance.rows().map(str::to_owned)), facts, DATASET.inputs)
    },
};

pub const MISSED_HOURS: &str = "Losses in hours not recorded are not counted";
const EQUIPMENT_DESTRUCTION_PARTIAL_WHY: &str = "Equipment losses were not counted for the whole of this period";
const SCALE: u8 = 5;
const AMOUNT_SCALE: i128 = 100_000;
const LEND_LEASE_SUNK_CODE: u8 = EquipmentLossTotalRow::LEND_LEASE + 1;
const NOTHING: &str = "No equipment losses recorded";
const TYPE_NOT_RECORDED: &str = "Equipment type not recorded";
const TYPE_PART: &str = "Equipment Type Not Recorded";
const TOO_LARGE: &str = "The sum is too large to show";
const IN_COMBAT: &str = "COMBAT_LOG_LOSS_REASON_COMBAT";
const BY_ATTRITION: &str = "COMBAT_LOG_LOSS_REASON_ATTRITION";
const DESTRUCTION_NOT_COUNTING: &str = "Equipment losses were not yet counted at this hour";
const NO_DESTRUCTION_READ: &str = "Equipment losses were not recorded at this hour";
pub(crate) const UNREAD_DESTRUCTION: &str = "~destruction-unread";
pub(crate) const UNREAD_COMBAT_LOG: &str = "~combat-log-unread";
const DOMAIN_UNKNOWN: &str = "Whether this lost equipment was land, air or naval is not known";
const RETENTION_UNREAD: &str = "How long the game keeps its Combat Log is not known, so whether it deleted older entries is not known";
const UNPLACED: &str = "Some equipment losses could not be placed on a country at this hour";
const NO_DESIGN: &str = "These losses name no design, so they have no production cost";
const NO_CONVOY_DESIGN: &str = "No convoy design is recorded, so sunk convoys have no production cost";
pub(crate) const CONVOYS_MIXED: &str = "The convoy designs fall in more than one production category";
const UNPRICED_PARTS: &str = "Lost equipment with no recorded production cost is not counted";
const CONVOYS: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Destruction,
    CombatLog,
}

impl Mode {
    fn of(name: &str) -> Self {
        match name {
            "combat-log" => Self::CombatLog,
            _ => Self::Destruction,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Cause {
    CombatLog(u8),
    SunkShips,
    SunkConvoys,
    LendLeaseSunk,
    Destruction(u8),
}

const CAUSE_KEY: u8 = 16;

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let key = key?;
    if let Some((cause, types)) = Cause::of_key(key) {
        let mut cells = vec![Cell::Text(cause_text(&facts.names, cause)), Cell::Paint(Paint::Series(cause.paint_slot())), Cell::Empty];
        cells.extend(tree::category_cells(&facts.names, convoy_category(&facts.definitions, types).as_ref()));
        return Some(Named::Cells(cells));
    }
    tree::categorised_cells(facts, key).map(Named::Cells)
}

impl Cause {
    fn name_key(self) -> NameKey {
        let (kind, n) = match self {
            Self::CombatLog(n) => (0, n),
            Self::SunkShips => (1, 0),
            Self::SunkConvoys => (2, 0),
            Self::LendLeaseSunk => (3, 0),
            Self::Destruction(n) => (4, n),
        };
        NameKey::List(vec![NameKey::Code(CAUSE_KEY), NameKey::Code(kind), NameKey::Code(n)])
    }

    fn of_key(key: &NameKey) -> Option<(Self, &[NameKey])> {
        let (types, at) = match key.list() {
            [NameKey::Code(CAUSE_KEY), NameKey::Code(kind), NameKey::Code(n)] => (&[][..], (*kind, *n)),
            [NameKey::Code(CAUSE_KEY), NameKey::Code(kind), NameKey::Code(n), NameKey::List(types)] => (types.as_slice(), (*kind, *n)),
            _ => return None,
        };
        let (kind, n) = at;
        let cause = match kind {
            0 => Self::CombatLog(n),
            1 => Self::SunkShips,
            2 => Self::SunkConvoys,
            3 => Self::LendLeaseSunk,
            4 => Self::Destruction(n),
            _ => return None,
        };
        Some((cause, types))
    }

    fn from_source(code: u8) -> Option<Self> {
        match code {
            0..=3 => Some(Self::CombatLog(code)),
            EquipmentLossTotalRow::SUNK_CONVOYS => Some(Self::SunkConvoys),
            LEND_LEASE_SUNK_CODE => Some(Self::LendLeaseSunk),
            c if c >= EquipmentLossTotalRow::DESTRUCTION => {
                let raw = c - EquipmentLossTotalRow::DESTRUCTION;
                EquipmentDestructionCause::ALL.into_iter().find(|d| *d as u8 == raw).map(|_| Self::Destruction(raw))
            }
            _ => None,
        }
    }

    fn destruction_cause(self) -> Option<EquipmentDestructionCause> {
        let Self::Destruction(raw) = self else { return None };
        EquipmentDestructionCause::ALL.into_iter().find(|d| *d as u8 == raw)
    }

    fn mixed(self) -> bool {
        matches!(self.destruction_cause(), Some(EquipmentDestructionCause::Unknown | EquipmentDestructionCause::ScriptedStockpileFraction))
    }

    fn shown_in(self, mode: Mode) -> bool {
        match (mode, self) {
            (Mode::Destruction, Self::CombatLog(_)) => false,
            (Mode::Destruction, _) => true,
            (Mode::CombatLog, Self::Destruction(_)) => {
                self.mixed() || self.destruction_cause().is_some_and(EquipmentDestructionCause::is_air)
            }
            (Mode::CombatLog, _) => true,
        }
    }

    fn code(self) -> u64 {
        match self {
            Self::CombatLog(n) => 1 + u64::from(n),
            Self::SunkShips => 10,
            Self::SunkConvoys => 11,
            Self::LendLeaseSunk => 12,
            Self::Destruction(raw) => 100 + u64::from(raw),
        }
    }

    fn key(self) -> String {
        match self {
            Self::CombatLog(n) => format!("combat-log-{n}"),
            Self::SunkShips => "sunk-ships".to_owned(),
            Self::SunkConvoys => "sunk-convoys".to_owned(),
            Self::LendLeaseSunk => "lend-lease-sunk".to_owned(),
            Self::Destruction(raw) => match self.destruction_cause() {
                Some(c) => format!("destruction-{}", c.as_str()),
                None => format!("destruction-{raw}"),
            },
        }
    }

    fn paint_slot(self) -> u8 {
        match self {
            Self::CombatLog(n) => n,
            Self::SunkShips => 4,
            Self::SunkConvoys => 5,
            Self::LendLeaseSunk => 6,
            Self::Destruction(raw) => raw.wrapping_add(7) % 12,
        }
    }
}

fn destruction_label(cause: EquipmentDestructionCause) -> &'static str {
    use EquipmentDestructionCause::*;
    match cause {
        Unknown => "Unrecognised Destruction Caller",
        LandCombat => "Land Combat Losses",
        NavalTransport => "Naval Transport Losses",
        Immediate => "Immediate Army Damage",
        Attrition => "Attrition",
        Garrison => "Resistance Attacks On Garrisons",
        AirNuclear => "Nuclear Air Losses",
        AirAccident => "Air Accidents",
        AirStrategic => "Strategic Air Losses",
        AirMissionAa => "Air Mission Losses",
        AirLandCombatCas => "Land Combat Anti-Air",
        AirRaid => "Raid Air Losses",
        AirNavalAa => "Naval Anti-Air",
        DivisionDestroyed => "Divisions Destroyed In Combat",
        DivisionOverrun => "Divisions Overrun",
        DivisionDeleted => "Deleted Divisions",
        DivisionDisbanded => "Disconnected Disbands",
        DivisionCapitulation => "Divisions Lost At Capitulation",
        DivisionScripted => "Scripted Division Removals",
        DivisionTemplateRemoved => "Removed Division Templates",
        ParadropDisruption => "Paradrop Disruption",
        DivisionMerged => "Unreturned Equipment From Division Merges",
        ExileEquipment => "Exile Equipment Reductions",
        VolunteerReturnEquipment => "Volunteer Return Equipment Reductions",
        CapitulationEscapeEquipment => "Capitulation Escape Equipment Reductions",
        ScriptedEquipmentFraction => "Scripted Equipment Reductions",
        ScriptedStockpileFraction => "Scripted Stockpile Reductions",
    }
}

fn plain_destruction_reason(text: &str) -> String {
    fn translate(part: &str) -> &str {
        match part {
            EquipmentLossCoverageRow::DRAIN_WITHHELD => "Equipment losses were not recorded in this part of the recording",
            EquipmentLossCoverageRow::DRAIN_SUPPLEMENTAL_NOT_RECORDED => "Whether equipment losses were recorded in full is not known",
            EquipmentLossCoverageRow::DRAIN_OWNER_UNKNOWN => "Some destroyed equipment could not be placed on a country",
            EquipmentLossCoverageRow::DRAIN_NOT_RECORDED => "This recording does not hold equipment losses",
            EquipmentLossCoverageRow::DRAIN_NOT_READ => "Equipment losses were not read at this hour",
            EquipmentLossCoverageRow::DRAIN_LOST => "Equipment losses were not recorded at some hours",
            EQUIPMENT_DESTRUCTION_PARTIAL_REASON => EQUIPMENT_DESTRUCTION_PARTIAL_WHY,
            other => other,
        }
    }
    let whole = text.replace(EquipmentLossCoverageRow::DRAIN_TRUNCATED, "Equipment losses were only partly recorded, so this part of the recording does not hold them");
    whole.split("; ").map(translate).collect::<Vec<_>>().join("; ")
}

fn default_drain_reason(state: u8) -> &'static str {
    if state & EquipmentLossCoverageRow::DRAIN_STATE_WITHHELD != 0 {
        EquipmentLossCoverageRow::DRAIN_WITHHELD
    } else if state & EquipmentLossCoverageRow::DRAIN_STATE_PARTIAL_INTERVAL != 0 {
        EQUIPMENT_DESTRUCTION_PARTIAL_REASON
    } else if state & EquipmentLossCoverageRow::DRAIN_STATE_NOT_READ != 0 {
        EquipmentLossCoverageRow::DRAIN_NOT_READ
    } else if state & EquipmentLossCoverageRow::DRAIN_STATE_LOST != 0 {
        EquipmentLossCoverageRow::DRAIN_LOST
    } else if state & EquipmentLossCoverageRow::DRAIN_STATE_OWNER_UNKNOWN != 0 {
        EquipmentLossCoverageRow::DRAIN_OWNER_UNKNOWN
    } else if state & EquipmentLossCoverageRow::DRAIN_STATE_SUPPLEMENTAL_UNAVAILABLE != 0 {
        EquipmentLossCoverageRow::DRAIN_SUPPLEMENTAL_NOT_RECORDED
    } else {
        EquipmentLossCoverageRow::DRAIN_WITHHELD
    }
}

fn cause_text(names: &Names, cause: Cause) -> TextValue {
    match cause {
        Cause::CombatLog(0) => names.text(IN_COMBAT),
        Cause::CombatLog(1) => known_text("Lost For Other Reasons"),
        Cause::CombatLog(2) => known_text("Lost In Combat"),
        Cause::CombatLog(_) => known_text("Lost In Training"),
        Cause::SunkShips => known_text("Sunk Ships"),
        Cause::SunkConvoys => known_text("Sunk Convoys"),
        Cause::LendLeaseSunk => known_text("Lend-Lease Equipment Sunk"),
        Cause::Destruction(_) => match cause.destruction_cause() {
            Some(EquipmentDestructionCause::LandCombat) => names.text(IN_COMBAT),
            Some(EquipmentDestructionCause::Attrition) => names.text(BY_ATTRITION),
            Some(other) => known_text(destruction_label(other)),
            None => known_text("Equipment Destruction"),
        },
    }
}

fn table_columns() -> Vec<Column> {
    COLUMNS
        .iter()
        .map(|spec| {
            if spec.key == parts::VALUE || spec.key == IC.key {
                Column::new(spec.key, spec.label).format(Format::Number(NumberFormat::new(0)))
            } else {
                Column::new(spec.key, spec.label)
            }
        })
        .collect()
}

type Pair = (u32, u32);

const EVERY: u32 = u32::MAX;
const HEADER: u128 = (handover::OWN as u128) << 120;
const COVERAGE_RECORD: u128 = (handover::OWN as u128 + 1) << 120;
const SHIP_RECORD: u128 = (handover::OWN as u128 + 2) << 120;
const LOSS_BANK: u8 = handover::OWN + 3;
const SHIP_BANK: u8 = handover::OWN + 6;
const COST_BANK: u8 = handover::OWN + 9;
const UNCOUNTED: u8 = COST_BANK + DesignCosts::PARTS;

fn variant_code(variant: Option<u32>) -> u64 {
    variant.map_or(0, |variant| u64::from(variant) + 1)
}

fn variant_of(code: u64) -> Option<u32> {
    code.checked_sub(1).and_then(|variant| u32::try_from(variant).ok())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ShipEntry {
    record: u64,
    visible_hour: i32,
    variant: Option<u32>,
    count: u32,
    counted: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RunCoverage {
    seen: bool,
    counted_from: Option<i32>,
    withheld_from: Option<i32>,
    drain_issue: Option<Hole>,
    unread_mask: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CountryCoverage {
    land_issue: Option<String>,
    ended_from: Option<i32>,
}

#[derive(Clone, Copy, Debug)]
struct VariantMeta {
    handle: u64,
    archetype: u32,
    flags: u64,
}

#[derive(Clone, Copy, Debug)]
struct Loss {
    source: u8,
    cause: Cause,
    variant: Option<u32>,
    total: Option<i64>,
    incomplete_from: Option<i32>,
}

struct Stale {
    slot: u32,
    leaf: u32,
    lost: Option<Value>,
}

#[derive(Default)]
struct Dirty {
    all: bool,
    slots: BTreeSet<u32>,
}

struct Context {
    hour: i32,
    destruction_counting: bool,
    destruction_reason: Option<String>,
    combat_log_unread: Option<&'static str>,
    ships_unread: Option<&'static str>,
    convoys_unread: Option<&'static str>,
    lend_unread: Option<&'static str>,
}

impl Context {
    fn counts_current(&self, cause: Cause) -> bool {
        self.destruction_counting || !matches!(cause, Cause::Destruction(_))
    }
}

#[derive(Default)]
struct Records {
    reset: bool,
    dirty: BTreeSet<u128>,
}

struct Fields {
    flags: usize,
    archetype: usize,
    literal: usize,
    total: usize,
    incomplete_from: usize,
    cov_land: usize,
    cov_ungrouped: usize,
    cov_drain: usize,
    cov_unread: usize,
    cov_counted: usize,
    cov_withheld: usize,
    cov_ended: usize,
    cov_drain_state: usize,
    ship_sink: usize,
    ship_variant: usize,
    ship_count: usize,
    ship_check: usize,
}

impl Fields {
    fn new() -> Self {
        let c = fold::column;
        Self {
            flags: c(TableId::VariantDefinitions, "classifier_flags"),
            archetype: c(TableId::VariantDefinitions, "archetype_token"),
            literal: c(TableId::LexicalTokens, "literal"),
            total: c(TableId::EquipmentLossTotals, "total"),
            incomplete_from: c(TableId::EquipmentLossTotals, "incomplete_from"),
            cov_land: c(TableId::EquipmentLossCoverage, "land"),
            cov_ungrouped: c(TableId::EquipmentLossCoverage, "ungrouped"),
            cov_drain: c(TableId::EquipmentLossCoverage, "drain"),
            cov_unread: c(TableId::EquipmentLossCoverage, "unread"),
            cov_counted: c(TableId::EquipmentLossCoverage, "counted_from"),
            cov_withheld: c(TableId::EquipmentLossCoverage, "withheld_from"),
            cov_ended: c(TableId::EquipmentLossCoverage, "ended_from"),
            cov_drain_state: c(TableId::EquipmentLossCoverage, "drain_state"),
            ship_sink: c(TableId::ShipLosses, "sink_hour"),
            ship_variant: c(TableId::ShipLosses, "variant"),
            ship_count: c(TableId::ShipLosses, "count"),
            ship_check: c(TableId::ShipLosses, "check"),
        }
    }
}

fn loss_value(raw: Option<i128>, issue: Option<&str>) -> Option<Value> {
    Some(match raw {
        Some(0) => Value::NotRecorded(reason(issue?)),
        Some(v) => match Fixed::new(v, SCALE) {
            Ok(fixed) => match issue {
                Some(why) => Value::partial(fixed, reason(why), Bound::Partial),
                None => Value::known(fixed),
            },
            Err(_) => Value::NotRecorded(reason(TOO_LARGE)),
        },
        None => Value::NotRecorded(reason(issue.unwrap_or("Equipment losses were not recorded at this hour"))),
    })
}

fn retention_refusal(mode: Mode, definitions: &Definitions) -> Option<String> {
    if mode != Mode::CombatLog {
        return None;
    }
    match definitions.define_i32("NGame", "COMBAT_LOG_MAX_MONTHS") {
        Ok(months) if months < 1 => Some("The game deletes Combat Log entries each day, so no land total can be kept".to_owned()),
        Ok(_) => None,
        Err(_) => Some(RETENTION_UNREAD.to_owned()),
    }
}

fn pair_of_total(key: u128) -> Pair {
    ((key >> 73) as u32, (key >> 41) as u32)
}

fn tally(sunk: &mut BTreeMap<Pair, BTreeMap<Option<u32>, (i128, u32)>>, pair: Pair, entry: &ShipEntry, up: bool) {
    if !entry.counted || entry.count == 0 {
        return;
    }
    let by_variant = sunk.entry(pair).or_default();
    let emptied = {
        let (sum, entries) = by_variant.entry(entry.variant).or_insert((0, 0));
        if up {
            *sum += i128::from(entry.count);
            *entries += 1;
        } else {
            *sum -= i128::from(entry.count);
            *entries = entries.saturating_sub(1);
        }
        *entries == 0
    };
    if emptied {
        by_variant.remove(&entry.variant);
    }
    if by_variant.is_empty() {
        sunk.remove(&pair);
    }
}

fn put(tree: &mut Tree, leaves: &mut Vec<Leaf>, path: &[&Arc<Part>], lost: Value, ic: Value, price: Price, entry: Option<(Entry, Option<Arc<str>>)>) {
    tree.add_priced_shared(path, &lost, &ic);
    leaves.push(Leaf::new(path.iter().map(|part| part.code), lost, ic, price, entry));
}

fn unread(tree: &mut Tree, leaves: &mut Vec<Leaf>, path: &[&Arc<Part>], why: &str) {
    let unread = Value::NotRecorded(reason(why));
    put(tree, leaves, path, unread.clone(), unread, Price::Unpriced, None);
}

fn put_hour(w: &mut Writer, hour: i32) {
    w.i64(i64::from(hour));
}

fn get_hour(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

fn put_u32(w: &mut Writer, value: u32) {
    w.uv(u128::from(value));
}

fn get_u32(r: &mut Reader<'_>) -> Result<u32, CodecError> {
    u32::try_from(r.uv()?).map_err(|_| CodecError::BadNumber)
}

fn unreadable(_: CodecError) -> String {
    "Equipment losses could not be read from the recording".to_owned()
}

pub struct Losses {
    mode: Mode,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    retention: Option<String>,
    designs: Designs,
    fields: Fields,
    shown: Shown<Id>,
    refused: bool,
    whole: bool,
    ships: BTreeMap<Pair, BTreeMap<(u64, u64), ShipEntry>>,
    ship_records: HashMap<u64, (Pair, (u64, u64))>,
    next_ship: u64,
    sunk: BTreeMap<Pair, BTreeMap<Option<u32>, (i128, u32)>>,
    pending: BTreeSet<(i32, Pair, (u64, u64))>,
    run_cov: RunCoverage,
    country_cov: BTreeMap<Pair, CountryCoverage>,
    variant_meta: HashMap<u32, VariantMeta>,
    totals: BTreeMap<Pair, BTreeMap<u32, Loss>>,
    emitted: HashMap<u32, Vec<Id>>,
    unplaced: BTreeSet<Pair>,
    uses: HashMap<u32, BTreeSet<u32>>,
    used: HashMap<u32, Vec<u32>>,
    token_uses: HashMap<u32, BTreeSet<u32>>,
    token_used: HashMap<u32, Vec<u32>>,
    wakes: BTreeSet<(i32, u32)>,
    records: Records,
    keyed: Keyed,
    loss_bank: Banked<(u32, u32, u8, u64), 2>,
    uncounted: Uncounted,
    ship_bank: Banked<(u32, u32, u64), 1>,
    costs: DesignCosts,
    convoys: BTreeSet<u32>,
    convoy_types: Option<BTreeSet<u32>>,
    imported: bool,
    clear_shown: bool,
    convoy_part_cache: Option<Arc<Part>>,
    type_parts: HashMap<u32, Arc<Part>>,
    no_type_part: Arc<Part>,
    cause_parts: HashMap<Cause, Arc<Part>>,
    design_parts: HashMap<u32, Arc<Part>>,
    design_part_memo: HashMap<u32, (Arc<SharedKey>, Arc<Part>)>,
    palette: Arc<CategoryPalette>,
    unread_combat_log_part: Arc<Part>,
    unread_destruction_part: Arc<Part>,
    ledgers: HashMap<u32, Ledger>,
    ledger_touched: HashSet<u32>,
    pruned: bool,
    value_at: usize,
    ic_at: usize,
    only_prefix: Option<String>,
    carried_seeded: bool,
}

fn convoy_category(definitions: &Definitions, types: &[NameKey]) -> Option<Result<Option<Category>, String>> {
    let mut found: Option<Option<Category>> = None;
    for key in types {
        let category = match key {
            NameKey::Spelling(spelling) => tree::type_category(definitions, spelling),
            NameKey::Recorded(why) => Err(why.to_string()),
            _ => Err(TYPE_NOT_RECORDED.to_owned()),
        };
        match (category, found) {
            (Err(why), _) => return Some(Err(why)),
            (Ok(c), None) => found = Some(c),
            (Ok(c), Some(seen)) if c == seen => {}
            (Ok(_), Some(_)) => return Some(Err(CONVOYS_MIXED.to_owned())),
        }
    }
    found.map(Ok)
}

impl Losses {
    fn new(mode: Mode, names: Arc<Names>, definitions: Arc<Definitions>, only_prefix: Option<String>) -> Self {
        let palette = Arc::new(CategoryPalette::new(&names));
        Self {
            mode,
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            names,
            retention: retention_refusal(mode, &definitions),
            definitions,
            fields: Fields::new(),
            shown: Shown::compact(table_columns()),
            refused: true,
            whole: true,
            ships: BTreeMap::new(),
            ship_records: HashMap::new(),
            next_ship: 0,
            sunk: BTreeMap::new(),
            pending: BTreeSet::new(),
            run_cov: RunCoverage::default(),
            country_cov: BTreeMap::new(),
            variant_meta: HashMap::new(),
            totals: BTreeMap::new(),
            emitted: HashMap::new(),
            unplaced: BTreeSet::new(),
            uses: HashMap::new(),
            used: HashMap::new(),
            token_uses: HashMap::new(),
            token_used: HashMap::new(),
            wakes: BTreeSet::new(),
            records: Records { reset: true, dirty: BTreeSet::new() },
            keyed: Keyed::default(),
            loss_bank: Banked::default(),
            uncounted: Uncounted::new(),
            ship_bank: Banked::default(),
            costs: DesignCosts::new(),
            convoys: BTreeSet::new(),
            convoy_types: None,
            imported: false,
            clear_shown: true,
            convoy_part_cache: None,
            type_parts: HashMap::new(),
            no_type_part: Arc::new(Part::named(2 << 40, "~type", TYPE_PART, None)),
            cause_parts: HashMap::new(),
            design_parts: HashMap::new(),
            design_part_memo: HashMap::new(),
            palette,
            unread_combat_log_part: Arc::new(Part::named(901, UNREAD_COMBAT_LOG, "Unread Land Losses", None)),
            unread_destruction_part: Arc::new(Part::named(900, UNREAD_DESTRUCTION, "Unread Destruction Losses", None)),
            ledgers: HashMap::new(),
            ledger_touched: HashSet::new(),
            pruned: false,
            value_at: COLUMNS.iter().position(|column| column.key == parts::VALUE).expect("production.losses has a value column"),
            ic_at: COLUMNS.iter().position(|column| column.key == IC.key).expect("production.losses has an IC column"),
            only_prefix,
            carried_seeded: false,
        }
    }

    fn convoy_cost_of(costs: &DesignCosts, convoys: &BTreeSet<u32>) -> Result<design_costs::Cost, String> {
        if convoys.is_empty() {
            return Err(NO_CONVOY_DESIGN.to_owned());
        }
        costs.cost(convoys.iter().copied())
    }

    fn convoy_cost(&self) -> Result<design_costs::Cost, String> {
        Self::convoy_cost_of(&self.costs, &self.convoys)
    }

    fn variant_meta_of(&self, defs: &In<'_>, slot: u32, handle: u64) -> VariantMeta {
        let archetype = defs.number(self.fields.archetype, slot).and_then(|t| u32::try_from(t).ok()).unwrap_or(0);
        let flags = defs.number(self.fields.flags, slot).map_or(0, |v| v as u64);
        VariantMeta { handle, archetype, flags }
    }

    fn mirror_ships(&mut self) {
        self.ship_bank.hold_all(self.sunk.iter().flat_map(|(&(slot, id), by_variant)| by_variant.iter().map(move |(&variant, &(sum, _))| ((slot, id, variant_code(variant)), [i64::try_from(sum).unwrap_or(i64::MAX)]))));
    }

    fn banked_pairs(&self) -> BTreeSet<Pair> {
        self.loss_bank.banked_keys().map(|&(slot, id, _, _)| (slot, id)).chain(self.ship_bank.banked_keys().map(|&(slot, id, _)| (slot, id))).collect()
    }

    fn banked_pairs_of(&self, slot: u32) -> BTreeSet<Pair> {
        let losses = self.loss_bank.banked_range((slot, 0, 0, 0)..=(slot, u32::MAX, u8::MAX, u64::MAX)).map(|(&(slot, id, _, _), _)| (slot, id));
        let ships = self.ship_bank.banked_range((slot, 0, 0)..=(slot, u32::MAX, u64::MAX)).map(|(&(slot, id, _), _)| (slot, id));
        losses.chain(ships).collect()
    }

    fn ship_counts(&self, pair: Pair) -> Vec<(Option<u32>, i128)> {
        let mut counts: BTreeMap<u64, i128> = self.sunk.get(&pair).map(|by_variant| by_variant.iter().map(|(&variant, &(sum, _))| (variant_code(variant), sum)).collect()).unwrap_or_default();
        for (&(_, _, variant), &[before]) in self.ship_bank.banked_range((pair.0, pair.1, 0)..=(pair.0, pair.1, u64::MAX)) {
            *counts.entry(variant).or_default() += i128::from(before);
        }
        counts.into_iter().map(|(variant, sum)| (variant_of(variant), sum)).collect()
    }

    fn with_banked(before: Option<&[i64; 2]>, now: Option<i64>) -> Option<i64> {
        match before {
            Some(&[before, lost]) => now.zip((lost == 0).then_some(before)).and_then(|(now, before)| now.checked_add(before)),
            None => now,
        }
    }

    fn loss_entries(&self, pair: Pair, ctx: &Context) -> Vec<Loss> {
        let mut entries: Vec<Loss> = self.totals.get(&pair).into_iter().flat_map(|rows| rows.values())
            .filter(|loss| ctx.counts_current(loss.cause)).copied().collect();
        if !self.loss_bank.carried() {
            return entries;
        }
        let mut by_key: Option<HashMap<(u8, u64), usize>> = (entries.len() >= 8).then(|| {
            entries.iter().enumerate().map(|(at, loss)| ((loss.source, variant_code(loss.variant)), at)).collect()
        });
        for (&(_, _, source, variant), banked) in self.loss_bank.banked_range((pair.0, pair.1, 0, 0)..=(pair.0, pair.1, u8::MAX, u64::MAX)) {
            let [before, lost] = *banked;
            let hit = match &by_key {
                Some(index) => index.get(&(source, variant)).copied(),
                None => entries.iter().position(|loss| loss.source == source && variant_code(loss.variant) == variant),
            };
            match hit {
                Some(at) => entries[at].total = Self::with_banked(Some(banked), entries[at].total),
                None => {
                    let before = (lost == 0).then_some(before);
                    let Some(cause) = Cause::from_source(source).filter(|cause| cause.shown_in(self.mode)) else { continue };
                    let at = entries.len();
                    entries.push(Loss { source, cause, variant: variant_of(variant), total: before, incomplete_from: None });
                    if let Some(index) = by_key.as_mut() {
                        index.insert((source, variant), at);
                    }
                }
            }
        }
        entries
    }

    fn recount(&mut self, hour: i32) {
        self.sunk.clear();
        self.pending.clear();
        for (&pair, by_sig) in &mut self.ships {
            for (&listing, entry) in by_sig.iter_mut() {
                entry.counted = entry.visible_hour <= hour;
                if entry.counted {
                    tally(&mut self.sunk, pair, entry, true);
                } else {
                    self.pending.insert((entry.visible_hour, pair, listing));
                }
            }
        }
    }

    fn reset(&mut self) {
        self.ships.clear();
        self.ship_records.clear();
        self.next_ship = 0;
        self.sunk.clear();
        self.pending.clear();
        self.run_cov = RunCoverage::default();
        self.country_cov.clear();
        self.variant_meta.clear();
        self.convoys.clear();
        self.convoy_types = None;
        self.convoy_part_cache = None;
        self.type_parts.clear();
        self.design_parts.clear();
        self.costs.forget();
        self.totals.clear();
        self.uses.clear();
        self.used.clear();
        self.token_uses.clear();
        self.token_used.clear();
        self.wakes.clear();
        self.designs.forget();
        self.ledgers.clear();
        self.ledger_touched.clear();
        self.whole = true;
        self.clear_shown = true;
        self.records = Records { reset: true, dirty: BTreeSet::new() };
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.pruned = true;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.designs.forget();
        self.design_parts.clear();
        self.emitted.clear();
        self.unplaced.clear();
        self.ledgers.clear();
        self.ledger_touched.clear();
        self.refused = true;
        self.keyed.clear();
    }

    fn ingest_ships(&mut self, at: &Hour<'_>, dirty: &mut Dirty) {
        let ships = at.input(SHIPS);
        if !ships.complete() || !(ships.whole || ships.moved || !ships.quiet()) {
            return;
        }
        let mut rows = if ships.whole || ships.moved { ships.rows() } else { ships.touched() };
        rows.sort_unstable_by_key(|&(_, key)| key);
        let f = &self.fields;
        for (slot_row, key) in rows {
            let country_slot = ((key >> 104) as u32) & ShipLossRow::FIELD;
            let country_id = ((key >> 80) as u32) & ShipLossRow::FIELD;
            let sig = (key as u64) & ShipLossRow::SIGNATURE;
            let sink = ships.number(f.ship_sink, slot_row).and_then(|v| i32::try_from(v).ok()).unwrap_or(at.hour);
            let handle = ships.number(f.ship_variant, slot_row).map_or(0, |v| v as u64);
            let count = ships.number(f.ship_count, slot_row).and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
            let check = ships.number(f.ship_check, slot_row).map_or(0, |v| v as u64);
            let pair = (country_slot, country_id);
            let listing = (sig, check);
            let by_sig = self.ships.entry(pair).or_default();
            let record = match by_sig.get(&listing) {
                Some(prev) if count <= prev.count => continue,
                Some(prev) => prev.record,
                None => {
                    let record = self.next_ship;
                    self.next_ship += 1;
                    self.ship_records.insert(record, (pair, listing));
                    record
                }
            };
            let visible_hour = at.hour.max(sink);
            let entry = ShipEntry { record, visible_hour, variant: EquipmentLossTotalRow::variant_id(handle), count, counted: visible_hour <= at.hour };
            if let Some(old) = by_sig.insert(listing, entry) {
                if old.counted {
                    tally(&mut self.sunk, pair, &old, false);
                } else {
                    self.pending.remove(&(old.visible_hour, pair, listing));
                }
            }
            if entry.counted {
                tally(&mut self.sunk, pair, &entry, true);
            } else {
                self.pending.insert((visible_hour, pair, listing));
            }
            self.records.dirty.insert(SHIP_RECORD | u128::from(record));
            dirty.slots.insert(country_slot);
        }
    }

    fn reveal(&mut self, hour: i32, dirty: &mut Dirty) {
        while let Some(&(visible, pair, listing)) = self.pending.first() {
            if visible > hour {
                break;
            }
            self.pending.pop_first();
            if let Some(entry) = self.ships.get_mut(&pair).and_then(|by_sig| by_sig.get_mut(&listing)) {
                entry.counted = true;
                let entry = *entry;
                tally(&mut self.sunk, pair, &entry, true);
                dirty.slots.insert(pair.0);
            }
        }
    }

    fn campaign_start(&self, at: &Hour<'_>) -> bool {
        let mut start = dataset::campaign::Start::new(&self.definitions);
        let _ = start.read(&at.input(CAMPAIGN));
        start.hour() == Some(at.hour)
    }

    fn ingest_coverage(&mut self, at: &Hour<'_>, dirty: &mut Dirty) {
        let cov = at.input(COVERAGE);
        if !cov.complete() || !(at.fresh || cov.whole || cov.moved || !cov.quiet()) {
            return;
        }
        let rows = if at.fresh || cov.whole || cov.moved { cov.rows() } else { cov.touched() };
        let f = &self.fields;
        let run_key = u128::from(EquipmentLossCoverageRow::RUN) << 32 | u128::from(EquipmentLossCoverageRow::RUN);
        for (slot_row, key) in rows {
            if key == run_key {
                let before = self.run_cov.clone();
                let run = &mut self.run_cov;
                run.seen = true;
                if let Some(c) = cov.number(f.cov_counted, slot_row).and_then(|v| i32::try_from(v).ok()) {
                    run.counted_from = Some(run.counted_from.map_or(c, |prev| prev.min(c)));
                }
                if let Some(w) = cov.number(f.cov_withheld, slot_row).and_then(|v| i32::try_from(v).ok()) {
                    run.withheld_from = Some(run.withheld_from.map_or(w, |prev| prev.min(w)));
                }
                if let Some(u) = cov.number(f.cov_unread, slot_row).and_then(|v| u8::try_from(v).ok()) {
                    run.unread_mask |= u;
                }
                let drain_text = cov.text(f.cov_drain, slot_row).and_then(|b| std::str::from_utf8(b).ok()).filter(|s| !s.is_empty());
                let drain_state = cov.number(f.cov_drain_state, slot_row).and_then(|v| u8::try_from(v).ok());
                let partial = drain_state == Some(EquipmentLossCoverageRow::DRAIN_STATE_PARTIAL_INTERVAL);
                let issue = match (drain_state, drain_text) {
                    (_, Some(EQUIPMENT_DESTRUCTION_PARTIAL_REASON)) if partial && at.fresh && self.campaign_start(at) => None,
                    _ if partial && self.uncounted.paused_at_a_taken_up_load(at.hour) => self.uncounted.reason().map(Hole::Said),
                    _ if partial => {
                        if self.uncounted.missed(at.hour) {
                            dirty.all = true;
                        }
                        Some(Hole::From(at.hour))
                    }
                    (Some(EquipmentLossCoverageRow::DRAIN_STATE_COMPLETE), None) => None,
                    (Some(EquipmentLossCoverageRow::DRAIN_STATE_COMPLETE), Some(text)) => Some(Hole::Said(plain_destruction_reason(text))),
                    (Some(_), Some(text)) => Some(Hole::Said(plain_destruction_reason(text))),
                    (Some(state), None) => Some(Hole::Said(plain_destruction_reason(default_drain_reason(state)))),
                    (None, Some(text)) => Some(Hole::Said(plain_destruction_reason(text))),
                    (None, None) => None,
                };
                let run = &mut self.run_cov;
                if let Some(hole) = issue {
                    run.drain_issue.get_or_insert(hole);
                }
                if self.run_cov != before {
                    dirty.all = true;
                    self.records.dirty.insert(HEADER);
                }
            } else {
                let pair = ((key >> 32) as u32, key as u32);
                let fresh = !self.country_cov.contains_key(&pair);
                let entry = self.country_cov.entry(pair).or_default();
                let before = entry.clone();
                if let Some(ended) = cov.number(f.cov_ended, slot_row).and_then(|v| i32::try_from(v).ok()) {
                    entry.ended_from = Some(entry.ended_from.map_or(ended, |prev| prev.min(ended)));
                }
                if let Some(land) = cov.number(f.cov_land, slot_row).and_then(|v| u8::try_from(v).ok()) {
                    let issue = match land {
                        EquipmentLossCoverageRow::LOGGED => None,
                        EquipmentLossCoverageRow::NOT_LOGGED => Some("The game did not log this country's land losses at some hours".to_owned()),
                        EquipmentLossCoverageRow::PARTIAL => {
                            let u = cov.number(f.cov_ungrouped, slot_row).unwrap_or(0);
                            if u > 0 {
                                Some(format!("{u} divisions had no orders group, so their land losses were not logged"))
                            } else {
                                Some("Land-loss coverage was partial at some hours".to_owned())
                            }
                        }
                        EquipmentLossCoverageRow::PRUNE_UNOBSERVED => Some("Combat Log retention could not be observed at some hours".to_owned()),
                        _ => Some("Land-loss coverage was not recorded at some hours".to_owned()),
                    };
                    if let Some(why) = issue {
                        entry.land_issue.get_or_insert(why);
                    }
                }
                if fresh || *entry != before {
                    self.records.dirty.insert(COVERAGE_RECORD | u128::from(pair.0) << 32 | u128::from(pair.1));
                    if fresh || self.mode == Mode::CombatLog || entry.ended_from != before.ended_from {
                        dirty.slots.insert(pair.0);
                    }
                }
            }
        }
    }

    fn wake(&mut self, hour: i32, dirty: &mut Dirty) {
        while let Some(&(at, slot)) = self.wakes.first() {
            if at > hour {
                break;
            }
            self.wakes.pop_first();
            if slot == EVERY {
                dirty.all = true;
            } else {
                dirty.slots.insert(slot);
            }
        }
    }

    fn handles_whole(&mut self, defs: &In<'_>) {
        if !defs.complete() {
            return;
        }
        self.variant_meta.clear();
        self.convoys.clear();
        self.convoy_types = None;
        self.convoy_part_cache = None;
        for (slot, key) in defs.rows() {
            let handle = key as u64;
            if let Some(id) = EquipmentLossTotalRow::variant_id(handle) {
                let meta = self.variant_meta_of(defs, slot, handle);
                self.variant_meta.insert(id, meta);
                if meta.flags & dataset::variant_icons::CONVOY_FLAG != 0 {
                    self.convoys.insert(id);
                }
            }
        }
    }

    fn handles_delta(&mut self, defs: &In<'_>) -> BTreeSet<u32> {
        let mut changed = BTreeSet::new();
        if !defs.complete() {
            return changed;
        }
        let convoys = self.convoys.len();
        let mut convoys_changed = false;
        for &(_, key) in defs.deleted() {
            if let Some(id) = EquipmentLossTotalRow::variant_id(key as u64) {
                self.variant_meta.remove(&id);
                convoys_changed |= self.convoys.remove(&id);
                changed.insert(id);
            }
        }
        for (slot, key) in defs.touched() {
            let handle = key as u64;
            if let Some(id) = EquipmentLossTotalRow::variant_id(handle) {
                let meta = self.variant_meta_of(defs, slot, handle);
                self.variant_meta.insert(id, meta);
                convoys_changed |= if meta.flags & dataset::variant_icons::CONVOY_FLAG != 0 { self.convoys.insert(id) } else { self.convoys.remove(&id) };
                convoys_changed |= self.convoys.contains(&id);
                changed.insert(id);
            }
        }
        if convoys_changed || self.convoys.len() != convoys {
            self.convoy_types = None;
            self.convoy_part_cache = None;
            changed.insert(CONVOYS);
        }
        changed
    }

    fn index_row_only(&mut self, totals: &In<'_>, row: u32, key: u128) -> Option<((u32, u32, u8, u64), [i64; 2])> {
        let source_code = (key >> 33) as u8;
        let variant = ((key >> 32) & 1 == 1).then_some(key as u32);
        let cause = Cause::from_source(source_code).filter(|cause| cause.shown_in(self.mode))?;
        let pair = pair_of_total(key);
        let total = totals.number(self.fields.total, row);
        let incomplete_from = totals.number(self.fields.incomplete_from, row).and_then(|v| i32::try_from(v).ok());
        self.totals.entry(pair).or_default().insert(row, Loss { source: source_code, cause, variant, total, incomplete_from });
        Some(((pair.0, pair.1, source_code, variant_code(variant)), [total.unwrap_or(0), i64::from(total.is_none())]))
    }

    fn sync_totals_delta(&mut self, totals: &In<'_>) {
        for &(row, key) in totals.deleted() {
            let pair = pair_of_total(key);
            let variant = ((key >> 32) & 1 == 1).then_some(key as u32);
            self.loss_bank.release(&(pair.0, pair.1, (key >> 33) as u8, variant_code(variant)));
            if let Some(rows) = self.totals.get_mut(&pair) {
                rows.remove(&row);
                if rows.is_empty() {
                    self.totals.remove(&pair);
                }
            }
        }
        for (row, key) in totals.touched() {
            if let Some((bank_key, counts)) = self.index_row_only(totals, row, key) {
                self.loss_bank.hold(bank_key, counts);
            }
        }
    }

    fn index_delta(&mut self, totals: &In<'_>, ctx: &Context, dirty: &mut Dirty, relost: &mut Vec<(u32, Entry, Option<i64>)>, added: &mut Vec<(Pair, Loss)>) {
        for &(row, key) in totals.deleted() {
            let pair = pair_of_total(key);
            let variant = ((key >> 32) & 1 == 1).then_some(key as u32);
            self.loss_bank.release(&(pair.0, pair.1, (key >> 33) as u8, variant_code(variant)));
            if let Some(rows) = self.totals.get_mut(&pair) {
                if rows.remove(&row).is_some() {
                    dirty.slots.insert(pair.0);
                }
                if rows.is_empty() {
                    self.totals.remove(&pair);
                }
            }
        }
        for (row, key) in totals.touched() {
            let source_code = (key >> 33) as u8;
            let variant = ((key >> 32) & 1 == 1).then_some(key as u32);
            let Some(cause) = Cause::from_source(source_code).filter(|cause| cause.shown_in(self.mode)) else { continue };
            let pair = pair_of_total(key);
            let total = totals.number(self.fields.total, row);
            let incomplete_from = totals.number(self.fields.incomplete_from, row).and_then(|v| i32::try_from(v).ok());
            let now = Loss { source: source_code, cause, variant, total, incomplete_from };
            let was = self.totals.entry(pair).or_default().insert(row, now);
            let variant_id = variant_code(variant);
            self.loss_bank.hold((pair.0, pair.1, source_code, variant_id), [total.unwrap_or(0), i64::from(total.is_none())]);
            if !ctx.counts_current(cause) {
                continue;
            }
            match was {
                Some(was) if (was.source, was.variant, was.incomplete_from) == (now.source, now.variant, now.incomplete_from) => {
                    relost.push((pair.0, Entry { id: pair.1, source: source_code, variant: variant_id }, total));
                }
                None if incomplete_from.is_none_or(|from| from > ctx.hour) => {
                    let entry = Entry { id: pair.1, source: source_code, variant: variant_id };
                    match self.ledgers.get(&pair.0) {
                        Some(ledger) if ledger.entry(&entry).is_some() => {
                            if let Some(from) = incomplete_from {
                                self.wakes.insert((from, pair.0));
                            }
                            relost.push((pair.0, entry, total));
                        }
                        Some(ledger) if ledger.can_insert() => {
                            added.push((pair, now));
                        }
                        _ => {
                            dirty.slots.insert(pair.0);
                        }
                    }
                }
                _ => {
                    dirty.slots.insert(pair.0);
                }
            }
        }
    }

    fn stale(&self, designs: &BTreeSet<u32>, relost: Vec<(u32, Entry, Option<i64>)>, dirty: &mut Dirty) -> Vec<Stale> {
        let mut stale = Vec::with_capacity(relost.len() + designs.len() * 4);
        let convoys = designs.iter().any(|design| self.convoys.contains(design));
        let prices = designs.iter().map(|&design| (Price::Design(design), design)).chain(convoys.then_some((Price::Convoys, CONVOYS)));
        for (price, used) in prices {
            for &slot in self.uses.get(&used).into_iter().flatten() {
                if !dirty.slots.contains(&slot)
                    && let Some(ledger) = self.ledgers.get(&slot)
                {
                    stale.extend(ledger.priced(price).iter().map(|&leaf| Stale { slot, leaf, lost: None }));
                }
            }
        }
        let carried = self.loss_bank.carried();
        for (slot, entry, now) in relost {
            if dirty.slots.contains(&slot) {
                continue;
            }
            let Some(ledger) = self.ledgers.get(&slot) else {
                dirty.slots.insert(slot);
                continue;
            };
            match ledger.entry(&entry) {
                Some(None) => {}
                Some(Some(leaf)) => {
                    let Some((_, issue)) = &ledger.leaf(leaf).entry else { unreachable!("a ledger finds a loss by its entry") };
                    let banked = carried.then(|| self.loss_bank.banked(&(slot, entry.id, entry.source, entry.variant))).flatten();
                    let total = Self::with_banked(banked, now);
                    match loss_value(total.map(i128::from), issue.as_deref()) {
                        Some(lost) => stale.push(Stale { slot, leaf, lost: Some(lost) }),
                        None => {
                            dirty.slots.insert(slot);
                        }
                    }
                }
                None => {
                    dirty.slots.insert(slot);
                }
            }
        }
        if !dirty.slots.is_empty() {
            stale.retain(|at| !dirty.slots.contains(&at.slot));
        }
        stale.sort_unstable_by_key(|at| (at.slot, at.leaf, at.lost.is_none()));
        stale.dedup_by_key(|at| (at.slot, at.leaf));
        stale
    }

    fn reprice(&mut self, stale: Vec<Stale>) -> Vec<u32> {
        let mut failed = Vec::new();
        let mut touched = Vec::new();
        let mut design_costs: HashMap<u32, Result<design_costs::Cost, String>> = HashMap::new();
        let mut convoy_cost: Option<Result<design_costs::Cost, String>> = None;
        let (costs, convoys, shown, value_at, ic_at) = (&self.costs, &self.convoys, &mut self.shown, self.value_at, self.ic_at);
        for leaves in stale.chunk_by(|a, b| a.slot == b.slot) {
            let slot = leaves[0].slot;
            let Some(ledger) = self.ledgers.get_mut(&slot) else {
                failed.push(slot);
                continue;
            };
            self.ledger_touched.insert(slot);
            ledger.begin_batch();
            touched.clear();
            let updated = leaves.iter().all(|at| {
                let (price, leaf_lost) = {
                    let leaf = ledger.leaf(at.leaf);
                    (leaf.price, &leaf.lost)
                };
                let lost_ref = at.lost.as_ref().unwrap_or(leaf_lost);
                let ic = match price {
                    Price::Unpriced => return false,
                    Price::NoDesign => priced(lost_ref, Err(NO_DESIGN)),
                    Price::Design(design) => {
                        let cost = design_costs.entry(design).or_insert_with(|| costs.cost_one(design));
                        priced(lost_ref, cost.as_ref().map_err(String::as_str))
                    }
                    Price::Convoys => {
                        let cost = convoy_cost.get_or_insert_with(|| Self::convoy_cost_of(costs, convoys));
                        priced(lost_ref, cost.as_ref().map_err(String::as_str))
                    }
                };
                ledger.update(at.leaf, at.lost.clone(), ic, &mut touched)
            });
            if updated {
                ledger.show(shown, &mut touched, value_at, ic_at);
            } else {
                self.ledgers.remove(&slot);
                failed.push(slot);
            }
        }
        failed
    }

    fn context(&self, hour: i32) -> Context {
        let run = &self.run_cov;
        let destruction_withheld = run.withheld_from.is_some_and(|w| hour >= w);
        let destruction_counting = run.counted_from.is_some_and(|c| hour >= c);
        let issue = run.drain_issue.as_ref().map(|hole| match hole {
            Hole::From(_) => self.uncounted.reason().unwrap_or_else(|| EQUIPMENT_DESTRUCTION_PARTIAL_WHY.to_owned()),
            Hole::Said(why) => why.clone(),
        });
        let destruction_reason = if destruction_withheld {
            issue.or_else(|| Some("Equipment losses were not recorded in this part of the recording".to_owned()))
        } else if destruction_counting || (run.seen && self.uncounted.paused_at_a_taken_up_load(hour)) {
            issue
        } else {
            issue.or_else(|| Some(if run.seen { DESTRUCTION_NOT_COUNTING } else { NO_DESTRUCTION_READ }.to_owned()))
        };
        let unread = |bit: u8| (run.unread_mask & bit != 0).then_some("Equipment loss cause was not read at some hours");
        Context {
            hour,
            destruction_counting: destruction_counting && !destruction_withheld,
            destruction_reason,
            combat_log_unread: (self.mode == Mode::CombatLog).then(|| unread(EquipmentLossCoverageRow::UNREAD_COMBAT_LOG)).flatten(),
            ships_unread: unread(EquipmentLossCoverageRow::UNREAD_SHIPS),
            convoys_unread: unread(EquipmentLossCoverageRow::UNREAD_CONVOYS),
            lend_unread: unread(EquipmentLossCoverageRow::UNREAD_LEND_LEASE),
        }
    }

    fn type_token(&self, defs: &In<'_>, variant: u32) -> u32 {
        if !defs.complete() {
            return 0;
        }
        self.variant_meta.get(&variant).map_or(0, |meta| meta.archetype)
    }

    fn convoy_part(&mut self, defs: &In<'_>, lexical: &In<'_>) -> Arc<Part> {
        if let Some(part) = &self.convoy_part_cache {
            return Arc::clone(part);
        }
        let tokens = match self.convoy_types.take() {
            Some(tokens) => tokens,
            None => self.convoys.iter().map(|&v| self.type_token(defs, v)).collect(),
        };
        let types: Vec<NameKey> = tokens
            .iter()
            .map(|&token| {
                if token == 0 {
                    return NameKey::Recorded(Arc::from(TYPE_NOT_RECORDED));
                }
                match spell_token(lexical, self.fields.literal, token) {
                    Ok(Some(spelled)) => NameKey::Spelling(Arc::from(spelled.as_str())),
                    Ok(None) => NameKey::Recorded(Arc::from("This equipment type's name was not recorded".to_owned().as_str())),
                    Err(why) => NameKey::Recorded(Arc::from(why.as_str())),
                }
            })
            .collect();
        self.convoy_types = Some(tokens);
        let mut part = (*self.cause_part(Cause::SunkConvoys)).clone();
        part.category = convoy_category(&self.definitions, &types);
        let NameKey::List(mut key) = Cause::SunkConvoys.name_key() else { unreachable!("a cause is named by a list") };
        key.push(NameKey::List(types));
        part.named = Some(SharedKey::new(NameKey::List(key)));
        let part = Arc::new(part);
        self.convoy_part_cache = Some(Arc::clone(&part));
        part
    }

    fn type_part(&mut self, defs: &In<'_>, lexical: &In<'_>, variant: u32, tokens: &mut Vec<u32>) -> Arc<Part> {
        let token = self.type_token(defs, variant);
        if token == 0 {
            return Arc::clone(&self.no_type_part);
        }
        tokens.push(token);
        if let Some(part) = self.type_parts.get(&token) {
            return Arc::clone(part);
        }
        let (code, key) = ((1 << 40) | u64::from(token), format!("t{token}"));
        let part = Arc::new(match spell_token(lexical, self.fields.literal, token) {
            Ok(Some(spelled)) => Part::looked(code, key, &self.names, &self.definitions, &spelled),
            Ok(None) => Part::missing(code, key, "This equipment type's name was not recorded"),
            Err(why) => Part::missing(code, key, &why),
        });
        self.type_parts.insert(token, Arc::clone(&part));
        part
    }

    fn design_part(&mut self, at: &Hour<'_>, holders: &Holders, variant: u32) -> Arc<Part> {
        if let Some(part) = self.design_parts.get(&variant) {
            return Arc::clone(part);
        }
        let part = if let Some(meta) = self.variant_meta.get(&variant) {
            let handle = meta.handle;
            let (design, shared) = self.designs.design_shared(at, holders, handle);
            if let Some((prev_key, prev_part)) = self.design_part_memo.get(&variant)
                && Arc::ptr_eq(prev_key, &shared)
            {
                Arc::clone(prev_part)
            } else {
                let part = Arc::new(Part::designed(u64::from(variant) + 1, format!("v{variant}"), (design, shared.key())));
                self.design_part_memo.insert(variant, (shared, Arc::clone(&part)));
                part
            }
        } else {
            Arc::new(Part::missing(u64::from(variant) + 1, format!("v{variant}"), designs::NOT_NAMED))
        };
        self.design_parts.insert(variant, Arc::clone(&part));
        part
    }

    fn cause_part(&mut self, cause: Cause) -> Arc<Part> {
        if let Some(part) = self.cause_parts.get(&cause) {
            return Arc::clone(part);
        }
        let part = Arc::new(Part { code: cause.code(), key: cause.key(), name: cause_text(&self.names, cause), paint: Some(Paint::Series(cause.paint_slot())), art: None, named: Some(SharedKey::new(cause.name_key())), category: None, reworks: None });
        self.cause_parts.insert(cause, Arc::clone(&part));
        part
    }

    fn note_use(uses: &mut HashMap<u32, BTreeSet<u32>>, used: &mut HashMap<u32, Vec<u32>>, slot: u32, item: u32) {
        if uses.entry(item).or_default().insert(slot) {
            used.entry(slot).or_default().push(item);
        }
    }

    fn try_insert_leaf(&mut self, at: &Hour<'_>, ctx: &Context, defs: &In<'_>, lexical: &In<'_>, pair: Pair, loss: Loss, touched: &mut Vec<u32>) -> bool {
        let (slot, country_id) = pair;
        let holders = at.holders();
        let Some(country) = holders.country(slot) else { return false };
        if !holders.holding().ids_of_slot(slot).any(|held_id| held_id == country_id) {
            return false;
        }
        let Loss { source, cause, variant, total, incomplete_from } = loss;
        if let Some(from) = incomplete_from {
            if from <= ctx.hour {
                return false;
            }
            self.wakes.insert((from, slot));
        }
        if matches!(cause, Cause::CombatLog(_)) && self.retention.is_some() {
            return false;
        }
        if self.mode == Mode::CombatLog && cause.mixed() {
            let domain = variant.filter(|_| defs.complete()).and_then(|v| self.variant_meta.get(&v)).map(|meta| EquipmentDomain::of(meta.flags));
            let stockpile = cause.destruction_cause() == Some(EquipmentDestructionCause::ScriptedStockpileFraction);
            let wanted = if stockpile { EquipmentDomain::Naval } else { EquipmentDomain::Land };
            if !(domain == Some(EquipmentDomain::Air) || domain == Some(wanted)) {
                return false;
            }
        }
        let ccov = self.country_cov.get(&pair);
        let land_issue = if self.mode == Mode::CombatLog { ctx.combat_log_unread.map(str::to_owned).or_else(|| ccov.and_then(|c| c.land_issue.clone())) } else { None };
        let lend_issue = ctx.lend_unread.map(str::to_owned).or_else(|| {
            ccov.and_then(|c| c.ended_from).filter(|&from| from <= ctx.hour).map(|_| "A lend-lease exchange ended after its last read".to_owned())
        });
        let cause_issue: Option<&str> = match cause {
            Cause::Destruction(_) => ctx.destruction_reason.as_deref(),
            Cause::CombatLog(_) => land_issue.as_deref(),
            Cause::SunkConvoys => ctx.convoys_unread,
            Cause::LendLeaseSunk => lend_issue.as_deref(),
            Cause::SunkShips => ctx.ships_unread,
        };
        let Some(val) = loss_value(total.map(i128::from), cause_issue) else { return false };
        let cpart = if cause == Cause::SunkConvoys { self.convoy_part(defs, lexical) } else { self.cause_part(cause) };
        let entry = (Entry { id: country_id, source, variant: variant_code(variant) }, cause_issue.map(Arc::from));
        let owner = country.key.as_str();
        let mut new_tokens = Vec::new();
        let (path_parts, ic, price, tracked_variant): (Vec<Arc<Part>>, Value, Price, Option<u32>) = if let Some(v) = variant {
            let tpart = self.type_part(defs, lexical, v, &mut new_tokens);
            let dpart = self.design_part(at, holders, v);
            let cost = self.costs.cost_one(v);
            let ic = priced(&val, cost.as_ref().map_err(String::as_str));
            (vec![cpart, tpart, dpart], ic, Price::Design(v), Some(v))
        } else if cause == Cause::SunkConvoys {
            let cost = self.convoy_cost();
            let ic = priced(&val, cost.as_ref().map_err(String::as_str));
            (vec![cpart], ic, Price::Convoys, Some(CONVOYS))
        } else {
            let ic = priced(&val, Err(NO_DESIGN));
            (vec![cpart], ic, Price::NoDesign, None)
        };
        let path_refs: Vec<&Arc<Part>> = path_parts.iter().collect();
        let (Some(ledger), Some(emitted)) = (self.ledgers.get_mut(&slot), self.emitted.get_mut(&slot)) else { return false };
        self.ledger_touched.insert(slot);
        let ok = ledger.insert_leaf(slot, owner, &path_refs, val, ic, price, entry, &mut self.shown, &mut self.keyed, &self.palette, emitted, touched, self.value_at, self.ic_at);
        if ok {
            if cause == Cause::SunkConvoys {
                Self::note_use(&mut self.uses, &mut self.used, slot, CONVOYS);
            }
            if let Some(v) = tracked_variant {
                Self::note_use(&mut self.uses, &mut self.used, slot, v);
            }
            for token in new_tokens {
                Self::note_use(&mut self.token_uses, &mut self.token_used, slot, token);
            }
        }
        ok
    }

    fn build_whole(&mut self, at: &Hour<'_>, ctx: &Context, defs: &In<'_>, totals: &In<'_>, reindex_defs: bool, reindex_totals: bool, reindex_ships: bool) {
        if reindex_defs {
            self.handles_whole(defs);
        } else {
            for variant in self.handles_delta(defs) {
                self.design_parts.remove(&variant);
            }
        }
        self.loss_bank.fresh();
        if reindex_totals {
            self.totals.clear();
            let mut held = Vec::new();
            for (row, key) in totals.rows() {
                if let Some(item) = self.index_row_only(totals, row, key) {
                    held.push(item);
                }
            }
            self.loss_bank.hold_all(held);
        } else {
            self.sync_totals_delta(totals);
        }
        if reindex_ships {
            self.sunk.clear();
            self.pending.clear();
            for (&pair, by_sig) in &mut self.ships {
                for (&listing, entry) in by_sig.iter_mut() {
                    entry.counted = entry.visible_hour <= at.hour;
                    if entry.counted {
                        tally(&mut self.sunk, pair, entry, true);
                    } else {
                        self.pending.insert((entry.visible_hour, pair, listing));
                    }
                }
            }
        }
        self.unplaced.clear();
        self.ledgers.clear();
        self.ledger_touched.clear();
        self.uses.clear();
        self.used.clear();
        self.token_uses.clear();
        self.token_used.clear();
        self.wakes.clear();
        for from in [self.run_cov.counted_from, self.run_cov.withheld_from].into_iter().flatten() {
            if from > at.hour {
                self.wakes.insert((from, EVERY));
            }
        }
        let banked = self.banked_pairs();
        let slots: BTreeSet<u32> = self.ships.keys().chain(self.country_cov.keys()).chain(self.totals.keys()).chain(&banked).map(|&(slot, _)| slot).collect();
        let clear_shown = std::mem::take(&mut self.clear_shown);
        if clear_shown {
            self.shown.clear();
            self.emitted.clear();
            self.pruned = true;
        } else {
            let gone_slots: Vec<u32> = self.emitted.keys().copied().filter(|slot| !slots.contains(slot)).collect();
            for slot in gone_slots {
                for id in self.emitted.remove(&slot).unwrap_or_default() {
                    self.shown.remove(id);
                    self.pruned = true;
                }
            }
        }
        let holders = at.holders();
        for slot in slots {
            if let Some(ref prefix) = self.only_prefix {
                let matched = holders.country(slot).is_some_and(|c| c.key.as_str().starts_with(prefix.as_str()));
                if !matched {
                    continue;
                }
            }
            self.build(at, ctx, slot);
        }
    }

    fn build(&mut self, at: &Hour<'_>, ctx: &Context, slot: u32) {
        let holders = at.holders();
        let country = holders.country(slot);
        let links = at.input(LINKS);
        let placed = |id: u32| country.is_some() && (holders.holding().ids_of_slot(slot).any(|held_id| held_id == id) || holders.country_of(&links, id) == Some(slot));
        let within = (slot, 0)..=(slot, u32::MAX);
        let stale: Vec<Pair> = self.unplaced.range(within.clone()).copied().collect();
        for pair in stale {
            self.unplaced.remove(&pair);
        }
        let mut ids: BTreeSet<u32> = BTreeSet::new();
        for &(_, id) in self.ships.range(within.clone()).map(|(pair, _)| pair).chain(self.country_cov.range(within.clone()).map(|(pair, _)| pair)) {
            if placed(id) {
                ids.insert(id);
            }
        }
        let banked = self.banked_pairs_of(slot);
        for &(_, id) in self.totals.range(within).map(|(pair, _)| pair).chain(&banked) {
            if placed(id) {
                ids.insert(id);
            } else if !holders.placeholder(id) {
                self.unplaced.insert((slot, id));
            }
        }
        let old = self.emitted.remove(&slot).unwrap_or_default();
        let mut shown_ids = Vec::new();
        let mut variants = Vec::new();
        let mut tokens = Vec::new();
        self.ledgers.remove(&slot);
        if let Some(country) = country.filter(|_| !ids.is_empty()) {
            let (tree, leaves, inert, has_placeholder) = self.tree(at, ctx, slot, &ids, &mut variants, &mut tokens);
            tree::emit(&mut self.shown, slot, country, tree::whole_of(&tree, NOTHING), &tree, &mut shown_ids, Some(&mut self.keyed));
            shown_ids.sort_unstable();
            self.ledgers.insert(slot, Ledger::new(slot, tree, leaves, inert, has_placeholder));
            self.ledger_touched.insert(slot);
        }
        for id in old {
            if shown_ids.binary_search(&id).is_err() {
                self.shown.remove(id);
                self.pruned = true;
            }
        }
        if !shown_ids.is_empty() {
            self.emitted.insert(slot, shown_ids);
        }
        Self::track_into(&mut self.uses, &mut self.used, slot, variants);
        Self::track_into(&mut self.token_uses, &mut self.token_used, slot, tokens);
    }

    fn track_into(uses: &mut HashMap<u32, BTreeSet<u32>>, used: &mut HashMap<u32, Vec<u32>>, slot: u32, mut items: Vec<u32>) {
        items.sort_unstable();
        items.dedup();
        for item in used.remove(&slot).unwrap_or_default() {
            if let Some(slots) = uses.get_mut(&item) {
                slots.remove(&slot);
                if slots.is_empty() {
                    uses.remove(&item);
                }
            }
        }
        for &item in &items {
            uses.entry(item).or_default().insert(slot);
        }
        if !items.is_empty() {
            used.insert(slot, items);
        }
    }

    fn tree(&mut self, at: &Hour<'_>, ctx: &Context, slot: u32, ids: &BTreeSet<u32>, variants: &mut Vec<u32>, tokens: &mut Vec<u32>) -> (Tree, Vec<Leaf>, Vec<Entry>, bool) {
        let holders = at.holders();
        let (defs, lexical) = (at.input(EXTRA_DEFS), at.input(LEXICAL));
        let mut tree = Tree::priced_with(Arc::clone(&self.palette), UNPRICED_PARTS);
        let mut leaves = Vec::new();
        let mut inert = Vec::new();
        let mut has_placeholder = false;
        let mut combat_log_qualified = false;

        for &country_id in ids {
            let pair = (slot, country_id);
            let ccov = self.country_cov.get(&pair);
            if let Some(ended) = ccov.and_then(|c| c.ended_from).filter(|&from| from > ctx.hour) {
                self.wakes.insert((ended, slot));
            }
            let land_issue = if self.mode == Mode::CombatLog { ctx.combat_log_unread.map(str::to_owned).or_else(|| ccov.and_then(|c| c.land_issue.clone())) } else { None };
            let lend_issue = ctx.lend_unread.map(str::to_owned).or_else(|| {
                ccov.and_then(|c| c.ended_from).filter(|&from| from <= ctx.hour).map(|_| "A lend-lease exchange ended after its last read".to_owned())
            });

            if let Some(why) = self.retention.clone() {
                for n in 0..=3_u8 {
                    let part = self.cause_part(Cause::CombatLog(n));
                    unread(&mut tree, &mut leaves, &[&part], &why);
                    combat_log_qualified = true;
                    has_placeholder = true;
                }
            }

            let ship_counts = self.ship_counts(pair);
            let ship_part = self.cause_part(Cause::SunkShips);
            let mut had_ship = false;
            for (variant, count) in ship_counts {
                had_ship = true;
                let raw = count * AMOUNT_SCALE;
                if let Some(val) = loss_value(Some(raw), ctx.ships_unread) {
                    if let Some(v) = variant {
                        variants.push(v);
                        let tpart = self.type_part(&defs, &lexical, v, tokens);
                        let dpart = self.design_part(at, holders, v);
                        let cost = self.costs.cost_one(v);
                        let ic = priced(&val, cost.as_ref().map_err(String::as_str));
                        put(&mut tree, &mut leaves, &[&ship_part, &tpart, &dpart], val, ic, Price::Design(v), None);
                    } else {
                        let ic = priced(&val, Err(NO_DESIGN));
                        put(&mut tree, &mut leaves, &[&ship_part], val, ic, Price::NoDesign, None);
                    }
                }
            }
            if !had_ship
                && let Some(why) = ctx.ships_unread
            {
                unread(&mut tree, &mut leaves, &[&ship_part], why);
                has_placeholder = true;
            }

            let entries = self.loss_entries(pair, ctx);
            let mut domain_unresolved_causes: BTreeSet<Cause> = BTreeSet::new();
            let mut emitted_convoys = false;
            let mut emitted_lend = false;
            for Loss { source, cause, variant, total, incomplete_from } in entries {
                if let Some(from) = incomplete_from.filter(|&from| from > ctx.hour) {
                    self.wakes.insert((from, slot));
                }
                variants.extend(variant);
                let entry = Entry { id: country_id, source, variant: variant_code(variant) };
                if matches!(cause, Cause::CombatLog(_)) && self.retention.is_some() {
                    inert.push(entry);
                    continue;
                }
                if self.mode == Mode::CombatLog && cause.mixed() {
                    let domain = variant
                        .filter(|_| defs.complete())
                        .and_then(|v| self.variant_meta.get(&v))
                        .map(|meta| EquipmentDomain::of(meta.flags));
                    let stockpile = cause.destruction_cause() == Some(EquipmentDestructionCause::ScriptedStockpileFraction);
                    let wanted = if stockpile { EquipmentDomain::Naval } else { EquipmentDomain::Land };
                    let proven = domain == Some(EquipmentDomain::Air) || domain == Some(wanted);
                    if !proven {
                        if !(stockpile && domain == Some(EquipmentDomain::Land)) {
                            domain_unresolved_causes.insert(cause);
                        }
                        inert.push(entry);
                        continue;
                    }
                }
                let cause_issue: Option<&str> = match cause {
                    Cause::Destruction(_) => ctx.destruction_reason.as_deref(),
                    Cause::CombatLog(_) => land_issue.as_deref(),
                    Cause::SunkConvoys => ctx.convoys_unread,
                    Cause::LendLeaseSunk => lend_issue.as_deref(),
                    Cause::SunkShips => ctx.ships_unread,
                };
                let leaf_issue = cause_issue.or_else(|| incomplete_from.filter(|&from| from <= ctx.hour).map(|_| "Some losses for this item were not recorded"));
                let Some(val) = loss_value(total.map(i128::from), leaf_issue) else { continue };
                if matches!(cause, Cause::CombatLog(_)) && leaf_issue.is_some() {
                    combat_log_qualified = true;
                }
                if cause == Cause::SunkConvoys {
                    emitted_convoys = true;
                }
                if cause == Cause::LendLeaseSunk {
                    emitted_lend = true;
                }
                let cpart = if cause == Cause::SunkConvoys {
                    variants.push(CONVOYS);
                    self.convoy_part(&defs, &lexical)
                } else {
                    self.cause_part(cause)
                };
                let entry = Some((entry, leaf_issue.map(Arc::from)));
                if let Some(v) = variant {
                    let tpart = self.type_part(&defs, &lexical, v, tokens);
                    let dpart = self.design_part(at, holders, v);
                    let cost = self.costs.cost_one(v);
                    let ic = priced(&val, cost.as_ref().map_err(String::as_str));
                    put(&mut tree, &mut leaves, &[&cpart, &tpart, &dpart], val, ic, Price::Design(v), entry);
                } else if cause == Cause::SunkConvoys {
                    let cost = self.convoy_cost();
                    let ic = priced(&val, cost.as_ref().map_err(String::as_str));
                    put(&mut tree, &mut leaves, &[&cpart], val, ic, Price::Convoys, entry);
                } else {
                    let ic = priced(&val, Err(NO_DESIGN));
                    put(&mut tree, &mut leaves, &[&cpart], val, ic, Price::NoDesign, entry);
                }
            }
            for cause in domain_unresolved_causes {
                let part = self.cause_part(cause);
                unread(&mut tree, &mut leaves, &[&part], DOMAIN_UNKNOWN);
                has_placeholder = true;
            }
            if !emitted_convoys
                && let Some(why) = ctx.convoys_unread
            {
                variants.push(CONVOYS);
                let part = self.convoy_part(&defs, &lexical);
                unread(&mut tree, &mut leaves, &[&part], why);
                has_placeholder = true;
            }
            if !emitted_lend
                && let Some(ref why) = lend_issue
            {
                let part = self.cause_part(Cause::LendLeaseSunk);
                unread(&mut tree, &mut leaves, &[&part], why);
                has_placeholder = true;
            }
            if self.mode == Mode::CombatLog
                && let Some(ref why) = land_issue
                && !combat_log_qualified
            {
                let part = Arc::clone(&self.unread_combat_log_part);
                unread(&mut tree, &mut leaves, &[&part], why);
                combat_log_qualified = true;
                has_placeholder = true;
            }
        }

        if let Some(ref why) = ctx.destruction_reason {
            let part = Arc::clone(&self.unread_destruction_part);
            unread(&mut tree, &mut leaves, &[&part], why);
            has_placeholder = true;
        }
        if self.loss_bank.missed() || self.ship_bank.missed() {
            tree.at_least(&self.uncounted.reason().unwrap_or_else(|| MISSED_HOURS.to_owned()));
        }
        (tree, leaves, inert, has_placeholder)
    }

    fn prune(&mut self) {
        if std::mem::take(&mut self.pruned) || self.shown.fault().is_some() {
            tree::kept_to_shown(&mut self.keyed, &self.shown);
        }
    }

    fn populate(&mut self, holders: &Holders) {
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }

    fn header(&self) -> Vec<u8> {
        let mut w = Writer::default();
        let run = &self.run_cov;
        w.bool(run.seen);
        w.opt(&run.counted_from, |w, hour| put_hour(w, *hour));
        w.opt(&run.withheld_from, |w, hour| put_hour(w, *hour));
        w.opt(&run.drain_issue, |w, hole| hole.put(w));
        w.u8(run.unread_mask);
        w.bytes
    }

    fn coverage_bytes(coverage: &CountryCoverage) -> Vec<u8> {
        let mut w = Writer::default();
        w.opt(&coverage.land_issue, |w, why| w.str(why));
        w.opt(&coverage.ended_from, |w, hour| put_hour(w, *hour));
        w.bytes
    }

    fn ship_bytes(pair: Pair, listing: (u64, u64), entry: &ShipEntry) -> Vec<u8> {
        let mut w = Writer::default();
        put_u32(&mut w, pair.0);
        put_u32(&mut w, pair.1);
        w.u64(listing.0);
        w.u64(listing.1);
        put_hour(&mut w, entry.visible_hour);
        w.opt(&entry.variant, |w, variant| put_u32(w, *variant));
        put_u32(&mut w, entry.count);
        w.bytes
    }

    fn record(&self, key: u128) -> Option<Vec<u8>> {
        match key & (0xff << 120) {
            HEADER => Some(self.header()),
            COVERAGE_RECORD => self.country_cov.get(&((key >> 32) as u32, key as u32)).map(Self::coverage_bytes),
            SHIP_RECORD => {
                let &(pair, listing) = self.ship_records.get(&(key as u64))?;
                self.ships.get(&pair)?.get(&listing).map(|entry| Self::ship_bytes(pair, listing, entry))
            }
            _ => None,
        }
    }

    fn load(&mut self, key: u128, bytes: &[u8]) -> Result<(), CodecError> {
        let mut r = Reader::new(bytes);
        match key & (0xff << 120) {
            HEADER => {
                self.run_cov = RunCoverage {
                    seen: r.bool()?,
                    counted_from: r.opt(get_hour)?,
                    withheld_from: r.opt(get_hour)?,
                    drain_issue: r.opt(Hole::take)?,
                    unread_mask: r.u8()?,
                };
            }
            COVERAGE_RECORD => {
                let coverage = CountryCoverage { land_issue: r.opt(|r| r.str().map(|why| why.to_string()))?, ended_from: r.opt(get_hour)? };
                self.country_cov.insert(((key >> 32) as u32, key as u32), coverage);
            }
            SHIP_RECORD => {
                let record = key as u64;
                let pair = (get_u32(&mut r)?, get_u32(&mut r)?);
                let listing = (r.u64()?, r.u64()?);
                let entry = ShipEntry { record, visible_hour: get_hour(&mut r)?, variant: r.opt(get_u32)?, count: get_u32(&mut r)?, counted: false };
                self.pending.insert((entry.visible_hour, pair, listing));
                self.ships.entry(pair).or_default().insert(listing, entry);
                self.ship_records.insert(record, (pair, listing));
                self.next_ship = self.next_ship.max(record + 1);
            }
            _ => return Err(CodecError::BadTag((key >> 120) as u8)),
        }
        if r.is_done() { Ok(()) } else { Err(CodecError::BadNumber) }
    }
}

impl Fold for Losses {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            if self.carried_seeded {
                self.recount(at.hour);
                self.whole = true;
                self.clear_shown = true;
            } else {
                self.reset();
            }
        }
        if std::mem::take(&mut self.imported) {
            self.recount(at.hour);
        }
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let design_changes = self.designs.changes(at, held);
        let mut dirty = Dirty::default();
        self.ingest_ships(at, &mut dirty);
        self.reveal(at.hour, &mut dirty);
        if !dirty.slots.is_empty() {
            self.mirror_ships();
        }
        self.ingest_coverage(at, &mut dirty);
        let cost_changes = self.costs.read(at, PRODUCTION, PRODUCTION_COVERAGE, BUILD_COSTS, &self.convoys);
        dirty.all |= cost_changes.all;
        self.wake(at.hour, &mut dirty);
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            self.loss_bank.unread();
            return self.refuse(&why);
        }
        let totals = at.input(TOTALS);
        if !totals.complete() {
            self.loss_bank.stale();
            let why = totals.refusal();
            return self.refuse(&why);
        }
        let (defs, lexical) = (at.input(EXTRA_DEFS), at.input(LEXICAL));
        let holders_whole = holders.whole() || holders.renamed();
        let lexical_whole = lexical.whole || lexical.moved;
        if lexical_whole {
            self.type_parts.clear();
            self.convoy_part_cache = None;
        }
        if design_changes.all || defs.whole || defs.moved || holders_whole {
            self.design_parts.clear();
        }
        let was_whole = std::mem::take(&mut self.whole);
        let was_refused = self.refused;
        let whole = was_whole
            || was_refused
            || at.fresh
            || holders_whole
            || design_changes.all
            || dirty.all
            || totals.whole
            || totals.moved
            || defs.whole
            || defs.moved
            || lexical_whole;
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        let ctx = self.context(at.hour);
        if whole {
            if !design_changes.all {
                for &handle in &design_changes.variants {
                    if let Some(variant) = EquipmentLossTotalRow::variant_id(handle) {
                        self.design_parts.remove(&variant);
                    }
                }
            }
            if !lexical_whole && !lexical.quiet() {
                for (_, key) in lexical.deleted().iter().copied().chain(lexical.touched()) {
                    let token = key as u32;
                    self.type_parts.remove(&token);
                    if self.convoy_types.as_ref().is_some_and(|tokens| tokens.contains(&token)) {
                        self.convoy_part_cache = None;
                    }
                }
            }
            let reindex_defs = was_whole || was_refused || at.fresh || defs.whole || defs.moved;
            let reindex_totals = was_whole || was_refused || at.fresh || totals.whole || totals.moved;
            let reindex_ships = was_whole || was_refused || at.fresh;
            self.build_whole(at, &ctx, &defs, &totals, reindex_defs, reindex_totals, reindex_ships);
        } else {
            dirty.slots.extend(holders.changed().iter().copied());
            let mut variants = self.handles_delta(&defs);
            variants.extend(design_changes.variants.iter().filter_map(|&handle| EquipmentLossTotalRow::variant_id(handle)));
            for variant in variants {
                self.design_parts.remove(&variant);
                if let Some(slots) = self.uses.get(&variant) {
                    dirty.slots.extend(slots.iter().copied());
                }
            }
            if !lexical.quiet() {
                for (_, key) in lexical.deleted().iter().copied().chain(lexical.touched()) {
                    let token = key as u32;
                    self.type_parts.remove(&token);
                    if let Some(slots) = self.token_uses.get(&token) {
                        dirty.slots.extend(slots.iter().copied());
                    }
                    if self.convoy_types.as_ref().is_some_and(|tokens| tokens.contains(&token)) {
                        self.convoy_part_cache = None;
                        if let Some(slots) = self.uses.get(&CONVOYS) {
                            dirty.slots.extend(slots.iter().copied());
                        }
                    }
                }
            }
            let mut relost = Vec::new();
            let mut added = Vec::new();
            self.index_delta(&totals, &ctx, &mut dirty, &mut relost, &mut added);
            let stale = self.stale(&cost_changes.designs, relost, &mut dirty);
            if dirty.slots.is_empty() && stale.is_empty() && added.is_empty() {
                return;
            }
            let mut rebuilt = std::mem::take(&mut dirty.slots);
            for &slot in &rebuilt {
                self.build(at, &ctx, slot);
            }
            for slot in self.reprice(stale) {
                self.build(at, &ctx, slot);
                rebuilt.insert(slot);
            }
            if !added.is_empty() {
                let mut touched = Vec::new();
                for (pair, loss) in added {
                    if rebuilt.contains(&pair.0) {
                        continue;
                    }
                    if !self.try_insert_leaf(at, &ctx, &defs, &lexical, pair, loss, &mut touched) {
                        self.build(at, &ctx, pair.0);
                        rebuilt.insert(pair.0);
                    }
                }
            }
        }
        self.populate(holders);
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        self.uncounted.gap(hour);
        self.gap(why);
    }

    fn gap(&mut self, why: &str) {
        self.ship_bank.joined(true);
        self.reset();
        self.refuse(why);
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn next_wake(&self) -> Option<i32> {
        if self.imported || self.whole || self.refused {
            return Some(i32::MIN);
        }
        match (self.pending.first().map(|&(h, ..)| h), self.wakes.first().map(|&(h, _)| h)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        let short = self.uncounted.restarted(seam, self.loss_bank.is_stale() || self.ship_bank.is_stale());
        self.loss_bank.joined(short);
        self.ship_bank.joined(short);
        self.costs.joined(seam);
        self.whole = true;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let taken = self.shown.take(out);
        self.prune();
        self.keyed.settle();
        self.loss_bank.settle();
        self.ship_bank.settle();
        self.costs.settle();
        self.uncounted.settle();
        taken
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        let taken = self.shown.take_changed(out);
        self.prune();
        self.keyed.settle();
        self.loss_bank.settle();
        self.ship_bank.settle();
        self.costs.settle();
        self.uncounted.settle();
        taken
    }

    fn settle(&mut self) -> bool {
        let settled = self.shown.settle();
        self.prune();
        self.keyed.settle();
        self.loss_bank.settle();
        self.ship_bank.settle();
        self.costs.settle();
        self.uncounted.settle();
        settled
    }

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        if !self.shown.export(handover::SHOWN, out) {
            return false;
        }
        out(HEADER, &self.header());
        for (&pair, coverage) in &self.country_cov {
            out(COVERAGE_RECORD | u128::from(pair.0) << 32 | u128::from(pair.1), &Self::coverage_bytes(coverage));
        }
        for (&pair, by_sig) in &self.ships {
            for (&listing, entry) in by_sig {
                out(SHIP_RECORD | u128::from(entry.record), &Self::ship_bytes(pair, listing, entry));
            }
        }
        self.loss_bank.export(LOSS_BANK, out) && self.ship_bank.export(SHIP_BANK, out) && self.costs.export(COST_BANK, out) && self.uncounted.export(UNCOUNTED, out) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let costs: Vec<u8> = (COST_BANK..COST_BANK + DesignCosts::PARTS).collect();
        let banks = [&[LOSS_BANK, LOSS_BANK + 1, LOSS_BANK + 2, SHIP_BANK, SHIP_BANK + 1, SHIP_BANK + 2, UNCOUNTED, UNCOUNTED + 1][..], &costs[..]].concat();
        handover::claimed(records, &[&[handover::SHOWN, handover::OWN, handover::OWN + 1, handover::OWN + 2, handover::KEYS][..], &banks[..]].concat())?;
        self.reset();
        self.shown.import(handover::SHOWN, records)?;
        self.refused = self.shown.is_missing();
        self.clear_shown = false;
        for id in self.shown.ids() {
            self.emitted.entry(id.0).or_default().push(id);
        }
        self.keyed.import(records)?;
        self.loss_bank.import(LOSS_BANK, records)?;
        self.ship_bank.import(SHIP_BANK, records)?;
        self.costs.import(COST_BANK, records)?;
        self.uncounted.import(UNCOUNTED, records)?;
        for (key, bytes) in records.iter().filter(|(key, _)| [handover::OWN, handover::OWN + 1, handover::OWN + 2].contains(&handover::part(*key))) {
            self.load(*key, bytes).map_err(unreadable)?;
        }
        self.records = Records::default();
        self.imported = true;
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let shown = self.shown.changed(handover::SHOWN, out);
        let keyed = self.keyed.changed(out);
        let banks = self.loss_bank.changed(LOSS_BANK, out) & self.ship_bank.changed(SHIP_BANK, out) & self.costs.changed(COST_BANK, out) & self.uncounted.changed(UNCOUNTED, out);
        if std::mem::take(&mut self.records.reset) {
            self.records.dirty.clear();
            return false;
        }
        for key in std::mem::take(&mut self.records.dirty) {
            out(key, self.record(key).as_deref());
        }
        shown && keyed && banks
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(HEADER, &self.header());
        for (&pair, coverage) in &self.country_cov {
            out(COVERAGE_RECORD | u128::from(pair.0) << 32 | u128::from(pair.1), &Self::coverage_bytes(coverage));
        }
        for (&pair, by_sig) in &self.ships {
            for (&listing, entry) in by_sig {
                out(SHIP_RECORD | u128::from(entry.record), &Self::ship_bytes(pair, listing, entry));
            }
        }
        self.loss_bank.export_kept(LOSS_BANK, out) && self.ship_bank.export_tally(SHIP_BANK, out) && self.costs.export_kept(COST_BANK, out) && self.uncounted.export_packed(UNCOUNTED, out)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let banks: Vec<u8> = [LOSS_BANK, LOSS_BANK + 1, LOSS_BANK + 2, SHIP_BANK, SHIP_BANK + 1, SHIP_BANK + 2, UNCOUNTED, UNCOUNTED + 1].into_iter().chain(COST_BANK..COST_BANK + DesignCosts::PARTS).collect();
        handover::claimed(records, &[&[handover::OWN, handover::OWN + 1, handover::OWN + 2][..], &banks[..]].concat())?;
        self.reset();
        self.loss_bank.import_kept(LOSS_BANK, records)?;
        self.ship_bank.import_tally(SHIP_BANK, records)?;
        self.costs.import_kept(COST_BANK, records)?;
        self.uncounted.import_packed(UNCOUNTED, records)?;
        for (key, bytes) in records.iter().filter(|(key, _)| [handover::OWN, handover::OWN + 1, handover::OWN + 2].contains(&handover::part(*key))) {
            self.load(*key, bytes).map_err(unreadable)?;
        }
        self.records = Records::default();
        self.imported = true;
        self.carried_seeded = true;
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let banks = self.loss_bank.changed_kept(LOSS_BANK, out) & self.ship_bank.changed_tally(SHIP_BANK, out) & self.costs.changed_kept(COST_BANK, out) & self.uncounted.changed_packed(UNCOUNTED, out);
        if std::mem::take(&mut self.records.reset) {
            self.records.dirty.clear();
            return false;
        }
        for key in std::mem::take(&mut self.records.dirty) {
            out(key, self.record(key).as_deref());
        }
        banks
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn shed(&mut self) {
        self.shown.shrink_excess();
        let touched = std::mem::take(&mut self.ledger_touched);
        self.ledgers.retain(|slot, _| touched.contains(slot));
        self.ledgers.shrink_to_fit();
        self.design_parts.clear();
        self.design_parts.shrink_to_fit();
        self.design_part_memo.clear();
        self.design_part_memo.shrink_to_fit();
        self.type_parts.clear();
        self.type_parts.shrink_to_fit();
        self.cause_parts.clear();
        self.cause_parts.shrink_to_fit();
        self.convoy_part_cache = None;
        for ids in self.emitted.values_mut() {
            if ids.capacity() > ids.len().saturating_add(16) {
                ids.shrink_to_fit();
            }
        }
        self.emitted.shrink_to_fit();
        self.ship_records.shrink_to_fit();
        self.variant_meta.shrink_to_fit();
        self.uses.shrink_to_fit();
        self.used.shrink_to_fit();
        self.token_uses.shrink_to_fit();
        self.token_used.shrink_to_fit();
    }

    fn direct_snapshot(&self) -> bool {
        true
    }

    fn pure_snapshot(&self) -> bool {
        self.wakes.is_empty() && self.pending.is_empty()
    }

    fn sparse_run_tables(&self) -> &'static [TableId] {
        &[TableId::ShipLosses, TableId::EquipmentLossCoverage, TableId::VariantStats, TableId::Campaign]
    }

    fn sparse_hour(&mut self, at: &Hour<'_>) {
        let mut dirty = Dirty::default();
        self.ingest_ships(at, &mut dirty);
        self.reveal(at.hour, &mut dirty);
        if !dirty.slots.is_empty() {
            self.mirror_ships();
        }
        self.ingest_coverage(at, &mut dirty);
        self.costs.read_build_costs_only(at, BUILD_COSTS);
        self.carried_seeded = true;
    }

    fn reset_for_run(&mut self) {
        self.reset();
        self.carried_seeded = true;
    }
}
