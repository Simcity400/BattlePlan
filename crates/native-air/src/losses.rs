use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::banked::Banked;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::rows::{Population, reason};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::uncounted::Uncounted;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, Instance, NAME, PAINT, ParamSpec, Shape, Shown, State, TAG};
use game_model::air_losses::cause_name;
use replay_data::rows::{AirLossTotalRow, TableId};
use views::series::part_key;

use crate::choices::cause_label;
use widget_data::model::{Cell, CodecError, Column, Paint, Reader, Writer};
use widget_data::{Bound, Fixed, Format, NumberFormat, Value};

pub const TAKEN_PART: u32 = 0;
pub const DEALT_PART: u32 = 1;
pub const CAUSE_PREFIX: &str = "cause:";

pub const TAKEN_COL: ColumnSpec = ColumnSpec::new(
    "taken",
    CellKind::Value,
    "Own aircraft lost across all regions and causes since the branch began, across loads, in hundred-thousandths of an aircraft",
)
.label("Losses")
.unit("Aircraft")
.decimals(5);

pub const DEALT_COL: ColumnSpec = ColumnSpec::new(
    "dealt",
    CellKind::Value,
    "Enemy aircraft destroyed across all regions and causes since the branch began, across loads, in hundred-thousandths of an aircraft",
)
.label("Kills")
.unit("Aircraft")
.decimals(5);

pub const CAUSE_COL: ColumnSpec = ColumnSpec::new(
    CAUSE_PREFIX,
    CellKind::Value,
    "Own aircraft lost to one recorded cause, labelled with its proved name or unproved cause id, in hundred-thousandths of an aircraft",
)
.unit("Aircraft")
.decimals(5)
.family()
.words(cause_words);

fn cause_words(key: &str) -> Option<String> {
    key.strip_prefix(CAUSE_PREFIX)?.parse().ok().map(crate::choices::cause_label)
}

pub const REGIONS_PARAM: ParamSpec = ParamSpec {
    name: "regions",
    choices: &[],
    default: "",
    meaning: "The strategic region ids, joined by commas, whose losses are counted; empty counts every region",
};
pub const CAUSES_PARAM: ParamSpec = ParamSpec { name: "causes", choices: &[], default: "", meaning: "The cause ids, joined by commas, whose losses are counted; empty counts every cause" };

pub static LOSSES: Descriptor = Descriptor {
    name: "air.losses",
    version: 8,
    title: "Air kills & losses by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row per country held at the hour, or with recorded air losses; the series is keyed by (slot << 32) | part (0 own losses, 1 enemy losses)",
    columns: &[NAME, PAINT, ART, TAG, TAKEN_COL, DEALT_COL, CAUSE_COL],
    cadence: Cadence::Hourly,
    content: false,
    params: &[REGIONS_PARAM, CAUSES_PARAM],
    missing: "The hour is refused (and the series dark) while TagHolders or AirLossTotals is not complete, or while a region or cause filter is not a list of ids; unattributed losses (slot = u32::MAX) that name a country count for the slot that country holds at the hour, and those that name none mark every country's affected totals as at-least lower bounds in the table (with Population.refused) and as at-least lower bounds with the same reason in the series; an overflowed or unrecorded total cell is not recorded; a held country with no air loss rows lost and shot down nothing the recorder counted, so its totals are zero. The recorder counts AirLossTotals from zero at each run; a carried join hands this fold the branch's totals so far and they are added to the new run's. Once AirLossEvents has been complete in the branch, a gap, a missed hour at a load, an incomplete read, or a matching air loss without complete country links makes all subsequent totals lower bounds. The reason names what it may miss and when: a load whose run starts at an hour its parent read and was not handed the parent's reading of it (a run handed it misses nothing, as the game runs no hour while paused, ADR 0904), hours not recorded, or hours read only in part",
};

const FIELDS: [&str; 4] = ["dealt_known", "dealt_unknown", "taken_known", "taken_unknown"];

