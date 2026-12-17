use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};

use dataset::campaign::Start;
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holding, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::keyed::{Keyed, NameKey, Named, SharedKey};
use dataset::definitions::Definitions;
use dataset::rows::reason;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, ParamSpec, Shape, Shown, State};
use game_model::calendar::{HOURS_PER_DAY, month_first_hour, month_index, month_last_hour};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Codec, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

use crate::losses_months::{AIR_COL, GROUND_COL, NAVY_COL};

pub const SLOT: ColumnSpec = ColumnSpec::new(views::months::SLOT, CellKind::Value, "The holder's slot (the slot of world.countries' TAG#slot rows)").label("Slot");
pub const MONTH: ColumnSpec = ColumnSpec::new(views::months::MONTH, CellKind::Value, "The calendar month of the combat log rows, counted as year × 12 + month − 1 on the game's calendar").label("Month");
pub const PART: ColumnSpec = ColumnSpec::new(
    views::months::PART,
    CellKind::Text,
    "The stack part: ground, air or navy by source; t:<equipment type> or unclassified by equipment type; g<handle>, independent or unresolved by army group; empty on a row that only says whether the whole month is recorded",
)
.label("Part");
pub const NAME: ColumnSpec = ColumnSpec::new(views::months::NAME, CellKind::Text, "The part's name: the source, the equipment type or the army group through the recording's localisation, or the key when it has no entry").label("Name");
pub const AMOUNT: ColumnSpec = ColumnSpec::new(
    views::months::AMOUNT,
    CellKind::Value,
    "Manpower the part lost in the month across the country's surviving armies, as the game's combat log held it at the month's last hour, or at the last hour the log held the month when its last hour was not read in full; the month in progress reads at the hour (32-bit wrapping sum as the game computes it); on a row with an empty part, zero for a month the log held nothing for at its last hour, or so far while the month runs, or not recorded when that cannot be vouched for",
)
.label("Manpower Lost")
.unit("Casualties");

pub const COLUMNS: [ColumnSpec; 5] = [SLOT, MONTH, PART, NAME, AMOUNT];

pub const STACK: ParamSpec = ParamSpec {
    name: "stack",
    choices: &["source", "army-group"],
    default: "source",
    meaning: "Whether a month's losses are split by source (ground, air, navy) or by the army group each army belonged to at the hour the month's figure was read",
};

pub static LOSSES_MONTH_TOTALS: Descriptor = Descriptor {
    name: "land.losses-month-totals",
    version: 10,
    title: "Army manpower losses of each month the recording has seen",
    shape: Shape::Table,
    key: "s<slot>/m<month>/<part>: one row per holder slot, calendar month its armies' combat logs have held in the branch, and stack part; s<slot>/m<month>/ (an empty part) for a month the log holds nothing for, for each slot held in it",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[STACK],
    missing: "The hour is refused while TagHolders, CountryLinks, OrdersGroups, CombatLogGroups or CombatLogManpower is not complete; a loss count not recorded makes its part's month not recorded with its reason; a combat log row with no recorded date makes every month of its country the log holds not recorded, and its current month is listed so; armies absent from OrdersGroups, army groups, and countries with no recorded link are left out as the game's combat log leaves them out; a month keeps the figure the log held at its last hour, or at the last hour the log held it when its last hour was not read in full, after the game drops the month; a slot held at an hour whose log holds nothing for that hour's month has one row with an empty part for it: zero, so far while the month runs, when the log was read without a break from the month's first day, or from the campaign's first hour (Campaign.start, or NGame.START_DATE in a recording made before that was recorded or whose start the collector refused), and NGame.COMBAT_LOG_MAX_MONTHS keeps a month past its end, otherwise not recorded with its reason, and not recorded once the month ends with its last hour unread; months before the branch began, and months the log held only in a gap, are not listed; the game writes only a combat a player's country fights in into the combat logs, so a slot that is neither the local player's country (or, when there is none, the observed country LocalPlayer names) nor another player's at an hour the month was read, or at an hour Players is not complete or neither CombatLogState nor LocalPlayer names the viewing country, has its empty month not recorded and its figures at least what the log held, with that reason",
};

pub const LOGGING_INPUTS: [Input; 3] = [
    Input { table: TableId::CombatLogState, columns: &["viewing_country_raw"], keyed: false },
    Input { table: TableId::Players, columns: &["country"], keyed: false },
    Input { table: TableId::LocalPlayer, columns: &["country", "observer_country"], keyed: false },
];

pub struct Logging {
    viewing: usize,
    player: usize,
    local: [usize; 2],
}

impl Default for Logging {
    fn default() -> Self {
        Self::new()
    }
}

impl Logging {
    pub fn new() -> Self {
        Self {
            viewing: fold::column(TableId::CombatLogState, "viewing_country_raw"),
            player: fold::column(TableId::Players, "country"),
            local: ["country", "observer_country"].map(|c| fold::column(TableId::LocalPlayer, c)),
        }
    }

    pub fn countries(&self, state: &In<'_>, players: &In<'_>, local: &In<'_>) -> Option<Vec<u32>> {
        if !players.complete() {
            return None;
        }
        let operand = state.complete().then(|| state.rows().into_iter().find_map(|(row, _)| state.number(self.viewing, row))).flatten();
        let viewing = match operand {
            Some(raw) if raw > 0 => u32::try_from(raw).ok(),
            _ => {
                if !local.complete() {
                    return None;
                }
                match local.rows().first() {
                    None => None,
                    Some(&(row, _)) => {
                        let [country, observer_country] = self.local.map(|col| local.number(col, row).map(|raw| raw as u32));
                        replay_data::rows::LocalPlayerRow { country: country?, observer_country: observer_country? }.viewing_country()
                    }
                }
            }
        };
        let played = players.rows().into_iter().filter_map(|(row, _)| players.number(self.player, row)).filter_map(|raw| u32::try_from(raw).ok());
        Some(viewing.into_iter().chain(played).collect())
    }
}

pub const ARMY_INPUTS: [Input; 3] = [
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
    Input { table: TableId::OrdersGroups, columns: &["is_army_group", "parent", "name"], keyed: false },
    Input { table: TableId::CombatLogGroups, columns: &[], keyed: false },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &LOSSES_MONTH_TOTALS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        ARMY_INPUTS[0],
        ARMY_INPUTS[1],
        ARMY_INPUTS[2],
        Input { table: TableId::CombatLogManpower, columns: &["date", "losses_0", "losses_1", "losses_2"], keyed: false },
        LOGGING_INPUTS[0],
        LOGGING_INPUTS[1],
        LOGGING_INPUTS[2],
        dataset::campaign::INPUT,
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |instance, facts| fold::lent(MonthTotals::new(facts, instance.params.get(STACK.name) == Some("army-group")), facts, DATASET.inputs),
};

