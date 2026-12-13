use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::{Definitions, LEXICON, Lexicon};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, Arg, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, PAINT, Shape, Shown, State, TAG};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column};
use widget_data::{Fixed, Format, Reason, Text, TextValue, Value};

pub static AGENCIES: Descriptor = Descriptor {
    name: "intelligence.agencies",
    version: 4,
    title: "Intelligence agencies",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every slot holding a tag with an intelligence agency row at the hour, created or not, a created one before one not created",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        ColumnSpec::new(
            "agency",
            CellKind::Text,
            "The created agency's recorded name at the hour; for one not created, the recording's AGENCY_NAME, as the game names an agency before it is created; not recorded when the stored name has non-text or unsupported control bytes or is blank",
        )
        .label("Agency"),
        ColumnSpec::new(
            "upgrades",
            CellKind::Value,
            "The sum of non-negative acquired agency upgrade levels; not recorded when AgencyUpgradeLevels is incomplete, contains unauthenticated identities, or has missing or repeated ordinals",
        )
        .label("Upgrades"),
        ColumnSpec::new(
            "defense",
            CellKind::Text,
            "Counter-intelligence level formatted through the recording's AGENCY_DEFENSE_LEVEL template from defense_raw; not recorded naming why",
        )
        .label("Counter-Intelligence"),
        ColumnSpec::new("active", CellKind::Value, "Active operatives in the agency").label("Active Operatives"),
        ColumnSpec::new("maximum", CellKind::Value, "Maximum operatives the agency screen shows, as recorded").label("Maximum Operatives"),
        ColumnSpec::new("defense-level", CellKind::Value, "The recorded counter-intelligence level as a number, the one the defense text formats; not recorded when the level was not recorded")
            .label("Counter-Intelligence Level"),
        ColumnSpec::new("status", CellKind::Text, "Not created for a country that has not created its agency at the hour; empty for a created agency").label("Agency"),
        ColumnSpec::new(UPGRADE, CellKind::Text, "The localised name of the agency upgrade in progress at the hour, its game key looked up in the recording's localisation; not applicable when none is in progress; not recorded naming why when the recording predates this reading, the recorder refused the upgrade's identity, or its key is not in the recorded lexicon").label("Upgrade"),
        ColumnSpec::new(UPGRADE_KEY, CellKind::Text, "The game's key of the agency upgrade in progress, as common/intelligence_agency_upgrades of the recorded mod stack names it; not applicable or not recorded as upgrade is").label("Upgrade Key"),
        ColumnSpec::new(UPGRADE_BRANCH, CellKind::Text, "The game's key of the branch that holds the upgrade in progress; not applicable or not recorded as upgrade is").label("Upgrade Branch"),
        ColumnSpec::new(UPGRADE_LEVEL, CellKind::Value, "The level the upgrade in progress will reach: one more than the level of its first entry in the agency's acquired list, or 1 when it has none; not applicable or not recorded as upgrade is, or when the acquired list was not read").label("Upgrade Level"),
        ColumnSpec::new(UPGRADE_PROGRESS, CellKind::Value, "Days of progress on the upgrade in progress, the recorded upgrade_progress_raw; the game fills its bar with the whole days of this over the cost; not applicable or not recorded as upgrade is").label("Upgrade Progress").decimals(5),
        ColumnSpec::new(UPGRADE_COST, CellKind::Value, "Days the upgrade in progress needs, as the game computes it: NOperatives.AGENCY_UPGRADE_DAYS from the recorded defines times one plus the holder's recorded agency_upgrade_time modifier, truncated to whole days; not applicable or not recorded as upgrade is, or naming the missing define or modifier").label("Upgrade Cost"),
        ColumnSpec::new(UPGRADE_DAYS_LEFT, CellKind::Value, "Whole days left on the upgrade in progress, as the game's agency screen works them out: the cost less the progress, over the daily rate, truncated; the daily rate is one plus NFactions.FACTION_INTELLIGENCE_SHARING_BONUS from the recorded defines for each of the holder's faction upgrade slots held by a member, counted only while another member's agency holds this upgrade at a higher level, times the share of the factories the upgrade needs that it has: the holder's projects' available civilian factories over its civilian_factory_use modifier rounded to whole factories, at most one; not applicable when the rate is zero, which the game shows as blocked, or as upgrade is; not recorded as upgrade or cost is, or naming the operand the recording predates or could not read").label("Upgrade Days Left"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or IntelligenceAgencies is not complete; AgencyUpgradeLevels incomplete or invalid leaves upgrades not recorded naming why; counter-intelligence is formatted through AGENCY_DEFENSE_LEVEL from Facts.names or withheld naming why when the template or formatting is unavailable; an agency name that is not valid plain text is not recorded naming why; the upgrade in progress is not recorded in recordings made before it was read, and naming why when its identity was refused, LexicalTokens is not complete, or the define or modifier its cost needs is missing; its days left are not recorded in recordings made before its daily rate's operands were read, and naming the operand or define that is missing",
};