pub static DATASET: Dataset = Dataset {
    descriptor: &LOSSES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::AirLossTotals, columns: &FIELDS, keyed: false },
        Input { table: TableId::AirLossEvents, columns: &["region", "native_cause"], keyed: false },
        fold::LINKS,
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: true,
    open: |instance, facts| fold::lent(AirLosses::filtered(Filter::of(instance)), facts, DATASET.inputs),
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    regions: Option<BTreeSet<u32>>,
    causes: Option<BTreeSet<u32>>,
    refused: Option<String>,
}

fn ids(given: &str, what: &str) -> Result<Option<BTreeSet<u32>>, String> {
    if given.is_empty() {
        return Ok(None);
    }
    given.split(',').map(|id| id.parse::<u32>().map_err(|_| format!("The {what} filter {given:?} is not a list of {what} ids"))).collect::<Result<BTreeSet<u32>, String>>().map(Some)
}

impl Filter {
    pub fn of(instance: &Instance) -> Filter {
        let regions = ids(instance.params.get(REGIONS_PARAM.name).unwrap_or(""), "region");
        let causes = ids(instance.params.get(CAUSES_PARAM.name).unwrap_or(""), "cause");
        match (regions, causes) {
            (Ok(regions), Ok(causes)) => Filter { regions, causes, refused: None },
            (Err(why), _) | (_, Err(why)) => Filter { refused: Some(why), ..Filter::default() },
        }
    }

    fn admits(&self, region: u32, cause: u32) -> bool {
        self.regions.as_ref().is_none_or(|regions| regions.contains(&region)) && self.keeps(cause)
    }

    fn has_matching_event(&self, events: &In<'_>) -> bool {
        let region = fold::column(TableId::AirLossEvents, "region");
        let cause = fold::column(TableId::AirLossEvents, "native_cause");
        events.touched().into_iter().any(|(row, _)| {
            events.number(region, row).zip(events.number(cause, row))
                .is_none_or(|(region, cause)| self.admits(region as u32, cause as u32))
        })
    }

    fn keeps(&self, cause: u32) -> bool {
        self.causes.as_ref().is_none_or(|causes| causes.contains(&cause))
    }
}

pub const ABSENT: &str = "Air losses were not recorded for this country at this hour";
pub const MISSED_AT_LOAD: &str = "Air losses in hours not recorded or only partly recorded are not counted";
pub const UNATTRIBUTED: &str = "Some events since the totals' start have no recorded country; this country's share of them is not known";
pub const OVERFLOW_WHY: &str = "This air loss total was not recorded or is too large to show";
const UNPLACED_WHY: &str = "Some air losses could not be placed on a country at this hour";

const PROVED_CAUSES: [u32; 6] = [1, 2, 3, 4, 5, 6];
const LINKS: usize = 4;

fn format_aircraft() -> Format {
    Format::Number(NumberFormat::new(0))
}

fn cause_column(cause: u32, ordinal: u8) -> Column {
    Column::new(format!("{CAUSE_PREFIX}{cause}"), cause_label(cause)).format(format_aircraft()).paint(Paint::Series(ordinal % 10))
}

fn proved(filter: &Filter) -> Vec<u32> {
    PROVED_CAUSES.into_iter().filter(|&cause| filter.keeps(cause)).collect()
}

fn build_columns(causes: &[u32]) -> Vec<Column> {
    let mut cols = Vec::with_capacity(6 + causes.len());
    cols.push(Column::new(NAME.key, NAME.label));
    cols.push(Column::new(PAINT.key, PAINT.label));
    cols.push(Column::new(ART.key, ART.label));
    cols.push(Column::new(TAG.key, TAG.label));
    cols.push(Column::new(TAKEN_COL.key, TAKEN_COL.label).format(format_aircraft()));
    cols.push(Column::new(DEALT_COL.key, DEALT_COL.label).format(format_aircraft()));
    for (index, &cause) in causes.iter().enumerate() {
        cols.push(cause_column(cause, u8::try_from(index).unwrap_or(0)));
    }
    cols
}