const DATE_NOT_RECORDED: &str = "A manpower loss had no recorded date at this hour";
const SOURCE_NOT_RECORDED: [&str; 3] = [
    "Ground manpower losses were not recorded at this hour",
    "Air manpower losses were not recorded at this hour",
    "Navy manpower losses were not recorded at this hour",
];
const GROUP_NOT_READ: &str = "The army's army group was not read at this hour";
const GROUP_UNNAMED: &str = "The army group's name was not read at this hour";
const INDEPENDENT_LABEL: &str = "Independent armies";
const LAST_HOUR_UNREAD: &str = "The month's last hour was not read, so whether the combat log held anything for it is not known";
pub const READ_LATE: &str = "The combat log was not read from the month's first day, so an army that fought in it and was disbanded before the recording read it may be missing";
const RETENTION_UNREAD: &str = "How long the game keeps its Combat Log is not known, so a month with no entries may have had some the game already deleted";
pub const NOT_LOGGED: &str = "The game logs a battle only when a player's country fights in it, and no one played this country at an hour of this month, so its battles against countries the game runs are not counted";
pub const LOGGING_UNREAD: &str = "Which countries the game logged battles for was not recorded at an hour of this month, so battles may be missing";
const NOT_LOGGED_CODE: u8 = 0;
const LOGGING_UNREAD_CODE: u8 = 1;

fn unlogged_reason(code: u8) -> &'static str {
    if code == LOGGING_UNREAD_CODE { LOGGING_UNREAD } else { NOT_LOGGED }
}
pub const INDEPENDENT: u64 = 0;
pub const UNRESOLVED: u64 = u64::MAX;
pub const WHOLE_MONTH: u64 = u64::MAX - 1;

const INDEPENDENT_NAME: u8 = 3;
const GROUP_NOT_READ_NAME: u8 = 4;
const GROUP_UNNAMED_NAME: u8 = 5;
const WHOLE_MONTH_NAME: u8 = 6;
const EQUIPMENT_TYPE_NAME: u8 = 7;
const UNCLASSIFIED_NAME: u8 = 8;
const QUIET_NAME: u8 = 9;

pub type Id = (u32, i32, u64);
pub type Group = (u32, i32);
pub type Rows = BTreeMap<Id, (Arc<str>, Arc<SharedKey>, Value)>;

pub fn empty_part() -> Arc<str> {
    static EMPTY: OnceLock<Arc<str>> = OnceLock::new();
    Arc::clone(EMPTY.get_or_init(|| Arc::from("")))
}

pub fn quiet_shared_key() -> Arc<SharedKey> {
    static QUIET: OnceLock<Arc<SharedKey>> = OnceLock::new();
    Arc::clone(QUIET.get_or_init(|| SharedKey::new(NameKey::Code(QUIET_NAME))))
}

pub fn whole_month_shared_key() -> Arc<SharedKey> {
    static WHOLE: OnceLock<Arc<SharedKey>> = OnceLock::new();
    Arc::clone(WHOLE.get_or_init(|| SharedKey::new(NameKey::Code(WHOLE_MONTH_NAME))))
}

pub fn source_shared_key(part: u64) -> Arc<SharedKey> {
    static SOURCES: OnceLock<[Arc<SharedKey>; 3]> = OnceLock::new();
    let table = SOURCES.get_or_init(|| [SharedKey::new(NameKey::Code(0)), SharedKey::new(NameKey::Code(1)), SharedKey::new(NameKey::Code(2))]);
    Arc::clone(&table[usize::try_from(part.min(2)).unwrap_or(2)])
}

pub fn whole_value(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

pub fn empty_month(definitions: &Definitions) -> Value {
    match definitions.define_i32("NGame", "COMBAT_LOG_MAX_MONTHS") {
        Ok(months) if months >= 1 => Value::known(Fixed::ZERO),
        Ok(_) => Value::NotRecorded(reason("The game deletes Combat Log entries before their month ends, so a month with no entries may have had some")),
        Err(_) => Value::NotRecorded(reason(RETENTION_UNREAD)),
    }
}

pub fn text_cell(text: &str) -> Cell {
    match Text::new(text) {
        Ok(text) => Cell::Text(TextValue::Known(text)),
        Err(_) => Cell::Empty,
    }
}

fn clean_text(bytes: &[u8]) -> Option<String> {
    let raw = std::str::from_utf8(bytes.split(|&b| b == 0).next().unwrap_or_default()).ok()?;
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            let _ = chars.next();
            continue;
        }
        out.push(c);
    }
    let trimmed = out.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub fn source_key(part: u64) -> NameKey {
    NameKey::Code(u8::try_from(part.min(2)).unwrap_or(2))
}

pub fn whole_month_key() -> NameKey {
    NameKey::Code(WHOLE_MONTH_NAME)
}

pub fn equipment_type_key(archetype: &str) -> NameKey {
    NameKey::List(vec![NameKey::Code(EQUIPMENT_TYPE_NAME), NameKey::Spelling(Arc::from(archetype))])
}

pub fn unclassified_key(why: &str) -> NameKey {
    NameKey::List(vec![NameKey::Code(UNCLASSIFIED_NAME), NameKey::Recorded(Arc::from(why))])
}

pub fn name_cell(names: &Names, key: &NameKey) -> Option<Cell> {
    Some(match key {
        NameKey::Code(part @ 0..=2) => text_cell([GROUND_COL.label, AIR_COL.label, NAVY_COL.label][usize::from(*part)]),
        NameKey::Code(INDEPENDENT_NAME) => text_cell(INDEPENDENT_LABEL),
        NameKey::Code(GROUP_NOT_READ_NAME) => Cell::Text(TextValue::NotRecorded(reason(GROUP_NOT_READ))),
        NameKey::Code(GROUP_UNNAMED_NAME) => Cell::Text(TextValue::NotRecorded(reason(GROUP_UNNAMED))),
        NameKey::Code(WHOLE_MONTH_NAME | QUIET_NAME) => Cell::Empty,
        NameKey::Spelling(raw) if names.is_withheld(raw) => Cell::Text(names.text(raw)),
        NameKey::Spelling(raw) => match names.get(raw) {
            Ok(Some(localised)) => text_cell(&clean_text(localised.as_bytes()).unwrap_or_else(|| raw.to_string())),
            _ => text_cell(raw),
        },
        NameKey::List(keys) => match keys.as_slice() {
            [NameKey::Code(EQUIPMENT_TYPE_NAME), NameKey::Spelling(archetype)] if names.is_withheld(archetype) => Cell::Text(names.text(archetype)),
            [NameKey::Code(EQUIPMENT_TYPE_NAME), NameKey::Spelling(archetype)] => match names.get(archetype) {
                Ok(Some(name)) => Text::new(name).map_or_else(|_| text_cell(archetype), |text| Cell::Text(TextValue::Known(text))),
                _ => text_cell(archetype),
            },
            [NameKey::Code(UNCLASSIFIED_NAME), NameKey::Recorded(why)] => Cell::Text(TextValue::NotRecorded(reason(why))),
            _ => return None,
        },
        _ => return None,
    })
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    name_cell(&facts.names, key?).map(|cell| Named::Cells(vec![cell]))
}

pub struct Mirror<K, V> {
    pub rows: BTreeMap<K, V>,
}

impl<K: Ord + Copy, V> Default for Mirror<K, V> {
    fn default() -> Self {
        Self { rows: BTreeMap::new() }
    }
}

