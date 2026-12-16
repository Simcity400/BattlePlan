use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

use dataset::commands::{ActorCountry, ActorHour, Commands, CountryKey, Counts, PlayerName, Ticks};
use dataset::handover;
use dataset::rows::{Population, reason};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Dataset, Descriptor, Facts, Fold, Hour, Instance, ParamSpec, Seed, Shape, Shown, State, Stored};
use game_model::apm::{MINUTES_OVERFLOW, Minutes};
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Format, TextValue, Value};

pub const NOT_RECORDED: &str = "Player orders were not recorded in this campaign.";
pub const ABSENT: &str = "No player of this country was observed in this hour.";
pub const GAP: &str = "Totals exclude gaps in player order tracking.";
pub const HOUR_UNKNOWN: &str = "Player orders or play time were not fully recorded for this hour; the rate is unknown.";
pub const RATE_UNKNOWN: &str = "Player orders or play time were not fully recorded for this period; the rate is unknown.";
pub const ORDERS_UNKNOWN: &str = "Player orders were not recorded for this period.";
pub const PAUSED_UNKNOWN: &str = "Paused player orders were not recorded for this period.";
pub const BELOW: &str = "The rate is above zero but below the smallest step this figure keeps.";
const RATE_OVERFLOW: &str = "The exact rate exceeds the supported range.";
const NO_NAME: &str = "The game reported no name for this player.";

pub const WINDOW_SECONDS: u128 = 60;

pub const RATE_DECIMALS: u8 = 6;
pub const SECONDS_DECIMALS: u8 = 6;
pub const SERIES_DECIMALS: u8 = 3;

pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "Empty in the stored table; the view names the row through world.countries at the hour").label("Country");
pub const PAINT: ColumnSpec = ColumnSpec::new("paint", CellKind::Paint, "Empty in the stored table; the view paints the row through world.countries at the hour");
pub const ART: ColumnSpec = ColumnSpec::new("art", CellKind::Art, "Empty in the stored table; the view flags the row through world.countries at the hour");
pub const EAPM: ColumnSpec = ColumnSpec::new("eapm", CellKind::Value, "Counted player orders since this history's first hour per counted real minute since that hour (unpaused orders per unpaused minute, labelled eAPM; with paused counted, every order per minute present, labelled APM), cut (never rounded) to millionths; a lower bound when some orders could not be confirmed as player gameplay orders").label("eAPM").unit("Actions Per Minute").decimals(RATE_DECIMALS);
pub const ORDERS: ColumnSpec = ColumnSpec::new("orders", CellKind::Value, "Counted player-issued gameplay orders since this history's first hour: those given while unpaused, or with paused counted every one; a lower bound when some orders could not be confirmed as player gameplay orders").label("Actions").unit("Orders");
pub const PAUSED: ColumnSpec = ColumnSpec::new("paused", CellKind::Value, "Player-issued gameplay orders given while paused since this history's first hour; a lower bound when some paused orders could not be confirmed as player gameplay orders").label("Paused Actions").unit("Orders");
pub const PLAYED: ColumnSpec = ColumnSpec::new("played", CellKind::Value, "Counted real time the country's players were present since this history's first hour (unpaused time, labelled Played; with paused counted, all recorded time, labelled Present), co-op players counted once, cut to millionths of a second").label("Played").unit("Seconds").decimals(SECONDS_DECIMALS);
pub const PLAYER_PLAYED: ColumnSpec = ColumnSpec::new("played", CellKind::Value, "Counted real time the player was present for the country since this history's first hour (unpaused time, labelled Played; with paused counted, all recorded time, labelled Present), cut to millionths of a second").label("Played").unit("Seconds").decimals(SECONDS_DECIMALS);
pub const PLAYER: ColumnSpec = ColumnSpec::new("player", CellKind::Text, "The player's in-game name; a player the game reported no name for is told apart by the game's player key").label("Player");
pub const PART: ColumnSpec = ColumnSpec::new(views::series::PART, CellKind::Value, "The player's number in the stretch, in order of first appearance, keeping the players of one country apart").label("Player Number");
pub const SLOT: ColumnSpec = ColumnSpec::new(views::series::SLOT, CellKind::Value, "The country's holder slot in world.countries, as a whole-number cell").label("Slot");