pub const UPGRADE: &str = "upgrade";
pub const UPGRADE_KEY: &str = "upgrade-key";
pub const UPGRADE_BRANCH: &str = "upgrade-branch";
pub const UPGRADE_LEVEL: &str = "upgrade-level";
pub const UPGRADE_PROGRESS: &str = "upgrade-progress";
pub const UPGRADE_COST: &str = "upgrade-cost";
pub const UPGRADE_DAYS_LEFT: &str = "upgrade-days-left";

const AGENCY_FIELDS: [&str; 14] = [
    "created",
    "name",
    "defense_raw",
    "active_count",
    "unknown_f0",
    "upgrade_progress_raw",
    "upgrade_token",
    "upgrade_branch_token",
    "upgrade_level",
    "upgrade_identity_status",
    "upgrade_time_modifier_raw",
    "upgrade_factory_use_raw",
    "upgrade_factories_available",
    "upgrade_shared_slots",
];
const LEVEL_FIELDS: [&str; 2] = ["level", "identity_status"];

pub static DATASET: Dataset = Dataset {
    descriptor: &AGENCIES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::IntelligenceAgencies, columns: &AGENCY_FIELDS, keyed: false },
        Input { table: TableId::AgencyUpgradeLevels, columns: &LEVEL_FIELDS, keyed: false },
        LEXICON,
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Agencies::with_definitions(Arc::clone(&facts.names), &facts.definitions), facts, DATASET.inputs),
};