impl<K: Ord + Copy, V: PartialEq> Mirror<K, V> {
    pub fn update(&mut self, input: &In<'_>, stale: bool, key: impl Fn(u128) -> K, read: impl Fn(&In<'_>, u32) -> Option<V>) -> bool {
        self.update_filtered(input, stale, key, |_| true, read)
    }

    pub fn update_filtered(
        &mut self,
        input: &In<'_>,
        stale: bool,
        key: impl Fn(u128) -> K,
        keep: impl Fn(&K) -> bool,
        read: impl Fn(&In<'_>, u32) -> Option<V>,
    ) -> bool {
        if input.whole || stale {
            self.rows = input
                .rows()
                .into_iter()
                .filter_map(|(row, k)| {
                    let k = key(k);
                    keep(&k).then(|| Some((k, read(input, row)?))).flatten()
                })
                .collect();
            return true;
        }
        let mut dirty = false;
        for &(_, k) in input.deleted() {
            let k = key(k);
            if keep(&k) && self.rows.remove(&k).is_some() {
                dirty = true;
            }
        }
        for (row, k) in input.touched() {
            let k = key(k);
            if keep(&k) {
                match read(input, row) {
                    Some(value) => {
                        if self.rows.get(&k) != Some(&value) {
                            self.rows.insert(k, value);
                            dirty = true;
                        }
                    }
                    None => {
                        if self.rows.remove(&k).is_some() {
                            dirty = true;
                        }
                    }
                }
            }
        }
        dirty
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    group: bool,
    parent: u64,
    name: Option<Arc<str>>,
}

pub struct Armies {
    links: Mirror<u32, u32>,
    orders: Mirror<u64, Order>,
    groups: Mirror<(u32, u64), ()>,
    placed: Kept<u64, u64>,
    group_names: Kept<u64, Option<Arc<str>>>,
    link_col: usize,
    order_cols: [usize; 3],
    logging: Logging,
    logged_cache: Option<Option<BTreeSet<u32>>>,
}

const PLACED: u8 = handover::OWN + 3;
const GROUP_NAMES: u8 = handover::OWN + 4;

fn put_name(name: &Option<Arc<str>>, w: &mut Writer) {
    w.opt(name, |w, name| w.str(name));
}

fn name_of(r: &mut Reader<'_>) -> Result<Option<Arc<str>>, CodecError> {
    r.opt(|r| r.str())
}

impl Default for Armies {
    fn default() -> Self {
        Self::new()
    }
}

impl Armies {
    pub fn new() -> Self {
        Self {
            links: Mirror::default(),
            orders: Mirror::default(),
            groups: Mirror::default(),
            placed: Kept::new(),
            group_names: Kept::new(),
            link_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            order_cols: ["is_army_group", "parent", "name"].map(|c| fold::column(TableId::OrdersGroups, c)),
            logging: Logging::new(),
            logged_cache: None,
        }
    }

    pub fn clear(&mut self) {
        self.links.rows.clear();
        self.orders.rows.clear();
        self.groups.rows.clear();
        self.logged_cache = None;
    }

    pub fn update(&mut self, links: &In<'_>, orders: &In<'_>, groups: &In<'_>, stale: bool) -> bool {
        let link_col = self.link_col;
        let [group_col, parent_col, name_col] = self.order_cols;
        let a = self.links.update(links, stale, |k| k as u32, |rows, row| u32::try_from(rows.number(link_col, row)?).ok());
        if a {
            self.logged_cache = None;
        }
        let b = self.orders.update(orders, stale, |k| k as u64, |rows, row| {
            Some(Order {
                group: rows.number(group_col, row)? != 0,
                parent: rows.number(parent_col, row).and_then(|v| u64::try_from(v).ok()).unwrap_or(0),
                name: rows.opaque::<Option<Vec<u8>>>(name_col, row).and_then(Result::ok).flatten().as_deref().and_then(clean_text).map(Arc::from),
            })
        });
        let c = self.groups.update(groups, stale, |k| ((k >> 64) as u32, k as u64), |_, _| Some(()));
        if b || c {
            self.remember();
        }
        a || b || c
    }

    pub fn logged(&self, state: &In<'_>, players: &In<'_>, local: &In<'_>) -> Option<BTreeSet<u32>> {
        Some(self.logging.countries(state, players, local)?.into_iter().filter_map(|raw| self.links.rows.get(&raw).copied()).collect())
    }

    pub fn logged_cached(&mut self, state: &In<'_>, players: &In<'_>, local: &In<'_>, stale: bool) -> (Option<&BTreeSet<u32>>, bool) {
        let refresh = stale
            || self.logged_cache.is_none()
            || state.whole
            || state.moved
            || !state.quiet()
            || players.whole
            || players.moved
            || !players.quiet()
            || local.whole
            || local.moved
            || !local.quiet();
        let mut changed = false;
        if refresh {
            let next = self.logged(state, players, local);
            changed = self.logged_cache.as_ref() != Some(&next);
            self.logged_cache = Some(next);
        }
        (self.logged_cache.as_ref().and_then(Option::as_ref), changed)
    }

    fn remember(&mut self) {
        for (&handle, order) in self.orders.rows.iter().filter(|(_, order)| order.group) {
            if self.group_names.get(&handle) != Some(&order.name) {
                self.group_names.insert(handle, order.name.clone());
            }
        }
        let placed: Vec<(u64, u64)> = self.orders.rows.iter().filter(|(_, order)| !order.group).map(|(&handle, order)| (handle, self.resolve(order.parent))).filter(|&(_, group)| group != UNRESOLVED).collect();
        for (handle, group) in placed {
            if self.placed.get(&handle) != Some(&group) {
                self.placed.insert(handle, group);
            }
        }
        let logged: BTreeSet<u64> = self.groups.rows.keys().map(|&(_, handle)| handle).collect();
        let orders = &self.orders.rows;
        self.placed.retain(|handle, _| orders.contains_key(handle) || logged.contains(handle));
        let placed: BTreeSet<u64> = self.placed.iter().map(|(_, &group)| group).collect();
        self.group_names.retain(|group, _| orders.contains_key(group) || placed.contains(group));
    }

    fn resolve(&self, parent: u64) -> u64 {
        match parent {
            0 => INDEPENDENT,
            parent if self.orders.rows.contains_key(&parent) || self.group_names.contains_key(&parent) => parent,
            _ => UNRESOLVED,
        }
    }

    pub fn settle(&mut self) {
        self.placed.settle();
        self.group_names.settle();
    }

    pub fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.placed.export_by_key(PLACED, out, |group, w| w.u64(*group)) && self.group_names.export_by_key(GROUP_NAMES, out, put_name)
    }

    pub fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.logged_cache = None;
        self.placed.import_by_key(PLACED, records, |r| r.u64())?;
        self.group_names.import_by_key(GROUP_NAMES, records, name_of)
    }

    pub fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let placed = self.placed.changed_by_key(PLACED, out, |group, w| w.u64(*group));
        let names = self.group_names.changed_by_key(GROUP_NAMES, out, put_name);
        placed && names
    }

    pub fn link_of(&self, country: u32) -> Option<u32> {
        self.links.rows.get(&country).copied()
    }

    pub fn countries_of_slot(&self, slot: u32) -> Vec<u32> {
        self.links.rows.iter().filter_map(|(&c, &s)| (s == slot).then_some(c)).collect()
    }

    pub fn active(&self, held: &Holding) -> HashMap<(u32, u32), (u32, u64)> {
        let mut active = HashMap::new();
        for &(country, handle) in self.groups.rows.keys() {
            if self.orders.rows.get(&handle).is_some_and(|order| order.group) {
                continue;
            }
            if let Some(&slot) = self.links.rows.get(&country).filter(|&&slot| held.held(slot)) {
                active.insert((country, (handle >> 32) as u32), (slot, handle));
            }
        }
        active
    }

    pub fn active_for(&self, held: &Holding, countries: &BTreeSet<u32>) -> HashMap<(u32, u32), (u32, u64)> {
        let mut active = HashMap::new();
        for &country in countries {
            let Some(&slot) = self.links.rows.get(&country).filter(|&&slot| held.held(slot)) else { continue };
            for &(_, handle) in self.groups.rows.range((country, 0)..=(country, u64::MAX)).map(|(k, _)| k) {
                if self.orders.rows.get(&handle).is_some_and(|order| order.group) {
                    continue;
                }
                active.insert((country, (handle >> 32) as u32), (slot, handle));
            }
        }
        active
    }

    pub fn group_of(&self, handle: u64) -> u64 {
        match self.orders.rows.get(&handle) {
            Some(order) => self.resolve(order.parent),
            None => self.placed.get(&handle).copied().unwrap_or(UNRESOLVED),
        }
    }

    pub fn group_text(part: u64) -> Arc<str> {
        static INDEPENDENT_TEXT: OnceLock<Arc<str>> = OnceLock::new();
        static UNRESOLVED_TEXT: OnceLock<Arc<str>> = OnceLock::new();
        match part {
            INDEPENDENT => Arc::clone(INDEPENDENT_TEXT.get_or_init(|| Arc::from("independent"))),
            UNRESOLVED => Arc::clone(UNRESOLVED_TEXT.get_or_init(|| Arc::from("unresolved"))),
            handle => Arc::from(format!("g{handle}")),
        }
    }

    pub fn group_shared_key(&self, part: u64) -> Arc<SharedKey> {
        static IND_KEY: OnceLock<Arc<SharedKey>> = OnceLock::new();
        static UNR_KEY: OnceLock<Arc<SharedKey>> = OnceLock::new();
        static UNN_KEY: OnceLock<Arc<SharedKey>> = OnceLock::new();
        match part {
            INDEPENDENT => Arc::clone(IND_KEY.get_or_init(|| SharedKey::new(NameKey::Code(INDEPENDENT_NAME)))),
            UNRESOLVED => Arc::clone(UNR_KEY.get_or_init(|| SharedKey::new(NameKey::Code(GROUP_NOT_READ_NAME)))),
            handle => match self.orders.rows.get(&handle).map(|order| &order.name).or_else(|| self.group_names.get(&handle)).and_then(Option::as_ref) {
                Some(name) => SharedKey::new(NameKey::Spelling(Arc::clone(name))),
                None => Arc::clone(UNN_KEY.get_or_init(|| SharedKey::new(NameKey::Code(GROUP_UNNAMED_NAME)))),
            },
        }
    }
}

