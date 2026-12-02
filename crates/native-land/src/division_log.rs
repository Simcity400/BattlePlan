use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::log::{Birth, LogOut};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Stream, StreamDataset};
use replay_data::rows::{DivisionDeletionDisposition as Disposition, DivisionEventRow, EquipmentDestructionCause as Cause, TableId, TagHolderRow};
use widget_core::model::Cell;
use widget_core::{Bound, Text, TextValue, Value};

use crate::template;

pub const DATE: usize = 0;
pub const DIVISION: usize = 1;
pub const TEMPLATE: usize = 2;
pub const COUNTER: usize = 3;
pub const COUNTRY: usize = 4;
pub const PLACE: usize = 5;
pub const EVENT: usize = 6;
pub const KILLER: usize = 7;

pub static DIVISION_LOG: Descriptor = Descriptor {
    name: "land.division-log",
    version: 1,
    title: "Division log",
    shape: Shape::Log,
    key: "One occurrence for every recorded division creation, loss, transfer or disappearance in DivisionEvents, ordered by hour and event key",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour the division event occurred (native_hour when recorded, else observation hour)").label("Date"),
        ColumnSpec::new("division", CellKind::Text, "The division's recorded custom name, or its template name / id marked partial when the game generated it from a name group").label("Division"),
        ColumnSpec::new("template", CellKind::Text, "The division's template name from the recording's template definitions and localisation").label("Template"),
        ColumnSpec::new("counter", CellKind::Art, "The division template's unit counter or custom icon from the installed game").label("Counter"),
        ColumnSpec::new("country", CellKind::Value, "The division owner's holder slot at the event hour; indexed for country filtering").label("Country").indexed(),
        ColumnSpec::new("place", CellKind::Text, "The province or state name from the recording's place tables and definitions; partial with province id when unnamed").label("Place"),
        ColumnSpec::new("event", CellKind::Text, "What happened to the division (First seen, Destroyed, Overrun, Disbanded, Transferred, etc.)").label("Event"),
        ColumnSpec::new("killer", CellKind::Value, "The attacking country's holder slot when attributed; not applicable on creations or non-combat removals, not recorded when ambiguous").label("Removal"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour where DivisionEvents or TagHolders is not complete, or that no session recorded, is dark and placed as a gap; generated division names (from name groups not yet in Facts.definitions) show as partial with their reason; unknown removal causes, missing owners, and unlocalised provinces show as not recorded or partial naming why",
};

const EVENT_FIELDS: [&str; 14] = [
    "disposition",
    "cause",
    "slot",
    "native_hour",
    "province",
    "name",
    "icon_unit",
    "icon_custom",
    "icon_name",
    "killer_slot",
    "matched_deaths",
    "template_literal",
    "template_key",
    "template_country",
];

const INPUTS: [Input; 7] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    Input { table: TableId::Provinces, columns: &["state"], keyed: true },
    Input { table: TableId::ProvinceNames, columns: &["name"], keyed: true },
    Input { table: TableId::States, columns: &["custom_name", "owner_name"], keyed: true },
    Input { table: TableId::DivisionEvents, columns: &EVENT_FIELDS, keyed: false },
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &DIVISION_LOG,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::HourBefore,
    open,
};

fn open(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(DivisionLog::new(facts))
}

pub const CREATED_LABEL: &str = "First seen";
pub const GENERATED_NAME_WHY: &str = "The game names this division from its template's name group, which the recording's facts do not give yet";
const NO_OWNER: &str = "Division owner was not recorded for this event";
const NO_PLACE: &str = "Location not recorded";
const NO_CAUSE: &str = "Removal cause not recorded";
const NO_ATTACKER: &str = "No attacker attributed";
const MULTIPLE_DEATHS: &str = "Multiple deaths matched this observation";
const NOT_TEXT: &str = "The recorded name is not valid UTF-8 text";

