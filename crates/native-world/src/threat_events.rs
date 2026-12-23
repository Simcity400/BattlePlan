use std::collections::{BTreeMap, HashMap};

use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, Input, Seed};
use dataset::handover::{self, Kept, Scalars};
use dataset::log::{Amendment, Birth, Child, Filter, LogOut, hour_of};
use dataset::log_read::Page;
use dataset::rows::{label, reason};
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Shape, Stream, StreamDataset};
use replay_data::rows::TableId;
use views::common::COUNTRY as CHOSEN;
use views::log::LogProgram;
use views::series::{HISTORICAL_HOLDERS, Labels};
use views::{Beside, Family, Options, Program, Read, View};
use widget_data::date::format_day;
use widget_data::model::{Cell, Codec, CodecError, Reader, Valid, Writer};
use widget_data::{Bound, Fixed, Format, NumberFormat, Percent, Text, TextValue, Value};
use widget_models::table::{Figure, TableBuilder, TableModel, Tone, Who};

pub const CREATED: usize = 0;
pub const SLOT: usize = 1;
pub const REASON: usize = 2;
pub const ADDED: usize = 3;
pub const UNTIL: usize = 4;
pub const TARGET: usize = 5;

pub const FIXED5: u8 = 5;
pub const EMPTY: &str = "No Matching Threat Events";
pub const EMPTY_UNFILTERED: &str = "No Threat Events";
pub(crate) const STILL_LISTED: &str = "Still listed";
pub const NO_COUNTRY: &str = "This threat source names no country";
pub const NO_SLOT: &str = "This country is not known at this hour";
pub(crate) const MANY_SLOTS: &str = "More than one country matches this one at this hour, so which is meant is not known";
pub(crate) const MISSING_DATE: &str = "The threat source's creation date was not recorded";
pub(crate) const MISSING_AMOUNT: &str = "The threat source's contribution was not recorded";
pub const UNSCALED: &str = "The recorded threat contribution does not fit the stored scale";
pub(crate) const MISSING_REASON: &str = "The threat source's reason was not recorded";
pub(crate) const INVALID_UTF8: &str = "This threat's cause could not be read from the recording";
pub(crate) const UNSUPPORTED_CONTROL: &str = "This threat's cause holds characters that cannot be shown";
pub(crate) const BLANK_REASON: &str = "The threat source's reason is blank after stripping formatting codes";
const NOT_A_FIGURE: &str = "Not recorded";

pub static THREAT_EVENTS: Descriptor = Descriptor {
    name: "world.threat-events",
    version: 4,
    title: "Threat events",
    shape: Shape::Log,
    key: "One occurrence for each threat source incarnation recorded in ThreatSources, born when first listed and amended when its final contribution changes or it leaves the list",
    columns: &[
        ColumnSpec::new("created", CellKind::Value, "The game hour the game created this threat source").label("Created"),
        ColumnSpec::new("country", CellKind::Value, "The creator country's holder slot when the threat source was first recorded; not recorded with the reason when no single slot held its id, or not applicable when the source names no country").label("Country").indexed(),
        ColumnSpec::new("reason", CellKind::Text, "The game's recorded threat reason stripped of inline colour, flag and icon control codes").label("Event"),
        ColumnSpec::new("added", CellKind::Value, "Signed threat contribution added once its ramp ends, in percentage points (hundred-thousandths)").label("Adds").unit("%").decimals(FIXED5),
        ColumnSpec::new("until", CellKind::Value, "The last game hour this threat source was listed before leaving ThreatSources; empty while still listed, or not recorded with the reason when it left during unrecorded hours").label("Listed Until"),
        ColumnSpec::new("target", CellKind::Value, "The target country's holder slot when the threat source was first recorded, if the source names a target").label("Target"),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour whose ThreatSources table is not complete, or that no session recorded, is dark and placed as a gap; a source that leaves ThreatSources during unrecorded hours has its listed-until date marked not recorded naming those hours; an event open when a session ends stays open beside the gap and begins again if still listed in the next session",
};

const SOURCE_FIELDS: [&str; 5] = ["country", "second_country", "final_raw", "date", "reason"];

const INPUTS: [Input; 3] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::ThreatSources, columns: &SOURCE_FIELDS, keyed: false },
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &THREAT_EVENTS,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::RunStart,
    open,
    stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Log, dataset::form::Carry::Concatenate, dataset::form::Served::Hours)),
};

