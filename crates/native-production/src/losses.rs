use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Country, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::parts::{self, Row};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, ParamSpec, Shape, Shown, State};
use replay_data::rows::{
    EQUIPMENT_DESTRUCTION_PARTIAL_REASON, EquipmentDestructionCause, EquipmentDomain, EquipmentLossCoverageRow, EquipmentLossTotalRow, ShipLossRow, TableId,
};
use widget_core::model::{Cell, Column, Paint};
use widget_core::{Art, Bound, Fixed, Format, NumberFormat, Reason, Text, TextValue, Value};

use crate::organisations::{known_text, spell_token, stirred};

pub const SOURCE: ParamSpec = ParamSpec {
    name: "source",
    choices: &["destruction", "combat-log"],
    default: "destruction",
    meaning: "Which source supplies land equipment losses: every recorded equipment destruction event (destruction) or the game's Combat Log (combat-log)",
};

const LOST: ColumnSpec = ColumnSpec::new(parts::VALUE, CellKind::Value, "Equipment units lost since the stretch began counting (EquipmentLossTotals.total and ShipLosses.count, five decimals)")
    .label("Lost")
    .decimals(5)
    .unit("units");

const COLUMNS: [ColumnSpec; 8] = parts::columns(LOST);

pub static LOSSES: Descriptor = Descriptor {
    name: "production.losses",
    version: 1,
    title: "Equipment losses",
    shape: Shape::Table,
    key: "A parts table: the owner's whole (TAG#slot), the loss cause (TAG#slot/cause), the equipment type under it (TAG#slot/cause/type) and the design under that (TAG#slot/cause/type/design)",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[SOURCE],
    missing: "The hour is refused, naming the table, while who holds each tag or EquipmentLossTotals is not complete. EquipmentLossCoverage marks destruction, combat-log, ship, convoy or lend-lease losses partial or not recorded with the recorded reason when unread, withheld or incomplete. In combat-log mode, missing or zero NGame.COMBAT_LOG_MAX_MONTHS marks Combat Log causes not recorded by name. ShipLosses rows live one hour and are accumulated from the stretch start (Seed::RunStart), resetting at every gap and fresh stretch. Cause labels from GUI window texts fall back to plain labels marked partial until GUI texts are exposed to folds; equipment types and designs come from LexicalTokens, dataset::designs and recorded localisation",
};

const FIRST: usize = HOLDER_TABLES.len();
const LEXICAL: usize = FIRST + 1;
const EXTRA_DEFS: usize = FIRST + designs::INPUTS.len();
const TOTALS: usize = EXTRA_DEFS + 1;
const COVERAGE: usize = EXTRA_DEFS + 2;
const SHIPS: usize = EXTRA_DEFS + 3;

const EXTRA_DEF_FIELDS: [&str; 2] = ["classifier_flags", "archetype_token"];
const TOTAL_FIELDS: [&str; 2] = ["total", "incomplete_from"];
const COVERAGE_FIELDS: [&str; 8] = ["land", "ungrouped", "drain", "unread", "counted_from", "withheld_from", "ended_from", "drain_state"];
const SHIP_FIELDS: [&str; 4] = ["sink_hour", "variant", "count", "check"];

const INPUTS: [Input; 18] = [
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
];