pub fn event_status(kind: u8, disposition: Option<i64>, cause: Option<i64>) -> TextValue {
    if kind == DivisionEventRow::CREATED {
        return template::known(CREATED_LABEL);
    }
    if let Some(code) = cause.and_then(|c| u8::try_from(c).ok()).and_then(|c| Cause::try_from(c).ok()) {
        let label = match code {
            Cause::DivisionDestroyed => "Destroyed",
            Cause::DivisionOverrun => "Overrun",
            Cause::DivisionDeleted => "Removed",
            Cause::DivisionDisbanded => "Disbanded",
            Cause::DivisionCapitulation => "Removed at capitulation",
            Cause::DivisionScripted => "Removed by script",
            Cause::DivisionTemplateRemoved => "Template removed",
            _ => code.as_str(),
        };
        return template::known(label);
    }
    let label = match disposition {
        Some(0) => Some("Lost"),
        Some(1) => Some("Returned"),
        Some(2) => Some("Merged"),
        Some(3) => Some("HQ transferred"),
        Some(4) => Some("Volunteer transferred"),
        Some(5) => Some("Exile transferred"),
        _ => None,
    };
    let _ = Disposition::Loss;
    match label {
        Some(text) => template::known(text),
        None => TextValue::NotRecorded(reason(NO_CAUSE)),
    }
}