fn open(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(ThreatEvents::new())
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Identity {
    country: u32,
    second_country: u32,
    date: i32,
    reason: Vec<u8>,
    place: u32,
}

#[derive(Clone, Debug, PartialEq)]
struct OpenEvent {
    identity: Identity,
    born: i32,
    id: u64,
    created: Cell,
    slot: Cell,
    target: Cell,
    reason: Cell,
    added_raw: Option<i64>,
    added: Cell,
    until: Cell,
}

impl OpenEvent {
    fn cells(&self) -> Vec<Cell> {
        vec![self.created.clone(), self.slot.clone(), self.reason.clone(), self.added.clone(), self.until.clone(), self.target.clone()]
    }

    fn marker_reading(&self, hour: i32) -> Vec<Child> {
        if hour > self.identity.date || !matches!(self.created, Cell::Int(_)) {
            return Vec::new();
        }
        let mut cells = vec![Cell::Empty; THREAT_EVENTS.columns.len()];
        cells[ADDED] = self.added.clone();
        vec![Child { hour, cells, named: None }]
    }
}

const FIELDS_PART: u8 = handover::OWN;
const OPEN_PART: u8 = handover::OWN + 1;

fn number_of(r: &mut Reader<'_>) -> Result<u32, CodecError> {
    u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)
}

fn put_event(event: &OpenEvent, w: &mut Writer) {
    let identity = &event.identity;
    w.u64(u64::from(identity.country));
    w.u64(u64::from(identity.second_country));
    w.i64(i64::from(identity.date));
    w.list(&identity.reason, |w, &byte| w.u8(byte));
    w.u64(u64::from(identity.place));
    w.i64(i64::from(event.born));
    w.u64(event.id);
    event.created.encode(w);
    event.slot.encode(w);
    event.target.encode(w);
    event.reason.encode(w);
    w.opt(&event.added_raw, |w, &raw| w.i64(raw));
    event.added.encode(w);
    event.until.encode(w);
}

fn event_of(r: &mut Reader<'_>) -> Result<OpenEvent, CodecError> {
    let identity = Identity { country: number_of(r)?, second_country: number_of(r)?, date: hour_of(r)?, reason: r.list(|r| r.u8())?, place: number_of(r)? };
    Ok(OpenEvent {
        identity,
        born: hour_of(r)?,
        id: r.u64()?,
        created: Cell::decode(r)?,
        slot: Cell::decode(r)?,
        target: Cell::decode(r)?,
        reason: Cell::decode(r)?,
        added_raw: r.opt(|r| r.i64())?,
        added: Cell::decode(r)?,
        until: Cell::decode(r)?,
    })
}

struct Fields {
    country: usize,
    second_country: usize,
    final_raw: usize,
    date: usize,
    reason: usize,
}

impl Fields {
    fn new() -> Self {
        Self {
            country: fold::column(TableId::ThreatSources, "country"),
            second_country: fold::column(TableId::ThreatSources, "second_country"),
            final_raw: fold::column(TableId::ThreatSources, "final_raw"),
            date: fold::column(TableId::ThreatSources, "date"),
            reason: fold::column(TableId::ThreatSources, "reason"),
        }
    }
}

struct ThreatEvents {
    fields: Fields,
    holding: Holding,
    out: LogOut,
    open: Kept<u64, OpenEvent>,
    listed: HashMap<Identity, u64>,
    next_id: u64,
    blind_since: Option<i32>,
    told: Scalars,
}

