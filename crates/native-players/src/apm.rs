use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::commands::{Commands, CountryHour, CountryKey, Counts};
use dataset::handover;
use dataset::rows::{Population, reason};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Dataset, Descriptor, Facts, Fold, Hour, Instance, Seed, Shape, Shown, State, Stored};
use game_model::apm::{MINUTES_OVERFLOW, Minutes};
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Format, Value};

pub const NOT_RECORDED: &str = "Player orders were not recorded in this campaign.";
pub const ABSENT: &str = "No player of this country was observed in this hour.";
pub const GAP: &str = "Part of this period was not recorded; its orders and minutes are both left out.";
pub const HOUR_UNKNOWN: &str = "Player orders or unpaused time were not fully recorded for this hour; the rate is unknown.";
pub const HOUR_NO_TIME: &str = "No unpaused time was observed in this hour.";
pub const HOUR_UNCLEAR: &str = "It is unclear whether some orders in this hour count toward eAPM; the rate is unknown.";
pub const RATE_UNKNOWN: &str = "Player orders or unpaused time were not fully recorded for this period; the rate is unknown.";
pub const NO_TIME: &str = "No unpaused time was observed in this period.";
pub const RATE_UNCLEAR: &str = "It is unclear whether some orders count toward eAPM; the rate is unknown.";
pub const ORDERS_UNKNOWN: &str = "Player orders were not recorded for this period.";
pub const PAUSED_UNKNOWN: &str = "Paused player orders were not recorded for this period.";
pub const PLAYED_UNKNOWN: &str = "Unpaused play time was not recorded for this period.";
pub const BELOW: &str = "The rate is above zero but below the smallest step this figure keeps.";
const RATE_OVERFLOW: &str = "The exact rate exceeds the supported range.";

pub const RATE_DECIMALS: u8 = 6;
pub const SECONDS_DECIMALS: u8 = 6;
pub const SERIES_DECIMALS: u8 = 3;

pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "Empty in the stored table; the view names the row through world.countries at the hour").label("Country");
pub const PAINT: ColumnSpec = ColumnSpec::new("paint", CellKind::Paint, "Empty in the stored table; the view paints the row through world.countries at the hour");
pub const ART: ColumnSpec = ColumnSpec::new("art", CellKind::Art, "Empty in the stored table; the view flags the row through world.countries at the hour");
pub const EAPM: ColumnSpec = ColumnSpec::new("eapm", CellKind::Value, "Player orders since the stretch's first hour per unpaused real minute since that hour, cut (never rounded) to millionths").label("eAPM").unit("Actions Per Minute").decimals(RATE_DECIMALS);
pub const ORDERS: ColumnSpec = ColumnSpec::new("orders", CellKind::Value, "Player-issued gameplay orders given during unpaused play since the stretch's first hour").label("Actions").unit("Orders");
pub const PAUSED: ColumnSpec = ColumnSpec::new("paused", CellKind::Value, "Player-issued gameplay orders given while paused since the stretch's first hour").label("Paused Actions").unit("Orders");
pub const PLAYED: ColumnSpec = ColumnSpec::new("played", CellKind::Value, "Unpaused real time the country's players were present since the stretch's first hour, co-op players counted once, cut to millionths of a second").label("Played").unit("Seconds").decimals(SECONDS_DECIMALS);
pub const SLOT: ColumnSpec = ColumnSpec::new(views::series::SLOT, CellKind::Value, "The country's holder slot in world.countries, as a whole-number cell").label("Slot");

pub static APM: Descriptor = Descriptor {
    name: "players.apm",
    version: 1,
    title: "eAPM by country",
    shape: Shape::Table,
    key: "The country's holder slot (#slot, named by the view through world.countries); one row per country a player was observed playing with measured time since the stretch's first hour, holding running totals since that hour; the series is keyed by the same slot and holds each hour's own eAPM, cut to thousandths",
    columns: &[NAME, PAINT, ART, EAPM, ORDERS, PAUSED, PLAYED, SLOT],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "Withheld (and the series dark) when commands were not recorded or the command index is unreadable; a series hour no capture observed is dark; eAPM and actions are not recorded when any order since the stretch's first hour is unresolved or unclassified, or orders or unpaused time were not fully recorded, or the capture's clock jumped while the country was being measured; paused actions are not recorded when the pause state of any hour is unknown; eAPM with no unpaused time is not applicable; a period with unobserved hours keeps its totals as partial, never zero; countries the recording cannot place on a slot are counted as unplaced, never dropped",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &APM,
    inputs: &[],
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: true,
    open,
};