pub fn resolve_place(
    province: Option<u32>,
    provinces: &In<'_>,
    province_state_col: usize,
    province_names: &In<'_>,
    province_name_col: usize,
    states: &In<'_>,
    state_custom_col: usize,
    state_owner_col: usize,
    names: &Names,
    definitions: &Definitions,
) -> TextValue {
    let Some(province) = province else {
        return TextValue::NotRecorded(reason(NO_PLACE));
    };
    if province_names.complete()
        && let Some(row) = province_names.find(u128::from(province))
        && let Some(raw) = province_names.text(province_name_col, row)
        && !raw.is_empty()
        && let Ok(text) = std::str::from_utf8(raw)
        && let Ok(valid) = Text::new(text)
    {
        return TextValue::Known(valid);
    }
    let state_id = if provinces.complete() {
        provinces
            .find(u128::from(province))
            .and_then(|row| provinces.number(province_state_col, row))
            .and_then(|s| u32::try_from(s).ok())
            .filter(|&s| s != 0)
    } else {
        None
    };
    if let Some(state) = state_id {
        if states.complete()
            && let Some(row) = states.find(u128::from(state))
        {
            for col in [state_custom_col, state_owner_col] {
                if let Some(raw) = states.text(col, row)
                    && !raw.is_empty()
                    && let Ok(text) = std::str::from_utf8(raw)
                    && let Ok(valid) = Text::new(text)
                {
                    return TextValue::Known(valid);
                }
            }
        }
        if let Ok(Some(def)) = definitions.state(state)
            && let Ok(key) = def.name_key
            && let TextValue::Known(valid) = names.text(&key)
        {
            return TextValue::Known(valid);
        }
        let why = match definitions.state(state) {
            Ok(Some(def)) => match def.name_key {
                Ok(key) => match names.text(&key) {
                    TextValue::Partial { reason, .. }
                    | TextValue::NotRecorded(reason)
                    | TextValue::NotApplicable(reason)
                    | TextValue::Pending(reason) => reason.as_str().to_owned(),
                    TextValue::Known(_) => String::new(),
                },
                Err(why) => why,
            },
            Ok(None) => format!("State {state} is absent from the recording's content definitions"),
            Err(why) => why,
        };
        return match Text::new(format!("Province {province}")) {
            Ok(text) => TextValue::Partial { text, reason: reason(&why), bound: Bound::Partial },
            Err(_) => TextValue::NotRecorded(reason(&why)),
        };
    }
    let why = if !provinces.complete() {
        provinces.refusal(TableId::Provinces)
    } else {
        format!("Province {province} has no recorded state name")
    };
    match Text::new(format!("Province {province}")) {
        Ok(text) => TextValue::Partial { text, reason: reason(&why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(&why)),
    }
}

fn division_name(raw_name: Option<std::io::Result<Option<Vec<u8>>>>, division: u64, template_name: &TextValue) -> TextValue {
    match raw_name {
        Some(Ok(Some(bytes))) if !bytes.is_empty() => match std::str::from_utf8(&bytes) {
            Ok(text) => match Text::new(text) {
                Ok(valid) => TextValue::Known(valid),
                Err(_) => TextValue::NotRecorded(reason(NOT_TEXT)),
            },
            Err(_) => TextValue::NotRecorded(reason(NOT_TEXT)),
        },
        Some(Err(err)) => TextValue::NotRecorded(reason(&format!("Division name failed to decode: {err}"))),
        _ => {
            let fallback = match template_name.text() {
                Some(t) => format!("{} (#{division})", t.as_str()),
                None => format!("Division #{division}"),
            };
            match Text::new(fallback) {
                Ok(text) => TextValue::Partial { text, reason: reason(GENERATED_NAME_WHY), bound: Bound::Partial },
                Err(_) => TextValue::NotRecorded(reason(GENERATED_NAME_WHY)),
            }
        }
    }
}

struct Fields {
    link: usize,
    province_state: usize,
    province_name: usize,
    state_custom: usize,
    state_owner: usize,
    disposition: usize,
    cause: usize,
    slot: usize,
    native_hour: usize,
    province: usize,
    name: usize,
    icon_unit: usize,
    icon_custom: usize,
    icon_name: usize,
    killer_slot: usize,
    matched_deaths: usize,
    template_literal: usize,
    template_key: usize,
    template_country: usize,
}

impl Fields {
    fn new() -> Self {
        Self {
            link: fold::column(TableId::CountryLinks, "canonical_slot"),
            province_state: fold::column(TableId::Provinces, "state"),
            province_name: fold::column(TableId::ProvinceNames, "name"),
            state_custom: fold::column(TableId::States, "custom_name"),
            state_owner: fold::column(TableId::States, "owner_name"),
            disposition: fold::column(TableId::DivisionEvents, "disposition"),
            cause: fold::column(TableId::DivisionEvents, "cause"),
            slot: fold::column(TableId::DivisionEvents, "slot"),
            native_hour: fold::column(TableId::DivisionEvents, "native_hour"),
            province: fold::column(TableId::DivisionEvents, "province"),
            name: fold::column(TableId::DivisionEvents, "name"),
            icon_unit: fold::column(TableId::DivisionEvents, "icon_unit"),
            icon_custom: fold::column(TableId::DivisionEvents, "icon_custom"),
            icon_name: fold::column(TableId::DivisionEvents, "icon_name"),
            killer_slot: fold::column(TableId::DivisionEvents, "killer_slot"),
            matched_deaths: fold::column(TableId::DivisionEvents, "matched_deaths"),
            template_literal: fold::column(TableId::DivisionEvents, "template_literal"),
            template_key: fold::column(TableId::DivisionEvents, "template_key"),
            template_country: fold::column(TableId::DivisionEvents, "template_country"),
        }
    }
}

pub struct DivisionLog {
    out: LogOut,
    holding: Holding,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    fields: Fields,
}

impl DivisionLog {
    pub fn new(facts: &Facts) -> Self {
        Self {
            out: LogOut::new(&DIVISION_LOG),
            holding: Holding::default(),
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            fields: Fields::new(),
        }
    }

    fn reset(&mut self) {
        self.holding = Holding::default();
    }

    fn tag_of_country(&self, country_id: Option<i64>, links: &In<'_>) -> Option<&str> {
        let id = u32::try_from(country_id?).ok()?;
        let slot = links
            .complete()
            .then(|| links.find(u128::from(id)).and_then(|row| links.number(self.fields.link, row)).and_then(|v| u32::try_from(v).ok()))
            .flatten()?;
        match self.holding.holder(slot)? {
            fold::Holder::One { tag, .. } => Some(tag),
            fold::Holder::Many(_) => None,
        }
    }
}

impl Stream for DivisionLog {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        if at.fresh {
            self.reset();
        }
        let _ = self.holding.update(&at.input(0), &at.input(1));
        let links = at.input(2);
        let provinces = at.input(3);
        let province_names = at.input(4);
        let states = at.input(5);
        let events = at.input(6);

        if let Some(why) = self.holding.refused() {
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        if !events.complete() {
            self.out.dark(Dark::Blind(Arc::from(events.refusal(TableId::DivisionEvents))));
            return;
        }
        self.out.lit();

        let candidates: Vec<(u32, u128)> = if events.whole { events.rows() } else { events.touched() };
        let mut births: Vec<(u8, u64, u32)> = candidates
            .into_iter()
            .filter_map(|(row, key)| {
                let kind = (key >> 96) as u8;
                let row_hour = (key >> 64) as u32 as i32;
                let division = key as u64;
                (row_hour == at.hour).then_some((kind, division, row))
            })
            .collect();
        births.sort_unstable_by_key(|&(kind, division, _)| (kind, division));

        for (ordinal, (kind, division, row)) in births.into_iter().enumerate() {
            let date = events.number(self.fields.native_hour, row).and_then(|v| i32::try_from(v).ok()).unwrap_or(at.hour);
            let owner_slot = events.number(self.fields.slot, row).and_then(|v| u32::try_from(v).ok()).filter(|&s| s != TagHolderRow::NONE);
            let tpl_tag = self.tag_of_country(events.number(self.fields.template_country, row), &links);
            let tpl_name = template::name(
                &self.names,
                tpl_tag,
                events.text(self.fields.template_literal, row),
                events.text(self.fields.template_key, row),
            );
            let div_name = division_name(events.opaque::<Option<Vec<u8>>>(self.fields.name, row), division, &tpl_name);
            let counter = template::counter(
                events.number(self.fields.icon_unit, row).unwrap_or(0),
                events.text(self.fields.icon_name, row).unwrap_or_default(),
                events.number(self.fields.icon_custom, row).unwrap_or(-1),
            );
            let province = events.number(self.fields.province, row).and_then(|v| u32::try_from(v).ok());
            let place = resolve_place(
                province,
                &provinces,
                self.fields.province_state,
                &province_names,
                self.fields.province_name,
                &states,
                self.fields.state_custom,
                self.fields.state_owner,
                &self.names,
                &self.definitions,
            );
            let status = event_status(kind, events.number(self.fields.disposition, row), events.number(self.fields.cause, row));
            let killer_slot = events.number(self.fields.killer_slot, row).and_then(|v| u32::try_from(v).ok()).filter(|&s| s != TagHolderRow::NONE);
            let matched = events.number(self.fields.matched_deaths, row).and_then(|v| u32::try_from(v).ok());
            let killer_cell = match killer_slot {
                Some(slot) => Cell::Int(i64::from(slot)),
                None if matched.is_some_and(|n| n > 1) => Cell::Text(TextValue::NotRecorded(reason(MULTIPLE_DEATHS))),
                None if matched.is_some() => Cell::Text(TextValue::NotRecorded(reason("Killer not recorded"))),
                None => Cell::Value(Value::NotApplicable(reason(NO_ATTACKER))),
            };
            let country_cell = match owner_slot {
                Some(slot) => Cell::Int(i64::from(slot)),
                None => Cell::Text(TextValue::NotRecorded(reason(NO_OWNER))),
            };
            let mut index = Vec::new();
            if let Some(slot) = owner_slot {
                index.push((COUNTRY as u8, u64::from(slot)));
            }
            if let Some(killer) = killer_slot
                && owner_slot != Some(killer)
            {
                index.push((COUNTRY as u8, u64::from(killer)));
            }
            let cells = vec![
                Cell::Int(i64::from(date)),
                Cell::Text(div_name),
                Cell::Text(tpl_name),
                counter.map_or(Cell::Empty, Cell::Art),
                country_cell,
                Cell::Text(place),
                Cell::Text(status),
                killer_cell,
            ];
            self.out.born(Birth { id: ordinal as u64, index, cells, children: Vec::new() });
        }
    }

    fn gap(&mut self, hour: i32, why: &str) {
        self.out.begin(hour);
        self.reset();
        self.out.dark(Dark::Gap(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}
