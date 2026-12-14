use std::collections::{BTreeMap, BTreeSet, HashMap};

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holding, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, Value};

pub const COL_FROM: &str = "from";
pub const COL_TO: &str = "to";
pub const COL_COVERED_CONTROLLED: &str = "covered-controlled";
pub const COL_COVERED_CORE: &str = "covered-core";
pub const COL_STRENGTH_CONTROLLED: &str = "strength-controlled";
pub const COL_STRENGTH_CORE: &str = "strength-core";
pub const COL_STRONGEST: &str = "strongest";

pub const NO_NETWORK: &str = "No intel network at this hour";
pub const NOT_READ: &str = "Intel networks were not read for this pair at this hour";
const UNPLACED_WHY: &str = "Some intel networks could not be placed on a country at this hour";
const NEGATIVE_WHY: &str = "This intel network reading is below zero, so it is not shown";
const NONE_COVERED: &str = "The network covers none of these states, so it has no mean strength";

const STRENGTH_SCALE: u8 = 5;

pub static COVERAGE: Descriptor = Descriptor {
    name: "intelligence.coverage",
    version: 2,
    title: "Intel network coverage",
    shape: Shape::Table,
    key: "A held country's canonical slot (from) for its coverage row, or from>to for a witnessed directed intel network between distinct held slots",
    columns: &[
        ColumnSpec::new(COL_FROM, CellKind::Value, "The network owner's canonical holder slot, matching the #slot suffix in world.countries").label("Owner"),
        ColumnSpec::new(COL_TO, CellKind::Value, "The target country's canonical holder slot on a network pair row; empty on an owner coverage row").label("Target"),
        ColumnSpec::new(COL_COVERED_CONTROLLED, CellKind::Value, "Controlled states of the target covered by the owner's intel network; on an owner coverage row, not applicable when the summaries were read whole and not recorded naming why when read only in part").label("Controlled States"),
        ColumnSpec::new(COL_COVERED_CORE, CellKind::Value, "Core states of the target covered by the owner's intel network").label("Core States"),
        ColumnSpec::new(COL_STRENGTH_CONTROLLED, CellKind::Value, "Mean intel network strength over the target's covered controlled states, in percent: the game's strength sum (a strength of 0 to 100 a state, fixed5) over the covered-state count, rounded half away from zero at five decimals; not applicable when no state is covered, not recorded when the count or sum is").label("Controlled Strength").unit("%").decimals(STRENGTH_SCALE),
        ColumnSpec::new(COL_STRENGTH_CORE, CellKind::Value, "Mean intel network strength over the target's covered core states, in percent, as controlled strength is").label("Core Strength").unit("%").decimals(STRENGTH_SCALE),
        ColumnSpec::new(COL_STRONGEST, CellKind::Value, "The strongest single state's intel network strength in the target, in percent (the game's 0 to 100, fixed5)").label("Strongest State").unit("%").decimals(STRENGTH_SCALE),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag is not known or IntelNetworkSummaries is not recorded or unavailable; when IntelNetworkSummaries is read only in part (truncated), witnessed networks keep their readings and owner coverage rows mark unlisted pairs not recorded naming why; networks whose owner or target no slot holds are counted as not placed",
};

const SUMMARY_FIELDS: [&str; 5] = ["covered_controlled_states", "covered_core_states", "controlled_strength_sum", "core_strength_sum", "max_state_strength"];

const INPUTS: [Input; 4] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
    Input { table: TableId::IntelNetworkSummaries, columns: &SUMMARY_FIELDS, keyed: false },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &COVERAGE,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(CoverageFold::new(), facts, DATASET.inputs),
};

pub fn table_columns() -> Vec<Column> {
    vec![
        Column::new(COL_FROM, "Owner").format(Format::Integer),
        Column::new(COL_TO, "Target").format(Format::Integer),
        Column::new(COL_COVERED_CONTROLLED, "Controlled States").format(Format::Integer),
        Column::new(COL_COVERED_CORE, "Core States").format(Format::Integer),
        Column::new(COL_STRENGTH_CONTROLLED, "Controlled Strength").format(Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS)),
        Column::new(COL_STRENGTH_CORE, "Core Strength").format(Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS)),
        Column::new(COL_STRONGEST, "Strongest State").format(Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS)),
    ]
}

fn owner_key(slot: u32) -> u64 {
    (u64::from(slot) << 32) | u64::from(u32::MAX)
}

fn pair_key(from: u32, to: u32) -> u64 {
    (u64::from(from) << 32) | u64::from(to)
}