fn open(_: &Instance, facts: &Facts) -> Box<dyn Fold> {
    Box::new(ApmFold::new(Arc::clone(&facts.commands)))
}

fn columns() -> Vec<Column> {
    vec![
        Column::new(NAME.key, NAME.label),
        Column::new(PAINT.key, PAINT.label),
        Column::new(ART.key, ART.label),
        Column::new(EAPM.key, EAPM.label).format(Format::Decimal1),
        Column::new(ORDERS.key, ORDERS.label).format(Format::Integer),
        Column::new(PAUSED.key, PAUSED.label).format(Format::Integer),
        Column::new(PLAYED.key, PLAYED.label).format(Format::ClockSeconds),
        Column::new(SLOT.key, SLOT.label).format(Format::Integer),
    ]
}

fn minutes_of(entry: &CountryHour<'_>, minutes: &mut Minutes) -> Result<bool, &'static str> {
    let mut complete = true;
    for ticks in &entry.unpaused {
        complete &= ticks.complete;
        minutes.add_ticks(ticks.ticks, ticks.frequency)?;
    }
    Ok(complete)
}

fn hourly(entry: &CountryHour<'_>) -> Reading {
    let missing = |why: &str| Reading::Missing(Arc::from(why));
    let mut minutes = Minutes::default();
    let complete = match minutes_of(entry, &mut minutes) {
        Ok(complete) => complete && !entry.counts_incomplete && !entry.unpaused.is_empty(),
        Err(why) => return missing(why),
    };
    if !complete {
        return missing(HOUR_UNKNOWN);
    }
    if !minutes.is_positive() {
        return missing(HOUR_NO_TIME);
    }
    if entry.counts.unresolved > 0 || entry.counts.unclassified > 0 {
        return missing(HOUR_UNCLEAR);
    }
    match minutes.rate_units(entry.counts.orders, SERIES_DECIMALS).map(i64::try_from) {
        Some(Ok(0)) if entry.counts.orders > 0 => missing(BELOW),
        Some(Ok(units)) => Reading::Value(units),
        _ => missing(RATE_OVERFLOW),
    }
}

#[derive(Default)]
struct Total {
    counts: Counts,
    minutes: Minutes,
    measured: bool,
    incomplete: bool,
    paused_incomplete: bool,
    overflow: Option<&'static str>,
    breaks: Option<u32>,
}

impl Total {
    fn absorb(&mut self, entry: &CountryHour<'_>, breaks: u32) {
        self.counts.add(entry.counts);
        self.incomplete |= entry.counts_incomplete;
        self.paused_incomplete |= entry.pause_unknown;
        if !entry.unpaused.is_empty() {
            self.measured = true;
            self.incomplete |= self.breaks.is_some_and(|seen| seen < breaks);
            self.breaks = Some(breaks);
        }
        match minutes_of(entry, &mut self.minutes) {
            Ok(complete) => self.incomplete |= !complete,
            Err(why) => self.overflow = Some(why),
        }
    }

    fn cells(&self, slot: u32, gaps: bool) -> Vec<Cell> {
        let shown = |value: Fixed| {
            if gaps { Value::partial(value, reason(GAP), Bound::Partial) } else { Value::known(value) }
        };
        let whole = |count: u64| shown(Fixed::integer(i128::from(count)));
        let not_recorded = |why: &str| Value::NotRecorded(reason(why));
        let (eapm, orders, paused, played) = if let Some(why) = self.overflow {
            (not_recorded(why), not_recorded(why), not_recorded(why), not_recorded(why))
        } else {
            let complete = self.measured && !self.incomplete;
            let known = complete && self.counts.unresolved == 0 && self.counts.unclassified == 0;
            let eapm = if known && self.minutes.is_positive() {
                match self.minutes.rate_units(self.counts.orders, RATE_DECIMALS).map(i128::try_from) {
                    Some(Ok(0)) if self.counts.orders > 0 => Value::partial(Fixed::ZERO, reason(BELOW), Bound::AtLeast),
                    Some(Ok(units)) => Fixed::new(units, RATE_DECIMALS).map_or_else(|_| not_recorded(RATE_OVERFLOW), shown),
                    _ => not_recorded(RATE_OVERFLOW),
                }
            } else if !complete {
                not_recorded(RATE_UNKNOWN)
            } else if !self.minutes.is_positive() {
                Value::NotApplicable(reason(NO_TIME))
            } else {
                not_recorded(RATE_UNCLEAR)
            };
            let orders = if known { whole(self.counts.orders) } else { not_recorded(ORDERS_UNKNOWN) };
            let paused = if complete && !self.paused_incomplete && self.counts.paused_unresolved == 0 {
                whole(self.counts.paused_orders)
            } else {
                not_recorded(PAUSED_UNKNOWN)
            };
            let played = if complete {
                match self.minutes.seconds_units(SECONDS_DECIMALS).map(i128::try_from) {
                    Some(Ok(units)) => Fixed::new(units, SECONDS_DECIMALS).map_or_else(|_| not_recorded(MINUTES_OVERFLOW), shown),
                    _ => not_recorded(MINUTES_OVERFLOW),
                }
            } else {
                not_recorded(PLAYED_UNKNOWN)
            };
            (eapm, orders, paused, played)
        };
        vec![
            Cell::Empty,
            Cell::Empty,
            Cell::Empty,
            Cell::Value(eapm),
            Cell::Value(orders),
            Cell::Value(paused),
            Cell::Value(played),
            Cell::Int(i64::from(slot)),
        ]
    }
}

fn put_counts(w: &mut Writer, counts: &Counts) {
    for value in [counts.orders, counts.paused_orders, counts.unresolved, counts.unclassified, counts.paused_unresolved] {
        w.u64(value);
    }
}

fn take_counts(r: &mut Reader<'_>) -> Result<Counts, CodecError> {
    Ok(Counts { orders: r.u64()?, paused_orders: r.u64()?, unresolved: r.u64()?, unclassified: r.u64()?, paused_unresolved: r.u64()? })
}

fn put_total(w: &mut Writer, total: &Total) {
    put_counts(w, &total.counts);
    w.uv(total.minutes.num);
    w.uv(total.minutes.den);
    w.bool(total.measured);
    w.bool(total.incomplete);
    w.bool(total.paused_incomplete);
    w.bool(total.overflow.is_some());
    w.opt(&total.breaks, |w, breaks| w.u64(u64::from(*breaks)));
}

fn take_total(r: &mut Reader<'_>) -> Result<Total, CodecError> {
    let counts = take_counts(r)?;
    let minutes = Minutes { num: r.uv()?, den: r.uv()? };
    let (measured, incomplete, paused_incomplete) = (r.bool()?, r.bool()?, r.bool()?);
    let overflow = r.bool()?.then_some(MINUTES_OVERFLOW);
    let breaks = r.opt(|r| u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber))?;
    Ok(Total { counts, minutes, measured, incomplete, paused_incomplete, overflow, breaks })
}

