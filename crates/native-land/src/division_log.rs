use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, HOLDER_TABLES, Holder, Holding, Hour, In, Input, Seed};
use dataset::log::{Birth, LogOut};
use dataset::keyed::NameKey;
use dataset::rows::{label, reason};
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Stream, StreamDataset, handover};
use replay_data::rows::{DivisionDeletionDisposition as Disposition, DivisionEventRow, EquipmentDestructionCause as Cause, NameOperands, TableId, TagHolderRow};
use widget_data::model::Cell;
use widget_data::{TextValue, Value};

use crate::division_name;
use crate::template;

pub const DATE: usize = 0;
pub const DIVISION: usize = 1;
pub const TEMPLATE: usize = 2;
pub const COUNTER: usize = 3;
pub const COUNTRY: usize = 4;
pub const PLACE: usize = 5;
pub const EVENT: usize = 6;
pub const KILLER: usize = 7;
pub const AFTER: usize = 8;
pub const KIND: usize = 10;
pub(crate) const COUNTRY_KIND: usize = 11;

pub const CREATED: u64 = 0;
pub const REMOVED: u64 = 1;

pub const fn country_kind(slot: u64, kind: u64) -> u64 {
    slot * 2 + kind
}

pub(crate) static DIVISION_LOG: Descriptor = Descriptor {
    name: "land.division-log",
    version: 5,
    title: "Division log",
    shape: Shape::Log,
    key: "One occurrence for every recorded division creation, loss, transfer or disappearance in DivisionEvents, ordered by hour and event key",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour the division event occurred (native_hour when recorded, else observation hour)").label("Date"),
        ColumnSpec::new("division", CellKind::Text, "The division's own recorded or generated name from its name group; template name or id marked partial with its reason when unavailable").label("Division"),
        ColumnSpec::new("template", CellKind::Text, "The division's template name from the recording's template definitions and localisation").label("Template"),
        ColumnSpec::new("counter", CellKind::Art, "The division template's unit counter or custom icon from the installed game").label("Counter"),
        ColumnSpec::new("country", CellKind::Value, "The division owner's holder slot at the event hour; indexed for country filtering").label("Country").indexed(),
        ColumnSpec::new("place", CellKind::Text, "The province or state name from the recording's place tables and definitions, or the state name's key where the localisation has no entry for it; Province and its id, partial, when the recording names neither").label("Place"),
        ColumnSpec::new("event", CellKind::Text, "What happened to the division (First seen, Destroyed, Overrun, Disbanded, Transferred, etc.)").label("Event"),
        ColumnSpec::new("killer", CellKind::Value, "The attacking country's holder slot when attributed; not applicable on creations or non-combat removals, not recorded when ambiguous").label("Removal"),
        ColumnSpec::new("after", CellKind::Value, "The hour after which an inexact event happened (DivisionEvents.after); empty when none is recorded").label("First Seen After"),
        ColumnSpec::new("killer_division", CellKind::Text, "The credited killer division's recorded id (DivisionEvents.killer_division) when one is credited; empty otherwise").label("Killer Division"),
        ColumnSpec::new("kind", CellKind::Value, "0 for a creation, 1 for a loss, transfer or disappearance: the column a view filters event kinds on").indexed(),
        ColumnSpec::new("country_kind", CellKind::Value, "Each involved country's holder slot times two plus the event kind: the column a view filters a country's event kinds on").indexed(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour where DivisionEvents or TagHolders is not complete, or that no session recorded, is dark and placed as a gap; unresolved division names, unknown removal causes, missing owners, and unlocalised provinces show as not recorded or partial naming why",
};

const EVENT_FIELDS: [&str; 17] = [
    "disposition",
    "cause",
    "slot",
    "native_hour",
    "province",
    "name",
    "naming",
    "icon_unit",
    "icon_custom",
    "icon_name",
    "killer_slot",
    "matched_deaths",
    "template_literal",
    "template_key",
    "template_country",
    "after",
    "killer_division",
];

const INPUTS: [Input; 7] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    Input { table: TableId::Provinces, columns: &["state"], keyed: true },
    Input { table: TableId::ProvinceNames, columns: &["name"], keyed: true },
    Input { table: TableId::States, columns: &["owner", "custom_name", "owner_name"], keyed: true },
    Input { table: TableId::DivisionEvents, columns: &EVENT_FIELDS, keyed: false },
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &DIVISION_LOG,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::HourBefore,
    open,
    stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Counts, dataset::form::Carry::Local, dataset::form::Served::Windows)),
};

