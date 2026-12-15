use std::collections::{BTreeMap, HashMap};

use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, Input, Seed};
use dataset::handover::{self, Kept, Scalars};
use dataset::log::{Amendment, Birth, Child, Filter, LogOut};
use dataset::log_read::Page;
use dataset::rows::{label, reason};
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Shape, Stream, StreamDataset};
use replay_data::rows::TableId;
use views::common::COUNTRY as CHOSEN;
use views::log::LogProgram;
use views::series::{HOLDERS, Labels};
use views::{Beside, Family, Options, Program, Read, View};
use widget_data::date::format_day;
use widget_data::model::{Cell, Codec, CodecError, Reader, Valid, Writer};
use widget_data::{Bound, Fixed, Format, NumberFormat, Percent, Text, TextValue, Value};
use widget_models::table::{Figure, TableBuilder, TableModel, Who};

pub const CREATED: usize = 0;
pub const SLOT: usize = 1;
pub const REASON: usize = 2;
pub const ADDED: usize = 3;
pub const UNTIL: usize = 4;

pub const FIXED5: u8 = 5;
pub const EMPTY: &str = "No Matching Threat Events";
pub const EMPTY_UNFILTERED: &str = "No Threat Events";
pub const STILL_LISTED: &str = "Still listed";
pub const NO_COUNTRY: &str = "This threat source names no country";
pub const NO_SLOT: &str = "This country is not known at this hour";
pub const MANY_SLOTS: &str = "More than one country matches this one at this hour, so which is meant is not known";
pub const MISSING_DATE: &str = "The threat source's creation date was not recorded";
pub const MISSING_AMOUNT: &str = "The threat source's contribution was not recorded";
pub const UNSCALED: &str = "The recorded threat contribution does not fit the stored scale";
pub const MISSING_REASON: &str = "The threat source's reason was not recorded";
pub const INVALID_UTF8: &str = "This threat's cause could not be read from the recording";
pub const UNSUPPORTED_CONTROL: &str = "This threat's cause holds characters that cannot be shown";
pub const BLANK_REASON: &str = "The threat source's reason is blank after stripping formatting codes";
const NOT_A_FIGURE: &str = "Not recorded";