pub const PAUSED_PARAM: ParamSpec = ParamSpec {
    name: "paused",
    choices: &["left-out", "counted"],
    default: "left-out",
    meaning: "left-out counts only orders given while unpaused over unpaused time (eAPM); counted counts every order, paused or not, over all recorded time a player was present (APM)",
};
pub const AXIS_PARAM: ParamSpec = ParamSpec {
    name: "axis",
    choices: &["real", "game"],
    default: "real",
    meaning: "The series' time: real holds at each hour the rate over the last real minute of counted time; game holds each game hour's own rate",
};

pub static APM: Descriptor = Descriptor {
    name: "players.apm",
    version: 3,
    title: "eAPM by country",
    shape: Shape::Table,
    key: "The country's holder slot (#slot, named by the view through world.countries); one row per country a player was observed playing with measured time since this history's first hour, holding running totals since that hour; the series is keyed by the same slot and holds, at each hour, the rate over the last minute of counted time (the fewest latest whole hours holding at least a minute of it) or, on the game axis, the hour's own rate, cut to thousandths",
    columns: &[NAME, PAINT, ART, EAPM, ORDERS, PAUSED, PLAYED, SLOT],
    cadence: Cadence::Hourly,
    content: false,
    params: &[PAUSED_PARAM, AXIS_PARAM],
    missing: "Withheld (and the series dark) when commands were not recorded or the command index is unreadable; a series hour no capture observed is dark; the rate and actions are lower bounds when any counted order since this history's first hour is unresolved or unclassified, and not recorded when counted orders or time were not fully recorded (with paused counted, also when any paused order could not be attributed to a player or kind) or the capture's clock jumped while the country was being measured; a real-axis point is not recorded until a whole minute of fully recorded counted time lies behind it since this history began, recording was interrupted, the clock jumped or the country's players arrived; a point has no rate in an hour with no counted time; paused actions are not recorded when the pause state of any hour is unknown; a rate with no counted time is not applicable; a period with unobserved hours keeps its totals as partial, never zero; countries the recording cannot place on a slot are counted as unplaced, never dropped",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &APM,
    inputs: &[],
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: true,
    open,
};

pub static PLAYER_APM: Descriptor = Descriptor {
    name: "players.player-apm",
    version: 4,
    title: "eAPM by player",
    shape: Shape::Table,
    key: "The country's holder slot and the player's number (#slot:part, named by the view through world.countries). Each player has a row per country with their running totals since this history began. Players sharing an in-game name are numbered in order of appearance. A player with no name is identified by the game's player key.",
    columns: &[NAME, PAINT, ART, PLAYER, EAPM, ORDERS, PAUSED, PLAYER_PLAYED, SLOT, PART],
    cadence: Cadence::Hourly,
    content: false,
    params: &[PAUSED_PARAM],
    missing: "Withheld when commands were not recorded or the command index is unreadable; the rate and actions are lower bounds when any of the player's counted orders since this history's first hour is unresolved or unclassified, and not recorded when counted orders or time were not fully recorded (with paused counted, also when any paused order could not be attributed to a player or kind) or the capture's clock jumped while the player was being measured; paused actions are not recorded when the pause state of any hour is unknown; a rate with no counted time is not applicable; a period with unobserved hours keeps its totals as partial, never zero; players on countries the recording cannot place on a slot are counted as unplaced, never dropped",
};