fn lower(unattributed: bool, missed: Option<&str>) -> Option<String> {
    match (unattributed, missed) {
        (true, Some(missed)) => Some(format!("{UNATTRIBUTED}; {missed}")),
        (true, None) => Some(UNATTRIBUTED.to_owned()),
        (false, Some(missed)) => Some(missed.to_owned()),
        (false, None) => None,
    }
}

fn fixed5(raw: i128, missing: u32, unattributed: bool, missed: Option<&str>) -> Value {
    if missing > 0 {
        return Value::NotRecorded(reason(OVERFLOW_WHY));
    }
    match (Fixed::new(raw, 5), lower(unattributed, missed)) {
        (Ok(fixed), Some(why)) => Value::partial(fixed, reason(&why), Bound::AtLeast),
        (Ok(fixed), None) => Value::known(fixed),
        (Err(_), _) => Value::NotRecorded(reason(OVERFLOW_WHY)),
    }
}

fn series_reading(raw: i128, missing: u32, unattributed: bool, missed: Option<&str>) -> Reading {
    if missing > 0 {
        return Reading::Missing(Arc::from(OVERFLOW_WHY));
    }
    match (i64::try_from(raw), lower(unattributed, missed)) {
        (Ok(value), Some(why)) => Reading::AtLeast(value, Arc::from(why)),
        (Ok(value), None) => Reading::Value(value),
        (Err(_), _) => Reading::Missing(Arc::from(OVERFLOW_WHY)),
    }
}

const SCALARS: u8 = handover::OWN;
const RAW: u8 = handover::OWN + 1;
const BANK: u8 = handover::OWN + 2;
const UNCOUNTED: u8 = BANK + Banked::<RawKey, 4>::PARTS;

type RawKey = (u32, u32, u32, u32);

fn put_raw(entry: &RawEntry, w: &mut Writer) {
    w.opt(&entry.dealt, |w, v| w.i128(*v));
    w.opt(&entry.taken, |w, v| w.i128(*v));
}

fn raw_of(r: &mut Reader<'_>) -> Result<RawEntry, CodecError> {
    Ok(RawEntry { dealt: r.opt(|r| r.i128())?, taken: r.opt(|r| r.i128())? })
}

fn banked_of(entry: RawEntry) -> [i64; 4] {
    let part = |value: Option<i128>| value.and_then(|v| i64::try_from(v).ok());
    let (dealt, taken) = (part(entry.dealt), part(entry.taken));
    [dealt.unwrap_or(0), taken.unwrap_or(0), i64::from(dealt.is_none()), i64::from(taken.is_none())]
}