impl ThreatEvents {
    fn new() -> Self {
        Self {
            fields: Fields::new(),
            holding: Holding::default(),
            out: LogOut::new(&THREAT_EVENTS),
            open: Kept::new(),
            listed: HashMap::new(),
            next_id: 0,
            blind_since: None,
            told: Scalars::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.u64(self.next_id);
            w.opt(&self.blind_since, |w, &since| w.i64(i64::from(since)));
        })
    }

    fn reset(&mut self) {
        self.holding = Holding::default();
        for (_, event) in self.open.iter() {
            self.out.close(event.born, event.id);
        }
        self.open.clear();
        self.listed.clear();
        self.next_id = 0;
        self.blind_since = None;
    }

    fn resolve_slot(&self, country: u32) -> Cell {
        if country as i32 <= 0 {
            return Cell::Text(TextValue::NotApplicable(reason(NO_COUNTRY)));
        }
        if let Some(why) = self.holding.refused() {
            return Cell::Text(TextValue::NotRecorded(reason(why)));
        }
        let mut slots = self.holding.slots_of_id(country);
        match (slots.next(), slots.next()) {
            (Some(slot), None) => Cell::Int(i64::from(slot)),
            (None, _) => Cell::Text(TextValue::NotRecorded(reason(NO_SLOT))),
            (Some(_), Some(_)) => Cell::Text(TextValue::NotRecorded(reason(MANY_SLOTS))),
        }
    }
}