fn open(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(DivisionLog::new(facts))
}

pub(crate) const CREATED_LABEL: &str = "First Seen";
const NO_OWNER: &str = "Division owner was not recorded for this event";
const NO_PLACE: &str = "Location not recorded";
const NO_CAUSE: &str = "Removal cause not recorded";
const NO_ATTACKER: &str = "No attacker attributed";
const MULTIPLE_DEATHS: &str = "More than one division's removal matched this event, so which one is not known";

pub(crate) fn event_status(kind: u8, disposition: Option<i64>, cause: Option<i64>) -> TextValue {
    if kind == DivisionEventRow::CREATED {
        return template::known(CREATED_LABEL);
    }
    if let Some(code) = cause.and_then(|c| u8::try_from(c).ok()).and_then(|c| Cause::try_from(c).ok()) {
        let label = match code {
            Cause::DivisionDestroyed => "Destroyed",
            Cause::DivisionOverrun => "Overrun",
            Cause::DivisionDeleted => "Removed",
            Cause::DivisionDisbanded => "Disbanded",
            Cause::DivisionCapitulation => "Removed At Capitulation",
            Cause::DivisionScripted => "Removed By Script",
            Cause::DivisionTemplateRemoved => "Template Removed",
            _ => "Removed",
        };
        return template::known(label);
    }
    let label = match disposition {
        Some(0) => Some("Lost"),
        Some(1) => Some("Returned"),
        Some(2) => Some("Merged"),
        Some(3) => Some("HQ Transferred"),
        Some(4) => Some("Volunteer Transferred"),
        Some(5) => Some("Exile Transferred"),
        _ => None,
    };
    let _ = Disposition::Loss;
    match label {
        Some(text) => template::known(text),
        None => TextValue::NotRecorded(reason(NO_CAUSE)),
    }
}

pub(crate) struct PlaceTables<'a> {
    pub holding: &'a Holding,
    pub links: &'a In<'a>,
    pub link_col: usize,
    pub provinces: &'a In<'a>,
    pub province_state_col: usize,
    pub province_names: &'a In<'a>,
    pub province_name_col: usize,
    pub states: &'a In<'a>,
    pub state_owner_country_col: usize,
    pub state_custom_col: usize,
    pub state_owner_col: usize,
}

pub use dataset::definitions::PlaceQuery;

const NO_QUERY: u8 = 0;

pub fn place_key(query: Option<&PlaceQuery>) -> NameKey {
    query.map_or(NameKey::Code(NO_QUERY), PlaceQuery::key)
}

pub(crate) fn place_of_key(key: &NameKey) -> Option<Option<PlaceQuery>> {
    match key {
        NameKey::Code(NO_QUERY) => Some(None),
        other => PlaceQuery::of_key(other).map(Some),
    }
}

pub fn place_name(query: Option<&PlaceQuery>, names: &Names, definitions: &Definitions) -> TextValue {
    match query {
        Some(query) => query.name(names, definitions),
        None => TextValue::NotRecorded(label(NO_PLACE)),
    }
}

pub(crate) fn resolve_place(province: Option<u32>, tables: &PlaceTables<'_>, names: &Names, definitions: &Definitions) -> TextValue {
    place_name(place_query(province, tables).as_ref(), names, definitions)
}

