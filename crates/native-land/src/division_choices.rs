use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::banked::Banked;
use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::Facts;
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use game_model::division_career::{HISTORY_AWARDS, HISTORY_CAREER, HISTORY_SUMMARY, enemy_killed_men, history_division, history_list, history_ordinal, manpower_sum, unidentified_awards};
use replay_data::rows::{DivisionEventRow, DivisionManpowerContributor, NameOperands, TableId};
use views::{Beside, Choices, Followed, OptionKind, OptionSpec, Unset};
use widget_data::model::{Cell, Codec, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Fixed, Format, Text, TextValue, Value};

use crate::division_log::event_status;
use crate::division_name;
use crate::template::{self, ICON_FIELDS, NAME_FIELDS, NO_TEMPLATE};

pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country that last owned the division (its expeditionary owner when lent)").label("Country");
pub const FLAG: ColumnSpec = ColumnSpec::new("flag", CellKind::Art, "The flag of the country that last owned the division").label("Flag");
pub const TEMPLATE: ColumnSpec = ColumnSpec::new("template", CellKind::Text, "The division's template name").label("Template");
pub const SERVING: ColumnSpec = ColumnSpec::new("serving", CellKind::Value, "1 while the division is active on the map, 0 once removed or no longer observed").label("Active");
pub const REMOVED: ColumnSpec = ColumnSpec::new("removed", CellKind::Text, "Why the division left service when removed, or not applicable while active").label("Status");
pub const LAST_SEEN: ColumnSpec = ColumnSpec::new("last-seen", CellKind::Value, "The last game hour a removed division was observed on the map; not applicable while active").label("Last Seen");
pub const MEDALS: ColumnSpec = ColumnSpec::new("medals", CellKind::Value, "The division's recorded medal total").label("Medals").unit("Medals");
pub const EXPERIENCE: ColumnSpec = ColumnSpec::new("experience", CellKind::Value, "Manpower-normalised division experience, fixed-point with five decimals").label("Experience").decimals(5);
pub const LEVEL: ColumnSpec = ColumnSpec::new("level", CellKind::Value, "Zero-based experience level from NMilitary.UNIT_EXP_LEVELS").label("Level");
pub const LEVEL_NAME: ColumnSpec = ColumnSpec::new("level-name", CellKind::Text, "The division's in-game experience level name").label("Experience Level");
pub const CASUALTIES: ColumnSpec = ColumnSpec::new("casualties", CellKind::Value, "Casualties taken by the division as shown on its panel").label("Casualties").unit("Casualties");
pub const KILLED: ColumnSpec = ColumnSpec::new("enemy-killed", CellKind::Value, "Enemy men killed by the division in recorded battles since the branch began, across loads, rounded to whole men: DivisionKills.killed_raw of this run added to what earlier runs handed over at each carried join, at least when a join missed hours").label("Kills").unit("Casualties");
pub const AWARDS: ColumnSpec = ColumnSpec::new("awards", CellKind::Text, "Summary of the division's identified medals and counts").label("Honours");
pub const RECORD: ColumnSpec = ColumnSpec::new("record", CellKind::Value, "How many entries the game keeps in the division's career and award history").label("Record Entries");

pub const COLUMNS: [ColumnSpec; 16] = [NAME, ART, COUNTRY, FLAG, TEMPLATE, SERVING, REMOVED, LAST_SEEN, MEDALS, EXPERIENCE, LEVEL, LEVEL_NAME, CASUALTIES, KILLED, AWARDS, RECORD];

pub static DIVISION_CHOICES_DESC: Descriptor = Descriptor {
    name: "land.division-choices",
    version: 3,
    title: "Division choices",
    shape: Shape::Table,
    key: "One row per revealed division observed up to this hour in the branch, keyed by its recorded 64-bit id, carrying its latest name, counter, country, active status and service summary figures",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while Divisions is not complete or who holds each tag is not known; missing DivisionStatus, DivisionHistory, DivisionLandInputs, DivisionKills, templates or lexical tokens withhold only the affected cells",
};

const LINKS: usize = 2;
const DIVISIONS: usize = 3;
const STATUS: usize = 4;
const LAND_INPUTS: usize = 5;
const HISTORY: usize = 6;
const KILLS: usize = 7;
const TEMPLATES: usize = 8;
const ICONS: usize = 9;
const EVENTS: usize = 10;
const LEXICAL: usize = 11;

const DIVISION_FIELDS: [&str; 4] = ["roster_owner", "expeditionary_owner", "template", "reveal_skip"];
const STATUS_FIELDS: [&str; 4] = ["name", "naming", "experience", "career_counter"];
const HISTORY_FIELDS: [&str; 6] = ["available", "reason", "amount", "medal_token", "medal_definition", "medal_enabled"];
const KILL_FIELDS: [&str; 2] = ["killed_raw", "incomplete_from"];
const EVENT_FIELDS: [&str; 2] = ["disposition", "cause"];