pub static PLAYER_DATASET: Dataset = Dataset {
    descriptor: &PLAYER_APM,
    inputs: &[],
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: false,
    open: open_players,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Paused {
    LeftOut,
    Counted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    Real,
    Game,
}

pub struct Wording {
    pub hour_no_time: &'static str,
    pub no_time: &'static str,
    pub time_unknown: &'static str,
    pub window_short: &'static str,
}

pub const UNPAUSED: Wording = Wording {
    hour_no_time: "No unpaused time was observed in this hour.",
    no_time: "No unpaused time was observed in this period.",
    time_unknown: "Unpaused play time was not recorded for this period.",
    window_short: "Each point is the rate over the last minute of unpaused play, and less than a whole minute has been fully recorded since this history began, recording was interrupted or the country's players arrived.",
};

pub const PRESENT: Wording = Wording {
    hour_no_time: "No time with a player present was observed in this hour.",
    no_time: "No time with a player present was observed in this period.",
    time_unknown: "The time players were present was not recorded for this period.",
    window_short: "Each point is the rate over the last minute players were present, paused or not, and less than a whole minute has been fully recorded since this history began, recording was interrupted or the country's players arrived.",
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mode {
    paused: Paused,
    axis: Axis,
}

impl Mode {
    fn of(instance: &Instance) -> Self {
        let paused = if instance.params.get(PAUSED_PARAM.name) == Some("counted") { Paused::Counted } else { Paused::LeftOut };
        let axis = if instance.params.get(AXIS_PARAM.name) == Some("game") { Axis::Game } else { Axis::Real };
        Self { paused, axis }
    }

    fn words(self) -> &'static Wording {
        match self.paused {
            Paused::LeftOut => &UNPAUSED,
            Paused::Counted => &PRESENT,
        }
    }

    fn orders(self, counts: &Counts) -> u64 {
        match self.paused {
            Paused::LeftOut => counts.orders,
            Paused::Counted => counts.orders + counts.paused_orders,
        }
    }

    fn unclear(self, counts: &Counts) -> u64 {
        let paused = match self.paused {
            Paused::LeftOut => 0,
            Paused::Counted => counts.paused_unresolved,
        };
        counts.unresolved + counts.unclassified + paused
    }

    fn minutes(self, ticks: &[Ticks], minutes: &mut Minutes) -> Result<bool, &'static str> {
        let mut complete = true;
        for ticks in ticks {
            complete &= ticks.complete;
            let counted = match self.paused {
                Paused::LeftOut => ticks.ticks,
                Paused::Counted => ticks.present,
            };
            minutes.add_ticks(counted, ticks.frequency)?;
        }
        Ok(complete)
    }
}

fn open(instance: &Instance, facts: &Facts) -> Box<dyn Fold> {
    Box::new(ApmFold::new(By::Country, Mode::of(instance), Arc::clone(&facts.commands)))
}

fn open_players(instance: &Instance, facts: &Facts) -> Box<dyn Fold> {
    Box::new(ApmFold::new(By::Player, Mode::of(instance), Arc::clone(&facts.commands)))
}

fn columns(by: By, mode: Mode) -> Vec<Column> {
    let counted = mode.paused == Paused::Counted;
    let named = [Column::new(NAME.key, NAME.label), Column::new(PAINT.key, PAINT.label), Column::new(ART.key, ART.label)];
    let player = (by == By::Player).then(|| Column::new(PLAYER.key, PLAYER.label));
    let figures = [
        Column::new(EAPM.key, if counted { "APM" } else { EAPM.label }).format(Format::Decimal1),
        Column::new(ORDERS.key, ORDERS.label).format(Format::Integer),
        Column::new(PAUSED.key, PAUSED.label).format(Format::Integer),
        Column::new(PLAYED.key, if counted { "Present" } else { PLAYED.label }).format(Format::ClockSeconds),
        Column::new(SLOT.key, SLOT.label).format(Format::Integer),
    ];
    let part = (by == By::Player).then(|| Column::new(PART.key, PART.label).format(Format::Integer));
    named.into_iter().chain(player).chain(figures).chain(part).collect()
}