pub const NO_IDENTITY: u8 = 1;
const NO_UPGRADE: &str = "No agency upgrade is in progress at this hour";
pub(crate) const NO_AGENCY_YET: &str = "No intelligence agency yet";
pub const UPGRADE_NOT_RECORDED: &str = "This recording was made before the recorder kept agency upgrades";
const UPGRADE_KEY_MISSING: &str = "The upgrade in progress has no recorded name";
const UPGRADE_LEVEL_MISSING: &str = "The level of the upgrade in progress was not read because the agency's acquired upgrades were not";
const UPGRADE_TIME_MISSING: &str = "This country's agency upgrade time could not be read at this hour";
const DAYS_DEFINE: (&str, &str) = ("NOperatives", "AGENCY_UPGRADE_DAYS");
const SHARING_DEFINE: (&str, &str) = ("NFactions", "FACTION_INTELLIGENCE_SHARING_BONUS");
pub const RATE_NOT_RECORDED: &str = "This recording was made before the recorder kept the pace of agency upgrades";
const FACTORY_USE_MISSING: &str = "This country's civilian factory use could not be read at this hour";
const AVAILABLE_MISSING: &str = "This country's civilian factories free for projects could not be read at this hour";
const SHARED_MISSING: &str = "The faction intelligence sharing that speeds the upgrade was not readable at this hour";
const DAYS_LEFT_RANGE: &str = "The upgrade's days left are out of the range the game computes in";
const BLOCKED: &str = "The upgrade makes no progress because the country has none of the civilian factories it needs, which the game shows as blocked";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rate {
    Predates,
    Read { factory_use: Option<i64>, available: Option<i32>, shared: Option<i32> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum InProgress {
    NotRecorded,
    None,
    Refused(u8),
    Upgrade { token: Option<u32>, branch: Option<u32>, level: Option<i32>, time: Option<i64>, rate: Rate },
}

pub fn upgrade_days(days: i32, time_modifier_raw: i64) -> Option<i64> {
    let scaled = time_modifier_raw.checked_add(100_000)?.checked_mul(i64::from(days))?;
    Some(i64::from((scaled / 100_000) as i32))
}

fn round_to_integer(raw: i64) -> i64 {
    let (whole, part) = (raw / 100_000, raw % 100_000);
    match part {
        50_000.. => whole + 1,
        ..=-50_000 => whole - 1,
        _ => whole,
    }
}

pub fn upgrade_daily_rate(factory_use_raw: i64, available: i32, shared_slots: i32, sharing_bonus_raw: i64) -> Option<i64> {
    let needed = i64::from((round_to_integer(factory_use_raw) as i32).max(0));
    let available = i64::from(available);
    let share = if needed != 0 && available < needed { available.checked_mul(10_000_000_000)? / (needed * 100_000) } else { 100_000 };
    let bonus = i64::from(shared_slots).checked_mul(sharing_bonus_raw)?;
    Some(bonus.checked_add(100_000)?.checked_mul(share)? / 100_000)
}

pub fn upgrade_days_left(cost_days: i64, progress_raw: i64, daily_rate_raw: i64) -> Option<i64> {
    let left = cost_days.checked_mul(100_000)?.checked_sub(progress_raw)?.checked_mul(100_000)?.checked_div(daily_rate_raw)?;
    Some(i64::from((left / 100_000) as i32))
}

const AUTHENTICATED: u8 = 0;
const UNPLACED_WHY: &str = "Some intelligence agencies could not be placed on a country at this hour";
const NAME_NOT_RECORDED: &str = "The agency name was not recorded at this hour";
const NAME_NOT_TEXT: &str = "The stored agency name has bytes that are not text";
const NAME_CONTROL_CODE: &str = "This agency's name holds characters that cannot be shown";
const NAME_BLANK: &str = "The agency has no recorded name at this hour";
const UNAUTHENTICATED_UPGRADES: &str = "Acquired agency levels contain unauthenticated identities";
const BAD_ORDINALS: &str = "Acquired agency list has missing or repeated ordinals";
const DEFENSE_KEY: &str = "AGENCY_DEFENSE_LEVEL";
const DEFENSE_UNNAMED: &str = "The recording's names do not hold how the game writes a defense level";
const DEFENSE_UNREAD: &str = "The game's defense level text could not be read from the recording";
const DEFENSE_MARKER: &str = "\u{e000}";
const DEFENSE_NOT_RECORDED: &str = "Counter-intelligence level was not recorded at this hour";
const DEFENSE_BLANK: &str = "The game wrote this agency's defense level as blank text";
const ACTIVE_NOT_RECORDED: &str = "Active operative count was not recorded at this hour";
const MAXIMUM_NOT_RECORDED: &str = "Maximum operative count was not recorded at this hour";
const DEFAULT_NAME_KEY: &str = "AGENCY_NAME";
const NOT_CREATED: &str = "Not created";
const FIGURES: usize = 4;

fn defense_level_cell(raw: Option<i64>) -> Cell {
    match raw.map(|raw| Fixed::new(i128::from(raw), 5)) {
        Some(Ok(level)) => Cell::Value(Value::known(level)),
        Some(Err(_)) | None => Cell::Value(Value::NotRecorded(reason(DEFENSE_NOT_RECORDED))),
    }
}

const LEVEL_DECIMALS: u8 = 2;

pub(crate) fn displayed_level(cell: &Cell) -> Option<Cell> {
    let Cell::Text(TextValue::Known(text)) = cell else { return None };
    let value = Fixed::parse(text.as_str()).ok()?;
    let cut = widget_data::format::format_shown(value, &Format::Number(widget_data::NumberFormat::new(LEVEL_DECIMALS))).ok()?;
    let places = cut.split_once('.').map_or(0, |(_, decimals)| decimals.len());
    let shown = match places {
        0 => format!("{cut}.{}", "0".repeat(usize::from(LEVEL_DECIMALS))),
        n => format!("{cut}{}", "0".repeat(usize::from(LEVEL_DECIMALS).saturating_sub(n))),
    };
    if shown == text.as_str() {
        return None;
    }
    Some(Cell::Text(TextValue::Known(Text::new(shown).ok()?)))
}

struct DefenseTemplate {
    prefix: String,
    suffix: String,
    label: String,
}

impl DefenseTemplate {
    fn load(names: &Names) -> Result<Self, String> {
        match names.get(DEFENSE_KEY) {
            Ok(Some(_)) => {}
            Ok(None) => return Err(DEFENSE_UNNAMED.to_owned()),
            Err(why) => return Err(why),
        }
        let Some(text) = names.format(DEFENSE_KEY, &[("LEVEL", Arg::Text(DEFENSE_MARKER))])? else {
            return Err(DEFENSE_UNNAMED.to_owned());
        };
        let count = text.matches(DEFENSE_MARKER).count();
        if count != 1 {
            return Err(DEFENSE_UNREAD.to_owned());
        }
        let (prefix, suffix) = text.split_once(DEFENSE_MARKER).expect("one marker");
        let label = format!("{prefix}{suffix}").trim_matches(|character: char| character.is_whitespace() || matches!(character, ':' | '：')).to_owned();
        if label.is_empty() {
            return Err(DEFENSE_UNREAD.to_owned());
        }
        Ok(Self { prefix: prefix.to_owned(), suffix: suffix.to_owned(), label })
    }

    fn format(&self, names: &Names, raw: i64) -> Result<String, String> {
        let Some(text) = names.format(DEFENSE_KEY, &[("LEVEL", Arg::Fixed5(raw))])? else {
            return Err(DEFENSE_UNNAMED.to_owned());
        };
        text.strip_prefix(&self.prefix)
            .and_then(|rest| rest.strip_suffix(&self.suffix))
            .map(str::to_owned)
            .ok_or_else(|| DEFENSE_UNREAD.to_owned())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AgencyReading {
    created: bool,
    name: TextValue,
    defense_raw: Option<i64>,
    active: Option<i32>,
    maximum: Option<i32>,
    progress_raw: Option<i64>,
    upgrade: InProgress,
}

fn columns(defense_label: &str) -> Vec<Column> {
    AGENCIES
        .columns
        .iter()
        .map(|c| match c.key {
            "defense" => Column::new(c.key, defense_label),
            "defense-level" | UPGRADE_PROGRESS => Column::new(c.key, c.label).format(Format::Amount),
            _ if c.kind == CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

fn plain_agency_name(raw: Option<&[u8]>) -> TextValue {
    let Some(bytes) = raw else {
        return TextValue::NotRecorded(reason(NAME_NOT_RECORDED));
    };
    let head = bytes.split(|&b| b == 0).next().unwrap_or(bytes);
    let Ok(text) = std::str::from_utf8(head) else {
        return TextValue::NotRecorded(reason(NAME_NOT_TEXT));
    };
    let mut clean = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(character) = text[at..].chars().next() {
        let body = at + character.len_utf8();
        match character {
            '\u{11}' => {
                at = text[body..].chars().next().map_or(body, |code| body + code.len_utf8());
            }
            '\u{12}' => {
                at = text[body..].char_indices().nth(3).map_or(text.len(), |(offset, _)| body + offset);
            }
            '\u{13}' => {
                let mut next = text.len();
                let mut count = 0;
                for (offset, ch) in text[body..].char_indices() {
                    if !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '|') {
                        next = body + offset + ch.len_utf8();
                        break;
                    }
                    count += 1;
                    if count == 128 {
                        next = body + offset + 1;
                        break;
                    }
                }
                at = next;
            }
            '\u{14}' | '\u{1a}' => return TextValue::NotRecorded(reason(NAME_CONTROL_CODE)),
            _ => {
                clean.push(character);
                at = body;
            }
        }
    }
    match Text::new(clean) {
        Ok(text) => TextValue::Known(text),
        Err(_) => TextValue::NotRecorded(reason(NAME_BLANK)),
    }
}

fn int_cell(value: Option<i32>, why: &str) -> Cell {
    Cell::Value(match value {
        Some(v) => Value::known(Fixed::from(i64::from(v))),
        None => Value::NotRecorded(reason(why)),
    })
}

pub struct Agencies {
    names: Arc<Names>,
    days: Result<i32, String>,
    sharing: Result<i64, String>,
    lexicon: Lexicon,
    defense: Result<DefenseTemplate, String>,
    shown: Shown<u32>,
    agencies: HashMap<u32, AgencyReading>,
    levels: HashMap<u32, BTreeMap<u32, (i32, u8)>>,
    agency_fields: [usize; 14],
    level_fields: [usize; 2],
    levels_refusal: Option<String>,
    refused: bool,
    unplaced: Option<(u32, Option<Reason>)>,
    seen: u64,
}

impl Default for Agencies {
    fn default() -> Self {
        Self::new(Arc::new(Names::default()))
    }
}

impl Agencies {
    pub fn new(names: Arc<Names>) -> Self {
        Self::with_definitions(names, &Definitions::default())
    }

    pub fn with_definitions(names: Arc<Names>, definitions: &Definitions) -> Self {
        let defense = DefenseTemplate::load(&names);
        let defense_label = defense.as_ref().map_or("Counter-Intelligence", |t| t.label.as_str()).to_owned();
        Self {
            names,
            days: definitions.define_i32(DAYS_DEFINE.0, DAYS_DEFINE.1).map_err(|_| "The game's agency upgrade time could not be read from the recording's game content".to_owned()),
            sharing: definitions.define_fixed5(SHARING_DEFINE.0, SHARING_DEFINE.1).map_err(|_| "The game's faction intelligence sharing bonus could not be read from the recording's game content".to_owned()),
            lexicon: Lexicon::default(),
            defense,
            shown: Shown::new(columns(&defense_label)),
            agencies: HashMap::new(),
            levels: HashMap::new(),
            agency_fields: AGENCY_FIELDS.map(|f| fold::column(TableId::IntelligenceAgencies, f)),
            level_fields: LEVEL_FIELDS.map(|f| fold::column(TableId::AgencyUpgradeLevels, f)),
            levels_refusal: None,
            refused: false,
            unplaced: None,
            seen: u64::MAX,
        }
    }

    fn read_agency(&self, at: &fold::In<'_>, slot: u32) -> AgencyReading {
        AgencyReading {
            created: at.number(self.agency_fields[0], slot).is_some_and(|v| v != 0),
            name: plain_agency_name(at.text(self.agency_fields[1], slot)),
            defense_raw: at.number(self.agency_fields[2], slot),
            active: at.number(self.agency_fields[3], slot).map(|v| v as i32),
            maximum: at.number(self.agency_fields[4], slot).map(|v| (v as u32) as i32),
            progress_raw: at.number(self.agency_fields[5], slot),
            upgrade: self.read_upgrade(at, slot),
        }
    }

    fn read_upgrade(&self, at: &fold::In<'_>, slot: u32) -> InProgress {
        let [token, branch, level, status, time, factory_use, available, shared] = [6, 7, 8, 9, 10, 11, 12, 13].map(|at| self.agency_fields[at]);
        if !at.recorded(status, slot) {
            return InProgress::NotRecorded;
        }
        let rate = if [factory_use, available, shared].iter().all(|&column| at.recorded(column, slot)) {
            Rate::Read {
                factory_use: at.number(factory_use, slot),
                available: at.number(available, slot).map(|v| v as i32),
                shared: at.number(shared, slot).map(|v| v as i32),
            }
        } else {
            Rate::Predates
        };
        match at.number(status, slot).map(|v| v as u8) {
            Some(NO_IDENTITY) => InProgress::None,
            Some(AUTHENTICATED) => InProgress::Upgrade {
                token: at.number(token, slot).map(|v| v as u32),
                branch: at.number(branch, slot).map(|v| v as u32),
                level: at.number(level, slot).map(|v| v as i32),
                time: at.number(time, slot),
                rate,
            },
            Some(status) => InProgress::Refused(status),
            None => InProgress::NotRecorded,
        }
    }

    fn upgrade_cells(&self, tokens: &In<'_>, agency: &AgencyReading) -> [Cell; 7] {
        let all = |text: TextValue, value: Value| {
            [
                Cell::Text(text.clone()),
                Cell::Text(text.clone()),
                Cell::Text(text),
                Cell::Value(value.clone()),
                Cell::Value(value.clone()),
                Cell::Value(value.clone()),
                Cell::Value(value),
            ]
        };
        if !agency.created {
            return all(TextValue::NotApplicable(reason(NO_AGENCY_YET)), Value::NotApplicable(reason(NO_AGENCY_YET)));
        }
        let (token, branch, level, time, rate) = match &agency.upgrade {
            InProgress::NotRecorded => return all(TextValue::NotRecorded(reason(UPGRADE_NOT_RECORDED)), Value::NotRecorded(reason(UPGRADE_NOT_RECORDED))),
            InProgress::Refused(_) => {
                let why = reason("The upgrade in progress could not be identified");
                return all(TextValue::NotRecorded(why.clone()), Value::NotRecorded(why));
            }
            InProgress::None => return all(TextValue::NotApplicable(reason(NO_UPGRADE)), Value::NotApplicable(reason(NO_UPGRADE))),
            InProgress::Upgrade { token, branch, level, time, rate } => (*token, *branch, *level, *time, *rate),
        };
        let spelled = |token: Option<u32>| -> Result<Text, String> {
            let token = token.ok_or_else(|| UPGRADE_KEY_MISSING.to_owned())?;
            let spelling = self.lexicon.spelling(tokens, token)?.ok_or_else(|| UPGRADE_KEY_MISSING.to_owned())?;
            Text::new(spelling).map_err(|_| UPGRADE_KEY_MISSING.to_owned())
        };
        let text = |value: Result<Text, String>| Cell::Text(value.map_or_else(|why| TextValue::NotRecorded(reason(&why)), TextValue::Known));
        let key = spelled(token);
        let name = match &key {
            Ok(key) => self.names.text(key.as_str()),
            Err(why) => TextValue::NotRecorded(reason(why)),
        };
        let cost = match (&self.days, time) {
            (Err(why), _) => Err(why.clone()),
            (Ok(days), Some(time)) => upgrade_days(*days, time).ok_or_else(|| UPGRADE_TIME_MISSING.to_owned()),
            (Ok(_), None) => Err(UPGRADE_TIME_MISSING.to_owned()),
        };
        let progress = match agency.progress_raw.map(|raw| Fixed::new(i128::from(raw), 5)) {
            Some(Ok(days)) => Value::known(days),
            Some(Err(_)) | None => Value::NotRecorded(reason(UPGRADE_NOT_RECORDED)),
        };
        let days_left = match (&cost, agency.progress_raw, &self.daily_rate(rate)) {
            (Err(why), _, _) | (_, _, Err(why)) => Value::NotRecorded(reason(why)),
            (_, None, _) => Value::NotRecorded(reason(UPGRADE_NOT_RECORDED)),
            (_, _, Ok(0)) => Value::NotApplicable(reason(BLOCKED)),
            (Ok(cost), Some(progress), Ok(rate)) => upgrade_days_left(*cost, progress, *rate)
                .map_or_else(|| Value::NotRecorded(reason(DAYS_LEFT_RANGE)), |days| Value::known(Fixed::integer(i128::from(days)))),
        };
        [
            Cell::Text(name),
            text(key),
            text(spelled(branch)),
            int_cell(level, UPGRADE_LEVEL_MISSING),
            Cell::Value(progress),
            Cell::Value(cost.map_or_else(|why| Value::NotRecorded(reason(&why)), |days| Value::known(Fixed::integer(i128::from(days))))),
            Cell::Value(days_left),
        ]
    }

    fn daily_rate(&self, rate: Rate) -> Result<i64, String> {
        let Rate::Read { factory_use, available, shared } = rate else {
            return Err(RATE_NOT_RECORDED.to_owned());
        };
        let factory_use = factory_use.ok_or(FACTORY_USE_MISSING)?;
        let available = available.ok_or(AVAILABLE_MISSING)?;
        let shared = shared.ok_or(SHARED_MISSING)?;
        let bonus = match shared {
            0 => 0,
            _ => self.sharing.clone()?,
        };
        upgrade_daily_rate(factory_use, available, shared, bonus).ok_or_else(|| DAYS_LEFT_RANGE.to_owned())
    }

    fn defense_cell(&self, raw: Option<i64>) -> Cell {
        let Some(raw) = raw else {
            return Cell::Text(TextValue::NotRecorded(reason(DEFENSE_NOT_RECORDED)));
        };
        match self.defense.as_ref().map_err(Clone::clone).and_then(|template| template.format(&self.names, raw)) {
            Ok(rendered) => match Text::new(rendered.as_str()) {
                Ok(text) => Cell::Text(TextValue::Known(text)),
                Err(_) => Cell::Text(TextValue::NotRecorded(reason(DEFENSE_BLANK))),
            },
            Err(why) => Cell::Text(TextValue::NotRecorded(reason(&why))),
        }
    }

    fn read_level(&self, at: &fold::In<'_>, slot: u32) -> (i32, u8) {
        let level = at.number(self.level_fields[0], slot).unwrap_or(0) as i32;
        let status = at.number(self.level_fields[1], slot).unwrap_or(u8::MAX as i64) as u8;
        (level, status)
    }

    fn upgrades_cell(&self, id: u32) -> Cell {
        if let Some(why) = &self.levels_refusal {
            return Cell::Value(Value::NotRecorded(reason(why)));
        }
        let Some(items) = self.levels.get(&id) else {
            return Cell::Value(Value::Zero);
        };
        if items.values().any(|&(_, status)| status != AUTHENTICATED) {
            return Cell::Value(Value::NotRecorded(reason(UNAUTHENTICATED_UPGRADES)));
        }
        if items.keys().enumerate().any(|(at, &ordinal)| ordinal as usize != at) {
            return Cell::Value(Value::NotRecorded(reason(BAD_ORDINALS)));
        }
        let sum: i128 = items.values().map(|&(level, _)| i128::from(level.max(0))).sum();
        Cell::Value(Value::known(Fixed::integer(sum)))
    }

    fn unplaced(&self, holders: &Holders) -> (u32, Option<Reason>) {
        let holding = holders.holding();
        let mut count = 0i64;
        let mut seen: BTreeSet<u32> = BTreeSet::new();
        for (&id, reading) in &self.agencies {
            if !reading.created {
                continue;
            }
            let mut slots = holding.slots_of_id(id).filter(|&s| holding.held(s)).peekable();
            if slots.peek().is_none() {
                count += 1;
            }
            seen.extend(slots);
        }
        for slot in seen {
            let matching = holding
                .ids_of_slot(slot)
                .filter(|id| self.agencies.get(id).is_some_and(|r| r.created))
                .count();
            count += i64::try_from(matching.saturating_sub(1)).unwrap_or(0);
        }
        (u32::try_from(count).unwrap_or(u32::MAX), holding.unresolved().map(|_| reason(UNPLACED_WHY)))
    }

    fn row(&mut self, slot: u32, whole: bool, holders: &Holders, tokens: &In<'_>) {
        let holding = holders.holding();
        let found = holding
            .ids_of_slot(slot)
            .find_map(|id| self.agencies.get(&id).filter(|r| r.created).map(|r| (id, r)))
            .or_else(|| holding.ids_of_slot(slot).find_map(|id| self.agencies.get(&id).map(|r| (id, r))));
        let (Some((id, agency)), Some(country)) = (found, holders.country(slot)) else {
            self.shown.remove(slot);
            return;
        };
        let (name, status) = if agency.created {
            (agency.name.clone(), Cell::Empty)
        } else {
            (self.names.text(DEFAULT_NAME_KEY), Cell::Text(TextValue::Known(Text::new(NOT_CREATED).expect("fixed word"))))
        };
        let values = [
            Cell::Text(name),
            self.upgrades_cell(id),
            self.defense_cell(agency.defense_raw),
            int_cell(agency.active, ACTIVE_NOT_RECORDED),
            int_cell(agency.maximum, MAXIMUM_NOT_RECORDED),
            defense_level_cell(agency.defense_raw),
            status,
        ];
        let values: Vec<Cell> = values.into_iter().chain(self.upgrade_cells(tokens, agency)).collect();
        if whole || !self.shown.has(slot) {
            let mut cells = Vec::with_capacity(FIGURES + values.len());
            cells.extend(country.cells.iter().cloned());
            cells.extend(values);
            self.shown.set(slot, country.key.clone(), cells);
        } else {
            for (offset, cell) in values.into_iter().enumerate() {
                self.shown.set_cell(slot, FIGURES + offset, cell);
            }
        }
    }
}

impl Fold for Agencies {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, agencies, levels, tokens) = (at.input(0), at.input(2), at.input(3), at.input(4));
        self.lexicon.hour(&tokens);
        let tokens_changed = tokens.whole || tokens.moved || !tokens.quiet();
        let rekeyed = held.changed();
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        let mut counted = holding.version() != self.seen;
        self.seen = holding.version();
        let mut all = agencies.whole || agencies.moved || held.renamed();
        if agencies.whole {
            self.agencies = agencies.rows().into_iter().map(|(slot, key)| (key as u32, self.read_agency(&agencies, slot))).collect();
            counted = true;
        } else {
            for &(_, key) in agencies.deleted() {
                let id = key as u32;
                counted |= self.agencies.remove(&id).is_some();
                touched.extend(holding.slots_of_id(id));
            }
            for (slot, key) in agencies.touched() {
                let id = key as u32;
                let reading = self.read_agency(&agencies, slot);
                if self.agencies.insert(id, reading.clone()).as_ref() == Some(&reading) {
                    continue;
                }
                counted = true;
                touched.extend(holding.slots_of_id(id));
            }
        }
        let next_levels_refusal = (!levels.complete()).then(|| levels.refusal());
        let levels_refusal_changed = next_levels_refusal != self.levels_refusal;
        self.levels_refusal = next_levels_refusal;
        if levels.whole || levels.moved {
            self.levels.clear();
            if levels.complete() {
                for (slot, key) in levels.rows() {
                    let country = (key >> 32) as u32;
                    let ordinal = key as u32;
                    let value = self.read_level(&levels, slot);
                    self.levels.entry(country).or_default().insert(ordinal, value);
                }
            }
            all = true;
        } else if levels.complete() {
            for &(_, key) in levels.deleted() {
                let country = (key >> 32) as u32;
                let ordinal = key as u32;
                if let Some(items) = self.levels.get_mut(&country)
                    && items.remove(&ordinal).is_some()
                {
                    if items.is_empty() {
                        self.levels.remove(&country);
                    }
                    touched.extend(holding.slots_of_id(country));
                }
            }
            for (slot, key) in levels.touched() {
                let country = (key >> 32) as u32;
                let ordinal = key as u32;
                let value = self.read_level(&levels, slot);
                let items = self.levels.entry(country).or_default();
                if items.insert(ordinal, value) != Some(value) {
                    touched.extend(holding.slots_of_id(country));
                }
            }
        }
        if levels_refusal_changed || tokens_changed {
            all = true;
        }
        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!agencies.complete()).then(|| agencies.refused("Intelligence agencies are")));
        if let Some(why) = why {
            if !self.refused || agencies.moved || holders.moved {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(Arc::from(why)));
                self.refused = true;
                self.unplaced = None;
            }
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            all = true;
            counted = true;
        }
        if counted || self.unplaced.is_none() {
            let (unplaced, refused) = self.unplaced(held);
            self.shown.populate(Population { refused: refused.clone(), unplaced, breakdown: None });
            self.unplaced = Some((unplaced, refused));
        }
        if all {
            touched.extend(self.shown.ids());
            touched.extend(self.agencies.keys().flat_map(|&id| holding.slots_of_id(id)));
        }
        touched.extend(rekeyed);
        for slot in touched {
            self.row(slot, all || rekeyed.contains(&slot), held, &tokens);
        }
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        let (days, sharing) = (self.days.clone(), self.sharing.clone());
        *self = Agencies::new(Arc::clone(&self.names));
        (self.days, self.sharing) = (days, sharing);
        shown.clear();
        shown.populate(Population::default());
        shown.refuse(Some(Arc::from(why)));
        self.shown = shown;
        self.refused = true;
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