pub static DATASET: Dataset = Dataset {
    descriptor: &DIVISION_CHOICES_DESC,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
        Input { table: TableId::Divisions, columns: &DIVISION_FIELDS, keyed: true },
        Input { table: TableId::DivisionStatus, columns: &STATUS_FIELDS, keyed: true },
        Input { table: TableId::DivisionLandInputs, columns: &["manpower"], keyed: true },
        Input { table: TableId::DivisionHistory, columns: &HISTORY_FIELDS, keyed: false },
        Input { table: TableId::DivisionKills, columns: &KILL_FIELDS, keyed: true },
        Input { table: TableId::DivisionTemplates, columns: &NAME_FIELDS, keyed: true },
        Input { table: TableId::DivisionTemplateIcons, columns: &ICON_FIELDS, keyed: true },
        Input { table: TableId::DivisionEvents, columns: &EVENT_FIELDS, keyed: false },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(DivisionChoices::with_definitions(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

pub static DIVISION_CHOICES: Choices = Choices {
    dataset: &DIVISION_CHOICES_DESC,
    key: "",
    label: NAME.key,
    art: Some(ART.key),
    group: Some(COUNTRY.key),
    choose: "Choose A Division",
    find: "Find A Division",
    every: None,
    unset: Unset::Lead(most_decorated_of),
};

pub const NO_DIVISIONS: &str = "This country has no divisions at this hour";

pub fn most_decorated_of(country: &str, state: &State, _: &Beside<'_>) -> Result<Followed<Vec<String>>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let t = &state.table;
    let (Some(country_c), Some(medals_c)) = (t.column(COUNTRY.key), t.column(MEDALS.key)) else { return Ok(Followed::Row(Vec::new())) };
    let base = |tag: &str| tag.split_once('#').map_or(tag, |(tag, _)| tag).to_owned();
    let wanted = base(country);
    let own: Vec<usize> = (0..t.len()).filter(|&row| matches!(t.cell(row, country_c), Cell::Text(TextValue::Known(tag)) if base(tag.as_str()) == wanted)).collect();
    if own.is_empty() {
        return Ok(Followed::Absent(widget_data::body::Why::sentence(NO_DIVISIONS)));
    }
    let whole = |row: usize, column: Option<usize>| column.and_then(|c| t.cell(row, c).value().and_then(Value::measured)).map(|figure| figure.trunc());
    let (serving_c, record_c) = (t.column(SERVING.key), t.column(RECORD.key));
    let rank = |row: usize| Some((whole(row, Some(medals_c))?, whole(row, serving_c) == Some(1), whole(row, record_c).unwrap_or(0)));
    let most = own.into_iter().filter_map(|row| Some((rank(row)?, row))).max_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    Ok(Followed::Row(most.map(|(_, row)| t.rows()[row].key.as_str().to_owned()).into_iter().collect()))
}

pub const DIVISION_OPTION: OptionSpec = OptionSpec {
    name: "division",
    label: "Division",
    kind: OptionKind::Row(&DIVISION_CHOICES),
};

const ACTIVE_STATUS: &str = "Division is active on the map";
const REMOVED_UNKNOWN: &str = "Division is no longer on the map; removal cause was not recorded";
const NO_OWNER: &str = "This division's country is not known at this hour";
const CASUALTIES_MISSING: &str = "The division's casualties taken were not recorded at this hour";
const EXPERIENCE_MISSING: &str = "The division's experience was not recorded at this hour";
const MANPOWER_MISSING: &str = "The division's manpower was not recorded at this hour";
const HISTORY_UNREAD: &str = "The division's history was not read at this hour";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActiveDivision {
    owner: u32,
    template: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SummaryMedals {
    Held(i64),
    Refused(Arc<str>),
}

type AwardEntry = (Option<i32>, Option<i32>);

#[derive(Clone, Debug, PartialEq)]
struct Remembered {
    name: TextValue,
    art: Cell,
    country: TextValue,
    flag: Cell,
    template: TextValue,
    serving: i64,
    removed: TextValue,
    last_seen: Value,
    medals: Value,
    experience: Value,
    level: Value,
    level_name: TextValue,
    casualties: Value,
    killed: Value,
    awards: TextValue,
    record: Value,
}

impl Remembered {
    fn cells(&self) -> Vec<Cell> {
        vec![
            Cell::Text(self.name.clone()),
            self.art.clone(),
            Cell::Text(self.country.clone()),
            self.flag.clone(),
            Cell::Text(self.template.clone()),
            Cell::Value(Value::known(Fixed::integer(i128::from(self.serving)))),
            Cell::Text(self.removed.clone()),
            Cell::Value(self.last_seen.clone()),
            Cell::Value(self.medals.clone()),
            Cell::Value(self.experience.clone()),
            Cell::Value(self.level.clone()),
            Cell::Text(self.level_name.clone()),
            Cell::Value(self.casualties.clone()),
            Cell::Value(self.killed.clone()),
            Cell::Text(self.awards.clone()),
            Cell::Value(self.record.clone()),
        ]
    }
}

pub const MISSED_AT_LOAD: &str = "Kills in hours the recording missed at a load are not counted";

type KillBank = Banked<u64, 2>;

fn kills_of(kills: &In<'_>, columns: [usize; 2], slot: u32) -> [i64; 2] {
    [kills.number(columns[0], slot).unwrap_or(0), i64::from(kills.number(columns[1], slot).is_some())]
}

fn killed(bank: &KillBank, kills: &In<'_>, columns: [usize; 2], id: u64) -> Value {
    if !kills.complete() {
        return Value::NotRecorded(reason(&kills.refused("Enemy killed is")));
    }
    let now = kills.find(u128::from(id)).map_or([0; 2], |slot| kills_of(kills, columns, slot));
    match bank.total(&id, now) {
        [_, unknown] if unknown > 0 => Value::NotRecorded(reason(game_model::division_career::KILLS_UNKNOWN)),
        [raw, _] => bank.value(Fixed::integer(i128::from(enemy_killed_men(raw))), &reason(MISSED_AT_LOAD)),
    }
}

const SCALARS: u8 = handover::OWN;
const ACTIVE: u8 = handover::OWN + 1;
const MEDALS_PART: u8 = handover::OWN + 2;
const AWARDS_PART: u8 = handover::OWN + 3;
const REMOVALS: u8 = handover::OWN + 4;
const REMEMBERED: u8 = handover::OWN + 5;
const BANK: u8 = handover::OWN + 6;
const DEAD_KEYED: u8 = handover::OWN + 9;
const REFUSED_ALIVE: u8 = handover::OWN + 10;
const UNREAD_HISTORY: u8 = handover::OWN + 11;
const CAREER_PART: u8 = handover::OWN + 12;

fn put_active(div: &ActiveDivision, w: &mut Writer) {
    w.u64(u64::from(div.owner));
    w.u64(div.template);
}

fn active_of(r: &mut Reader<'_>) -> Result<ActiveDivision, CodecError> {
    let owner = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
    Ok(ActiveDivision { owner, template: r.u64()? })
}

fn put_medals(medals: &SummaryMedals, w: &mut Writer) {
    match medals {
        SummaryMedals::Held(amount) => {
            w.u8(0);
            w.i64(*amount);
        }
        SummaryMedals::Refused(why) => {
            w.u8(1);
            w.str(why);
        }
    }
}

fn medals_of(r: &mut Reader<'_>) -> Result<SummaryMedals, CodecError> {
    Ok(match r.u8()? {
        0 => SummaryMedals::Held(r.i64()?),
        1 => SummaryMedals::Refused(r.str()?),
        tag => return Err(CodecError::BadTag(tag)),
    })
}

fn put_i32(w: &mut Writer, value: &i32) {
    w.i64(i64::from(*value));
}

fn i32_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

fn put_awards(awards: &BTreeMap<u32, AwardEntry>, w: &mut Writer) {
    w.usize(awards.len());
    for (&ordinal, (token, definition)) in awards {
        w.u64(u64::from(ordinal));
        w.opt(token, put_i32);
        w.opt(definition, put_i32);
    }
}

fn put_career(career: &BTreeSet<u32>, w: &mut Writer) {
    w.usize(career.len());
    for &ordinal in career {
        w.u64(u64::from(ordinal));
    }
}

fn career_of(r: &mut Reader<'_>) -> Result<BTreeSet<u32>, CodecError> {
    let entries = r.list(|r| u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber))?;
    Ok(entries.into_iter().collect())
}

fn awards_of(r: &mut Reader<'_>) -> Result<BTreeMap<u32, AwardEntry>, CodecError> {
    let entries = r.list(|r| {
        let ordinal = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
        let token = r.opt(i32_of)?;
        let definition = r.opt(i32_of)?;
        Ok((ordinal, (token, definition)))
    })?;
    Ok(entries.into_iter().collect())
}

fn put_removal(removal: &TextValue, w: &mut Writer) {
    removal.encode(w);
}

fn put_name_key(key: &NameKey, w: &mut Writer) {
    key.put(w);
}

fn name_key_of(r: &mut Reader<'_>) -> Result<NameKey, CodecError> {
    NameKey::take(r)
}

fn removal_of(r: &mut Reader<'_>) -> Result<TextValue, CodecError> {
    TextValue::decode(r)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct EncodedRemembered {
    serving: i64,
    raw: Box<[u8]>,
}

impl EncodedRemembered {
    fn encode(row: &Remembered) -> Self {
        let mut w = Writer::default();
        put_remembered_fields(row, &mut w);
        Self { serving: row.serving, raw: w.bytes.into_boxed_slice() }
    }

    fn decode(&self) -> Remembered {
        let mut r = Reader::new(&self.raw);
        remembered_fields_of(&mut r).expect("encoded remembered division is valid")
    }
}

fn put_remembered_fields(row: &Remembered, w: &mut Writer) {
    row.name.encode(w);
    row.art.encode(w);
    row.country.encode(w);
    row.flag.encode(w);
    row.template.encode(w);
    w.i64(row.serving);
    row.removed.encode(w);
    row.last_seen.encode(w);
    row.medals.encode(w);
    row.experience.encode(w);
    row.level.encode(w);
    row.level_name.encode(w);
    row.casualties.encode(w);
    row.killed.encode(w);
    row.awards.encode(w);
    row.record.encode(w);
}

fn remembered_fields_of(r: &mut Reader<'_>) -> Result<Remembered, CodecError> {
    Ok(Remembered {
        name: TextValue::decode(r)?,
        art: Cell::decode(r)?,
        country: TextValue::decode(r)?,
        flag: Cell::decode(r)?,
        template: TextValue::decode(r)?,
        serving: r.i64()?,
        removed: TextValue::decode(r)?,
        last_seen: Value::decode(r)?,
        medals: Value::decode(r)?,
        experience: Value::decode(r)?,
        level: Value::decode(r)?,
        level_name: TextValue::decode(r)?,
        casualties: Value::decode(r)?,
        killed: Value::decode(r)?,
        awards: TextValue::decode(r)?,
        record: Value::decode(r)?,
    })
}

fn put_remembered(row: &EncodedRemembered, w: &mut Writer) {
    w.bytes.extend_from_slice(&row.raw);
}

fn remembered_of(r: &mut Reader<'_>) -> Result<EncodedRemembered, CodecError> {
    let row = remembered_fields_of(r)?;
    Ok(EncodedRemembered::encode(&row))
}

pub struct DivisionChoices {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<u64>,
    active: Kept<u64, ActiveDivision>,
    by_template: HashMap<u64, BTreeSet<u64>>,
    medals: Kept<u64, SummaryMedals>,
    awards: Kept<u64, BTreeMap<u32, AwardEntry>>,
    career: Kept<u64, BTreeSet<u32>>,
    removals: Kept<u64, TextValue>,
    remembered: Kept<u64, EncodedRemembered>,
    link: usize,
    division: [usize; 4],
    status: [usize; 4],
    manpower: usize,
    history: [usize; 6],
    kills: [usize; 2],
    bank: KillBank,
    template: [usize; 2],
    icon: [usize; 3],
    event: [usize; 2],
    literal: usize,
    refused: bool,
    seen: u64,
    last_lit_hour: Option<i32>,
    told: handover::Scalars,
    keyed: Keyed,
    dead_keyed: Kept<u64, NameKey>,
    kept_refused: bool,
    unread_divisions: bool,
    unread_history: bool,
    kept_history: bool,
}

const TEMPLATE_NAMED: u8 = 0;
const TEMPLATE_UNREAD: u8 = 1;
const NO_ICON: u8 = 0;
const NO_FLAG: u8 = 0;
const NO_TAG: u8 = 0;
const AWARDS_HELD: u8 = 0;
const AWARDS_UNREAD: u8 = 1;

fn name_fallback(template: &TextValue, id: u64) -> Option<String> {
    Some(match template.text() {
        Some(t) => format!("{} (#{id})", t.as_str()),
        None => format!("Division #{id}"),
    })
}

fn icon_art(key: &NameKey) -> Option<Cell> {
    match key.list() {
        [NameKey::Code(NO_ICON)] => Some(Cell::Empty),
        [NameKey::Id(priority), NameKey::Bytes(unit), NameKey::Id(custom)] => Some(template::counter(*priority as i64, unit, *custom as i64).map_or(Cell::Empty, Cell::Art)),
        _ => None,
    }
}

fn reading(key: &NameKey) -> Option<Result<i64, String>> {
    match key {
        NameKey::Id(value) => Some(Ok(*value as i64)),
        NameKey::Recorded(why) => Some(Err(why.to_string())),
        _ => None,
    }
}

fn awards_unread(why: &str) -> NameKey {
    NameKey::List(vec![NameKey::Code(AWARDS_UNREAD), NameKey::Recorded(Arc::from(why))])
}

fn awards_text(names: &Names, key: &NameKey) -> Option<TextValue> {
    let (total, held) = match key.list() {
        [NameKey::Code(AWARDS_UNREAD), NameKey::Recorded(why)] => return Some(TextValue::NotRecorded(reason(why))),
        [NameKey::Code(AWARDS_HELD), NameKey::Id(total), NameKey::List(held)] => (*total as i64, held),
        _ => return None,
    };
    if total <= 0 {
        return Some(template::known("No Medals"));
    }
    let mut parts: Vec<String> = Vec::new();
    let mut partial_why: Option<String> = None;
    let mut identified = 0u32;
    for entry in held {
        let [award, NameKey::Id(count)] = entry.list() else { return None };
        let count = u32::try_from(*count).ok()?;
        identified = identified.saturating_add(count);
        let label = match award {
            NameKey::Spelling(spelling) => match names.text(spelling) {
                TextValue::Known(t) => t.as_str().to_owned(),
                TextValue::Partial { text, reason, .. } => {
                    partial_why.get_or_insert_with(|| reason.as_str().to_owned());
                    text.as_str().to_owned()
                }
                TextValue::NotRecorded(r) | TextValue::NotApplicable(r) | TextValue::Pending(r) => {
                    partial_why.get_or_insert_with(|| r.as_str().to_owned());
                    spelling.to_string()
                }
            },
            NameKey::List(unread) => {
                let [NameKey::Recorded(why), NameKey::Id(token)] = unread.as_slice() else { return None };
                partial_why.get_or_insert_with(|| why.to_string());
                format!("Medal #{token}")
            }
            _ => return None,
        };
        if count > 1 {
            parts.push(format!("{label} \u{00d7}{count}"));
        } else {
            parts.push(label);
        }
    }
    if let Some(rest) = i32::try_from(total).ok().and_then(|t| unidentified_awards(t, identified)) {
        partial_why.get_or_insert_with(|| "Some awards in the recorded medal total could not be identified".to_owned());
        parts.push(format!("{rest} unidentified"));
    }
    if parts.is_empty() {
        return Some(TextValue::NotRecorded(reason(partial_why.as_deref().unwrap_or("Medal details were not recorded"))));
    }
    let joined = parts.join(", ");
    Some(match (Text::new(joined), partial_why) {
        (Ok(text), None) => TextValue::Known(text),
        (Ok(text), Some(why)) => TextValue::Partial { text, reason: reason(&why), bound: widget_data::Bound::Partial },
        (Err(_), why) => TextValue::NotRecorded(reason(why.as_deref().unwrap_or("Medal summary is blank"))),
    })
}

pub fn named(facts: &Facts, row: &str, key: Option<&NameKey>, asked: i32) -> Option<Named> {
    let (names, definitions) = (&*facts.names, &*facts.definitions);
    let id: u64 = row.parse().ok()?;
    let (army, template_key, icon, flag, level_name, awards) = match key?.list() {
        [army, template_key, icon, flag, level_key, awards] => {
            let level_name = match level_key {
                NameKey::Id(level) => names.text(&game_model::division_career::experience_level_key(i32::try_from(*level).ok()?)),
                NameKey::Recorded(why) => TextValue::NotRecorded(reason(why)),
                _ => return None,
            };
            (army, template_key, icon, flag, level_name, awards)
        }
        [army, template_key, icon, flag, experience, manpower, awards] => {
            let manpower = reading(manpower)?.and_then(|men| i32::try_from(men).map_err(|_| "Division manpower is out of range".to_owned()));
            let (_, _, level_name) = division_name::resolve_experience(reading(experience)?, manpower, definitions, names);
            (army, template_key, icon, flag, level_name, awards)
        }
        _ => return None,
    };
    let template_name = match template_key.list() {
        [NameKey::Code(TEMPLATE_NAMED), tag, NameKey::Bytes(name), NameKey::Bytes(key)] => template::name(names, tag.text(), Some(&**name), Some(&**key)),
        [NameKey::Code(TEMPLATE_UNREAD), NameKey::Recorded(why)] => TextValue::NotRecorded(reason(why)),
        _ => return None,
    };
    let name = division_name::text_or_partial(division_name::army_name(definitions, division_name::ArmyName::of_key(army)?), || name_fallback(&template_name, id));
    let flag = match flag {
        NameKey::Code(NO_FLAG) => Cell::Empty,
        NameKey::Recorded(tag) => {
            let [_, _, art] = facts.identities.at(tag, asked).cells();
            art
        }
        _ => return None,
    };
    Some(Named::Cells(vec![Cell::Text(name), icon_art(icon)?, flag, Cell::Text(template_name), Cell::Text(level_name), Cell::Text(awards_text(names, awards)?)]))
}

impl DivisionChoices {
    pub fn with_definitions(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let columns = COLUMNS
            .iter()
            .map(|c| match c.key {
                "experience" => Column::new(c.key, c.label).format(Format::Amount),
                _ if matches!(c.kind, CellKind::Value) => Column::new(c.key, c.label).format(Format::Integer),
                _ => Column::new(c.key, c.label),
            })
            .collect();
        Self {
            names,
            definitions,
            shown: Shown::compact(columns),
            active: Kept::new(),
            by_template: HashMap::new(),
            medals: Kept::new(),
            awards: Kept::new(),
            career: Kept::new(),
            removals: Kept::new(),
            remembered: Kept::new(),
            link: fold::column(TableId::CountryLinks, "canonical_slot"),
            division: DIVISION_FIELDS.map(|f| fold::column(TableId::Divisions, f)),
            status: STATUS_FIELDS.map(|f| fold::column(TableId::DivisionStatus, f)),
            manpower: fold::column(TableId::DivisionLandInputs, "manpower"),
            history: HISTORY_FIELDS.map(|f| fold::column(TableId::DivisionHistory, f)),
            kills: KILL_FIELDS.map(|f| fold::column(TableId::DivisionKills, f)),
            bank: KillBank::default(),
            template: NAME_FIELDS.map(|f| fold::column(TableId::DivisionTemplates, f)),
            icon: ICON_FIELDS.map(|f| fold::column(TableId::DivisionTemplateIcons, f)),
            event: EVENT_FIELDS.map(|f| fold::column(TableId::DivisionEvents, f)),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            refused: false,
            seen: u64::MAX,
            last_lit_hour: None,
            told: handover::Scalars::default(),
            keyed: Keyed::default(),
            dead_keyed: Kept::new(),
            kept_refused: false,
            unread_divisions: false,
            unread_history: false,
            kept_history: false,
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.bool(self.refused);
            w.opt(&self.last_lit_hour, put_i32);
        })
    }

    fn refused_alive_blob(&self) -> Vec<u8> {
        let alive: Vec<(u64, &EncodedRemembered, Option<std::borrow::Cow<'_, [u8]>>)> = self
            .remembered
            .iter()
            .filter(|(_, r)| r.serving != 0)
            .map(|(&id, r)| (id, r, self.keyed.get_bytes(&RowKey::new(id.to_string()))))
            .collect();
        handover::bytes(|w| {
            w.opt(&self.last_lit_hour, put_i32);
            w.usize(alive.len());
            for (id, r, key) in alive {
                w.u64(id);
                put_remembered(r, w);
                w.opt(&key, |w, k| w.bytes.extend_from_slice(k.as_ref()));
            }
            w.usize(self.active.len());
            for (&id, div) in self.active.iter() {
                w.u64(id);
                put_active(div, w);
            }
        })
    }

    fn unread_history_blob(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.usize(self.medals.len());
            for (&id, m) in self.medals.iter() {
                w.u64(id);
                put_medals(m, w);
            }
            w.usize(self.awards.len());
            for (&id, a) in self.awards.iter() {
                w.u64(id);
                put_awards(a, w);
            }
            w.usize(self.career.len());
            for (&id, c) in self.career.iter() {
                w.u64(id);
                put_career(c, w);
            }
        })
    }

    fn settle_kept(&mut self) {
        self.active.settle();
        self.medals.settle();
        self.awards.settle();
        self.career.settle();
        self.removals.settle();
        self.remembered.settle();
        self.bank.settle();
        self.keyed.settle();
        self.dead_keyed.settle();
    }

    fn read_division(&self, table: &In<'_>, slot: u32) -> Option<ActiveDivision> {
        if table.number(self.division[3], slot).unwrap_or(0) != 0 {
            return None;
        }
        let roster = table.number(self.division[0], slot).unwrap_or(0);
        let expeditionary = table.number(self.division[1], slot).unwrap_or(0);
        let owner = u32::try_from(if i32::try_from(expeditionary).unwrap_or(0) > 0 { expeditionary } else { roster }).unwrap_or(0);
        let template = u64::try_from(table.number(self.division[2], slot).unwrap_or(0)).unwrap_or(0);
        Some(ActiveDivision { owner, template })
    }

    fn read_summary(&self, table: &In<'_>, slot: u32) -> SummaryMedals {
        if table.number(self.history[0], slot).unwrap_or(0) == 0 {
            let why = table
                .text(self.history[1], slot)
                .map(String::from_utf8_lossy)
                .filter(|w| !w.is_empty())
                .map_or_else(|| "The game gave no history for this division".to_owned(), |w| w.into_owned());
            return SummaryMedals::Refused(Arc::from(why));
        }
        SummaryMedals::Held(table.number(self.history[2], slot).unwrap_or(0))
    }

    fn read_award(&self, table: &In<'_>, slot: u32) -> Option<AwardEntry> {
        if table.number(self.history[5], slot).unwrap_or(0) == 0 {
            return None;
        }
        let token = table.number(self.history[3], slot).and_then(|v| i32::try_from(v).ok());
        let def = table.number(self.history[4], slot).and_then(|v| i32::try_from(v).ok());
        Some((token, def))
    }

    fn set_active(&mut self, id: u64, next: Option<ActiveDivision>) -> bool {
        let old = self.active.get(&id).copied();
        if old == next {
            return false;
        }
        match next {
            Some(div) => self.active.insert(id, div),
            None => self.active.remove(&id),
        };
        if let Some(prev) = old
            && let Some(set) = self.by_template.get_mut(&prev.template)
        {
            set.remove(&id);
            if set.is_empty() {
                self.by_template.remove(&prev.template);
            }
        }
        if let Some(div) = next {
            self.by_template.entry(div.template).or_default().insert(id);
            if self.remembered.get(&id).is_some_and(|row| row.serving == 0) {
                self.removals.remove(&id);
            }
        }
        true
    }

    fn set_summary(&mut self, id: u64, next: Option<SummaryMedals>) -> bool {
        match next {
            Some(m) => {
                if self.medals.get(&id) == Some(&m) {
                    return false;
                }
                self.medals.insert(id, m);
                true
            }
            None => self.medals.remove(&id).is_some(),
        }
    }

    fn set_career(&mut self, id: u64, ordinal: u32, held: bool) -> bool {
        if held {
            return self.career.get_or_insert_with(id, BTreeSet::new).insert(ordinal);
        }
        let Some(entries) = self.career.get_mut(&id) else { return false };
        let removed = entries.remove(&ordinal);
        if entries.is_empty() {
            self.career.remove(&id);
        }
        removed
    }

    fn set_award(&mut self, id: u64, ordinal: u32, next: Option<AwardEntry>) -> bool {
        match next {
            Some(entry) => {
                if self.awards.get(&id).and_then(|map| map.get(&ordinal)) == Some(&entry) {
                    return false;
                }
                self.awards.get_or_insert_with(id, BTreeMap::new).insert(ordinal, entry);
                true
            }
            None => {
                if !self.awards.get(&id).is_some_and(|map| map.contains_key(&ordinal)) {
                    return false;
                }
                let Some(map) = self.awards.get_mut(&id) else { return false };
                map.remove(&ordinal);
                if map.is_empty() {
                    self.awards.remove(&id);
                }
                true
            }
        }
    }

    fn resolve_owner<'a>(&self, owner: u32, links: &In<'_>, held: &'a Holders) -> Option<(u32, &'a dataset::fold::Country)> {
        let holding = held.holding();
        if let Some(found) = holding.slots_of_id(owner).filter(|&slot| holding.held(slot)).find_map(|slot| Some((slot, held.country(slot)?))) {
            return Some(found);
        }
        if links.complete()
            && let Some(row) = links.find(u128::from(owner))
            && let Some(slot) = links.number(self.link, row).and_then(|s| u32::try_from(s).ok())
            && holding.held(slot)
            && let Some(country) = held.country(slot)
        {
            return Some((slot, country));
        }
        None
    }

    fn awards_key(&self, id: u64, total: i64, lexical: &In<'_>) -> NameKey {
        let mut grouped: BTreeMap<(Option<i32>, i32), u32> = BTreeMap::new();
        let mut order: Vec<(Option<i32>, i32)> = Vec::new();
        if let Some(entries) = self.awards.get(&id).filter(|_| total > 0) {
            for &(token, def) in entries.values() {
                let Some(token) = token else { continue };
                let key = (def, token);
                let count = grouped.entry(key).or_insert(0);
                if *count == 0 {
                    order.push(key);
                }
                *count = count.saturating_add(1);
            }
        }
        let held = order
            .into_iter()
            .map(|key| {
                let token = key.1 as u32;
                let award = match template::literal(lexical, self.literal, token) {
                    Ok(spelling) => NameKey::Spelling(Arc::from(spelling)),
                    Err(why) => NameKey::List(vec![NameKey::Recorded(Arc::from(why)), NameKey::Id(u64::from(token))]),
                };
                NameKey::List(vec![award, NameKey::Id(u64::from(grouped[&key]))])
            })
            .collect();
        NameKey::List(vec![NameKey::Code(AWARDS_HELD), NameKey::Id(total as u64), NameKey::List(held)])
    }

    fn update_row(&mut self, id: u64, held: &Holders, at: &Hour<'_>, force_write: bool) {
        let Some(active) = self.active.get(&id).copied() else {
            let Some(prev_enc) = self.remembered.get(&id) else {
                return;
            };
            let mut prev = prev_enc.decode();
            let removed = self.removals.get(&id).cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(REMOVED_UNKNOWN)));
            let last_seen = if prev.serving != 0 {
                match self.last_lit_hour {
                    Some(h) => Value::known(Fixed::integer(i128::from(h))),
                    None => Value::known(Fixed::integer(i128::from(at.hour))),
                }
            } else {
                prev.last_seen.clone()
            };
            let kills = at.input(KILLS);
            let killed = match &prev.killed {
                Value::NotRecorded(_) if kills.complete() => killed(&self.bank, &kills, self.kills, id),
                held => held.clone(),
            };
            let changed = prev.serving != 0 || prev.removed != removed || prev.last_seen != last_seen || prev.killed != killed;
            if changed {
                prev.serving = 0;
                prev.removed = removed;
                prev.last_seen = last_seen;
                prev.killed = killed;
                self.remembered.insert(id, EncodedRemembered::encode(&prev));
            }
            let row = RowKey::new(id.to_string());
            if let Some(key) = self.keyed.get(&row)
                && self.dead_keyed.get(&id) != Some(&key)
            {
                self.dead_keyed.insert(id, key);
            }
            if changed || force_write {
                self.shown.set(id, row, prev.cells());
            }
            return;
        };
        let (links, status, land_inputs, history, kills, templates, icons, lexical) = (
            at.input(LINKS),
            at.input(STATUS),
            at.input(LAND_INPUTS),
            at.input(HISTORY),
            at.input(KILLS),
            at.input(TEMPLATES),
            at.input(ICONS),
            at.input(LEXICAL),
        );
        let placed = self.resolve_owner(active.owner, &links, held);
        let (country, flag, owner_tag, flag_key) = match placed {
            Some((slot, country)) => (
                match &country.cells[3] {
                    Cell::Text(tv) => tv.clone(),
                    _ => TextValue::NotRecorded(reason(NO_OWNER)),
                },
                country.cells[2].clone(),
                template::tag(held, slot),
                match country.key.as_str().split_once('#') {
                    Some((tag, _)) if !tag.is_empty() => NameKey::Recorded(Arc::from(tag)),
                    _ => NameKey::Code(NO_FLAG),
                },
            ),
            None => (TextValue::NotRecorded(reason(NO_OWNER)), Cell::Empty, None, NameKey::Code(NO_FLAG)),
        };
        let unread_template = |why: &str| (TextValue::NotRecorded(reason(why)), NameKey::List(vec![NameKey::Code(TEMPLATE_UNREAD), NameKey::Recorded(Arc::from(why))]));
        let (template_name, template_key) = match templates.find(u128::from(active.template)).filter(|_| templates.complete()) {
            Some(slot) => {
                let (name, key) = (templates.text(self.template[0], slot), templates.text(self.template[1], slot));
                let tag = owner_tag.map_or(NameKey::Code(NO_TAG), |tag| NameKey::Recorded(Arc::from(tag)));
                let template_key = NameKey::List(vec![NameKey::Code(TEMPLATE_NAMED), tag, NameKey::Bytes(name.unwrap_or_default().into()), NameKey::Bytes(key.unwrap_or_default().into())]);
                (template::name(&self.names, owner_tag, name, key), template_key)
            }
            None if templates.complete() => unread_template(NO_TEMPLATE),
            None => unread_template(&templates.refused("The division's template is")),
        };
        let icon_key = icons.find(u128::from(active.template)).filter(|_| icons.complete()).map_or(NameKey::List(vec![NameKey::Code(NO_ICON)]), |slot| {
            NameKey::List(vec![
                NameKey::Id(icons.number(self.icon[0], slot).unwrap_or(0) as u64),
                NameKey::Bytes(icons.text(self.icon[1], slot).unwrap_or_default().into()),
                NameKey::Id(icons.number(self.icon[2], slot).unwrap_or(-1) as u64),
            ])
        });
        let art = icon_art(&icon_key).unwrap_or(Cell::Empty);

        let status_slot = status.find(u128::from(id)).filter(|&slot| status.witnessed(slot));
        let army = match status_slot {
            Some(slot) => division_name::army_name_of(id, status.opaque::<Option<Vec<u8>>>(self.status[0], slot), status.opaque::<Option<NameOperands>>(self.status[1], slot)),
            None => division_name::ArmyName::Resolved(Err(if status.complete() {
                "The division's status was not read at this hour".to_owned()
            } else {
                (status.refused("The division's status is")).to_string()
            })),
        };
        let army_key = army.key();
        let name = division_name::text_or_partial(division_name::army_name(&self.definitions, army), || name_fallback(&template_name, id));
        let casualties = match status_slot {
            Some(slot) => status.number(self.status[3], slot).map_or_else(|| Value::NotRecorded(reason(CASUALTIES_MISSING)), |n| Value::known(Fixed::integer(i128::from(n)))),
            None if status.complete() => Value::NotRecorded(reason(CASUALTIES_MISSING)),
            None => Value::NotRecorded(reason(&status.refused("The division's casualties are"))),
        };
        let experience_raw = match status_slot {
            Some(slot) => status.number(self.status[2], slot).ok_or_else(|| EXPERIENCE_MISSING.to_owned()),
            None if status.complete() => Err(EXPERIENCE_MISSING.to_owned()),
            None => (Err(status.refused("The division's experience is"))).map_err(String::from),
        };
        let manpower_read = match land_inputs.find(u128::from(id)).filter(|&slot| land_inputs.witnessed(slot)) {
            Some(slot) => match land_inputs.opaque::<Vec<DivisionManpowerContributor>>(self.manpower, slot) {
                Some(Ok(parts)) => Ok(manpower_sum(parts.into_iter().map(|part| part.amount))),
                Some(Err(_)) => Err("Division manpower could not be read from the recording".to_owned()),
                None => Err(MANPOWER_MISSING.to_owned()),
            },
            None if land_inputs.complete() => Err(MANPOWER_MISSING.to_owned()),
            None => (Err(land_inputs.refused("The division's manpower is"))).map_err(String::from),
        };
        let (experience, level, level_name) = division_name::resolve_experience(experience_raw, manpower_read, &self.definitions, &self.names);
        let level_key = match &level {
            Value::Known(n) => NameKey::Id(u64::try_from(n.get().units()).unwrap_or(0)),
            Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why) => NameKey::Recorded(Arc::from(why.as_str())),
            Value::Zero => NameKey::Id(0),
            Value::Partial { value, .. } => NameKey::Id(u64::try_from(value.units()).unwrap_or(0)),
        };
        let (medals, awards_key) = if !history.complete() {
            let why = history.refused("Division history is");
            (Value::NotRecorded(reason(&why)), awards_unread(&why))
        } else {
            match self.medals.get(&id) {
                Some(SummaryMedals::Held(amount)) => (Value::known(Fixed::integer(i128::from(*amount))), self.awards_key(id, *amount, &lexical)),
                Some(SummaryMedals::Refused(why)) => (Value::NotRecorded(reason(why)), awards_unread(why)),
                None => (Value::NotRecorded(reason(HISTORY_UNREAD)), awards_unread(HISTORY_UNREAD)),
            }
        };
        let awards = awards_text(&self.names, &awards_key).unwrap_or_else(|| TextValue::NotRecorded(reason(HISTORY_UNREAD)));
        let record = if history.complete() {
            let entries = self.career.get(&id).map_or(0, BTreeSet::len) + self.awards.get(&id).map_or(0, BTreeMap::len);
            Value::known(Fixed::integer(i128::try_from(entries).unwrap_or(i128::MAX)))
        } else {
            Value::NotRecorded(reason(&history.refused("Division history is")))
        };
        let row = RowKey::new(id.to_string());
        self.keyed.set(&row, NameKey::List(vec![army_key, template_key, icon_key, flag_key, level_key, awards_key]));
        self.dead_keyed.remove(&id);

        let killed = killed(&self.bank, &kills, self.kills, id);

        let next = Remembered {
            name,
            art,
            country,
            flag,
            template: template_name,
            serving: 1,
            removed: TextValue::NotApplicable(reason(ACTIVE_STATUS)),
            last_seen: Value::NotApplicable(reason(ACTIVE_STATUS)),
            medals,
            experience,
            level,
            level_name,
            casualties,
            killed,
            awards,
            record,
        };
        let encoded = EncodedRemembered::encode(&next);
        let changed = self.remembered.get(&id) != Some(&encoded);
        if changed || force_write {
            self.shown.set(id, row, next.cells());
            if changed {
                self.remembered.insert(id, encoded);
            }
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

impl Fold for DivisionChoices {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, divisions, history, events) = (at.input(0), at.input(DIVISIONS), at.input(HISTORY), at.input(EVENTS));
        let kills = at.input(KILLS);
        self.bank.read(&kills, |key| key as u64, |slot| kills_of(&kills, self.kills, slot));
        let mut dirty: BTreeSet<u64> = BTreeSet::new();

        let reread_divisions = std::mem::replace(&mut self.unread_divisions, !divisions.complete());
        if divisions.complete() {
            if (divisions.whole && !divisions.resumed) || divisions.moved || reread_divisions {
                let old_ids: Vec<u64> = self.active.keys().copied().collect();
                self.active.clear();
                self.by_template.clear();
                for (slot, key) in divisions.rows() {
                    if let Some(div) = self.read_division(&divisions, slot) {
                        self.set_active(key as u64, Some(div));
                    }
                }
                dirty.extend(old_ids);
                dirty.extend(self.active.keys().copied());
            } else {
                for &(_, key) in divisions.deleted() {
                    if self.set_active(key as u64, None) {
                        dirty.insert(key as u64);
                    }
                }
                for (slot, key) in divisions.touched() {
                    let next = self.read_division(&divisions, slot);
                    if self.set_active(key as u64, next) {
                        dirty.insert(key as u64);
                    }
                }
            }
        }

        let reread_history = std::mem::replace(&mut self.unread_history, !history.complete());
        if history.complete() {
            if (history.whole && !history.resumed) || history.moved || reread_history {
                dirty.extend(self.medals.keys().copied());
                dirty.extend(self.awards.keys().copied());
                dirty.extend(self.career.keys().copied());
                self.medals.clear();
                self.awards.clear();
                self.career.clear();
                for (slot, key) in history.rows() {
                    let id = history_division(key);
                    match history_list(key) {
                        HISTORY_SUMMARY => {
                            self.medals.insert(id, self.read_summary(&history, slot));
                            dirty.insert(id);
                        }
                        HISTORY_AWARDS => {
                            if let Some(a) = self.read_award(&history, slot) {
                                self.awards.get_or_insert_with(id, BTreeMap::new).insert(history_ordinal(key), a);
                                dirty.insert(id);
                            }
                        }
                        HISTORY_CAREER => {
                            self.career.get_or_insert_with(id, BTreeSet::new).insert(history_ordinal(key));
                            dirty.insert(id);
                        }
                        _ => {}
                    }
                }
            } else {
                for &(_, key) in history.deleted() {
                    let id = history_division(key);
                    match history_list(key) {
                        HISTORY_SUMMARY if self.set_summary(id, None) => {
                            dirty.insert(id);
                        }
                        HISTORY_AWARDS if self.set_award(id, history_ordinal(key), None) => {
                            dirty.insert(id);
                        }
                        HISTORY_CAREER if self.set_career(id, history_ordinal(key), false) => {
                            dirty.insert(id);
                        }
                        _ => {}
                    }
                }
                for (slot, key) in history.touched() {
                    let id = history_division(key);
                    match history_list(key) {
                        HISTORY_SUMMARY if self.set_summary(id, Some(self.read_summary(&history, slot))) => {
                            dirty.insert(id);
                        }
                        HISTORY_AWARDS if self.set_award(id, history_ordinal(key), self.read_award(&history, slot)) => {
                            dirty.insert(id);
                        }
                        HISTORY_CAREER if self.set_career(id, history_ordinal(key), true) => {
                            dirty.insert(id);
                        }
                        _ => {}
                    }
                }
            }
        }

        if events.complete() {
            let candidates: Vec<(u32, u128)> = if events.whole { events.rows() } else { events.touched() };
            for (slot, key) in candidates {
                let kind = (key >> 96) as u8;
                let row_hour = (key >> 64) as u32 as i32;
                if row_hour != at.hour || kind == DivisionEventRow::CREATED || kind == DivisionEventRow::VANISHED {
                    continue;
                }
                let id = key as u64;
                let status = event_status(kind, events.number(self.event[0], slot), events.number(self.event[1], slot));
                if self.removals.get(&id) != Some(&status) {
                    self.removals.insert(id, status);
                }
                dirty.insert(id);
            }
        }

        for input in [STATUS, LAND_INPUTS, KILLS] {
            let table = at.input(input);
            for (_, key) in table.touched().into_iter().chain(table.deleted().iter().copied()) {
                dirty.insert(key as u64);
            }
        }
        for input in [TEMPLATES, ICONS] {
            let table = at.input(input);
            for (_, key) in table.touched().into_iter().chain(table.deleted().iter().copied()) {
                dirty.extend(self.by_template.get(&(key as u64)).into_iter().flatten().copied());
            }
        }

        let why = holding
            .refused()
            .cloned()
            .or_else(|| (!divisions.complete()).then(|| divisions.refused("Divisions are")));
        if let Some(why) = why {
            if !self.refused || divisions.moved || holders.moved {
                self.refuse(&why);
            }
            return;
        }

        let was_refused = self.refused;
        let links = at.input(LINKS);
        let lexical = at.input(LEXICAL);
        let moved = (LINKS..=LEXICAL).any(|input| {
            let table = at.input(input);
            table.whole || table.moved
        });
        if !moved && !lexical.quiet() && !self.awards.is_empty() {
            let touched: BTreeSet<i32> = lexical.deleted().iter().map(|&(_, k)| k as i32).chain(lexical.touched().into_iter().map(|(_, k)| k as i32)).collect();
            for (&id, entries) in self.awards.iter() {
                if entries.values().any(|&(token, _)| token.is_some_and(|t| touched.contains(&t))) {
                    dirty.insert(id);
                }
            }
        }
        let all = was_refused || moved || !links.quiet() || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if all {
            dirty.extend(self.active.keys().copied());
            dirty.extend(self.remembered.keys().copied());
        }
        for id in dirty {
            self.update_row(id, held, at, was_refused);
        }
        self.last_lit_hour = Some(at.hour);
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, why: &str) {
        self.active.clear();
        self.by_template.clear();
        self.medals.clear();
        self.awards.clear();
        self.seen = u64::MAX;
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.settle_kept();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.settle_kept();
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.settle_kept();
        self.shown.settle()

    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.bank.joined(seam.missed());
        self.seen = u64::MAX;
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
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out)
            && self.active.export(ACTIVE, out, put_active)
            && self.medals.export(MEDALS_PART, out, put_medals)
            && self.awards.export(AWARDS_PART, out, put_awards)
            && self.career.export(CAREER_PART, out, put_career)
            && self.removals.export(REMOVALS, out, put_removal)
            && self.remembered.export(REMEMBERED, out, put_remembered)
            && self.bank.export(BANK, out)
            && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SHOWN, ACTIVE, MEDALS_PART, AWARDS_PART, CAREER_PART, REMOVALS, REMEMBERED, BANK, BANK + 1, BANK + 2, handover::KEYS])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the division choices' loose fields are not one record".to_owned());
        };
        let (refused, last_lit_hour) = handover::read("division choices' fields", bytes, |r| Ok((r.bool()?, r.opt(i32_of)?)))?;
        self.refused = refused;
        self.last_lit_hour = last_lit_hour;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.active.import(ACTIVE, records, active_of)?;
        self.medals.import(MEDALS_PART, records, medals_of)?;
        self.awards.import(AWARDS_PART, records, awards_of)?;
        self.career.import(CAREER_PART, records, career_of)?;
        self.removals.import(REMOVALS, records, removal_of)?;
        self.remembered.import(REMEMBERED, records, remembered_of)?;
        self.bank.import(BANK, records)?;
        self.keyed.import(records)?;
        self.by_template.clear();
        for (&id, div) in self.active.iter() {
            self.by_template.entry(div.template).or_default().insert(id);
        }
        self.dead_keyed.clear();
        for (&id, r) in self.remembered.iter() {
            if r.serving == 0
                && let Some(key) = self.keyed.get(&RowKey::new(id.to_string()))
            {
                self.dead_keyed.insert(id, key);
            }
        }
        self.dead_keyed.settle();
        self.kept_refused = self.refused;
        self.kept_history = self.unread_history;
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let active = self.active.changed(ACTIVE, out, put_active);
        let medals = self.medals.changed(MEDALS_PART, out, put_medals);
        let awards = self.awards.changed(AWARDS_PART, out, put_awards);
        let career = self.career.changed(CAREER_PART, out, put_career);
        let removals = self.removals.changed(REMOVALS, out, put_removal);
        let remembered = self.remembered.changed(REMEMBERED, out, put_remembered);
        let bank = self.bank.changed(BANK, out);
        let keyed = self.keyed.changed(out);
        scalars && shown && active && medals && awards && career && removals && remembered && bank && keyed
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        if self.refused {
            out(handover::key(REFUSED_ALIVE, 0), self.refused_alive_blob().as_slice());
        }
        if self.unread_history {
            out(handover::key(UNREAD_HISTORY, 0), self.unread_history_blob().as_slice());
        }
        self.removals.export_by_key(REMOVALS, out, put_removal)
            && self.remembered.export_by_key_where(REMEMBERED, out, put_remembered, |_, r| r.serving == 0)
            && self.dead_keyed.export_by_key(DEAD_KEYED, out, put_name_key)
            && self.bank.export_kept(BANK, out)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[REMOVALS, REMEMBERED, DEAD_KEYED, REFUSED_ALIVE, UNREAD_HISTORY, BANK, BANK + 1, BANK + 2])?;
        self.removals.import_by_key(REMOVALS, records, removal_of)?;
        self.remembered.import_by_key(REMEMBERED, records, remembered_of)?;
        self.dead_keyed.import_by_key(DEAD_KEYED, records, name_key_of)?;
        self.bank.import_kept(BANK, records)?;
        for (&id, key) in self.dead_keyed.iter() {
            self.keyed.set(&RowKey::new(id.to_string()), key.clone());
        }
        let mut had_refused = false;
        for (_, bytes) in handover::of(records, REFUSED_ALIVE) {
            had_refused = true;
            let (last_lit, alive, active) = handover::read("division choices' refused state", bytes, |r| {
                let last_lit = r.opt(i32_of)?;
                let count = r.usize()?;
                let mut alive = Vec::with_capacity(count.min(4096));
                for _ in 0..count {
                    let id = r.u64()?;
                    let row = remembered_of(r)?;
                    let key = r.opt(name_key_of)?;
                    alive.push((id, row, key));
                }
                let active_count = r.usize()?;
                let mut active = Vec::with_capacity(active_count.min(4096));
                for _ in 0..active_count {
                    active.push((r.u64()?, active_of(r)?));
                }
                Ok((last_lit, alive, active))
            })?;
            self.last_lit_hour = last_lit;
            for (id, row, key) in alive {
                self.remembered.insert(id, row);
                if let Some(key) = key {
                    self.keyed.set(&RowKey::new(id.to_string()), key);
                }
            }
            for (id, div) in active {
                self.active.insert(id, div);
                self.by_template.entry(div.template).or_default().insert(id);
            }
        }
        let mut had_history = false;
        for (_, bytes) in handover::of(records, UNREAD_HISTORY) {
            had_history = true;
            let (medals, awards, career) = handover::read("division choices' unread history", bytes, |r| {
                let mc = r.usize()?;
                let mut medals = Vec::with_capacity(mc.min(4096));
                for _ in 0..mc {
                    medals.push((r.u64()?, medals_of(r)?));
                }
                let ac = r.usize()?;
                let mut awards = Vec::with_capacity(ac.min(4096));
                for _ in 0..ac {
                    awards.push((r.u64()?, awards_of(r)?));
                }
                let cc = r.usize()?;
                let mut career = Vec::with_capacity(cc.min(4096));
                for _ in 0..cc {
                    career.push((r.u64()?, career_of(r)?));
                }
                Ok((medals, awards, career))
            })?;
            for (id, m) in medals {
                self.medals.insert(id, m);
            }
            for (id, a) in awards {
                self.awards.insert(id, a);
            }
            for (id, c) in career {
                self.career.insert(id, c);
            }
        }
        self.active.settle();
        self.medals.settle();
        self.awards.settle();
        self.career.settle();
        self.remembered.settle();
        self.keyed.settle();
        self.refused = true;
        self.kept_refused = had_refused;
        self.unread_history = had_history;
        self.kept_history = had_history;
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let removals = self.removals.changed_by_key(REMOVALS, out, put_removal);
        let remembered = self.remembered.changed_by_key_where(REMEMBERED, out, put_remembered, |_, r| r.serving == 0);
        let dead_keyed = self.dead_keyed.changed_by_key(DEAD_KEYED, out, put_name_key);
        let bank = self.bank.changed_kept(BANK, out);
        let refused = self.refused;
        let was_refused = std::mem::replace(&mut self.kept_refused, refused);
        let unread_history = self.unread_history;
        let was_history = std::mem::replace(&mut self.kept_history, unread_history);
        if !(removals && remembered && dead_keyed && bank) {
            return false;
        }
        if refused {
            out(handover::key(REFUSED_ALIVE, 0), Some(self.refused_alive_blob().as_slice()));
        } else if was_refused {
            out(handover::key(REFUSED_ALIVE, 0), None);
        }
        if unread_history {
            out(handover::key(UNREAD_HISTORY, 0), Some(self.unread_history_blob().as_slice()));
        } else if was_history {
            out(handover::key(UNREAD_HISTORY, 0), None);
        }
        true
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}