fn strip_display_codes(bytes: &[u8]) -> TextValue {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return TextValue::NotRecorded(reason(INVALID_UTF8));
    };
    let mut clean = String::with_capacity(text.len());
    let mut unsupported = false;
    let mut at = 0;
    let after = |from: usize, count: usize| text[from..].char_indices().nth(count).map_or(text.len(), |(offset, _)| from + offset);
    while let Some(character) = text[at..].chars().next() {
        let body = at + character.len_utf8();
        match character {
            '\u{11}' => {
                at = text[body..].chars().next().map_or(body, |code| body + code.len_utf8());
            }
            '\u{12}' => {
                at = after(body, 3);
            }
            '\u{13}' => {
                let mut count = 0usize;
                let mut next = text.len();
                for (offset, name) in text[body..].char_indices() {
                    if !(name.is_ascii_alphanumeric() || name == '_' || name == '|') {
                        next = body + offset + name.len_utf8();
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
            '\u{14}' => {
                unsupported = true;
                at = body;
            }
            '\u{1a}' => {
                unsupported = true;
                at = after(body, 2);
            }
            c if c.is_control() => {
                unsupported = true;
                at = body;
            }
            c => {
                clean.push(c);
                at = body;
            }
        }
    }
    let trimmed = clean.trim();
    match Text::new(trimmed) {
        Ok(valid) if unsupported => TextValue::Partial { text: valid, reason: reason(UNSUPPORTED_CONTROL), bound: Bound::Partial },
        Ok(valid) => TextValue::Known(valid),
        Err(_) => TextValue::NotRecorded(reason(if unsupported { UNSUPPORTED_CONTROL } else { BLANK_REASON })),
    }
}

fn amount_cell(raw: Option<i64>) -> Cell {
    let value = match raw {
        Some(v) => Fixed::from_i64(v, FIXED5).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
        None => Value::NotRecorded(reason(MISSING_AMOUNT)),
    };
    Cell::Value(value)
}

impl Stream for ThreatEvents {
    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.out.joined(seam);
    }

    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        if at.fresh {
            self.reset();
        }
        self.holding.update(&at.input(0), &at.input(1));
        let sources = at.input(2);
        if !sources.complete() {
            self.blind_since.get_or_insert(at.hour);
            self.out.dark(Dark::Blind(sources.refusal().into()));
            return;
        }
        self.out.lit();
        if !at.fresh && !sources.whole && self.blind_since.is_none() && sources.quiet() {
            return;
        }
        let mut rows: Vec<(u32, u32)> = sources.rows().into_iter().map(|(row, key)| (key as u32, row)).collect();
        rows.sort_unstable();
        let mut places: HashMap<(u32, u32, i32, Vec<u8>), u32> = HashMap::new();
        let mut seen: HashMap<Identity, (Option<i64>, Option<i32>, bool)> = HashMap::with_capacity(rows.len());
        let mut ordered: Vec<Identity> = Vec::with_capacity(rows.len());
        for (_, row) in rows {
            let country = sources.number(self.fields.country, row).and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
            let second_country = sources.number(self.fields.second_country, row).and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
            let date_opt = sources.number(self.fields.date, row).and_then(|v| i32::try_from(v).ok());
            let date = date_opt.unwrap_or(i32::MIN);
            let reason_opt = sources.text(self.fields.reason, row);
            let reason_bytes = reason_opt.map(|b| b.to_vec()).unwrap_or_default();
            let final_raw = sources.number(self.fields.final_raw, row);
            let place = places.entry((country, second_country, date, reason_bytes.clone())).or_default();
            let identity = Identity { country, second_country, date, reason: reason_bytes, place: *place };
            *place += 1;
            seen.insert(identity.clone(), (final_raw, date_opt, reason_opt.is_some()));
            ordered.push(identity);
        }
        let mut dropped: BTreeMap<u64, OpenEvent> = BTreeMap::new();
        self.open.retain(|_, event| {
            if seen.contains_key(&event.identity) {
                true
            } else {
                dropped.insert(event.id, event.clone());
                false
            }
        });
        for (_, mut event) in dropped {
            self.listed.remove(&event.identity);
            event.until = match self.blind_since {
                Some(since) => Cell::Text(TextValue::NotRecorded(reason(&format!("Threat sources were not recorded from hour {since} to hour {}, so when this event left the list is not known.", at.hour - 1)))),
                None => Cell::Int(i64::from(at.hour - 1)),
            };
            self.out.amend(Amendment { index: Vec::new(), born: event.born, id: event.id, cells: event.cells(), children: Vec::new() });
            self.out.close(event.born, event.id);
        }
        for identity in ordered {
            let Some(&(final_raw, date_opt, has_reason)) = seen.get(&identity) else { continue };
            if let Some(&id) = self.listed.get(&identity) {
                if self.open.get(&id).is_some_and(|existing| existing.added_raw != final_raw)
                    && let Some(existing) = self.open.get_mut(&id)
                {
                    existing.added_raw = final_raw;
                    existing.added = amount_cell(final_raw);
                    self.out.amend(Amendment { index: Vec::new(), born: existing.born, id: existing.id, cells: existing.cells(), children: existing.marker_reading(at.hour) });
                }
                continue;
            }
            let id = self.next_id;
            self.next_id += 1;
            let slot = self.resolve_slot(identity.country);
            let target = self.resolve_slot(identity.second_country);
            let index = match slot {
                Cell::Int(slot) => vec![(SLOT as u8, slot as u64)],
                _ => Vec::new(),
            };
            let created = match date_opt {
                Some(hour) => Cell::Int(i64::from(hour)),
                None => Cell::Text(TextValue::NotRecorded(reason(MISSING_DATE))),
            };
            let reason_cell = Cell::Text(if has_reason { strip_display_codes(&identity.reason) } else { TextValue::NotRecorded(reason(MISSING_REASON)) });
            let added = amount_cell(final_raw);
            let event = OpenEvent { identity: identity.clone(), born: at.hour, id, created, slot, target, reason: reason_cell, added_raw: final_raw, added, until: Cell::Empty };
            self.out.born(Birth { id, index, cells: event.cells(), children: event.marker_reading(at.hour) });
            self.listed.insert(identity, id);
            self.open.insert(id, event);
        }
        self.blind_since = None;
    }

    fn gap(&mut self, hour: i32, why: &str) {
        self.out.begin(hour);
        self.reset();
        self.out.dark(Dark::Gap(why.into()));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.open.settle();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(FIELDS_PART, 0), self.scalars().as_slice());
        self.out.export(handover::LOG, out) && self.open.export(OPEN_PART, out, put_event)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::LOG, FIELDS_PART, OPEN_PART])?;
        let mut fields = handover::of(records, FIELDS_PART);
        let (Some((0, bytes)), None) = (fields.next(), fields.next()) else {
            return Err("the handed-over threat events' fields are not one record".to_owned());
        };
        (self.next_id, self.blind_since) = handover::read("threat events' fields", bytes, |r| Ok((r.u64()?, r.opt(hour_of)?)))?;
        self.told.import();
        self.out.import(handover::LOG, records)?;
        self.open.import(OPEN_PART, records, event_of)?;
        self.listed = self.open.iter().map(|(&id, event)| (event.identity.clone(), id)).collect();
        if self.listed.len() != self.open.len() {
            return Err("the handed-over threat events list one threat source twice".to_owned());
        }
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(FIELDS_PART, 0), self.scalars(), out);
        let log = self.out.changed(handover::LOG, out);
        let open = self.open.changed(OPEN_PART, out, put_event);
        scalars && log && open
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }
}