fn covers(minutes: Minutes) -> bool {
    match (minutes.num.checked_mul(60), minutes.den.checked_mul(WINDOW_SECONDS)) {
        (Some(have), Some(need)) => have >= need,
        (None, _) => true,
        (_, None) => false,
    }
}

pub fn unattributed(count: u64) -> String {
    format!("{count} unconfirmed player {} excluded.", widget_data::format::plural(count, "order", "orders"))
}

fn rate(orders: u64, unclear: u64, minutes: Minutes) -> Reading {
    match minutes.rate_units(orders, SERIES_DECIMALS).map(i64::try_from) {
        Some(Ok(units)) if unclear > 0 => Reading::AtLeast(units, Arc::from(unattributed(unclear))),
        Some(Ok(0)) if orders > 0 => Reading::Missing(Arc::from(BELOW)),
        Some(Ok(units)) => Reading::Value(units),
        _ => Reading::Missing(Arc::from(RATE_OVERFLOW)),
    }
}

#[derive(Clone, Copy)]
struct Part<'a> {
    counts: Counts,
    counts_incomplete: bool,
    unpaused: &'a [Ticks],
    pause_unknown: bool,
}

impl<'a> Part<'a> {
    fn actor(entry: &'a ActorHour<'_>) -> Self {
        Self { counts: entry.counts, counts_incomplete: entry.counts_incomplete, unpaused: entry.unpaused.as_slice(), pause_unknown: entry.pause_unknown }
    }

    fn whole(&self, mode: Mode) -> bool {
        !self.counts_incomplete && !self.unpaused.is_empty() && (mode.paused == Paused::LeftOut || !self.pause_unknown)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slice {
    orders: u64,
    unclear: u64,
    minutes: Minutes,
}

#[derive(Default)]
struct Window {
    slices: VecDeque<Slice>,
    orders: u64,
    unclear: u64,
    minutes: Minutes,
}

impl Window {
    fn of(slices: Vec<Slice>) -> Result<Self, &'static str> {
        let mut window = Self::default();
        for slice in slices {
            window.add(slice)?;
        }
        Ok(window)
    }

    fn add(&mut self, slice: Slice) -> Result<(), &'static str> {
        self.minutes = self.minutes.combine(slice.minutes, u128::checked_add).ok_or(MINUTES_OVERFLOW)?;
        self.orders += slice.orders;
        self.unclear += slice.unclear;
        self.slices.push_back(slice);
        Ok(())
    }