pub static DATASET: Dataset = Dataset {
    descriptor: &LOSSES,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: false,
    open: |instance, facts| {
        let mode = Mode::of(instance.params.get(SOURCE.name).unwrap_or(SOURCE.default));
        fold::lent(Losses::new(mode, Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs)
    },
};

const SCALE: u8 = 5;
const AMOUNT_SCALE: i128 = 100_000;
const LEND_LEASE_SUNK_CODE: u8 = EquipmentLossTotalRow::LEND_LEASE + 1;
const NOTHING: &str = "No equipment losses recorded";
const TYPE_NOT_RECORDED: &str = "Equipment type not recorded";
const TOO_LARGE: &str = "The sum is too large to show";
const GUI_FALLBACK: &str = "GUI window text definitions are not yet available to folds";
const DESTRUCTION_NOT_COUNTING: &str = "Equipment destruction was not yet counting at this hour";
const NO_DESTRUCTION_READ: &str = "Equipment destruction was not recorded at this hour";
const DOMAIN_UNKNOWN: &str = "Equipment domain is not resolved for this destruction loss in Combat Log mode";
const RETENTION_UNREAD: &str = "NGame.COMBAT_LOG_MAX_MONTHS is not known from the recorded content, so whether the game deleted Combat Log entries is unknown";
const UNPLACED: &str = "Some equipment losses could not be placed on a country because no tag holds their country at this hour";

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Cause {
    CombatLog(u8),
    SunkShips,
    SunkConvoys,
    LendLeaseSunk,
    Destruction(u8),
}

impl Cause {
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
        Unknown => "Unrecognised destruction caller",
        LandCombat => "Land combat losses",
        NavalTransport => "Naval transport losses",
        Immediate => "Immediate army damage",
        Attrition => "Attrition",
        Garrison => "Resistance attacks on garrisons",
        AirNuclear => "Nuclear air losses",
        AirAccident => "Air accidents",
        AirStrategic => "Strategic air losses",
        AirMissionAa => "Air mission losses",
        AirLandCombatCas => "Land combat anti-air",
        AirRaid => "Raid air losses",
        AirNavalAa => "Naval anti-air",
        DivisionDestroyed => "Divisions destroyed in combat",
        DivisionOverrun => "Divisions overrun",
        DivisionDeleted => "Deleted divisions",
        DivisionDisbanded => "Disconnected disbands",
        DivisionCapitulation => "Divisions lost at capitulation",
        DivisionScripted => "Scripted division removals",
        DivisionTemplateRemoved => "Removed division templates",
        ParadropDisruption => "Paradrop disruption",
        DivisionMerged => "Unreturned equipment from division merges",
        ExileEquipment => "Exile equipment reductions",
        VolunteerReturnEquipment => "Volunteer return equipment reductions",
        CapitulationEscapeEquipment => "Capitulation escape equipment reductions",
        ScriptedEquipmentFraction => "Scripted equipment reductions",
        ScriptedStockpileFraction => "Scripted stockpile reductions",
    }
}

fn plain_destruction_reason(text: &str) -> String {
    fn translate(part: &str) -> &str {
        match part {
            EquipmentLossCoverageRow::DRAIN_WITHHELD => "Equipment destruction was withheld for this run",
            EquipmentLossCoverageRow::DRAIN_SUPPLEMENTAL_NOT_RECORDED => "Equipment destruction coverage was not recorded",
            EquipmentLossCoverageRow::DRAIN_OWNER_UNKNOWN => "Some destroyed equipment has no recorded country link",
            EquipmentLossCoverageRow::DRAIN_NOT_RECORDED => "Equipment destruction was not recorded in this recording",
            EquipmentLossCoverageRow::DRAIN_NOT_READ => "Equipment destruction was not read at this hour",
            EquipmentLossCoverageRow::DRAIN_LOST => "Equipment destruction was not recorded at some hours",
            EQUIPMENT_DESTRUCTION_PARTIAL_REASON => "Equipment destruction did not cover the full period from the start",
            other => other,
        }
    }
    let whole = text.replace(EquipmentLossCoverageRow::DRAIN_TRUNCATED, "Equipment destruction was truncated and withheld for this run");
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
    let partial_gui = |fallback: &str| TextValue::Partial { text: Text::new(fallback).expect("fixed label"), reason: reason(GUI_FALLBACK), bound: Bound::Partial };
    let local_or = |key: &str, fallback: &str| match names.get(key) {
        Ok(Some(text)) => known_text(&text),
        _ => known_text(fallback),
    };
    match cause {
        Cause::CombatLog(0) => partial_gui("Lost in combat"),
        Cause::CombatLog(1) => local_or("COMBAT_LOG_EQ_LOST_ATTR_OTHER", "Attrition: other"),
        Cause::CombatLog(2) => local_or("COMBAT_LOG_EQ_LOST_ATTR_COMBAT", "Attrition: in combat"),
        Cause::CombatLog(_) => local_or("COMBAT_LOG_EQ_LOST_ATTR_TRAINING", "Attrition: in training"),
        Cause::SunkShips => known_text("Sunk ships"),
        Cause::SunkConvoys => local_or("LEDGER_CHART_DAMAGED_CONVOYS", "Sunk convoys"),
        Cause::LendLeaseSunk => local_or("LEND_LEASE_DETAILS_EQUIPMENT_SUNK", "Lend-lease sunk in transit"),
        Cause::Destruction(_) => match cause.destruction_cause() {
            Some(EquipmentDestructionCause::LandCombat) => partial_gui("Land combat losses"),
            Some(EquipmentDestructionCause::Attrition) => partial_gui("Attrition"),
            Some(other) => known_text(destruction_label(other)),
            None => known_text("Equipment destruction"),
        },
    }
}