fn non_negative_count(raw: Option<i64>) -> Cell {
    match raw {
        Some(v) if v < 0 => Cell::Value(Value::NotRecorded(reason(NEGATIVE_WHY))),
        Some(0) => Cell::Value(Value::Zero),
        Some(v) => Cell::Value(Value::known(Fixed::from(v))),
        None => Cell::Value(Value::NotRecorded(reason(NOT_READ))),
    }
}

fn non_negative_percent(raw: Option<i64>) -> Cell {
    match raw {
        Some(v) if v < 0 => Cell::Value(Value::NotRecorded(reason(NEGATIVE_WHY))),
        Some(0) => Cell::Value(Value::Zero),
        Some(v) => match Fixed::from_i64(v, STRENGTH_SCALE) {
            Ok(f) => Cell::Value(Value::known(f)),
            Err(_) => Cell::Value(Value::NotRecorded(reason("Intel network strength is out of range"))),
        },
        None => Cell::Value(Value::NotRecorded(reason(NOT_READ))),
    }
}

fn mean_strength(sum: Option<i64>, covered: Option<i64>) -> Cell {
    match (sum, covered) {
        (Some(sum), Some(covered)) if sum < 0 || covered < 0 => Cell::Value(Value::NotRecorded(reason(NEGATIVE_WHY))),
        (Some(_), Some(0)) => Cell::Value(Value::NotApplicable(reason(NONE_COVERED))),
        (Some(sum), Some(covered)) => non_negative_percent(Some((sum + covered / 2) / covered)),
        _ => Cell::Value(Value::NotRecorded(reason(NOT_READ))),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawSummary {
    covered_controlled: Option<i64>,
    covered_core: Option<i64>,
    strength_controlled: Option<i64>,
    strength_core: Option<i64>,
    strongest: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ReadKind {
    Complete,
    Truncated(String),
    Missing(String),
}

pub struct CoverageFold {
    shown: Shown<u64>,
    link_col: usize,
    summary_cols: [usize; 5],
    links: HashMap<u32, u32>,
    links_complete: bool,
    networks: BTreeMap<(u32, u32), RawSummary>,
    read_kind: ReadKind,
    keys: BTreeSet<u64>,
    refused: Option<String>,
    seen_holding: u64,
}

impl Default for CoverageFold {
    fn default() -> Self {
        Self::new()
    }
}

impl CoverageFold {
    pub fn new() -> Self {
        Self {
            shown: Shown::new(table_columns()),
            link_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            summary_cols: SUMMARY_FIELDS.map(|name| fold::column(TableId::IntelNetworkSummaries, name)),
            links: HashMap::new(),
            links_complete: false,
            networks: BTreeMap::new(),
            read_kind: ReadKind::Missing(String::new()),
            keys: BTreeSet::new(),
            refused: None,
            seen_holding: u64::MAX,
        }
    }

    fn resolve(&self, holding: &Holding, raw: u32) -> Option<u32> {
        let linked = self.links_complete.then(|| self.links.get(&raw).copied().filter(|&s| holding.held(s))).flatten();
        linked.or_else(|| holding.slots_of_id(raw).find(|&s| holding.held(s)))
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.keys.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why.as_str())));
        self.refused = Some(why.to_string());
    }

    fn update_links(&mut self, links_in: &In<'_>) -> bool {
        if !links_in.complete() {
            let changed = self.links_complete;
            self.links.clear();
            self.links_complete = false;
            return changed;
        }
        if links_in.whole || !self.links_complete {
            self.links.clear();
            for (slot, key) in links_in.rows() {
                if let Some(canonical) = links_in.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok()) {
                    self.links.insert(key as u32, canonical);
                }
            }
            self.links_complete = true;
            return true;
        }
        let mut changed = false;
        for &(_, key) in links_in.deleted() {
            changed |= self.links.remove(&(key as u32)).is_some();
        }
        for (slot, key) in links_in.touched() {
            let next = links_in.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok());
            let id = key as u32;
            if self.links.get(&id).copied() != next {
                match next {
                    Some(v) => {
                        self.links.insert(id, v);
                    }
                    None => {
                        self.links.remove(&id);
                    }
                }
                changed = true;
            }
        }
        changed
    }

    fn read_summary(&self, input: &In<'_>, slot: u32) -> RawSummary {
        let [cc, core, sc, s_core, strongest] = self.summary_cols;
        RawSummary {
            covered_controlled: input.number(cc, slot),
            covered_core: input.number(core, slot),
            strength_controlled: input.number(sc, slot),
            strength_core: input.number(s_core, slot),
            strongest: input.number(strongest, slot),
        }
    }

    fn update_networks(&mut self, input: &In<'_>) -> bool {
        let next_kind = if input.complete() {
            ReadKind::Complete
        } else {
            let why = input.refusal();
            if input.in_part() {
                ReadKind::Truncated(why.to_string())
            } else {
                ReadKind::Missing(why.to_string())
            }
        };
        if matches!(next_kind, ReadKind::Missing(_)) {
            let changed = self.read_kind != next_kind || !self.networks.is_empty();
            self.networks.clear();
            self.read_kind = next_kind;
            return changed;
        }
        let kind_changed = self.read_kind != next_kind;
        self.read_kind = next_kind;
        if matches!(self.read_kind, ReadKind::Truncated(_)) || input.whole || input.moved || input.rewitnessed() || kind_changed {
            let mut next = BTreeMap::new();
            for (slot, key) in input.rows() {
                if input.witnessed(slot) {
                    next.insert(((key >> 32) as u32, key as u32), self.read_summary(input, slot));
                }
            }
            let changed = kind_changed || self.networks != next;
            self.networks = next;
            return changed;
        }
        let mut changed = false;
        for &(_, key) in input.deleted() {
            changed |= self.networks.remove(&((key >> 32) as u32, key as u32)).is_some();
        }
        for (slot, key) in input.touched() {
            let pair = ((key >> 32) as u32, key as u32);
            let next = self.read_summary(input, slot);
            if self.networks.get(&pair).copied() != Some(next) {
                self.networks.insert(pair, next);
                changed = true;
            }
        }
        changed
    }

    fn rebuild(&mut self, holding: &Holding) {
        let absent = match &self.read_kind {
            ReadKind::Complete => Cell::Value(Value::NotApplicable(reason(NO_NETWORK))),
            ReadKind::Truncated(why) => Cell::Value(Value::NotRecorded(reason(why))),
            ReadKind::Missing(why) => Cell::Value(Value::NotRecorded(reason(why))),
        };

        let mut kept: BTreeSet<u64> = BTreeSet::new();
        for slot in holding.slots() {
            let id = owner_key(slot);
            self.shown.set(
                id,
                RowKey::new(slot.to_string()),
                vec![count(Some(i64::from(slot)), None, None), Cell::Empty, absent.clone(), absent.clone(), absent.clone(), absent.clone(), absent.clone()],
            );
            kept.insert(id);
        }

        let mut placed: BTreeMap<(u32, u32), RawSummary> = BTreeMap::new();
        let mut unplaced = 0u32;
        for (&(owner_raw, target_raw), &raw) in &self.networks {
            let (Some(from), Some(to)) = (self.resolve(holding, owner_raw), self.resolve(holding, target_raw)) else {
                unplaced = unplaced.saturating_add(1);
                continue;
            };
            if from == to {
                continue;
            }
            placed.insert((from, to), raw);
        }

        for ((from, to), raw) in placed {
            let id = pair_key(from, to);
            let cells = vec![
                count(Some(i64::from(from)), None, None),
                count(Some(i64::from(to)), None, None),
                non_negative_count(raw.covered_controlled),
                non_negative_count(raw.covered_core),
                mean_strength(raw.strength_controlled, raw.covered_controlled),
                mean_strength(raw.strength_core, raw.covered_core),
                non_negative_percent(raw.strongest),
            ];
            self.shown.set(id, RowKey::new(format!("{from}>{to}")), cells);
            kept.insert(id);
        }

        for old in self.keys.difference(&kept) {
            self.shown.remove(*old);
        }
        self.keys = kept;
        self.shown.populate(Population { refused: (unplaced > 0).then(|| reason(UNPLACED_WHY)), unplaced, breakdown: None });
    }
}

impl Fold for CoverageFold {
    fn hour(&mut self, at: &Hour<'_>) {
        let holding = at.holders().holding();
        let links_in = at.input(2);
        let summaries = at.input(3);

        let mut changed = holding.version() != self.seen_holding;
        self.seen_holding = holding.version();
        changed |= self.update_links(&links_in);
        changed |= self.update_networks(&summaries);

        if let Some(why) = holding.refused() {
            self.refuse(why.to_owned());
            return;
        }
        if let ReadKind::Missing(_) = &self.read_kind {
            self.refuse("Intel networks are not known at this hour".to_owned());
            return;
        }
        if self.refused.is_some() {
            self.shown.refuse(None);
            self.refused = None;
            changed = true;
        }
        if changed {
            self.rebuild(holding);
        }
    }

    fn gap(&mut self, why: &str) {
        self.links.clear();
        self.links_complete = false;
        self.networks.clear();
        self.read_kind = ReadKind::Missing(String::new());
        self.keys.clear();
        self.seen_holding = u64::MAX;
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = Some(why.to_owned());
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