pub(crate) fn place_query(province: Option<u32>, tables: &PlaceTables<'_>) -> Option<PlaceQuery> {
    let province = province.filter(|&p| p != 0)?;
    let rename = tables
        .province_names
        .complete()
        .then(|| tables.province_names.find(u128::from(province)).and_then(|row| tables.province_names.text(tables.province_name_col, row)))
        .flatten();
    let state = tables
        .provinces
        .complete()
        .then(|| {
            tables
                .provinces
                .find(u128::from(province))
                .and_then(|row| tables.provinces.number(tables.province_state_col, row))
                .and_then(|s| u32::try_from(s).ok())
                .filter(|&s| s != 0)
        })
        .flatten();
    let (state_custom, state_owner, vp_tag) = if let Some(state_id) = state
        && tables.states.complete()
        && let Some(row) = tables.states.find(u128::from(state_id))
    {
        let custom = tables.states.text(tables.state_custom_col, row);
        let owner_name = tables.states.text(tables.state_owner_col, row);
        let vp_tag = tables
            .states
            .number(tables.state_owner_country_col, row)
            .and_then(|v| u32::try_from(v).ok())
            .filter(|&id| id != 0)
            .and_then(|id| {
                tables
                    .links
                    .complete()
                    .then(|| tables.links.find(u128::from(id)).and_then(|lr| tables.links.number(tables.link_col, lr)).and_then(|s| u32::try_from(s).ok()))
                    .flatten()
                    .or_else(|| tables.holding.slots_of_id(id).find(|&s| tables.holding.held(s)))
            })
            .and_then(|slot| match tables.holding.holder(slot)? {
                Holder::One { tag, .. } => Some(tag),
                Holder::Many(_) => None,
            });
        (custom, owner_name, vp_tag)
    } else {
        (None, None, None)
    };
    let provinces_refusal = (!tables.provinces.complete()).then(|| tables.provinces.refusal());
    Some(PlaceQuery {
        province,
        rename: rename.map(<[u8]>::to_vec),
        vp_tag: vp_tag.map(str::to_owned),
        state,
        state_custom: state_custom.map(<[u8]>::to_vec),
        state_owner: state_owner.map(<[u8]>::to_vec),
        provinces_refusal: provinces_refusal.map(String::from),
    })
}

fn division_name(
    raw_name: Option<std::io::Result<Option<Vec<u8>>>>,
    raw_naming: Option<std::io::Result<Option<NameOperands>>>,
    division: u64,
    template_name: &TextValue,
    definitions: &Definitions,
) -> TextValue {
    let resolved = division_name::resolve_army_name(division, raw_name, raw_naming, definitions);
    division_name::text_or_partial(resolved, || {
        Some(match template_name.text() {
            Some(t) => format!("{} (#{division})", t.as_str()),
            None => format!("Division #{division}"),
        })
    })
}

struct Fields {
    link: usize,
    province_state: usize,
    province_name: usize,
    state_owner_country: usize,
    state_custom: usize,
    state_owner: usize,
    disposition: usize,
    cause: usize,
    slot: usize,
    native_hour: usize,
    province: usize,
    name: usize,
    naming: usize,
    icon_unit: usize,
    icon_custom: usize,
    icon_name: usize,
    killer_slot: usize,
    matched_deaths: usize,
    template_literal: usize,
    template_key: usize,
    template_country: usize,
    after: usize,
    killer_division: usize,
}