#[derive(Clone, Debug, Default)]
struct Sum {
    total: Option<Fixed>,
    measured: u32,
    missing: Option<Reason>,
    partial: Option<Reason>,
}

impl Sum {
    fn add(&mut self, value: &Value) {
        let total = self.total.unwrap_or(Fixed::ZERO);
        match value {
            Value::Known(v) => {
                self.total = total.checked_add(v.get()).ok();
                self.measured += 1;
            }
            Value::Zero => {
                self.total.get_or_insert(Fixed::ZERO);
                self.measured += 1;
            }
            Value::Partial { value, reason, bound } => {
                self.total = total.checked_add(*value).ok();
                self.measured += 1;
                match bound {
                    Bound::Partial => self.partial.get_or_insert_with(|| reason.clone()),
                    Bound::AtLeast => self.missing.get_or_insert_with(|| reason.clone()),
                };
            }
            Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why) => {
                self.missing.get_or_insert_with(|| why.clone());
            }
        }
        if self.total.is_none() && self.measured > 0 {
            self.missing = Some(reason(TOO_LARGE));
        }
    }

    fn value(&self) -> Value {
        let total = self.total.unwrap_or(Fixed::ZERO);
        match (&self.missing, &self.partial) {
            (Some(why), _) if self.measured == 0 || self.total.is_none() => Value::NotRecorded(why.clone()),
            (Some(why), _) => Value::partial(total, why.clone(), Bound::AtLeast),
            (None, Some(why)) => Value::partial(total, why.clone(), Bound::Partial),
            (None, None) => Value::known(total),
        }
    }
}

#[derive(Clone, Debug)]
struct Part {
    code: u64,
    key: String,
    name: TextValue,
    paint: Option<Paint>,
    art: Option<Art>,
}

struct Branch {
    part: Part,
    sum: Sum,
    kids: BTreeMap<u64, Branch>,
}

#[derive(Default)]
struct Tree {
    whole: Sum,
    tops: BTreeMap<u64, Branch>,
}

impl Tree {
    fn add(&mut self, path: &[Part], value: &Value) {
        self.whole.add(value);
        let mut level = &mut self.tops;
        for part in path {
            let branch = level.entry(part.code).or_insert_with(|| Branch { part: part.clone(), sum: Sum::default(), kids: BTreeMap::new() });
            branch.sum.add(value);
            level = &mut branch.kids;
        }
    }

    fn is_empty(&self) -> bool {
        self.tops.is_empty()
    }
}

type Id = (u32, u64, u64, u64);

fn emit_tree(shown: &mut Shown<Id>, slot: u32, country: &Country, tree: &Tree) {
    let owner = country.key.as_str();
    let text = |cell: &Cell| match cell {
        Cell::Text(t) => t.clone(),
        _ => TextValue::NotRecorded(reason("The recording holds no name for this country")),
    };
    let paint = match &country.cells[1] {
        Cell::Paint(p) => Some(*p),
        _ => None,
    };
    let art = match &country.cells[2] {
        Cell::Art(a) => Some(a.clone()),
        _ => None,
    };
    let whole_val = tree.whole.value();
    let composition = match &whole_val {
        Value::Zero if tree.is_empty() => Some(known_text(NOTHING)),
        Value::NotRecorded(why) if tree.is_empty() => Some(known_text(why.as_str())),
        _ => None,
    };
    let row = Row { owner, parent: None, part: None, name: text(&country.cells[0]), paint, art, value: whole_val, composition };
    shown.set((slot, 0, 0, 0), row.key(), row.cells());
    for top in tree.tops.values() {
        let row = Row { owner, parent: None, part: Some(&top.part.key), name: top.part.name.clone(), paint: top.part.paint, art: top.part.art.clone(), value: top.sum.value(), composition: None };
        shown.set((slot, top.part.code, 0, 0), row.key(), row.cells());
        for mid in top.kids.values() {
            let row = Row { owner, parent: Some(&top.part.key), part: Some(&mid.part.key), name: mid.part.name.clone(), paint: mid.part.paint, art: mid.part.art.clone(), value: mid.sum.value(), composition: None };
            shown.set((slot, top.part.code, mid.part.code, 0), row.key(), row.cells());
            let parent = format!("{}/{}", top.part.key, mid.part.key);
            for leaf in mid.kids.values() {
                let row = Row { owner, parent: Some(&parent), part: Some(&leaf.part.key), name: leaf.part.name.clone(), paint: leaf.part.paint, art: leaf.part.art.clone(), value: leaf.sum.value(), composition: None };
                shown.set((slot, top.part.code, mid.part.code, leaf.part.code), row.key(), row.cells());
            }
        }
    }
}