fn decode_key(key: u128) -> (u32, u32, u32, u32) {
    ((key >> 96) as u32, (key >> 64) as u32, (key >> 32) as u32, key as u32)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RawEntry {
    dealt: Option<i128>,
    taken: Option<i128>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct HolderTotals {
    dealt_sum: i128,
    dealt_missing: u32,
    taken_sum: i128,
    taken_missing: u32,
    by_cause: BTreeMap<u32, (i128, u32)>,
    row_count: u32,
}

impl HolderTotals {
    fn merged(&self, other: &HolderTotals) -> HolderTotals {
        let mut by_cause = self.by_cause.clone();
        for (&cause, &(sum, missing)) in &other.by_cause {
            let cell = by_cause.entry(cause).or_default();
            cell.0 += sum;
            cell.1 = cell.1.saturating_add(missing);
        }
        HolderTotals {
            dealt_sum: self.dealt_sum + other.dealt_sum,
            dealt_missing: self.dealt_missing.saturating_add(other.dealt_missing),
            taken_sum: self.taken_sum + other.taken_sum,
            taken_missing: self.taken_missing.saturating_add(other.taken_missing),
            by_cause,
            row_count: self.row_count.saturating_add(other.row_count),
        }
    }

    fn apply(&mut self, cause: u32, entry: RawEntry, sign: i128) {
        if sign > 0 {
            self.row_count = self.row_count.saturating_add(1);
        } else {
            self.row_count = self.row_count.saturating_sub(1);
        }
        match entry.dealt {
            Some(v) => self.dealt_sum += sign * v,
            None if sign > 0 => self.dealt_missing = self.dealt_missing.saturating_add(1),
            None => self.dealt_missing = self.dealt_missing.saturating_sub(1),
        }
        match entry.taken {
            Some(v) => {
                self.taken_sum += sign * v;
                let cell = self.by_cause.entry(cause).or_default();
                cell.0 += sign * v;
                if cell.0 == 0 && cell.1 == 0 {
                    self.by_cause.remove(&cause);
                }
            }
            None if sign > 0 => {
                self.taken_missing = self.taken_missing.saturating_add(1);
                let cell = self.by_cause.entry(cause).or_default();
                cell.1 = cell.1.saturating_add(1);
            }
            None => {
                self.taken_missing = self.taken_missing.saturating_sub(1);
                if let Some(cell) = self.by_cause.get_mut(&cause) {
                    cell.1 = cell.1.saturating_sub(1);
                    if cell.0 == 0 && cell.1 == 0 {
                        self.by_cause.remove(&cause);
                    }
                }
            }
        }
    }
}

pub struct AirLosses {
    shown: Shown<u32>,
    causes: Vec<u32>,
    extra_causes: BTreeMap<u32, u32>,
    raw_rows: Kept<RawKey, RawEntry>,
    by_holder: HashMap<(u32, u32), HolderTotals>,
    bank: Banked<RawKey, 4>,
    banked: HashMap<(u32, u32), HolderTotals>,
    uncounted: Uncounted,
    placed: BTreeMap<u32, BTreeSet<(u32, u32)>>,
    told: handover::Scalars,
    fields: [usize; 4],
    seen_holders: u64,
    unattributed_flags: (bool, bool),
    stale: bool,
    refused: bool,
    events_read: bool,
    series: SeriesOut,
    filter: Filter,
}

impl Default for AirLosses {
    fn default() -> Self {
        Self::new()
    }
}

impl AirLosses {
    pub fn new() -> Self {
        Self::filtered(Filter::default())
    }

    pub fn filtered(filter: Filter) -> Self {
        let causes = proved(&filter);
        Self {
            shown: Shown::new(build_columns(&causes)),
            causes,
            extra_causes: BTreeMap::new(),
            raw_rows: Kept::new(),
            by_holder: HashMap::new(),
            bank: Banked::default(),
            banked: HashMap::new(),
            uncounted: Uncounted::new(),
            placed: BTreeMap::new(),
            told: handover::Scalars::default(),
            fields: FIELDS.map(|f| fold::column(TableId::AirLossTotals, f)),
            seen_holders: u64::MAX,
            unattributed_flags: (false, false),
            stale: true,
            refused: false,
            events_read: false,
            series: SeriesOut::new(ABSENT),
            filter,
        }
    }

    fn read_entry(&self, input: &In<'_>, slot: u32) -> RawEntry {
        let dealt = input.number(self.fields[0], slot).zip(input.number(self.fields[1], slot)).map(|(a, b)| i128::from(a) + i128::from(b));
        let taken = input.number(self.fields[2], slot).zip(input.number(self.fields[3], slot)).map(|(a, b)| i128::from(a) + i128::from(b));
        RawEntry { dealt, taken }
    }

    fn bump_extra_cause(&mut self, cause: u32, up: bool) {
        if cause_name(cause).is_some() {
            return;
        }
        if up {
            *self.extra_causes.entry(cause).or_default() += 1;
        } else if let Some(count) = self.extra_causes.get_mut(&cause) {
            *count -= 1;
            if *count == 0 {
                self.extra_causes.remove(&cause);
            }
        }
    }

    fn rebank(&mut self) {
        self.banked.clear();
        let banked: Vec<(RawKey, [i64; 4])> = self.bank.banked_keys().filter_map(|key| self.bank.banked(key).map(|counts| (*key, *counts))).collect();
        for ((slot, id, _, cause), [dealt, taken, dealt_missing, taken_missing]) in banked {
            let entry = RawEntry { dealt: (dealt_missing == 0).then_some(i128::from(dealt)), taken: (taken_missing == 0).then_some(i128::from(taken)) };
            self.banked.entry((slot, id)).or_default().apply(cause, entry, 1);
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.bool(self.stale);
            w.bool(self.refused);
            w.bool(self.unattributed_flags.0);
            w.bool(self.unattributed_flags.1);
            w.bool(self.events_read);
        })
    }

    fn insert_raw(&mut self, key: (u32, u32, u32, u32), entry: RawEntry) -> bool {
        self.bank.hold(key, banked_of(entry));
        let (slot, id, _, cause) = key;
        if let Some(old) = self.raw_rows.insert(key, entry) {
            if old == entry {
                return false;
            }
            if let Some(holder) = self.by_holder.get_mut(&(slot, id)) {
                holder.apply(cause, old, -1);
            }
        } else {
            self.bump_extra_cause(cause, true);
        }
        self.by_holder.entry((slot, id)).or_default().apply(cause, entry, 1);
        true
    }

    fn remove_raw(&mut self, key: (u32, u32, u32, u32)) -> bool {
        self.bank.release(&key);
        let Some(old) = self.raw_rows.remove(&key) else {
            return false;
        };
        let (slot, id, _, cause) = key;
        self.bump_extra_cause(cause, false);
        if let Some(holder) = self.by_holder.get_mut(&(slot, id)) {
            holder.apply(cause, old, -1);
            if holder.row_count == 0 {
                self.by_holder.remove(&(slot, id));
            }
        }
        true
    }

    fn place(&mut self, holders: &Holders, links: &In<'_>) {
        self.placed.clear();
        for &(slot, id) in self.by_holder.keys().chain(self.banked.keys()) {
            let shown = if slot == AirLossTotalRow::NONE {
                (id != AirLossTotalRow::NONE).then(|| holders.country_of(links, id).or_else(|| holders.holding().slots_of_id(id).find(|&held| holders.holding().held(held)))).flatten()
            } else {
                (holders.holding().ids_of_slot(slot).any(|held| held == id) || holders.country_of(links, id) == Some(slot)).then_some(slot)
            };
            if let Some(shown) = shown {
                self.placed.entry(shown).or_default().insert((slot, id));
            }
        }
    }

    fn active_totals(&self, slot: u32) -> Option<HolderTotals> {
        let totals = self.placed.get(&slot)?.iter().filter_map(|key| match (self.by_holder.get(key), self.banked.get(key)) {
            (None, None) => None,
            (Some(now), None) => Some(now.clone()),
            (None, Some(before)) => Some(before.clone()),
            (Some(now), Some(before)) => Some(now.merged(before)),
        });
        totals.reduce(|held, next| held.merged(&next))
    }

    fn unattributed_state(&self) -> (bool, bool) {
        let mut taken = false;
        let mut dealt = false;
        for (&(slot, id), totals) in self.by_holder.iter().chain(&self.banked) {
            if slot == AirLossTotalRow::NONE && id == AirLossTotalRow::NONE {
                taken |= totals.taken_missing > 0 || totals.taken_sum != 0;
                dealt |= totals.dealt_missing > 0 || totals.dealt_sum != 0;
            }
        }
        (taken, dealt)
    }

    fn desired_causes(&self) -> Vec<u32> {
        let mut causes = PROVED_CAUSES.to_vec();
        let banked: BTreeSet<u32> = self.banked.values().flat_map(|totals| totals.by_cause.keys().copied()).filter(|&cause| cause_name(cause).is_none()).collect();
        for cause in self.extra_causes.keys().copied().chain(banked) {
            if !causes.contains(&cause) {
                causes.push(cause);
            }
        }
        causes.retain(|&cause| self.filter.keeps(cause));
        causes
    }

    fn missed(&self) -> Option<String> {
        self.bank.missed().then(|| self.uncounted.reason().unwrap_or_else(|| MISSED_AT_LOAD.to_owned()))
    }

    fn emit_row(&mut self, slot: u32, holders: &Holders, unattributed: (bool, bool), missed: Option<&str>) {
        let held = holders.holding().held(slot).then(HolderTotals::default);
        let (Some(totals), Some(country)) = (self.active_totals(slot).or(held), holders.country(slot)) else {
            self.shown.remove(slot);
            return;
        };
        let mut cells = Vec::with_capacity(6 + self.causes.len());
        cells.extend(country.cells.iter().cloned());
        cells.push(Cell::Value(fixed5(totals.taken_sum, totals.taken_missing, unattributed.0, missed)));
        cells.push(Cell::Value(fixed5(totals.dealt_sum, totals.dealt_missing, unattributed.1, missed)));
        for &cause in &self.causes {
            let (sum, missing) = totals.by_cause.get(&cause).copied().unwrap_or((0, 0));
            cells.push(Cell::Value(fixed5(sum, missing, unattributed.0, missed)));
        }
        self.shown.set(slot, country.key.clone(), cells);
    }

    fn emit_series_slot(&mut self, slot: u32, unattributed: (bool, bool), missed: Option<&str>) {
        let taken_key = part_key(u64::from(slot), TAKEN_PART);
        let dealt_key = part_key(u64::from(slot), DEALT_PART);
        let readings = self.shown.has(slot).then(|| self.active_totals(slot).unwrap_or_default()).map(|totals| {
            (
                series_reading(totals.taken_sum, totals.taken_missing, unattributed.0, missed),
                series_reading(totals.dealt_sum, totals.dealt_missing, unattributed.1, missed),
            )
        });
        match readings {
            Some((taken, dealt)) => {
                self.series.set(taken_key, taken);
                self.series.set(dealt_key, dealt);
            }
            None => {
                self.series.gone(taken_key);
                self.series.gone(dealt_key);
            }
        }
    }

    fn emit_series(&mut self, all: bool, touched: &[u32], unattributed: (bool, bool), missed: Option<&str>) {
        if self.series.lit() || all {
            let shown: BTreeSet<u32> = self.shown.ids().chain(touched.iter().copied()).filter(|&slot| self.shown.has(slot)).collect();
            let live: BTreeSet<u64> = shown
                .iter()
                .flat_map(|&slot| [part_key(u64::from(slot), TAKEN_PART), part_key(u64::from(slot), DEALT_PART)])
                .collect();
            let gone: Vec<u64> = self.series.keys().filter(|key| !live.contains(key)).collect();
            for key in gone {
                self.series.gone(key);
            }
            for slot in shown {
                self.emit_series_slot(slot, unattributed, missed);
            }
            return;
        }
        for &slot in touched {
            self.emit_series_slot(slot, unattributed, missed);
        }
    }

    fn unplaced(&self, holders: &Holders, unattributed: (bool, bool)) -> Population {
        let holding = holders.holding();
        let mut count = 0_u32;
        let pairs: BTreeSet<(u32, u32)> = self.by_holder.keys().chain(self.banked.keys()).copied().collect();
        for (slot, id) in pairs {
            if id == AirLossTotalRow::NONE || holders.placeholder(id) {
                continue;
            }
            let matched = if slot == AirLossTotalRow::NONE { self.placed.values().any(|keys| keys.contains(&(slot, id))) } else { holding.held(slot) && self.placed.get(&slot).is_some_and(|keys| keys.contains(&(slot, id))) };
            if !matched {
                count = count.saturating_add(1);
            }
        }
        let refused = if unattributed.0 || unattributed.1 {
            Some(reason(UNATTRIBUTED))
        } else if count > 0 {
            Some(reason(UNPLACED_WHY))
        } else {
            holding.unresolved().map(|why| reason(&why))
        };
        Population { refused, unplaced: count, breakdown: None }
    }
}

impl Fold for AirLosses {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        if let Some(why) = self.filter.refused.clone() {
            self.series.dark(Dark::Blind(Arc::from(why.as_str())));
            if !self.refused {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
                self.refused = true;
            }
            return;
        }
        let held = at.holders();
        let holding = held.holding();
        let holders_in = at.input(0);
        let table = at.input(2);
        let events = at.input(3);
        let links = at.input(LINKS);

        let rekeyed = held.changed();
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        let holders_moved = holding.version() != self.seen_holders;
        self.seen_holders = holding.version();

        let mut all = table.whole || table.moved || held.renamed() || held.whole();
        self.events_read |= events.complete();
        let uncredited = !links.complete() && self.filter.has_matching_event(&events);
        if (uncredited || (self.events_read && !events.complete())) && !self.uncounted.paused_at_a_taken_up_load(at.hour) {
            all |= self.bank.miss();
            all |= self.uncounted.missed(at.hour);
        }
        if !table.complete() {
            self.raw_rows.clear();
            self.by_holder.clear();
            self.extra_causes.clear();
            self.stale = true;
            self.bank.stale();
        } else if table.whole || self.stale {
            let mut next: BTreeMap<RawKey, RawEntry> = BTreeMap::new();
            for (row_slot, raw_key) in table.rows() {
                let key = decode_key(raw_key);
                if self.filter.admits(key.2, key.3) {
                    next.insert(key, self.read_entry(&table, row_slot));
                }
            }
            let gone: Vec<RawKey> = self.raw_rows.keys().filter(|key| !next.contains_key(key)).copied().collect();
            for key in gone {
                self.remove_raw(key);
            }
            self.bank.fresh();
            self.bank.hold_all(next.iter().map(|(&key, &entry)| (key, banked_of(entry))));
            for (key, entry) in next {
                self.insert_raw(key, entry);
            }
            self.stale = false;
            all = true;
        } else {
            for &(_, raw_key) in table.deleted() {
                let key = decode_key(raw_key);
                if !self.filter.admits(key.2, key.3) {
                    continue;
                }
                if self.remove_raw(key) {
                    if key.0 != AirLossTotalRow::NONE {
                        touched.insert(key.0);
                    } else if key.1 != AirLossTotalRow::NONE {
                        all = true;
                    }
                }
            }
            for (row_slot, raw_key) in table.touched() {
                let key = decode_key(raw_key);
                if !self.filter.admits(key.2, key.3) {
                    continue;
                }
                let entry = self.read_entry(&table, row_slot);
                if self.insert_raw(key, entry) {
                    if key.0 != AirLossTotalRow::NONE {
                        touched.insert(key.0);
                    } else if key.1 != AirLossTotalRow::NONE {
                        all = true;
                    }
                }
            }
        }

        let why = holding
            .refused()
            .cloned()
            .or_else(|| (!table.complete()).then(|| table.refused("Air losses are")));
        if let Some(why) = why {
            let dark: Arc<str> = if table.complete() { Arc::from(why.as_str()) } else { Arc::from(table.refusal()) };
            self.series.dark(Dark::Blind(dark));
            if !self.refused || table.moved || holders_in.moved {
                let proved = proved(&self.filter);
                if self.causes != proved {
                    self.causes = proved;
                    self.shown.reset(build_columns(&self.causes));
                }
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
                self.refused = true;
            }
            return;
        }

        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            all = true;
        }

        let next_causes = self.desired_causes();
        if next_causes != self.causes {
            self.causes = next_causes;
            self.shown.reset(build_columns(&self.causes));
            all = true;
        }

        let unattributed = self.unattributed_state();
        if unattributed != self.unattributed_flags {
            self.unattributed_flags = unattributed;
            all = true;
        }

        if all || holders_moved {
            touched.extend(held.slots());
        }
        if all {
            touched.extend(self.shown.ids());
            touched.extend(self.by_holder.keys().chain(self.banked.keys()).filter_map(|&(slot, _)| (slot != AirLossTotalRow::NONE).then_some(slot)));
        }
        touched.extend(rekeyed);
        let touched: Vec<u32> = touched.into_iter().collect();

        if !touched.is_empty() || holders_moved || all || self.series.lit() {
            self.place(held, &links);
            let missed = self.missed();
            for &slot in &touched {
                self.emit_row(slot, held, unattributed, missed.as_deref());
            }
            self.emit_series(all, &touched, unattributed, missed.as_deref());
            let population = self.unplaced(held, unattributed);
            self.shown.populate(population);
        }
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        if self.events_read {
            self.uncounted.gap(hour);
        }
        let mut series = std::mem::replace(&mut self.series, SeriesOut::new(ABSENT));
        self.gap(why);
        series.begin(hour);
        series.dark(Dark::Gap(Arc::from(why)));
        self.series = series;
    }

    fn series(&mut self) -> Option<&mut SeriesOut> {
        Some(&mut self.series)
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        let (mut bank, banked, uncounted, events_read) = (std::mem::take(&mut self.bank), std::mem::take(&mut self.banked), std::mem::take(&mut self.uncounted), self.events_read);
        if events_read {
            bank.miss();
        }
        *self = AirLosses::filtered(self.filter.clone());
        (self.bank, self.banked, self.uncounted, self.events_read) = (bank, banked, uncounted, events_read);
        shown.clear();
        shown.reset(build_columns(&self.causes));
        shown.populate(Population::default());
        shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.shown = shown;
        self.refused = true;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.raw_rows.settle();
        self.bank.settle();
        self.uncounted.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.raw_rows.settle();
        self.bank.settle();
        self.uncounted.settle();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.raw_rows.settle();
        self.bank.settle();
        self.uncounted.settle();
        self.shown.settle()
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.uncounted.joined(seam);
        if self.bank.is_stale() {
            self.uncounted.read_in_part(seam.last);
        }
        for hour in seam.last.saturating_add(1)..seam.first {
            self.uncounted.gap(hour);
        }
        self.bank.joined(seam.missed());
        self.rebank();
        self.stale = true;
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.series.export(handover::SERIES, out) && self.raw_rows.export(RAW, out, put_raw) && self.bank.export(BANK, out) && self.uncounted.export(UNCOUNTED, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SHOWN, handover::SERIES, RAW, BANK, BANK + 1, BANK + 2, UNCOUNTED, UNCOUNTED + 1])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the air losses' loose fields are not one record".to_owned());
        };
        (self.stale, self.refused, self.unattributed_flags, self.events_read) =
            handover::read("air losses' fields", bytes, |r| Ok((r.bool()?, r.bool()?, (r.bool()?, r.bool()?), r.bool()?)))?;
        self.seen_holders = u64::MAX;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.series.import(handover::SERIES, records)?;
        self.bank.import(BANK, records)?;
        self.uncounted.import(UNCOUNTED, records)?;
        let mut raw = Kept::new();
        raw.import(RAW, records, raw_of)?;
        self.by_holder.clear();
        self.extra_causes.clear();
        for (&(slot, id, _, cause), &entry) in raw.iter() {
            self.bump_extra_cause(cause, true);
            self.by_holder.entry((slot, id)).or_default().apply(cause, entry, 1);
        }
        self.raw_rows = raw;
        self.rebank();
        self.causes = self.shown.columns().iter().filter_map(|column| column.key.strip_prefix(CAUSE_PREFIX)?.parse().ok()).collect();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let series = self.series.changed(handover::SERIES, out);
        let raw = self.raw_rows.changed(RAW, out, put_raw);
        let bank = self.bank.changed(BANK, out);
        let uncounted = self.uncounted.changed(UNCOUNTED, out);
        scalars && shown && series && raw && bank && uncounted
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