    fn push(&mut self, slice: Slice) -> Result<(), &'static str> {
        self.add(slice)?;
        while let Some(front) = self.slices.front().copied() {
            match self.minutes.combine(front.minutes, u128::checked_sub) {
                Some(rest) if covers(rest) => {
                    self.minutes = rest;
                    self.orders -= front.orders;
                    self.unclear -= front.unclear;
                    self.slices.pop_front();
                }
                _ => break,
            }
        }
        Ok(())
    }

    fn advance(&mut self, part: Part<'_>, mode: Mode) -> Reading {
        let missing = |why: &str| Reading::Missing(Arc::from(why));
        let words = mode.words();
        let mut minutes = Minutes::default();
        let complete = match mode.minutes(part.unpaused, &mut minutes) {
            Ok(complete) => complete && part.whole(mode),
            Err(why) => {
                *self = Self::default();
                return missing(why);
            }
        };
        if !complete {
            *self = Self::default();
            return missing(HOUR_UNKNOWN);
        }
        let slice = Slice { orders: mode.orders(&part.counts), unclear: mode.unclear(&part.counts), minutes };
        if mode.axis == Axis::Game {
            return if minutes.is_positive() { rate(slice.orders, slice.unclear, minutes) } else { missing(words.hour_no_time) };
        }
        if let Err(why) = self.push(slice) {
            *self = Self::default();
            return missing(why);
        }
        if !minutes.is_positive() {
            return missing(words.hour_no_time);
        }
        if !covers(self.minutes) {
            return missing(words.window_short);
        }
        rate(self.orders, self.unclear, self.minutes)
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
    fn absorb(&mut self, part: Part<'_>, mode: Mode, breaks: u32) {
        self.counts.add(part.counts);
        self.incomplete |= part.counts_incomplete;
        self.paused_incomplete |= part.pause_unknown;
        if !part.unpaused.is_empty() {
            self.measured = true;
            self.incomplete |= self.breaks.is_some_and(|seen| seen < breaks);
            self.breaks = Some(breaks);
        }
        match mode.minutes(part.unpaused, &mut self.minutes) {
            Ok(complete) => self.incomplete |= !complete,
            Err(why) => self.overflow = Some(why),
        }
    }

    fn figures(&self, gaps: bool, mode: Mode) -> [Value; 4] {
        let not_recorded = |why: &str| Value::NotRecorded(reason(why));
        if let Some(why) = self.overflow {
            return [not_recorded(why), not_recorded(why), not_recorded(why), not_recorded(why)];
        }
        let bound = |count: u64| (count > 0).then(|| unattributed(count));
        let shown = |value: Fixed, unclear: Option<&str>| match (gaps, unclear) {
            (false, None) => Value::known(value),
            (true, None) => Value::partial(value, reason(GAP), Bound::Partial),
            (false, Some(why)) => Value::partial(value, reason(why), Bound::AtLeast),
            (true, Some(why)) => Value::partial(value, reason(&format!("{GAP}\n{why}")), Bound::Partial),
        };
        let measured = self.measured && !self.incomplete;
        let complete = measured && (mode.paused == Paused::LeftOut || !self.paused_incomplete);
        let (orders, unclear) = (mode.orders(&self.counts), bound(mode.unclear(&self.counts)));
        let eapm = if complete && self.minutes.is_positive() {
            match self.minutes.rate_units(orders, RATE_DECIMALS).map(i128::try_from) {
                Some(Ok(0)) if orders > 0 => Value::partial(Fixed::ZERO, reason(BELOW), Bound::AtLeast),
                Some(Ok(units)) => Fixed::new(units, RATE_DECIMALS).map_or_else(|_| not_recorded(RATE_OVERFLOW), |rate| shown(rate, unclear.as_deref())),
                _ => not_recorded(RATE_OVERFLOW),
            }
        } else if !complete {
            not_recorded(RATE_UNKNOWN)
        } else {
            Value::NotApplicable(reason(mode.words().no_time))
        };
        let orders = if complete { shown(Fixed::integer(i128::from(orders)), unclear.as_deref()) } else { not_recorded(ORDERS_UNKNOWN) };
        let paused = if measured && !self.paused_incomplete {
            shown(Fixed::integer(i128::from(self.counts.paused_orders)), bound(self.counts.paused_unresolved).as_deref())
        } else {
            not_recorded(PAUSED_UNKNOWN)
        };
        let played = if measured {
            match self.minutes.seconds_units(SECONDS_DECIMALS).map(i128::try_from) {
                Some(Ok(units)) => Fixed::new(units, SECONDS_DECIMALS).map_or_else(|_| not_recorded(MINUTES_OVERFLOW), |seconds| shown(seconds, None)),
                _ => not_recorded(MINUTES_OVERFLOW),
            }
        } else {
            not_recorded(mode.words().time_unknown)
        };
        [eapm, orders, paused, played]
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

fn put_slice(w: &mut Writer, slice: &Slice) {
    w.u64(slice.orders);
    w.u64(slice.unclear);
    w.uv(slice.minutes.num);
    w.uv(slice.minutes.den);
}

fn take_slice(r: &mut Reader<'_>) -> Result<Slice, CodecError> {
    Ok(Slice { orders: r.u64()?, unclear: r.u64()?, minutes: Minutes { num: r.uv()?, den: r.uv()? } })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Country,
    Player,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Player {
    Identified(String),
    Keyed(i32),
}

fn player_labels(names: &[String]) -> Vec<TextValue> {
    let mut groups = BTreeMap::<&str, Vec<usize>>::new();
    let mut labels = Vec::with_capacity(names.len());
    for (part, name) in names.iter().enumerate() {
        groups.entry(name).or_default().push(part);
        labels.push(TextValue::from_option(Some(name), reason(NO_NAME)));
    }
    for (name, parts) in groups {
        if parts.len() > 1 {
            for (index, part) in parts.into_iter().enumerate() {
                labels[part] = labels[part].relabelled(format!("{name} ({})", index + 1));
            }
        }
    }
    labels
}

const fn player_row(slot: u32, part: u32) -> u64 {
    ((slot as u64) << 32) | part as u64
}

struct ApmFold {
    by: By,
    mode: Mode,
    commands: Arc<Commands>,
    shown: Shown<u64>,
    series: SeriesOut,
    totals: BTreeMap<u64, Total>,
    windows: BTreeMap<u32, Window>,
    players: BTreeMap<Player, u32>,
    names: Vec<String>,
    labels: Vec<TextValue>,
    unplaced: BTreeMap<u32, String>,
    ends: BTreeMap<u32, u64>,
    breaks: u32,
    gaps: bool,
    started: bool,
    withheld: bool,
    row_keys: HashMap<u64, RowKey>,
    dirty_all: bool,
    dirty_population: bool,
    dirty_rows: BTreeSet<u64>,
    placed_scratch: BTreeSet<u64>,
    gone_scratch: Vec<u64>,
}

impl ApmFold {
    fn new(by: By, mode: Mode, commands: Arc<Commands>) -> Self {
        Self {
            by,
            mode,
            commands,
            shown: Shown::new(columns(by, mode)),
            series: SeriesOut::new(ABSENT),
            totals: BTreeMap::new(),
            windows: BTreeMap::new(),
            players: BTreeMap::new(),
            names: Vec::new(),
            labels: Vec::new(),
            unplaced: BTreeMap::new(),
            ends: BTreeMap::new(),
            breaks: 0,
            gaps: false,
            started: false,
            withheld: false,
            row_keys: HashMap::new(),
            dirty_all: false,
            dirty_population: false,
            dirty_rows: BTreeSet::new(),
            placed_scratch: BTreeSet::new(),
            gone_scratch: Vec::new(),
        }
    }

    fn restart(&mut self) {
        self.totals.clear();
        self.windows.clear();
        self.players.clear();
        self.names.clear();
        self.labels.clear();
        self.unplaced.clear();
        self.ends.clear();
        self.breaks = 0;
        self.gaps = false;
        self.dirty_all = false;
        self.dirty_population = false;
        self.dirty_rows.clear();
        self.shown.clear();
        self.shown.populate(Population::default());
    }

    fn withhold(&mut self, why: &str, dark: Dark) {
        self.started = false;
        self.restart();
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.withheld = true;
        self.series.dark(dark);
    }

    fn population(&self) -> Population {
        let refused = self.unplaced.values().next().map(|why| reason(why));
        Population { refused, unplaced: u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX), breakdown: None }
    }

    fn countries(&mut self, commands: &Commands, hour: i32, observed: bool) {
        self.placed_scratch.clear();
        let mode = self.mode;
        let breaks = self.breaks;
        commands.for_each_country_apm(hour, |country, counts, counts_incomplete, unpaused, pause_unknown| {
            match country {
                CountryKey::Placed { slot, .. } => {
                    let part = Part { counts, counts_incomplete, unpaused, pause_unknown };
                    let row = u64::from(slot);
                    self.totals.entry(row).or_default().absorb(part, mode, breaks);
                    if !self.dirty_all {
                        self.dirty_rows.insert(row);
                    }
                    if observed {
                        self.placed_scratch.insert(row);
                        let reading = self.windows.entry(slot).or_default().advance(part, mode);
                        self.series.set(row, reading);
                    }
                }
                CountryKey::Unplaced { raw, reason, .. } => {
                    self.unplaced.entry(raw).or_insert_with(|| reason.to_owned());
                }
            }
        });
        if observed {
            self.gone_scratch.clear();
            self.gone_scratch.extend(self.series.keys().filter(|key| !self.placed_scratch.contains(key)));
            for &key in &self.gone_scratch {
                self.series.gone(key);
            }
            if !self.windows.is_empty() {
                self.windows.retain(|slot, _| self.placed_scratch.contains(&u64::from(*slot)));
            }
        }
    }

    fn players(&mut self, commands: &Commands, hour: i32) {
        let mut names_changed = false;
        let mode = self.mode;
        let breaks = self.breaks;
        commands.for_each_actor(hour, |entry| {
            let slot = match entry.country {
                ActorCountry::Placed { slot, .. } => slot,
                ActorCountry::Observer => return,
                ActorCountry::Unplaced { raw, reason, .. } => {
                    self.unplaced.entry(raw).or_insert_with(|| reason.to_owned());
                    return;
                }
            };
            let player = match entry.player_name {
                PlayerName::Set(_) => Player::Identified(entry.player_id.to_owned()),
                PlayerName::NotSet | PlayerName::Unreadable => Player::Keyed(entry.player),
            };
            let next = u32::try_from(self.names.len()).unwrap_or(u32::MAX);
            let part = *self.players.entry(player).or_insert(next);
            let name = entry.player_name.label(entry.player);
            if part == next {
                self.names.push(name);
                names_changed = true;
            } else if let Some(previous) = self.names.get_mut(part as usize)
                && *previous != name
            {
                *previous = name;
                names_changed = true;
            }
            let row = player_row(slot, part);
            self.totals.entry(row).or_default().absorb(Part::actor(&entry), mode, breaks);
            if !self.dirty_all {
                self.dirty_rows.insert(row);
            }
        });
        if names_changed {
            self.labels = player_labels(&self.names);
            self.dirty_all = true;
        }
    }

    fn cells(&self, row: u64, total: &Total) -> Vec<Cell> {
        let [eapm, orders, paused, played] = total.figures(self.gaps, self.mode);
        let figures = [Cell::Value(eapm), Cell::Value(orders), Cell::Value(paused), Cell::Value(played)];
        let empty = [Cell::Empty, Cell::Empty, Cell::Empty];
        match self.by {
            By::Country => empty.into_iter().chain(figures).chain([Cell::Int(i64::from(row as u32))]).collect(),
            By::Player => {
                let (slot, part) = ((row >> 32) as u32, row as u32);
                let name = self.labels.get(part as usize).cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(NO_NAME)));
                empty.into_iter().chain([Cell::Text(name)]).chain(figures).chain([Cell::Int(i64::from(slot)), Cell::Int(i64::from(part))]).collect()
            }
        }
    }

    fn row_key(&mut self, row: u64) -> RowKey {
        let by = self.by;
        self.row_keys
            .entry(row)
            .or_insert_with(|| match by {
                By::Country => RowKey::new(format!("#{row}")),
                By::Player => RowKey::new(format!("#{}:{}", row >> 32, row as u32)),
            })
            .clone()
    }
}