struct ApmFold {
    commands: Arc<Commands>,
    shown: Shown<u32>,
    series: SeriesOut,
    totals: BTreeMap<u32, Total>,
    unplaced: BTreeMap<u32, String>,
    ends: BTreeMap<u32, u64>,
    breaks: u32,
    gaps: bool,
    started: bool,
    withheld: bool,
}

impl ApmFold {
    fn new(commands: Arc<Commands>) -> Self {
        Self {
            commands,
            shown: Shown::new(columns()),
            series: SeriesOut::new(ABSENT),
            totals: BTreeMap::new(),
            unplaced: BTreeMap::new(),
            ends: BTreeMap::new(),
            breaks: 0,
            gaps: false,
            started: false,
            withheld: false,
        }
    }

    fn restart(&mut self) {
        self.totals.clear();
        self.unplaced.clear();
        self.ends.clear();
        self.breaks = 0;
        self.gaps = false;
        self.shown.clear();
        self.shown.populate(Population::default());
    }

    fn withhold(&mut self, why: &str, dark: Dark) {
        self.started = false;
        self.restart();
        self.shown.refuse(Some(Arc::from(why)));
        self.withheld = true;
        self.series.dark(dark);
    }

    fn population(&self) -> Population {
        let refused = self.unplaced.values().next().map(|why| reason(why));
        Population { refused, unplaced: u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX), breakdown: None }
    }
}