fn table_columns() -> Vec<Column> {
    COLUMNS
        .iter()
        .map(|spec| {
            if spec.key == parts::VALUE {
                Column::new(spec.key, spec.label).format(Format::Number(NumberFormat::new(0)))
            } else {
                Column::new(spec.key, spec.label)
            }
        })
        .collect()
}

#[derive(Clone, Debug)]
struct ShipEntry {
    visible_hour: i32,
    variant: Option<u32>,
    count: u32,
}

#[derive(Default)]
struct RunCoverage {
    seen: bool,
    counted_from: Option<i32>,
    withheld_from: Option<i32>,
    drain_issue: Option<String>,
    unread_mask: u8,
}

#[derive(Default)]
struct CountryCoverage {
    land_issue: Option<String>,
    ended_from: Option<i32>,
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

pub struct Losses {
    mode: Mode,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    designs: Designs,
    fields: Fields,
    shown: Shown<Id>,
    refused: bool,
    ships: BTreeMap<(u32, u32), BTreeMap<(u64, u64), ShipEntry>>,
    pending_ship_hour: Option<i32>,
    next_threshold: Option<i32>,
    run_cov: RunCoverage,
    country_cov: BTreeMap<(u32, u32), CountryCoverage>,
    variant_handles: HashMap<u32, u64>,
}

impl Losses {
    fn new(mode: Mode, names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            mode,
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            names,
            definitions,
            fields: Fields::new(),
            shown: Shown::new(table_columns()),
            refused: true,
            ships: BTreeMap::new(),
            pending_ship_hour: None,
            next_threshold: None,
            run_cov: RunCoverage::default(),
            country_cov: BTreeMap::new(),
            variant_handles: HashMap::new(),
        }
    }

    fn reset(&mut self) {
        self.ships.clear();
        self.pending_ship_hour = None;
        self.next_threshold = None;
        self.run_cov = RunCoverage::default();
        self.country_cov.clear();
        self.variant_handles.clear();
        self.designs.forget();
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.designs.forget();
        self.refused = true;
    }

    fn retention_refusal(&self) -> Option<String> {
        if self.mode != Mode::CombatLog {
            return None;
        }
        match self.definitions.define_i32("NGame", "COMBAT_LOG_MAX_MONTHS") {
            Ok(months) if months < 1 => Some(format!(
                "NGame.COMBAT_LOG_MAX_MONTHS is {months}: the game deletes Combat Log entries each day, so no land total can be kept"
            )),
            Ok(_) => None,
            Err(_) => Some(RETENTION_UNREAD.to_owned()),
        }
    }

    fn ingest_ships(&mut self, at: &Hour<'_>) -> bool {
        let ships = at.input(SHIPS);
        let mut changed = self.pending_ship_hour.is_some_and(|h| h <= at.hour);
        if ships.complete() && (ships.whole || ships.moved || !ships.quiet()) {
            let f = &self.fields;
            for (slot_row, key) in ships.rows() {
                let country_slot = ((key >> 104) as u32) & ShipLossRow::FIELD;
                let country_id = ((key >> 80) as u32) & ShipLossRow::FIELD;
                let sig = (key as u64) & ShipLossRow::SIGNATURE;
                let sink = ships.number(f.ship_sink, slot_row).and_then(|v| i32::try_from(v).ok()).unwrap_or(at.hour);
                let handle = ships.number(f.ship_variant, slot_row).map_or(0, |v| v as u64);
                let count = ships.number(f.ship_count, slot_row).and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
                let check = ships.number(f.ship_check, slot_row).map_or(0, |v| v as u64);
                let visible_hour = at.hour.max(sink);
                let variant = EquipmentLossTotalRow::variant_id(handle);
                let by_sig = self.ships.entry((country_slot, country_id)).or_default();
                let replace = by_sig.get(&(sig, check)).is_none_or(|prev| count > prev.count);
                if replace {
                    by_sig.insert((sig, check), ShipEntry { visible_hour, variant, count });
                    changed = true;
                }
            }
        }
        let mut next_pending: Option<i32> = None;
        for by_sig in self.ships.values() {
            for entry in by_sig.values() {
                if entry.visible_hour > at.hour {
                    next_pending = Some(next_pending.map_or(entry.visible_hour, |h| h.min(entry.visible_hour)));
                }
            }
        }
        self.pending_ship_hour = next_pending;
        changed
    }