impl Fields {
    fn new() -> Self {
        Self {
            link: fold::column(TableId::CountryLinks, "canonical_slot"),
            province_state: fold::column(TableId::Provinces, "state"),
            province_name: fold::column(TableId::ProvinceNames, "name"),
            state_owner_country: fold::column(TableId::States, "owner"),
            state_custom: fold::column(TableId::States, "custom_name"),
            state_owner: fold::column(TableId::States, "owner_name"),
            disposition: fold::column(TableId::DivisionEvents, "disposition"),
            cause: fold::column(TableId::DivisionEvents, "cause"),
            slot: fold::column(TableId::DivisionEvents, "slot"),
            native_hour: fold::column(TableId::DivisionEvents, "native_hour"),
            province: fold::column(TableId::DivisionEvents, "province"),
            name: fold::column(TableId::DivisionEvents, "name"),
            naming: fold::column(TableId::DivisionEvents, "naming"),
            icon_unit: fold::column(TableId::DivisionEvents, "icon_unit"),
            icon_custom: fold::column(TableId::DivisionEvents, "icon_custom"),
            icon_name: fold::column(TableId::DivisionEvents, "icon_name"),
            killer_slot: fold::column(TableId::DivisionEvents, "killer_slot"),
            matched_deaths: fold::column(TableId::DivisionEvents, "matched_deaths"),
            template_literal: fold::column(TableId::DivisionEvents, "template_literal"),
            template_key: fold::column(TableId::DivisionEvents, "template_key"),
            template_country: fold::column(TableId::DivisionEvents, "template_country"),
            after: fold::column(TableId::DivisionEvents, "after"),
            killer_division: fold::column(TableId::DivisionEvents, "killer_division"),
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
    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.out.joined(seam);
    }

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
            self.out.dark(Dark::Blind(Arc::from(events.refusal())));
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
            let div_name = division_name(
                events.opaque::<Option<Vec<u8>>>(self.fields.name, row),
                events.opaque::<Option<NameOperands>>(self.fields.naming, row),
                division,
                &tpl_name,
                &self.definitions,
            );
            let counter = template::counter(
                events.number(self.fields.icon_unit, row).unwrap_or(0),
                events.text(self.fields.icon_name, row).unwrap_or_default(),
                events.number(self.fields.icon_custom, row).unwrap_or(-1),
            );
            let province = events.number(self.fields.province, row).and_then(|v| u32::try_from(v).ok());
            let place_tables = PlaceTables {
                holding: &self.holding,
                links: &links,
                link_col: self.fields.link,
                provinces: &provinces,
                province_state_col: self.fields.province_state,
                province_names: &province_names,
                province_name_col: self.fields.province_name,
                states: &states,
                state_owner_country_col: self.fields.state_owner_country,
                state_custom_col: self.fields.state_custom,
                state_owner_col: self.fields.state_owner,
            };
            let place = resolve_place(province, &place_tables, &self.names, &self.definitions);
            let status = event_status(kind, events.number(self.fields.disposition, row), events.number(self.fields.cause, row));
            let killer_slot = events.number(self.fields.killer_slot, row).and_then(|v| u32::try_from(v).ok()).filter(|&s| s != TagHolderRow::NONE);
            let matched = events.number(self.fields.matched_deaths, row).and_then(|v| u32::try_from(v).ok());
            let killer_cell = match killer_slot {
                Some(slot) => Cell::Int(i64::from(slot)),
                None if matched.is_some_and(|n| n > 1) => Cell::Text(TextValue::NotRecorded(reason(MULTIPLE_DEATHS))),
                None if matched.is_some() => Cell::Text(TextValue::NotRecorded(label("Killer not recorded"))),
                None => Cell::Value(Value::NotApplicable(label(NO_ATTACKER))),
            };
            let country_cell = match owner_slot {
                Some(slot) => Cell::Int(i64::from(slot)),
                None => Cell::Text(TextValue::NotRecorded(reason(NO_OWNER))),
            };
            let class = if kind == DivisionEventRow::CREATED { CREATED } else { REMOVED };
            let after_cell = events.number(self.fields.after, row).map_or(Cell::Empty, Cell::Int);
            let killer_division_cell = match events.number(self.fields.killer_division, row).filter(|&id| id != 0) {
                Some(id) => Cell::Text(template::known(&(id as u64).to_string())),
                None => Cell::Empty,
            };
            let mut index = vec![(KIND as u8, class)];
            for slot in owner_slot.into_iter().chain(killer_slot.filter(|&killer| owner_slot != Some(killer))) {
                index.push((COUNTRY as u8, u64::from(slot)));
                index.push((COUNTRY_KIND as u8, country_kind(u64::from(slot), class)));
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
                after_cell,
                killer_division_cell,
                Cell::Empty,
                Cell::Empty,
            ];
            self.out.born_closed(Birth { id: ordinal as u64, index, cells, children: Vec::new() });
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

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::LOG, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::LOG])?;
        self.out.import(handover::LOG, records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::LOG, out)
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }
}