pub static THREAT_EVENTS: Descriptor = Descriptor {
    name: "world.threat-events",
    version: 3,
    title: "Threat events",
    shape: Shape::Log,
    key: "One occurrence for each threat source incarnation recorded in ThreatSources, born when first listed and amended when its final contribution changes or it leaves the list",
    columns: &[
        ColumnSpec::new("created", CellKind::Value, "The game hour the game created this threat source").label("Created"),
        ColumnSpec::new("country", CellKind::Value, "The creator country's holder slot when the threat source was first recorded; not recorded with the reason when no single slot held its id, or not applicable when the source names no country").label("Country").indexed(),
        ColumnSpec::new("reason", CellKind::Text, "The game's recorded threat reason stripped of inline colour, flag and icon control codes").label("Event"),
        ColumnSpec::new("added", CellKind::Value, "Signed threat contribution added once its ramp ends, in percentage points (hundred-thousandths)").label("Adds").unit("%").decimals(FIXED5),
        ColumnSpec::new("until", CellKind::Value, "The last game hour this threat source was listed before leaving ThreatSources; empty while still listed, or not recorded with the reason when it left during unrecorded hours").label("Listed Until"),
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
    reason: Cell,
    added_raw: Option<i64>,
    added: Cell,
    until: Cell,
}

impl OpenEvent {
    fn cells(&self) -> Vec<Cell> {
        vec![self.created.clone(), self.slot.clone(), self.reason.clone(), self.added.clone(), self.until.clone()]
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

fn hour_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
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

    fn resolve_slot(&self, country: u32) -> (Cell, Vec<(u8, u64)>) {
        if country == 0 {
            return (Cell::Text(TextValue::NotApplicable(reason(NO_COUNTRY))), Vec::new());
        }
        if let Some(why) = self.holding.refused() {
            return (Cell::Text(TextValue::NotRecorded(reason(why))), Vec::new());
        }
        let mut slots = self.holding.slots_of_id(country);
        match (slots.next(), slots.next()) {
            (Some(slot), None) => (Cell::Int(i64::from(slot)), vec![(SLOT as u8, u64::from(slot))]),
            (None, _) => (Cell::Text(TextValue::NotRecorded(reason(NO_SLOT))), Vec::new()),
            (Some(_), Some(_)) => (Cell::Text(TextValue::NotRecorded(reason(MANY_SLOTS))), Vec::new()),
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
            let (slot, index) = self.resolve_slot(identity.country);
            let created = match date_opt {
                Some(hour) => Cell::Int(i64::from(hour)),
                None => Cell::Text(TextValue::NotRecorded(reason(MISSING_DATE))),
            };
            let reason_cell = Cell::Text(if has_reason { strip_display_codes(&identity.reason) } else { TextValue::NotRecorded(reason(MISSING_REASON)) });
            let added = amount_cell(final_raw);
            let event = OpenEvent { identity: identity.clone(), born: at.hour, id, created, slot, reason: reason_cell, added_raw: final_raw, added, until: Cell::Empty };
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

const READS: &[Read] = &[Read { dataset: &THREAT_EVENTS, params: &[] }, HOLDERS];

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

fn who(labels: &Labels, cell: &Cell, at: i32) -> Who {
    match cell {
        Cell::Int(slot) => match u64::try_from(*slot) {
            Ok(slot) => {
                let (name, paint, art) = labels.who_at(slot, at);
                let who = Who::new(name);
                let who = match paint {
                    Some(paint) => who.paint(paint),
                    None => who,
                };
                match art {
                    Some(art) => who.art(art),
                    None => who,
                }
            }
            Err(_) => Who::new(TextValue::NotRecorded(reason(NO_SLOT))),
        },
        Cell::Text(text) => Who::new(text.clone()),
        _ => Who::new(TextValue::NotRecorded(reason(NO_SLOT))),
    }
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

pub fn events_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let labels = Labels::of(beside);
    let added_fmt = Format::Number(NumberFormat::new(FIXED5).signed().percent(Percent::Points));
    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Created").id();
    let country = t.who("country", "Country").id();
    let event = t.text("reason", "Event").id();
    let added = t.figure("added", "Adds", added_fmt).id();
    let until = t.text("until", "Listed Until").id();
    t.title(THREAT_EVENTS.title);
    views::log::gaps(&mut t, page);
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let cells = &o.cells;
        let look_hour = o.born.min(hour);
        t.row(&key)
            .hour(o.born)
            .date(date, date_value(&cells[CREATED]))
            .who(country, who(&labels, &cells[SLOT], look_hour))
            .text(event, text(&cells[REASON]))
            .figure(added, Figure::of(value(&cells[ADDED])))
            .text(until, until_text(&cells[UNTIL]));
    }
    t.counted(page.total, "Threat Event", "Threat Events");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        let why = views::log::none(options, CHOSEN.name, beside, page, |name| format!("No event involving {name} has changed world tension"), "No event has changed world tension");
        t.empty_matching(EMPTY, EMPTY_UNFILTERED, why.as_deref());
    }
    t.build().map_err(views::not_built)
}

pub static EVENTS: View = View {
    kind: "world-tension",
    view: "events",
    title: "World Tension",
    group: "Diplomacy",
    label: "Threat Events",
    family: Family::Table,
    reads: READS,
    options: &[views::log::SEARCH, CHOSEN],
    choose: None,
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: events_table, filter, sift: views::log::searched })),
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use dataset::log::Filter;
    use dataset::log_read::Ask;
    use dataset::testing::{Campaign, holder, recording, snapshot};
    use dataset::{Registration, State};
    use replay_data::rows::{TableId, TagNameRow, ThreatSourceRow};
    use timeline::Span;
    use views::{Beside, Family, OptionValue, Side};
    use widget_data::model::{Cell, Column, Paint, RowKey, Table};
    use widget_data::{Fixed, TextValue, Value};

    use super::*;

    fn source(ordinal: u32, country: u32, date: i32, final_raw: i64, reason: &[u8]) -> ThreatSourceRow {
        ThreatSourceRow { ordinal, country, second_country: 0, current_raw: final_raw, final_raw, daily_raw: 0, date, reason: reason.to_vec() }
    }

    fn campaign() -> Campaign {
        let recording = recording(1, |synthetic, h| {
            let holders = if h < 12 {
                vec![holder("K00", 0, 0, 100), holder("K01", 1, 1, 101)]
            } else {
                vec![holder("K02", 2, 0, 102), holder("K01", 1, 1, 101)]
            };
            snapshot(synthetic, TableId::TagHolders, &holders);
            snapshot(synthetic, TableId::TagNames, &[
                TagNameRow { number: 0, tag: b"K00".to_vec() },
                TagNameRow { number: 1, tag: b"K01".to_vec() },
                TagNameRow { number: 2, tag: b"K02".to_vec() },
            ]);
            if (8..=9).contains(&h) {
                return;
            }
            let mut rows = Vec::new();
            if h < 6 {
                rows.push(source(0, 100, 0, if h < 4 { 500_000 } else { 750_000 }, b"\x11YBorder dispute in Korval\x11!"));
            }
            if (2..8).contains(&h) {
                rows.push(source(1, 101, 2, -250_000, b"Treaty of Dren"));
            }
            if (3..15).contains(&h) {
                rows.push(source(2, 0, 3, 100_000, b"Global crisis"));
            }
            if (5..14).contains(&h) {
                rows.push(source(3, 999, 5, 200_000, b"Unheld claim"));
            }
            if h >= 13 {
                rows.push(source(4, 102, 13, 300_000, b"New pact\x14"));
            }
            snapshot(synthetic, TableId::ThreatSources, &rows);
        });
        let stretches = vec![(0, 0, 14), (0, 17, 21)];
        Campaign { facts: dataset::Facts::default(), recording, stretches, span: Span::new(0, 21).unwrap(), witnessed: BTreeMap::new() }
    }

    fn instance() -> Instance {
        THREAT_EVENTS.instance(THREAT_EVENTS.defaults())
    }

    fn all() -> Ask {
        Ask { offset: 0, limit: 20, filter: None, sift: Default::default() }
    }

    fn holders_state() -> Arc<State> {
        let mut t = Table::new(dataset::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let known = |text: &str| TextValue::Known(Text::new(text).unwrap());
        let int = |v: i64| Cell::Value(Value::known(Fixed::from(v)));
        let row = |name: &str, paint: u8, tag: &str, slot: i64, first: i64, last: Option<i64>| {
            vec![
                Cell::Text(known(name)),
                Cell::Paint(Paint::Series(paint)),
                Cell::Art(dataset::art::flag([tag], tag)),
                Cell::Text(known(tag)),
                int(slot),
                int(first),
                last.map_or(Cell::Empty, int),
            ]
        };
        t.push(RowKey::from("K00#0@0"), row("Kandor", 1, "K00", 0, 0, Some(11))).unwrap();
        t.push(RowKey::from("K02#0@12"), row("Covet", 3, "K02", 0, 12, None)).unwrap();
        t.push(RowKey::from("K01#1@0"), row("Brell", 2, "K01", 1, 0, None)).unwrap();
        Arc::new(State::new(t))
    }

    #[test]
    fn threat_events_logs_births_amendments_drops_blind_recovery_gaps_and_filters() {
        let campaign = campaign();
        let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &instance());

        let at5 = baked.page(5, all());
        assert_eq!(at5.total, 4);
        assert!(!at5.bounded);
        let first = &at5.rows[3].occurrence;
        assert_eq!(first.born, 0);
        assert_eq!(first.cells[CREATED], Cell::Int(0));
        assert_eq!(first.cells[SLOT], Cell::Int(0));
        assert_eq!(first.cells[REASON], Cell::Text(TextValue::Known(Text::new("Border dispute in Korval").unwrap())));
        assert_eq!(first.cells[ADDED], Cell::Value(Value::known(Fixed::from_i64(750_000, FIXED5).unwrap())), "final_raw change amends the occurrence");
        assert_eq!(first.cells[UNTIL], Cell::Empty);

        let world_ev = &at5.rows[1].occurrence;
        assert!(matches!(&world_ev.cells[SLOT], Cell::Text(TextValue::NotApplicable(why)) if why.as_str() == NO_COUNTRY));
        let stray_ev = &at5.rows[0].occurrence;
        assert!(matches!(&stray_ev.cells[SLOT], Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == NO_SLOT));

        let at14 = baked.page(14, all());
        assert_eq!(at14.total, 5);
        assert!(at14.bounded, "blind hours 8..=9 make the count a lower bound");
        assert_eq!(at14.gaps.len(), 1);
        assert_eq!((at14.gaps[0].first, at14.gaps[0].last), (8, 9));

        let first = &at14.rows[4].occurrence;
        assert_eq!(first.cells[UNTIL], Cell::Int(5), "dropped on contiguous hour 6 sets listed until to hour 5");
        let second = &at14.rows[3].occurrence;
        assert!(matches!(&second.cells[UNTIL], Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("hour 8 to hour 9")), "dropped across blind hours marks listed until not recorded: {:?}", second.cells[UNTIL]);
        let fifth = &at14.rows[0].occurrence;
        assert!(matches!(&fifth.cells[REASON], Cell::Text(TextValue::Partial { text, reason, .. }) if text.as_str() == "New pact" && reason.as_str() == UNSUPPORTED_CONTROL));

        let filtered = baked.page(14, Ask { filter: Some(Filter::one(SLOT as u8, 0)), ..all() });
        assert_eq!(filtered.total, 2, "slot 0 matches K00's early event and K02's later event");

        let after_gap = baked.page(18, all());
        assert_eq!(after_gap.gaps.len(), 2, "blind stretch 8..=9 and session gap 15..=16");
        assert_eq!((after_gap.gaps[1].first, after_gap.gaps[1].last), (15, 16));
        assert_eq!(after_gap.total, 6, "an event still listed in the next session begins again");
    }

    #[test]
    fn world_tension_events_view_names_each_row_by_its_holder_at_birth_and_formats_signed_percent() {
        assert_eq!((EVENTS.kind, EVENTS.view, EVENTS.title, EVENTS.label, EVENTS.group, EVENTS.family), ("world-tension", "events", "World Tension", "Threat Events", "Diplomacy", Family::Table));
        assert_eq!(EVENTS.hosted(), Ok(()));
        let campaign = campaign();
        let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &instance());
        let page = baked.page(14, all());
        let sides = [Side::Read(holders_state())];
        let beside = Beside::new(EVENTS.beside(), &sides);
        let options = EVENTS.options([]).unwrap();
        let model = events_table(&options, &page, &beside, 14).unwrap();
        let country = model.column("country").unwrap();
        let added = model.column("added").unwrap();
        let until = model.column("until").unwrap();
        let early = model.rows().position(&RowKey::from("0-0")).unwrap();
        let late = model.rows().position(&RowKey::from("13-4")).unwrap();
        assert_eq!(widget_models::table::exact_text(&model, early, country), "Kandor", "hour-0 event on slot 0 keeps Kandor even after K02 took slot 0 at hour 12");
        assert_eq!(widget_models::table::exact_text(&model, late, country), "Covet", "hour-13 event on slot 0 is named Covet");
        assert_eq!(widget_models::table::exact_text(&model, early, added), "+7.5%");
        let second = model.rows().position(&RowKey::from("2-1")).unwrap();
        assert_eq!(widget_models::table::exact_text(&model, second, added), "\u{2212}2.5%");
        assert_eq!(widget_models::table::exact_text(&model, late, until), STILL_LISTED);
        assert_eq!(model.spec().gaps.len(), 1);
        assert!(model.spec().end_note.as_deref().is_some_and(|n| n == "5 Threat Events"));

        let opt = EVENTS.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("K01#1"))))]).unwrap();
        assert_eq!(filter(&opt), Some(Filter::one(SLOT as u8, 1)));
    }

    #[test]
    fn threat_events_is_a_function_of_the_recording_and_pinned() {
        let campaign = campaign();
        let reg = Registration::Stream(&DATASET);
        let inst = instance();
        dataset_fixtures::shapes::property(&campaign, reg, &inst, 16).unwrap();
    }
}