impl Fold for ApmFold {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        let commands = Arc::clone(&self.commands);
        if let Some(why) = commands.unavailable_reason() {
            self.withhold(why, Dark::Blind(Arc::from(why)));
            return;
        }
        if !commands.recorded() {
            self.withhold(NOT_RECORDED, Dark::Blind(Arc::from(NOT_RECORDED)));
            return;
        }
        let mut all = false;
        if at.fresh || !self.started {
            self.restart();
            self.started = true;
            all = true;
        }
        if self.withheld {
            self.shown.refuse(None);
            self.withheld = false;
            all = true;
        }
        let observed = commands.observed(at.hour);
        if !observed && !self.gaps {
            self.gaps = true;
            all = true;
        }
        if observed {
            self.series.lit();
        } else {
            self.series.dark(Dark::Blind(Arc::from(GAP)));
        }
        for reading in commands.clock(at.hour) {
            if self.ends.insert(reading.timeline, reading.to_qpc).is_some_and(|end| end != reading.from_qpc) {
                self.breaks += 1;
            }
        }
        let mut touched = BTreeSet::new();
        let mut placed_now = BTreeSet::new();
        let unplaced_before = self.unplaced.len();
        for entry in commands.countries(at.hour) {
            match entry.country {
                CountryKey::Placed { slot, .. } => {
                    self.totals.entry(slot).or_default().absorb(&entry, self.breaks);
                    touched.insert(slot);
                    if observed {
                        placed_now.insert(slot);
                        self.series.set(u64::from(slot), hourly(&entry));
                    }
                }
                CountryKey::Unplaced { raw, reason, .. } => {
                    self.unplaced.entry(raw).or_insert_with(|| reason.to_owned());
                }
            }
        }
        if observed {
            let gone: Vec<u64> = self.series.keys().filter(|key| u32::try_from(*key).is_ok_and(|slot| !placed_now.contains(&slot))).collect();
            for key in gone {
                self.series.gone(key);
            }
        }
        if all || self.unplaced.len() != unplaced_before {
            self.shown.populate(self.population());
        }
        let rows: Vec<u32> = if all { self.totals.keys().copied().collect() } else { touched.into_iter().collect() };
        for slot in rows {
            let total = &self.totals[&slot];
            if total.measured {
                self.shown.set(slot, RowKey::new(format!("#{slot}")), total.cells(slot, self.gaps));
            }
        }
    }

    fn gap(&mut self, why: &str) {
        self.withhold(why, Dark::Gap(Arc::from(why)));
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        self.series.begin(hour);
        self.gap(why);
    }

    fn series(&mut self) -> Option<&mut SeriesOut> {
        Some(&mut self.series)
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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        if !self.shown.export(handover::SHOWN, out) || !self.series.export(handover::SERIES, out) {
            return false;
        }
        let own = handover::bytes(|w| {
            w.list(&self.totals.iter().collect::<Vec<_>>(), |w, (slot, total)| {
                w.u64(u64::from(**slot));
                put_total(w, total);
            });
            w.list(&self.unplaced.iter().collect::<Vec<_>>(), |w, (raw, why)| {
                w.u64(u64::from(**raw));
                w.str(why);
            });
            w.list(&self.ends.iter().collect::<Vec<_>>(), |w, (timeline, end)| {
                w.u64(u64::from(**timeline));
                w.u64(**end);
            });
            w.u64(u64::from(self.breaks));
            w.bool(self.gaps);
            w.bool(self.started);
            w.bool(self.withheld);
        });
        out(handover::key(handover::OWN, 0), &own);
        true
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, handover::SERIES, handover::OWN])?;
        self.shown.import(handover::SHOWN, records)?;
        self.series.import(handover::SERIES, records)?;
        let (_, own) = handover::of(records, handover::OWN).next().ok_or_else(|| "the handed-over player actions hold no totals".to_owned())?;
        let narrow = |value: u64| u32::try_from(value).map_err(|_| CodecError::BadNumber);
        handover::read("player actions", own, |r| {
            self.totals = r.list(|r| Ok((narrow(r.u64()?)?, take_total(r)?)))?.into_iter().collect();
            self.unplaced = r.list(|r| Ok((narrow(r.u64()?)?, r.str()?.to_string())))?.into_iter().collect();
            self.ends = r.list(|r| Ok((narrow(r.u64()?)?, r.u64()?)))?.into_iter().collect();
            self.breaks = narrow(r.u64()?)?;
            self.gaps = r.bool()?;
            self.started = r.bool()?;
            self.withheld = r.bool()?;
            Ok(())
        })
    }
}