const KEPT_ROWS: u8 = handover::OWN + 1;
const OPEN_ROWS: u8 = handover::OWN + 2;
const READ_SINCE: u8 = handover::OWN + 5;
const UNLOGGED: u8 = handover::OWN + 6;
const OPEN_IDS: u8 = handover::OWN + 7;
const START: u8 = handover::OWN + 8;
const MAX_CELL_CACHE: usize = 2_048;

type KeptRow = (Arc<str>, Arc<SharedKey>, Value);

fn put_kept_row((part_text, key, value): &KeptRow, w: &mut Writer) {
    w.str(part_text);
    w.bytes.extend_from_slice(key.bytes());
    Cell::Value(value.clone()).encode(w);
}

fn shared_key(key: NameKey) -> Arc<SharedKey> {
    match key {
        NameKey::Code(QUIET_NAME) => quiet_shared_key(),
        NameKey::Code(WHOLE_MONTH_NAME) => whole_month_shared_key(),
        NameKey::Code(part @ 0..=2) => source_shared_key(u64::from(part)),
        other => SharedKey::new(other),
    }
}

fn kept_row_of(r: &mut Reader<'_>) -> Result<KeptRow, CodecError> {
    let raw_part = r.str()?;
    let part_text = if raw_part.is_empty() { empty_part() } else { raw_part };
    let key = shared_key(NameKey::take(r)?);
    let value = match Cell::decode(r)? {
        Cell::Value(v) => v,
        _ => return Err(CodecError::BadTag(0)),
    };
    Ok((part_text, key, value))
}

pub struct Carried {
    names: Arc<Names>,
    shown: Shown<Id>,
    keyed: Keyed,
    part_cells: HashMap<Arc<str>, Cell>,
    name_cells: HashMap<NameKey, Cell>,
    frozen: Kept<Group, ()>,
    unlogged: Kept<Group, u8>,
    kept_rows: Kept<Id, KeptRow>,
    open_rows: BTreeMap<Id, KeptRow>,
    told_open_ids: Scalars,
    refused: bool,
    kept_open: bool,
    published: Option<i32>,
    empty: Value,
    since: Option<i32>,
    told_since: Scalars,
    told_since_kept: Scalars,
    logged_month: Option<i32>,
    start: Start,
}

impl Carried {
    pub fn new(facts: &Facts, columns: &[ColumnSpec]) -> Self {
        Self {
            names: Arc::clone(&facts.names),
            shown: Shown::new(columns.iter().map(|c| Column::new(c.key, c.label)).collect()),
            keyed: Keyed::default(),
            part_cells: HashMap::new(),
            name_cells: HashMap::new(),
            frozen: Kept::new(),
            unlogged: Kept::new(),
            kept_rows: Kept::new(),
            open_rows: BTreeMap::new(),
            told_open_ids: Scalars::default(),
            refused: false,
            kept_open: false,
            published: None,
            empty: empty_month(&facts.definitions),
            since: None,
            told_since: Scalars::default(),
            told_since_kept: Scalars::default(),
            logged_month: None,
            start: Start::new(&facts.definitions),
        }
    }

    #[must_use = "the months are judged again when the start they are judged by changes"]
    pub fn read_start(&mut self, campaign: &In<'_>) -> bool {
        self.start.read(campaign)
    }

    fn read_late(&self, since: i32, month: i32) -> bool {
        since >= month_first_hour(month).saturating_add(HOURS_PER_DAY) && !self.start.began_by(i64::from(since))
    }

    fn since_record(&self) -> Vec<u8> {
        handover::bytes(|w| w.opt(&self.since, |w, since| w.i64(i64::from(*since))))
    }