    fn ingest_coverage(&mut self, at: &Hour<'_>) -> bool {
        let cov = at.input(COVERAGE);
        if !cov.complete() {
            return false;
        }
        if !(at.fresh || cov.whole || cov.moved || !cov.quiet()) {
            return false;
        }
        let f = &self.fields;
        let run_key = u128::from(EquipmentLossCoverageRow::RUN) << 32 | u128::from(EquipmentLossCoverageRow::RUN);
        for (slot_row, key) in cov.rows() {
            if key == run_key {
                self.run_cov.seen = true;
                if let Some(c) = cov.number(f.cov_counted, slot_row).and_then(|v| i32::try_from(v).ok()) {
                    self.run_cov.counted_from = Some(self.run_cov.counted_from.map_or(c, |prev| prev.min(c)));
                }
                if let Some(w) = cov.number(f.cov_withheld, slot_row).and_then(|v| i32::try_from(v).ok()) {
                    self.run_cov.withheld_from = Some(self.run_cov.withheld_from.map_or(w, |prev| prev.min(w)));
                }
                if let Some(u) = cov.number(f.cov_unread, slot_row).and_then(|v| u8::try_from(v).ok()) {
                    self.run_cov.unread_mask |= u;
                }
                let drain_text = cov.text(f.cov_drain, slot_row).and_then(|b| std::str::from_utf8(b).ok()).filter(|s| !s.is_empty());
                let drain_state = cov.number(f.cov_drain_state, slot_row).and_then(|v| u8::try_from(v).ok());
                let issue = match (drain_state, drain_text) {
                    (Some(EquipmentLossCoverageRow::DRAIN_STATE_COMPLETE), None) => None,
                    (Some(EquipmentLossCoverageRow::DRAIN_STATE_COMPLETE), Some(text)) => Some(plain_destruction_reason(text)),
                    (Some(_), Some(text)) => Some(plain_destruction_reason(text)),
                    (Some(state), None) => Some(plain_destruction_reason(default_drain_reason(state))),
                    (None, Some(text)) => Some(plain_destruction_reason(text)),
                    (None, None) => None,
                };
                if let Some(why) = issue {
                    self.run_cov.drain_issue.get_or_insert(why);
                }
            } else {
                let country_slot = (key >> 32) as u32;
                let country_id = key as u32;
                let entry = self.country_cov.entry((country_slot, country_id)).or_default();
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
            }
        }
        true
    }

    fn refresh_variant_handles(&mut self, defs: &In<'_>) {
        if !defs.complete() {
            return;
        }
        if defs.whole || defs.moved || self.variant_handles.is_empty() {
            self.variant_handles.clear();
            for (_, key) in defs.rows() {
                let handle = key as u64;
                if let Some(id) = EquipmentLossTotalRow::variant_id(handle) {
                    self.variant_handles.insert(id, handle);
                }
            }
        } else {
            for &(_, key) in defs.deleted() {
                if let Some(id) = EquipmentLossTotalRow::variant_id(key as u64) {
                    self.variant_handles.remove(&id);
                }
            }
            for (_, key) in defs.touched() {
                let handle = key as u64;
                if let Some(id) = EquipmentLossTotalRow::variant_id(handle) {
                    self.variant_handles.insert(id, handle);
                }
            }
        }
    }

    fn type_part(&self, defs: &In<'_>, lexical: &In<'_>, handle: Option<u64>) -> Part {
        let token = handle
            .filter(|_| defs.complete())
            .and_then(|h| defs.find(u128::from(h)))
            .and_then(|s| defs.number(self.fields.archetype, s))
            .and_then(|t| u32::try_from(t).ok())
            .unwrap_or(0);
        if token == 0 {
            return Part { code: 2 << 40, key: "~type".to_owned(), name: known_text(TYPE_NOT_RECORDED), paint: None, art: None };
        }
        let name = match spell_token(lexical, self.fields.literal, token) {
            Ok(Some(spelled)) => self.names.text(&spelled),
            Ok(None) => TextValue::NotRecorded(reason(&format!("Lexical tokens lack equipment type token {token}"))),
            Err(why) => TextValue::NotRecorded(reason(&why)),
        };
        Part { code: (1 << 40) | u64::from(token), key: format!("t{token}"), name, paint: None, art: None }
    }

