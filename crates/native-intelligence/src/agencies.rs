use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, Arg, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, PAINT, Shape, Shown, State, TAG};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column};
use widget_core::{Fixed, Format, Reason, Text, TextValue, Value};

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
        ColumnSpec::new(COUNTRY_ID, CellKind::Value, "The recorded country id of the agency's holder at the hour, the id the agency belongs to").label("Country ID"),
        ColumnSpec::new("status", CellKind::Text, "Not created for a country that has not created its agency at the hour; empty for a created agency").label("Agency"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or IntelligenceAgencies is not complete; AgencyUpgradeLevels incomplete or invalid leaves upgrades not recorded naming why; counter-intelligence is formatted through AGENCY_DEFENSE_LEVEL from Facts.names or withheld naming why when the template or formatting is unavailable; an agency name that is not valid plain text is not recorded naming why",
};

pub const COUNTRY_ID: &str = "country-id";

const AGENCY_FIELDS: [&str; 5] = ["created", "name", "defense_raw", "active_count", "unknown_f0"];
const LEVEL_FIELDS: [&str; 2] = ["level", "identity_status"];

pub static DATASET: Dataset = Dataset {
    descriptor: &AGENCIES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::IntelligenceAgencies, columns: &AGENCY_FIELDS, keyed: false },
        Input { table: TableId::AgencyUpgradeLevels, columns: &LEVEL_FIELDS, keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Agencies::new(Arc::clone(&facts.names)), facts, DATASET.inputs),
};

const AUTHENTICATED: u8 = 0;
const UNPLACED_WHY: &str = "Some intelligence agencies could not be placed on a country because who holds a tag is not known at this hour";
const NAME_NOT_RECORDED: &str = "The agency name was not recorded at this hour";
const NAME_NOT_TEXT: &str = "The stored agency name has bytes that are not text";
const NAME_CONTROL_CODE: &str = "The stored agency name holds control codes that plain text cannot show";
const NAME_BLANK: &str = "The agency has no recorded name at this hour";
const UNAUTHENTICATED_UPGRADES: &str = "Acquired agency levels contain unauthenticated identities";
const BAD_ORDINALS: &str = "Acquired agency list has missing or repeated ordinals";
const DEFENSE_KEY: &str = "AGENCY_DEFENSE_LEVEL";
const DEFENSE_MARKER: &str = "\u{e000}";
const DEFENSE_NOT_RECORDED: &str = "Counter-intelligence level was not recorded at this hour";
const DEFENSE_BLANK: &str = "AGENCY_DEFENSE_LEVEL rendered an empty value";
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

struct DefenseTemplate {
    prefix: String,
    suffix: String,
    label: String,
}

impl DefenseTemplate {
    fn load(names: &Names) -> Result<Self, String> {
        match names.get(DEFENSE_KEY) {
            Ok(Some(_)) => {}
            Ok(None) => return Err(format!("{DEFENSE_KEY}: required agency defence localisation key missing from the recorded content stack")),
            Err(why) => return Err(why),
        }
        let Some(text) = names.format(DEFENSE_KEY, &[("LEVEL", Arg::Text(DEFENSE_MARKER))])? else {
            return Err(format!("{DEFENSE_KEY}: required agency defence localisation key missing from the recorded content stack"));
        };
        let count = text.matches(DEFENSE_MARKER).count();
        if count != 1 {
            return Err(format!("{DEFENSE_KEY}: the template must render LEVEL once to separate its label and number; it rendered {count}"));
        }
        let (prefix, suffix) = text.split_once(DEFENSE_MARKER).expect("one marker");
        let label = format!("{prefix}{suffix}").trim_matches(|character: char| character.is_whitespace() || matches!(character, ':' | '：')).to_owned();
        if label.is_empty() {
            return Err(format!("{DEFENSE_KEY}: the template has no label apart from LEVEL"));
        }
        Ok(Self { prefix: prefix.to_owned(), suffix: suffix.to_owned(), label })
    }

    fn format(&self, names: &Names, raw: i64) -> Result<String, String> {
        let Some(text) = names.format(DEFENSE_KEY, &[("LEVEL", Arg::Fixed5(raw))])? else {
            return Err(format!("{DEFENSE_KEY}: required agency defence localisation key missing from the recorded content stack"));
        };
        text.strip_prefix(&self.prefix)
            .and_then(|rest| rest.strip_suffix(&self.suffix))
            .map(str::to_owned)
            .ok_or_else(|| format!("{DEFENSE_KEY}: the rendered number's boundaries differ from its fixed-point output"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AgencyReading {
    created: bool,
    name: TextValue,
    defense_raw: Option<i64>,
    active: Option<i32>,
    maximum: Option<i32>,
}

fn columns(defense_label: &str) -> Vec<Column> {
    AGENCIES
        .columns
        .iter()
        .map(|c| match c.key {
            "defense" => Column::new(c.key, defense_label),
            "defense-level" => Column::new(c.key, c.label).format(Format::Amount),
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
    defense: Result<DefenseTemplate, String>,
    shown: Shown<u32>,
    agencies: HashMap<u32, AgencyReading>,
    levels: HashMap<u32, BTreeMap<u32, (i32, u8)>>,
    agency_fields: [usize; 5],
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
        let defense = DefenseTemplate::load(&names);
        let defense_label = defense.as_ref().map_or("Counter-Intelligence", |t| t.label.as_str()).to_owned();
        Self {
            names,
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
        }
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

    fn row(&mut self, slot: u32, whole: bool, holders: &Holders) {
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
            Cell::Value(Value::known(Fixed::integer(i128::from(id)))),
            status,
        ];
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
        let (holders, agencies, levels) = (at.input(0), at.input(2), at.input(3));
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
        let next_levels_refusal = (!levels.complete()).then(|| levels.refusal(TableId::AgencyUpgradeLevels));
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
        if levels_refusal_changed {
            all = true;
        }
        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!agencies.complete()).then(|| format!("Intelligence agencies are not known at this hour: {}", agencies.refusal(TableId::IntelligenceAgencies))));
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
            self.row(slot, all || rekeyed.contains(&slot), held);
        }
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = Agencies::new(Arc::clone(&self.names));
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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