    fn import_since(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.since = None;
        self.told_since.import();
        self.told_since_kept.import();
        for (_, bytes) in handover::of(records, READ_SINCE) {
            self.since = handover::read("losses month totals' first read hour", bytes, |r| r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)))?;
        }
        Ok(())
    }

    fn drop_row(&mut self, id: Id) {
        if let Some(row) = self.shown.row_key(id) {
            self.shown.remove(id);
            self.keyed.forget(&row);
        }
        self.open_rows.remove(&id);
        self.kept_rows.remove(&id);
    }

    fn quiet_id(&self, id: Id) -> bool {
        self.open_rows.get(&id).or_else(|| self.kept_rows.get(&id)).is_some_and(|entry| entry.1 == quiet_shared_key())
    }

    fn add_quiet(&mut self, rows: &mut Rows, month: i32, since: i32, held: &Holding, only_slots: Option<&BTreeSet<u32>>) {
        let quiet = quiet_shared_key();
        let ended: Vec<Id> = match only_slots {
            None => self.open_rows.iter().filter(|(id, entry)| entry.1 == quiet && (id.1 < month || !held.held(id.0))).map(|(&id, _)| id).collect(),
            Some(slots) => slots
                .iter()
                .flat_map(|&slot| self.open_rows.range((slot, i32::MIN, 0)..=(slot, i32::MAX, u64::MAX)))
                .filter(|(id, entry)| entry.1 == quiet && (id.1 < month || !held.held(id.0)))
                .map(|(&id, _)| id)
                .collect(),
        };
        for id in ended {
            if id.1 == month {
                self.drop_row(id);
            } else if let Some(entry) = self.open_rows.remove(&id) {
                let entry = if entry.2.exact().is_some() { (entry.0, entry.1, Value::NotRecorded(reason(LAST_HOUR_UNREAD))) } else { entry };
                self.apply_row(id, &entry.0, &entry.1, entry.2.clone());
                self.kept_rows.insert(id, entry);
            }
        }
        let whole = !self.read_late(since, month);
        let read = if whole { self.empty.clone() } else { Value::NotRecorded(reason(READ_LATE)) };
        let empty_text = empty_part();
        let mut insert_quiet = |slot: u32| {
            let amount = match self.unlogged.get(&(slot, month)) {
                Some(&code) if whole => Value::NotRecorded(reason(unlogged_reason(code))),
                _ => read.clone(),
            };
            let (group, id) = ((slot, month), (slot, month, WHOLE_MONTH));
            if self.frozen.contains_key(&group) || rows.range((slot, month, 0)..=(slot, month, u64::MAX)).next().is_some() {
                return;
            }
            if self.shown.ids_in((slot, month, 0), (slot, month, u64::MAX)).into_iter().any(|held_id| held_id != id || !self.quiet_id(id)) {
                return;
            }
            rows.insert(id, (Arc::clone(&empty_text), Arc::clone(&quiet), amount));
        };
        match only_slots {
            None => {
                for slot in held.slots() {
                    insert_quiet(slot);
                }
            }
            Some(slots) => {
                for &slot in slots {
                    if held.held(slot) {
                        insert_quiet(slot);
                    }
                }
            }
        }
    }

    pub fn note_logged(&mut self, hour: i32, logged: Option<&BTreeSet<u32>>, held: &Holding, inputs_changed: bool) -> bool {
        let month = month_index(hour);
        if !inputs_changed && self.logged_month == Some(month) {
            return false;
        }
        self.logged_month = Some(month);
        let mut marked = false;
        for slot in held.slots() {
            let code = match logged {
                Some(logged) if logged.contains(&slot) => continue,
                Some(_) => NOT_LOGGED_CODE,
                None => LOGGING_UNREAD_CODE,
            };
            if !self.unlogged.contains_key(&(slot, month)) {
                self.unlogged.insert((slot, month), code);
                marked = true;
            }
        }
        marked
    }

    pub fn due(&self, hour: i32) -> bool {
        let current = month_index(hour);
        self.published != Some(current) || month_last_hour(current) == hour
    }

    pub fn is_frozen(&self, group: Group) -> bool {
        self.frozen.contains_key(&group)
    }

    pub fn refuse(&mut self, why: Option<&widget_data::missing::Missing>) {
        self.refused = why.is_some();
        self.logged_month = None;
        if self.refused {
            self.since = None;
        }
        self.shown.refuse(why.cloned());
    }

    fn build_row(
        names: &Names,
        part_cells: &mut HashMap<Arc<str>, Cell>,
        name_cells: &mut HashMap<NameKey, Cell>,
        (slot, month, _): Id,
        part_text: &Arc<str>,
        key: &SharedKey,
        amount: Value,
    ) -> (RowKey, Vec<Cell>) {
        let row = RowKey::new(format!("s{slot}/m{month}/{part_text}"));
        let part_cell = if part_text.is_empty() {
            Cell::Empty
        } else if let Some(cached) = part_cells.get(part_text) {
            cached.clone()
        } else {
            let cell = text_cell(part_text);
            if part_cells.len() < MAX_CELL_CACHE {
                part_cells.insert(Arc::clone(part_text), cell.clone());
            }
            cell
        };
        let name_key = key.key();
        let name = if let Some(cached) = name_cells.get(&name_key) {
            cached.clone()
        } else {
            let cell = name_cell(names, &name_key).unwrap_or(Cell::Empty);
            if name_cells.len() < MAX_CELL_CACHE {
                name_cells.insert(name_key, cell.clone());
            }
            cell
        };
        let cells = vec![Cell::Value(whole_value(i64::from(slot))), Cell::Value(whole_value(i64::from(month))), part_cell, name, Cell::Value(amount)];
        (row, cells)
    }

    fn apply_row(&mut self, id: Id, part_text: &Arc<str>, key: &Arc<SharedKey>, amount: Value) {
        let (row, cells) = Self::build_row(&self.names, &mut self.part_cells, &mut self.name_cells, id, part_text, key, amount);
        self.keyed.set_shared(&row, key);
        self.shown.set(id, row, cells);
    }

    pub fn publish(&mut self, hour: i32, rows: Rows, held: &Holding) {
        self.publish_slots(hour, rows, held, None);
    }

    pub fn publish_slots(&mut self, hour: i32, mut rows: Rows, held: &Holding, only_slots: Option<&BTreeSet<u32>>) {
        let current = month_index(hour);
        self.published = Some(current);
        let since = *self.since.get_or_insert(hour);
        for (&(slot, month, _), (_, _, amount)) in rows.iter_mut() {
            let Some(exact) = amount.exact() else { continue };
            let why = if self.read_late(since, month) { Some(READ_LATE) } else { self.unlogged.get(&(slot, month)).map(|&code| unlogged_reason(code)) };
            if let Some(why) = why {
                *amount = Value::partial(exact, reason(why), Bound::AtLeast);
            }
        }
        self.add_quiet(&mut rows, current, since, held, only_slots);
        let mut live: BTreeMap<Group, bool> = BTreeMap::new();
        for (&(slot, month, _), (_, _, amount)) in &rows {
            if !self.frozen.contains_key(&(slot, month)) {
                *live.entry((slot, month)).or_insert(true) &= amount.measured().is_some();
            }
        }
        let promote: Vec<Id> = match only_slots {
            None => self.open_rows.keys().copied().filter(|id| id.1 < current || !live.contains_key(&(id.0, id.1))).collect(),
            Some(slots) => slots
                .iter()
                .flat_map(|&slot| self.open_rows.range((slot, i32::MIN, 0)..=(slot, i32::MAX, u64::MAX)).map(|(&id, _)| id))
                .filter(|id| id.1 < current || !live.contains_key(&(id.0, id.1)))
                .collect(),
        };
        for id in promote {
            if let Some(entry) = self.open_rows.remove(&id) {
                self.kept_rows.insert(id, entry);
            }
        }
        for &(slot, month) in live.keys() {
            let stale: Vec<Id> = self.shown.ids_in((slot, month, 0), (slot, month, u64::MAX)).into_iter().filter(|id| !rows.contains_key(id)).collect();
            for id in stale {
                self.drop_row(id);
            }
        }
        for ((slot, month, part), (part_text, key, amount)) in rows {
            if !live.contains_key(&(slot, month)) {
                continue;
            }
            let id = (slot, month, part);
            let entry = (part_text, key, amount);
            if month < current {
                self.open_rows.remove(&id);
                let unchanged = self.shown.has(id) && self.kept_rows.get(&id) == Some(&entry);
                if !unchanged {
                    self.apply_row(id, &entry.0, &entry.1, entry.2.clone());
                    if self.kept_rows.get(&id) != Some(&entry) {
                        self.kept_rows.insert(id, entry);
                    }
                }
            } else {
                self.kept_rows.remove(&id);
                let unchanged = self.shown.has(id) && self.open_rows.get(&id) == Some(&entry);
                if !unchanged {
                    self.apply_row(id, &entry.0, &entry.1, entry.2.clone());
                    self.open_rows.insert(id, entry);
                }
            }
        }
        if month_last_hour(current) == hour {
            for (group, recorded) in live {
                if group.1 == current && recorded {
                    self.frozen.insert(group, ());
                    let closing: Vec<Id> = self.open_rows.range((group.0, group.1, 0)..=(group.0, group.1, u64::MAX)).map(|(&id, _)| id).collect();
                    for id in closing {
                        if let Some(entry) = self.open_rows.remove(&id) {
                            self.kept_rows.insert(id, entry);
                        }
                    }
                }
            }
        }
    }

    fn open_blob(&self) -> Option<Vec<u8>> {
        if self.open_rows.is_empty() {
            return None;
        }
        Some(handover::bytes(|w| {
            w.usize(self.open_rows.len());
            for (&id, entry) in &self.open_rows {
                handover::StateKey::put(id, w);
                put_kept_row(entry, w);
            }
        }))
    }

    fn open_ids(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.usize(self.open_rows.len());
            for &id in self.open_rows.keys() {
                handover::StateKey::put(id, w);
            }
        })
    }

    fn restore_rows(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let mut open = BTreeSet::new();
        for (_, bytes) in handover::of(records, OPEN_IDS) {
            open.extend(handover::read("losses month totals' open IDs", bytes, |r| r.list(<Id as handover::StateKey>::take))?);
        }
        let view = self.shown.view();
        let mut scratch = Vec::new();
        for (at, id) in self.shown.ids().enumerate() {
            let entry = view
                .with_row(at, &mut scratch, |row, cells| {
                    let part = row.splitn(3, '/').nth(2)?;
                    let part_text = if part.is_empty() { empty_part() } else { Arc::from(part) };
                    let key = self.keyed.get_str(row)?;
                    let Cell::Value(amount) = cells.get(4)? else { return None };
                    Some((part_text, shared_key(key), amount.clone()))
                })
                .ok_or_else(|| format!("the handed-over loss row {id:?} lacks a part, name key or amount"))?;
            if open.remove(&id) {
                self.open_rows.insert(id, entry);
            } else {
                self.kept_rows.insert(id, entry);
            }
        }
        if !open.is_empty() {
            return Err("the handed-over open losses include a missing row".to_owned());
        }
        self.kept_rows.settle();
        self.kept_open = self.refused && !self.open_rows.is_empty();
        self.told_open_ids.import();
        Ok(())
    }

    pub fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.keyed.settle();
        self.frozen.settle();
        self.unlogged.settle();
        self.kept_rows.settle();
        self.shown.take(out)
    }

    pub fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.keyed.settle();
        self.frozen.settle();
        self.unlogged.settle();
        self.kept_rows.settle();
        self.shown.take_changed(out)
    }

    pub fn settle(&mut self) -> bool {
        self.keyed.settle();
        self.frozen.settle();
        self.unlogged.settle();
        self.kept_rows.settle();
        self.shown.settle()
    }

    pub fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    pub fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    pub fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    pub fn shown(&self) -> &State {
        self.shown.shown()
    }

    pub fn shrink_excess(&mut self) {
        self.shown.shrink_excess();
        self.part_cells.clear();
        self.name_cells.clear();
    }

    pub fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    pub fn state(&self) -> Arc<State> {
        self.shown.state()
    }

    pub fn keys(&self) -> &Keyed {
        &self.keyed
    }

    pub fn keys_mut(&mut self) -> &mut Keyed {
        &mut self.keyed
    }

    pub fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(READ_SINCE, 0), self.since_record().as_slice());
        out(handover::key(OPEN_IDS, 0), &self.open_ids());
        self.start.export(START, out);
        self.shown.export(handover::SHOWN, out) && self.frozen.export(handover::OWN, out, |_, _| {}) && self.unlogged.export(UNLOGGED, out, |code, w| w.u8(*code)) && self.keyed.export(out)
    }

    pub fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, handover::OWN, handover::KEYS, PLACED, GROUP_NAMES, READ_SINCE, UNLOGGED, OPEN_IDS, START])?;
        self.import_since(records)?;
        self.start.import(START, records)?;
        self.shown.import(handover::SHOWN, records)?;
        self.frozen.import(handover::OWN, records, |_| Ok(()))?;
        self.unlogged.import(UNLOGGED, records, |r| r.u8())?;
        self.keyed.import(records)?;
        self.refused = self.shown.is_missing();
        self.logged_month = None;
        self.restore_rows(records)
    }

    pub fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let since = self.told_since.changed(handover::key(READ_SINCE, 0), self.since_record(), out);
        let open = self.told_open_ids.changed(handover::key(OPEN_IDS, 0), self.open_ids(), out);
        let start = self.start.changed(START, out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let frozen = self.frozen.changed(handover::OWN, out, |_, _| {});
        let unlogged = self.unlogged.changed(UNLOGGED, out, |code, w| w.u8(*code));
        let keyed = self.keyed.changed(out);
        since && open && start && shown && frozen && unlogged && keyed
    }

    pub fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(READ_SINCE, 0), self.since_record().as_slice());
        self.start.export(START, out);
        if self.refused
            && let Some(blob) = self.open_blob()
        {
            out(handover::key(OPEN_ROWS, 0), blob.as_slice());
        }
        self.frozen.export_packed(handover::OWN, out, |_, _| {}) && self.unlogged.export_packed(UNLOGGED, out, |code, w| w.u8(*code)) && self.kept_rows.export_by_key(KEPT_ROWS, out, put_kept_row)
    }

    pub fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::OWN, KEPT_ROWS, OPEN_ROWS, PLACED, GROUP_NAMES, READ_SINCE, UNLOGGED, START])?;
        self.import_since(records)?;
        self.start.import(START, records)?;
        self.frozen.import_packed(handover::OWN, records, |_| Ok(()))?;
        self.unlogged.import_packed(UNLOGGED, records, |r| r.u8())?;
        self.kept_rows.import_by_key(KEPT_ROWS, records, kept_row_of)?;
        let mut sorted = Vec::with_capacity(self.kept_rows.len());
        for (&id, (part_text, key, amount)) in self.kept_rows.iter() {
            let (row, cells) = Self::build_row(&self.names, &mut self.part_cells, &mut self.name_cells, id, part_text, key, amount.clone());
            self.keyed.set_shared(&row, key);
            sorted.push((id, row, cells));
        }
        self.shown.set_sorted(sorted);
        self.open_rows.clear();
        let mut had_open = false;
        for (_, bytes) in handover::of(records, OPEN_ROWS) {
            had_open = true;
            let entries = handover::read("losses month totals' open rows", bytes, |r| {
                let count = r.usize()?;
                let mut entries = Vec::with_capacity(count.min(4096));
                for _ in 0..count {
                    entries.push((<Id as handover::StateKey>::take(r)?, kept_row_of(r)?));
                }
                Ok(entries)
            })?;
            for (id, (part_text, key, amount)) in entries {
                self.apply_row(id, &part_text, &key, amount.clone());
                self.open_rows.insert(id, (part_text, key, amount));
            }
        }
        self.kept_open = had_open;
        self.logged_month = None;
        Ok(())
    }

    pub fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let since = self.told_since_kept.changed(handover::key(READ_SINCE, 0), self.since_record(), out);
        let start = self.start.changed_kept(START, out);
        let frozen = self.frozen.changed_packed(handover::OWN, out, |_, _| {});
        let unlogged = self.unlogged.changed_packed(UNLOGGED, out, |code, w| w.u8(*code));
        let kept = self.kept_rows.changed_by_key(KEPT_ROWS, out, put_kept_row);
        let keep_open = self.refused && !self.open_rows.is_empty();
        let was = std::mem::replace(&mut self.kept_open, keep_open);
        if !(since && start && frozen && unlogged && kept) {
            return false;
        }
        if keep_open {
            out(handover::key(OPEN_ROWS, 0), self.open_blob().as_deref());
        } else if was {
            out(handover::key(OPEN_ROWS, 0), None);
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ManpowerRow {
    date: Option<i32>,
    losses: [Option<i32>; 3],
}

pub struct MonthTotals {
    by_group: bool,
    carried: Carried,
    armies: Armies,
    manpower: Mirror<(u32, u32, u32), ManpowerRow>,
    undated: usize,
    stale: bool,
    last_hour: Option<i32>,
    refused: bool,
    mp_cols: [usize; 4],
}

impl MonthTotals {
    pub fn new(facts: &Facts, by_group: bool) -> Self {
        Self {
            by_group,
            carried: Carried::new(facts, &COLUMNS),
            armies: Armies::new(),
            manpower: Mirror::default(),
            undated: 0,
            stale: true,
            last_hour: None,
            refused: false,
            mp_cols: ["date", "losses_0", "losses_1", "losses_2"].map(|c| fold::column(TableId::CombatLogManpower, c)),
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.armies.clear();
        self.manpower.rows.clear();
        self.undated = 0;
        self.stale = true;
        self.refused = true;
        self.carried.refuse(Some(why));
    }

    fn part_text(&self, part: u64) -> Arc<str> {
        static SOURCES: OnceLock<[Arc<str>; 3]> = OnceLock::new();
        let sources = SOURCES.get_or_init(|| [Arc::from("ground"), Arc::from("air"), Arc::from("navy")]);
        match (self.by_group, part) {
            (false, 0) => Arc::clone(&sources[0]),
            (false, 1) => Arc::clone(&sources[1]),
            (false, _) => Arc::clone(&sources[2]),
            (true, part) => Armies::group_text(part),
        }
    }

    fn part_key(&self, part: u64) -> Arc<SharedKey> {
        if self.by_group { self.armies.group_shared_key(part) } else { source_shared_key(part) }
    }

    fn rebuild(&mut self, held: &Holding, hour: i32, only_countries: Option<&BTreeSet<u32>>) {
        let mut sums: BTreeMap<Id, Result<i32, &'static str>> = BTreeMap::new();
        let mut undated: BTreeSet<u32> = BTreeSet::new();
        let current = month_index(hour);
        let mut only_slots: Option<BTreeSet<u32>> = None;
        let countries: Option<BTreeSet<u32>> = only_countries.map(|dirty| {
            let mut slots = BTreeSet::new();
            let mut expanded = BTreeSet::new();
            for &country in dirty {
                if let Some(slot) = self.armies.link_of(country)
                    && slots.insert(slot)
                {
                    expanded.extend(self.armies.countries_of_slot(slot));
                }
            }
            only_slots = Some(slots);
            expanded
        });
        if only_slots.as_ref().is_some_and(BTreeSet::is_empty) {
            return;
        }
        let active = match &countries {
            None => self.armies.active(held),
            Some(cs) => self.armies.active_for(held, cs),
        };
        let mut visit = |country: u32, group: u32, row: &ManpowerRow| {
            let Some(&(slot, handle)) = active.get(&(country, group)) else { return };
            let month = match row.date {
                Some(date) => {
                    let m = month_index(date);
                    if self.carried.is_frozen((slot, m)) {
                        return;
                    }
                    m
                }
                None => {
                    undated.insert(slot);
                    current
                }
            };
            let mut add = |part: u64, value: Result<i32, &'static str>| {
                let acc = sums.entry((slot, month, part)).or_insert(Ok(0));
                *acc = match (*acc, value) {
                    (Ok(sum), Ok(v)) => Ok(sum.wrapping_add(v)),
                    (Err(why), _) | (Ok(_), Err(why)) => Err(why),
                };
            };
            if self.by_group {
                let total = row.losses.iter().zip(SOURCE_NOT_RECORDED).try_fold(0i32, |sum, (value, why)| value.map(|v| sum.wrapping_add(v)).ok_or(why));
                add(self.armies.group_of(handle), total);
            } else {
                for (part, (value, why)) in row.losses.iter().zip(SOURCE_NOT_RECORDED).enumerate() {
                    add(part as u64, value.ok_or(why));
                }
            }
        };
        match &countries {
            None => {
                for (&(country, group, _), row) in &self.manpower.rows {
                    visit(country, group, row);
                }
            }
            Some(cs) => {
                for &c in cs {
                    for (&(country, group, _), row) in self.manpower.rows.range((c, 0, 0)..=(c, u32::MAX, u32::MAX)) {
                        visit(country, group, row);
                    }
                }
            }
        }
        let rows = sums
            .into_iter()
            .map(|(id, value)| {
                let amount = match value {
                    _ if undated.contains(&id.0) => Value::NotRecorded(reason(DATE_NOT_RECORDED)),
                    Ok(v) => whole_value(i64::from(v)),
                    Err(why) => Value::NotRecorded(reason(why)),
                };
                (id, (self.part_text(id.2), self.part_key(id.2), amount))
            })
            .collect();
        self.carried.publish_slots(hour, rows, held, only_slots.as_ref());
    }
}

impl Fold for MonthTotals {
    fn hour(&mut self, at: &Hour<'_>) {
        self.last_hour = Some(at.hour);
        let started = self.carried.read_start(&at.input(9));
        let held = at.holders();
        let (links, orders, groups, manpower) = (at.input(2), at.input(3), at.input(4), at.input(5));
        let checked = [&links, &orders, &groups, &manpower];
        let moved = checked.iter().any(|input| input.moved);
        for input in checked {
            if !input.complete() {
                if !self.refused || moved {
                    self.refuse(&input.refusal());
                }
                return;
            }
        }
        let stale = self.stale;
        let held_changed = held.whole() || !held.changed().is_empty();
        let mut dirty_all = stale || held_changed || started;
        dirty_all |= self.armies.update(&links, &orders, &groups, stale);
        let cols = self.mp_cols;
        let mut dirty_countries: BTreeSet<u32> = BTreeSet::new();
        if manpower.whole || stale {
            self.manpower.rows.clear();
            self.undated = 0;
            for (row, k) in manpower.rows() {
                let number = |col: usize| manpower.number(col, row).and_then(|v| i32::try_from(v).ok());
                let entry = ManpowerRow { date: number(cols[0]), losses: [number(cols[1]), number(cols[2]), number(cols[3])] };
                if entry.date.is_none() {
                    self.undated += 1;
                }
                self.manpower.rows.insert(((k >> 64) as u32, (k >> 32) as u32, k as u32), entry);
            }
            dirty_all = true;
        } else {
            for &(_, k) in manpower.deleted() {
                let key = ((k >> 64) as u32, (k >> 32) as u32, k as u32);
                if let Some(old) = self.manpower.rows.remove(&key) {
                    if old.date.is_none() {
                        self.undated = self.undated.saturating_sub(1);
                    }
                    dirty_countries.insert(key.0);
                }
            }
            for (row, k) in manpower.touched() {
                let key = ((k >> 64) as u32, (k >> 32) as u32, k as u32);
                let number = |col: usize| manpower.number(col, row).and_then(|v| i32::try_from(v).ok());
                let entry = ManpowerRow { date: number(cols[0]), losses: [number(cols[1]), number(cols[2]), number(cols[3])] };
                if self.manpower.rows.get(&key) != Some(&entry) {
                    if entry.date.is_none() {
                        self.undated += 1;
                    }
                    if let Some(old) = self.manpower.rows.insert(key, entry)
                        && old.date.is_none()
                    {
                        self.undated = self.undated.saturating_sub(1);
                    }
                    dirty_countries.insert(key.0);
                }
            }
        }
        self.stale = false;

        if let Some(why) = held.holding().refused() {
            let why = why.to_owned();
            self.refuse(&why);
            return;
        }
        if self.refused {
            self.refused = false;
            self.carried.refuse(None);
            dirty_all = true;
        }
        let (logged, logged_changed) = self.armies.logged_cached(&at.input(6), &at.input(7), &at.input(8), stale);
        dirty_all |= self.carried.note_logged(at.hour, logged, held.holding(), stale || held_changed || logged_changed);
        if dirty_all || self.carried.due(at.hour) || self.undated > 0 {
            self.rebuild(held.holding(), at.hour, None);
        } else if !dirty_countries.is_empty() {
            self.rebuild(held.holding(), at.hour, Some(&dirty_countries));
        }
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.armies.settle();
        self.carried.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.armies.settle();
        self.carried.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.armies.settle();
        self.carried.settle()
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.carried.take_day(out)
    }

    fn settle_day(&mut self) {
        self.carried.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.carried.fault()
    }

    fn shown(&self) -> &State {
        self.carried.shown()
    }

    fn shed(&mut self) {
        self.carried.shrink_excess();
    }

    fn next_wake(&self) -> Option<i32> {
        if self.stale || self.refused {
            return Some(i32::MIN);
        }
        let Some(hour) = self.last_hour else {
            return Some(i32::MIN);
        };
        let month = month_index(hour);
        let last = month_last_hour(month);
        Some(if hour < last { last } else { game_model::calendar::month_first_hour(month + 1) })
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.carried.shown_view()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.carried.export(out) && self.armies.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.carried.import(records)?;
        self.armies.import(records)?;
        self.refused = self.carried.shown_view().missing().is_some();
        self.stale = true;
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let carried = self.carried.changed(out);
        let armies = self.armies.changed(out);
        carried && armies
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.carried.export_kept(out) && self.armies.export(out)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.carried.import_kept(records)?;
        self.armies.import(records)?;
        self.refused = false;
        self.stale = true;
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let carried = self.carried.changed_kept(out);
        let armies = self.armies.changed(out);
        carried && armies
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(self.carried.keys())
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(self.carried.keys_mut())
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.carried.state()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorder_oracle_freezing_month_totals_preserves_both_departed_and_live_armies() {
        let facts = Facts::default();
        let mut original = Carried::new(&facts, &COLUMNS);
        let held = Holding::default();
        let month = month_index(1);
        let losses = |slot| ((slot, month, 0), (Arc::from("ground"), source_shared_key(0), whole_value(12)));
        original.publish(1, Rows::from([losses(1), losses(2)]), &held);
        original.publish(2, Rows::from([losses(2)]), &held);
        original.settle();
        let mut snapshot = Vec::new();
        assert!(original.export(&mut |key, bytes| snapshot.push((key, bytes.to_vec()))));
        let mut resumed = Carried::new(&facts, &COLUMNS);
        resumed.import(&snapshot).unwrap();
        let carry = |state: &Carried| {
            let mut records = BTreeMap::new();
            assert!(state.export_kept(&mut |key, bytes| {
                records.insert(key, bytes.to_vec());
            }));
            records
        };
        assert_eq!(carry(&resumed), carry(&original));
        snapshot.retain(|(key, _)| handover::part(*key) != OPEN_IDS);
        let mut legacy = Carried::new(&facts, &COLUMNS);
        legacy.import(&snapshot).unwrap();
        legacy.publish(3, Rows::from([losses(2)]), &held);
        legacy.settle();
        assert_eq!(carry(&legacy), carry(&original));
        for state in [&mut original, &mut resumed, &mut legacy] {
            state.refuse(Some(&widget_data::missing::Missing::whole("missing combat log")));
            state.settle();
        }
        assert_eq!(carry(&resumed), carry(&original));
        assert_eq!(carry(&legacy), carry(&original));
    }
}