    fn design_part(&mut self, at: &Hour<'_>, holders: &Holders, variant: u32) -> Part {
        if let Some(&handle) = self.variant_handles.get(&variant) {
            let d = self.designs.design(at, holders, handle);
            Part { code: u64::from(variant) + 1, key: format!("v{variant}"), name: d.name, paint: None, art: Some(d.art) }
        } else {
            Part { code: u64::from(variant) + 1, key: format!("v{variant}"), name: TextValue::NotRecorded(reason(designs::NOT_NAMED)), paint: None, art: None }
        }
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (defs, lexical, totals) = (at.input(EXTRA_DEFS), at.input(LEXICAL), at.input(TOTALS));
        self.refresh_variant_handles(&defs);

        let mut active_countries: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        for (&(slot, id), _) in &self.ships {
            if holders.country(slot).is_some() && holders.holding().ids_of_slot(slot).any(|held_id| held_id == id) {
                active_countries.entry(slot).or_default().insert(id);
            }
        }
        for (&(slot, id), _) in &self.country_cov {
            if holders.country(slot).is_some() && holders.holding().ids_of_slot(slot).any(|held_id| held_id == id) {
                active_countries.entry(slot).or_default().insert(id);
            }
        }

        let mut next_threshold: Option<i32> = None;
        let mut watch = |h: Option<i32>| {
            if let Some(h) = h
                && h > at.hour
            {
                next_threshold = Some(next_threshold.map_or(h, |prev| prev.min(h)));
            }
        };
        watch(self.run_cov.counted_from);
        watch(self.run_cov.withheld_from);
        for ccov in self.country_cov.values() {
            watch(ccov.ended_from);
        }

        let mut rows_by_country: BTreeMap<(u32, u32), Vec<(Cause, Option<u32>, Option<i64>, Option<i32>)>> = BTreeMap::new();
        let mut unplaced: BTreeSet<(u32, u32)> = BTreeSet::new();
        for (slot_row, key) in totals.rows() {
            let slot = (key >> 73) as u32;
            let country_id = (key >> 41) as u32;
            let source_code = (key >> 33) as u8;
            let variant = ((key >> 32) & 1 == 1).then_some(key as u32);
            let Some(cause) = Cause::from_source(source_code) else { continue };
            if !cause.shown_in(self.mode) {
                continue;
            }
            if holders.country(slot).is_none() || !holders.holding().ids_of_slot(slot).any(|held_id| held_id == country_id) {
                unplaced.insert((slot, country_id));
                continue;
            }
            active_countries.entry(slot).or_default().insert(country_id);
            let total = totals.number(self.fields.total, slot_row);
            let incomplete_from = totals.number(self.fields.incomplete_from, slot_row).and_then(|v| i32::try_from(v).ok());
            watch(incomplete_from);
            rows_by_country.entry((slot, country_id)).or_default().push((cause, variant, total, incomplete_from));
        }
        self.next_threshold = next_threshold;

        let destruction_withheld = self.run_cov.withheld_from.is_some_and(|w| at.hour >= w);
        let destruction_counting = self.run_cov.counted_from.is_some_and(|c| at.hour >= c);
        let destruction_reason: Option<String> = if destruction_withheld {
            self.run_cov.drain_issue.clone().or_else(|| Some("Equipment destruction table was withheld".to_owned()))
        } else if !destruction_counting {
            self.run_cov
                .drain_issue
                .clone()
                .or_else(|| Some(if self.run_cov.seen { DESTRUCTION_NOT_COUNTING } else { NO_DESTRUCTION_READ }.to_owned()))
        } else {
            self.run_cov.drain_issue.clone()
        };
        let unread_why = |bit: u8| -> Option<&'static str> {
            (self.run_cov.unread_mask & bit != 0).then_some("Equipment loss cause was not read at some hours")
        };
        let combat_log_unread = (self.mode == Mode::CombatLog).then(|| unread_why(EquipmentLossCoverageRow::UNREAD_COMBAT_LOG)).flatten();
        let ships_unread = unread_why(EquipmentLossCoverageRow::UNREAD_SHIPS);
        let convoys_unread = unread_why(EquipmentLossCoverageRow::UNREAD_CONVOYS);
        let lend_unread_run = unread_why(EquipmentLossCoverageRow::UNREAD_LEND_LEASE);
        let retention_refusal = self.retention_refusal();