impl Fold for ApmFold {
    fn hour(&mut self, at: &Hour<'_>) {
        self.step_into(at);
        self.finish_steps();
    }

    fn step_into(&mut self, at: &Hour<'_>) {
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
        let breaks = self.breaks;
        commands.for_each_clock(at.hour, |reading| {
            if self.ends.insert(reading.timeline, reading.to_qpc).is_some_and(|end| end != reading.from_qpc) {
                self.breaks += 1;
            }
        });
        if !observed || self.breaks != breaks {
            self.windows.clear();
        }
        let unplaced_before = self.unplaced.len();
        if all {
            self.dirty_all = true;
        }
        match self.by {
            By::Country => self.countries(&commands, at.hour, observed),
            By::Player => self.players(&commands, at.hour),
        }
        if all || self.unplaced.len() != unplaced_before {
            self.dirty_population = true;
        }
    }

    fn finish_steps(&mut self) {
        if std::mem::take(&mut self.dirty_population) {
            self.shown.populate(self.population());
        }
        let rows: Vec<u64> = if std::mem::take(&mut self.dirty_all) {
            self.dirty_rows.clear();
            self.totals.keys().copied().collect()
        } else if !self.dirty_rows.is_empty() {
            std::mem::take(&mut self.dirty_rows).into_iter().collect()
        } else {
            return;
        };
        for row in rows {
            let cells = {
                let Some(total) = self.totals.get(&row) else { continue };
                if !total.measured {
                    continue;
                }
                self.cells(row, total)
            };
            let key = self.row_key(row);
            self.shown.set(row, key, cells);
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
        match self.by {
            By::Country => Some(&mut self.series),
            By::Player => None,
        }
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

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        if !self.shown.export(handover::SHOWN, out) || (self.by == By::Country && !self.series.export(handover::SERIES, out)) {
            return false;
        }
        let own = handover::bytes(|w| {
            w.list(&self.totals.iter().collect::<Vec<_>>(), |w, (row, total)| {
                w.u64(**row);
                put_total(w, total);
            });
            w.list(&self.windows.iter().collect::<Vec<_>>(), |w, (slot, window)| {
                w.u64(u64::from(**slot));
                w.list(&window.slices.iter().collect::<Vec<_>>(), |w, slice| put_slice(w, slice));
            });
            w.list(&self.players.iter().collect::<Vec<_>>(), |w, (player, part)| {
                match player {
                    Player::Identified(id) => {
                        w.bool(true);
                        w.str(id);
                    }
                    Player::Keyed(key) => {
                        w.bool(false);
                        w.i64(i64::from(*key));
                    }
                }
                w.u64(u64::from(**part));
            });
            w.list(&self.names, |w, name| w.str(name));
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
        let claimed: &[u8] = match self.by {
            By::Country => &[handover::SHOWN, handover::SERIES, handover::OWN],
            By::Player => &[handover::SHOWN, handover::OWN],
        };
        handover::claimed(records, claimed)?;
        self.shown.import(handover::SHOWN, records)?;
        if self.by == By::Country {
            self.series.import(handover::SERIES, records)?;
        }
        let (_, own) = handover::of(records, handover::OWN).next().ok_or_else(|| "the handed-over player actions hold no totals".to_owned())?;
        let narrow = |value: u64| u32::try_from(value).map_err(|_| CodecError::BadNumber);
        handover::read("player actions", own, |r| {
            self.totals = r.list(|r| Ok((r.u64()?, take_total(r)?)))?.into_iter().collect();
            self.windows = r
                .list(|r| {
                    let slot = narrow(r.u64()?)?;
                    let window = Window::of(r.list(take_slice)?).map_err(|_| CodecError::BadNumber)?;
                    Ok((slot, window))
                })?
                .into_iter()
                .collect();
            self.players = r
                .list(|r| {
                    let player = if r.bool()? { Player::Identified(r.str()?.to_string()) } else { Player::Keyed(i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?) };
                    Ok((player, narrow(r.u64()?)?))
                })?
                .into_iter()
                .collect();
            self.names = r.list(|r| Ok(r.str()?.to_string()))?;
            self.labels = player_labels(&self.names);
            self.unplaced = r.list(|r| Ok((narrow(r.u64()?)?, r.str()?.to_string())))?.into_iter().collect();
            self.ends = r.list(|r| Ok((narrow(r.u64()?)?, r.u64()?)))?.into_iter().collect();
            self.breaks = narrow(r.u64()?)?;
            self.gaps = r.bool()?;
            self.started = r.bool()?;
            self.withheld = r.bool()?;
            self.dirty_all = false;
            self.dirty_population = false;
            self.dirty_rows.clear();
            Ok(())
        })
    }
}