const READS: &[Read] = &[Read { dataset: &THREAT_EVENTS, params: &[] }, HISTORICAL_HOLDERS];

fn filter(options: &Options) -> Option<Filter> {
    views::log::country(&THREAT_EVENTS, "country", options, CHOSEN.name)
}

fn value(cell: &Cell) -> Value {
    match cell {
        Cell::Value(value) => value.clone(),
        Cell::Text(TextValue::NotRecorded(why)) => Value::NotRecorded(why.clone()),
        _ => Value::NotApplicable(label(NOT_A_FIGURE)),
    }
}

fn text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        Cell::Value(Value::NotApplicable(why)) => TextValue::NotApplicable(why.clone()),
        _ => TextValue::NotRecorded(label(NOT_A_FIGURE)),
    }
}

fn who(labels: &Labels, cell: &Cell, born: i32, created: i32) -> Who {
    use views::series::Holding::One;
    let slot = match cell {
        Cell::Int(slot) if *slot >= 0 => *slot as u64,
        Cell::Text(text) => return Who::new(text.clone()),
        _ => return Who::new(TextValue::NotRecorded(reason(NO_SLOT))),
    };
    let at = if created < born
        && let Some(history) = labels.tenancy()
        && let One(id) = history.at(slot, born)
        && history.at(slot, created) == One(id)
    {
        created
    } else {
        born
    };
    let (name, paint, art) = labels.who_at(slot, at);
    Who { paint, art, ..Who::new(name) }
}

fn date_value(cell: &Cell) -> Value {
    match cell {
        Cell::Int(at) => Value::known(Fixed::from(*at)),
        Cell::Text(TextValue::NotRecorded(why)) => Value::NotRecorded(why.clone()),
        Cell::Text(TextValue::NotApplicable(why)) => Value::NotApplicable(why.clone()),
        _ => Value::NotRecorded(reason(MISSING_DATE)),
    }
}

fn until_text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Int(last) => i32::try_from(*last)
            .ok()
            .and_then(|h| Text::new(format_day(h)).ok())
            .map_or_else(|| TextValue::NotRecorded(label(NOT_A_FIGURE)), TextValue::Known),
        Cell::Empty => TextValue::Known(Text::new(STILL_LISTED).expect("non-empty label")),
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(label(NOT_A_FIGURE)),
    }
}

pub(crate) fn events_table(_: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let labels = Labels::of(beside);
    let added_fmt = Format::Number(NumberFormat::new(FIXED5).signed().percent(Percent::Points));
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Created").id();
    let country = t.flags("country", "Countries").led().flags_only().keep().id();
    let event = t.text("reason", "Event").pinned().id();
    let added = t.figure("added", "Change", added_fmt).balance().keep().id();
    let until = t.text("until", "Listed Until").tone(Tone::Secondary).id();
    t.title(THREAT_EVENTS.title);
    views::log::gaps(&mut t, page);
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let cells = &o.cells;
        let born = o.born.min(hour);
        let created = match cells[CREATED] {
            Cell::Int(at) => i32::try_from(at).unwrap_or(born),
            _ => born,
        };
        let mut parties = vec![who(&labels, &cells[SLOT], born, created)];
        if !matches!(cells[TARGET], Cell::Text(TextValue::NotApplicable(_))) {
            parties.push(who(&labels, &cells[TARGET], born, created));
        }
        t.row(&key)
            .hour(o.born)
            .date(date, date_value(&cells[CREATED]))
            .flags(country, parties)
            .text(event, text(&cells[REASON]))
            .figure(added, Figure::of(value(&cells[ADDED])))
            .text(until, until_text(&cells[UNTIL]));
    }
    t.counted(page.total, "Threat Event", "Threat Events");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        t.empty_matching(EMPTY, EMPTY_UNFILTERED);
    }
    t.build().map_err(views::not_built)
}

pub static EVENTS: View = View {
    kind: "world-tension",
    view: "events",
    title: "World Tension",
    label: "Threat Events",
    family: Family::Table,
    reads: READS,
    options: &[views::log::SEARCH, CHOSEN],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: events_table, filter, sift: views::log::searched })),
};