        self.shown.clear();

        for (&slot, ids) in &active_countries {
            let Some(country) = holders.country(slot) else { continue };
            let mut tree = Tree::default();
            let mut destruction_qualified = false;
            let mut combat_log_qualified = false;

            for &country_id in ids {
                let ccov = self.country_cov.get(&(slot, country_id));
                let land_issue = if self.mode == Mode::CombatLog {
                    combat_log_unread.map(str::to_owned).or_else(|| ccov.and_then(|c| c.land_issue.clone()))
                } else {
                    None
                };
                let lend_issue = lend_unread_run.map(str::to_owned).or_else(|| {
                    ccov.and_then(|c| c.ended_from)
                        .filter(|&from| from <= at.hour)
                        .map(|_| "A lend-lease exchange ended after its last read".to_owned())
                });

                if let Some(ref why) = retention_refusal {
                    for n in 0..=3_u8 {
                        let cause = Cause::CombatLog(n);
                        let part = Part { code: cause.code(), key: cause.key(), name: cause_text(&self.names, cause), paint: Some(Paint::Series(cause.paint_slot())), art: None };
                        tree.add(&[part], &Value::NotRecorded(reason(why)));
                        combat_log_qualified = true;
                    }
                }

                let mut ship_counts: BTreeMap<Option<u32>, i128> = BTreeMap::new();
                if let Some(by_sig) = self.ships.get(&(slot, country_id)) {
                    for entry in by_sig.values() {
                        if entry.visible_hour <= at.hour && entry.count > 0 {
                            *ship_counts.entry(entry.variant).or_insert(0) += i128::from(entry.count);
                        }
                    }
                }
                let ship_cause = Cause::SunkShips;
                let ship_part = Part { code: ship_cause.code(), key: ship_cause.key(), name: cause_text(&self.names, ship_cause), paint: Some(Paint::Series(ship_cause.paint_slot())), art: None };
                let mut had_ship = false;
                for (variant, count) in ship_counts {
                    had_ship = true;
                    let raw = count * AMOUNT_SCALE;
                    if let Some(val) = loss_value(Some(raw), ships_unread) {
                        if let Some(v) = variant {
                            let handle = self.variant_handles.get(&v).copied();
                            let tpart = self.type_part(&defs, &lexical, handle);
                            let dpart = self.design_part(at, holders, v);
                            tree.add(&[ship_part.clone(), tpart, dpart], &val);
                        } else {
                            tree.add(std::slice::from_ref(&ship_part), &val);
                        }
                    }
                }
                if !had_ship
                    && let Some(why) = ships_unread
                {
                    tree.add(&[ship_part], &Value::NotRecorded(reason(why)));
                }

                let mut domain_unresolved_causes: BTreeSet<Cause> = BTreeSet::new();
                let mut emitted_convoys = false;
                let mut emitted_lend = false;
                if let Some(entries) = rows_by_country.get(&(slot, country_id)) {
                    for &(cause, variant, total, incomplete_from) in entries {
                        let is_destruction = matches!(cause, Cause::Destruction(_));
                        if is_destruction && (!destruction_counting || destruction_withheld) {
                            continue;
                        }
                        if matches!(cause, Cause::CombatLog(_)) && retention_refusal.is_some() {
                            continue;
                        }
                        if self.mode == Mode::CombatLog && cause.mixed() {
                            let domain = variant
                                .and_then(|v| self.variant_handles.get(&v).copied())
                                .filter(|_| defs.complete())
                                .and_then(|h| defs.find(u128::from(h)))
                                .and_then(|s| defs.number(self.fields.flags, s))
                                .map(|flags| EquipmentDomain::of(flags as u64));
                            let stockpile = cause.destruction_cause() == Some(EquipmentDestructionCause::ScriptedStockpileFraction);
                            let wanted = if stockpile { EquipmentDomain::Naval } else { EquipmentDomain::Land };
                            let proven = domain == Some(EquipmentDomain::Air) || domain == Some(wanted);
                            if !proven {
                                if !(stockpile && domain == Some(EquipmentDomain::Land)) {
                                    domain_unresolved_causes.insert(cause);
                                }
                                continue;
                            }
                        }
                        let cause_issue: Option<&str> = match cause {
                            Cause::Destruction(_) => destruction_reason.as_deref(),
                            Cause::CombatLog(_) => land_issue.as_deref(),
                            Cause::SunkConvoys => convoys_unread,
                            Cause::LendLeaseSunk => lend_issue.as_deref(),
                            Cause::SunkShips => ships_unread,
                        };
                        let leaf_issue = cause_issue.or_else(|| incomplete_from.filter(|&from| from <= at.hour).map(|_| "Some losses for this item were not recorded"));
                        let Some(val) = loss_value(total.map(i128::from), leaf_issue) else { continue };
                        if is_destruction && leaf_issue.is_some() {
                            destruction_qualified = true;
                        }
                        if matches!(cause, Cause::CombatLog(_)) && leaf_issue.is_some() {
                            combat_log_qualified = true;
                        }
                        if cause == Cause::SunkConvoys {
                            emitted_convoys = true;
                        }
                        if cause == Cause::LendLeaseSunk {
                            emitted_lend = true;
                        }
                        let cpart = Part { code: cause.code(), key: cause.key(), name: cause_text(&self.names, cause), paint: Some(Paint::Series(cause.paint_slot())), art: None };
                        if let Some(v) = variant {
                            let handle = self.variant_handles.get(&v).copied();
                            let tpart = self.type_part(&defs, &lexical, handle);
                            let dpart = self.design_part(at, holders, v);
                            tree.add(&[cpart, tpart, dpart], &val);
                        } else {
                            tree.add(&[cpart], &val);
                        }
                    }
                }
                for cause in domain_unresolved_causes {
                    let cpart = Part { code: cause.code(), key: cause.key(), name: cause_text(&self.names, cause), paint: Some(Paint::Series(cause.paint_slot())), art: None };
                    tree.add(&[cpart], &Value::NotRecorded(reason(DOMAIN_UNKNOWN)));
                    destruction_qualified = true;
                }
                if !emitted_convoys
                    && let Some(why) = convoys_unread
                {
                    let c = Cause::SunkConvoys;
                    let cpart = Part { code: c.code(), key: c.key(), name: cause_text(&self.names, c), paint: Some(Paint::Series(c.paint_slot())), art: None };
                    tree.add(&[cpart], &Value::NotRecorded(reason(why)));
                }
                if !emitted_lend
                    && let Some(ref why) = lend_issue
                {
                    let c = Cause::LendLeaseSunk;
                    let cpart = Part { code: c.code(), key: c.key(), name: cause_text(&self.names, c), paint: Some(Paint::Series(c.paint_slot())), art: None };
                    tree.add(&[cpart], &Value::NotRecorded(reason(why)));
                }
                if self.mode == Mode::CombatLog
                    && let Some(ref why) = land_issue
                    && !combat_log_qualified
                {
                    let part = Part { code: 901, key: "~combat-log-unread".to_owned(), name: known_text("Unread land losses"), paint: None, art: None };
                    tree.add(&[part], &Value::NotRecorded(reason(why)));
                    combat_log_qualified = true;
                }
            }

            if let Some(ref why) = destruction_reason
                && !destruction_qualified
            {
                let part = Part { code: 900, key: "~destruction-unread".to_owned(), name: known_text("Unread destruction losses"), paint: None, art: None };
                tree.add(&[part], &Value::NotRecorded(reason(why)));
            }

            emit_tree(&mut self.shown, slot, country, &tree);
        }

        let unplaced_count = u32::try_from(unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced_count > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced: unplaced_count, refused, ..Population::default() });
    }
}

impl Fold for Losses {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.reset();
        }
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        let changed = self.designs.changes(at, held);
        let ships_changed = self.ingest_ships(at);
        let cov_changed = self.ingest_coverage(at);
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            return self.refuse(&why);
        }
        let totals = at.input(TOTALS);
        if !totals.complete() {
            let why = totals.refusal(TableId::EquipmentLossTotals);
            return self.refuse(&why);
        }
        let threshold_crossed = self.next_threshold.is_some_and(|h| h <= at.hour);
        let moved = [EXTRA_DEFS, LEXICAL, TOTALS, COVERAGE].iter().any(|&i| stirred(&at.input(i))) || ships_changed || cov_changed || threshold_crossed;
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
        self.reset();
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
}
