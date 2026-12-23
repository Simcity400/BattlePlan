use std::borrow::Cow;
use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::sync::Arc;

use app_agent::envelope::{self, Reasons, State as CellState};
use app_agent::{Failure, SCHEMA_VERSION, Warning};
use dashboard_engine::{Content, Found, Request};
use dataset::log_read::Page;
use dataset::stream::Dark;
use dataset::{CellKind, ColumnSpec, Descriptor, Instance, Shape, State};
use game_model::calendar::{GameDate, engine_hour, game_date};
use serde_json::{Map, Value, json};
use timeline::Quality;
use views::{Base, Beside, LogAsk, Scope, Side};
use widget_core::model::{Cell, Paint};
use widget_core::{Bound, Fixed, TextValue, Value as Number};

pub(crate) const UNKNOWN_DATASET: &str = "No dataset is named";
pub(crate) const NOT_A_PARAMETER: &str = "is not a parameter of";
pub(crate) const NOT_A_CHOICE: &str = "cannot be";
pub const OUTSIDE: &str = "is outside the history read";
pub const UNREADABLE: &str = "cannot be read";
pub const PAGE: u32 = 256;
pub(crate) const SERIES_ROW: &str = "A series row holds one measure; its other measure columns are null.";

pub(crate) const HELD_BACK: &str = "The game never shows these to a player, so they are left out unless hidden content is asked for";
const NO_NAME: &str = "This dataset holds no name column, so its rows are named by their key only.";

pub fn when(text: &str) -> Result<i32, Failure> {
    if let Ok(hour) = text.parse::<i32>() {
        return Ok(hour);
    }
    let parts: Vec<&str> = text.split('.').collect();
    let number = |at: usize| parts.get(at).and_then(|part| part.parse::<u32>().ok());
    let date = match (parts.len(), number(0), number(1), number(2)) {
        (3 | 4, Some(year), Some(month), Some(day)) => {
            let hour = if parts.len() == 4 { number(3) } else { Some(1) };
            match (i32::try_from(year), u8::try_from(month), u8::try_from(day), hour.and_then(|h| u8::try_from(h).ok())) {
                (Ok(year), Ok(month), Ok(day), Some(hour)) => engine_hour(GameDate { year, month, day, hour }),
                _ => None,
            }
        }
        _ => None,
    };
    date.ok_or_else(|| Failure::usage("args.invalid", format!("{text:?} is neither a game hour nor a game date YEAR.MONTH.DAY or YEAR.MONTH.DAY.HOUR (HOUR 1 to 24).")))
}

pub fn date(hour: i32) -> Option<String> {
    game_date(hour).map(|d| format!("{}.{}.{}.{}", d.year, d.month, d.day, d.hour))
}

pub fn time(hour: i32) -> Value {
    json!({ "hour": hour, "date": date(hour) })
}

pub(crate) fn shown_date(hour: i32) -> Value {
    widget_core::date::date_parts(hour).map_or(Value::Null, |_| Value::String(widget_core::date::format_date_time(hour)))
}

fn dated(hour: i32) -> String {
    match date(hour) {
        Some(date) => format!("{hour} ({date})"),
        None => hour.to_string(),
    }
}

pub fn nearest(name: &str) -> Vec<String> {
    app_agent::request::nearest(name, catalogue::datasets().map(|d| d.name()))
}

fn parameters(descriptor: &Descriptor) -> String {
    if descriptor.params.is_empty() {
        return "none".to_owned();
    }
    descriptor.params.iter().map(|p| format!("{}={} (default {})", p.name, p.choices.join("|"), p.default)).collect::<Vec<_>>().join(", ")
}

pub fn instance(name: &str, params: &[(String, String)]) -> Result<Instance, Failure> {
    let Some(registration) = crate::details::reading::registered(name) else {
        let near = nearest(name);
        return Err(Failure::usage("dataset.unknown", format!("{UNKNOWN_DATASET} {name}.")).hint(format!("Nearest: {}. `data datasets` lists them all.", near.join(", "))).details(json!({ "nearest": near })));
    };
    let descriptor = registration.descriptor();
    let given = params.iter().map(|(name, value)| (name.as_str(), value.as_str()));
    let chosen = descriptor.params(given).map_err(|error| match error {
        dataset::ParamError::Unknown { dataset, name } => Failure::usage("param.unknown", format!("{name:?} {NOT_A_PARAMETER} {dataset}; its parameters: {}", parameters(descriptor))),
        dataset::ParamError::Choice { dataset, name, value } => Failure::usage("param.choice", format!("{dataset} parameter {name} {NOT_A_CHOICE} {value:?}; its parameters: {}", parameters(descriptor))),
    })?;
    Ok(descriptor.instance(chosen))
}

fn kind(shape: Shape) -> &'static str {
    match shape {
        Shape::Table | Shape::Countries(_) => "table",
        Shape::Series => "series",
        Shape::History => "history",
        Shape::Log => "log",
    }
}

fn cell_kind(kind: CellKind) -> &'static str {
    match kind {
        CellKind::Text => "text",
        CellKind::Value => "value",
        CellKind::Paint => "paint",
        CellKind::Art => "art",
        CellKind::List => "list",
    }
}

const SERIES_SLOT: ColumnSpec = ColumnSpec::new(views::series::SLOT, CellKind::Value, "The holder's slot, the slot of world.countries' TAG#slot rows").label("Slot");
const SERIES_PART: ColumnSpec = ColumnSpec::new(views::series::PART, CellKind::Value, "The part of the series key; where the dataset has several measures, the measure's place among its columns, and the row's measure cell is that column").label("Part");
const SERIES_KEY: ColumnSpec = ColumnSpec::new(views::series::KEY, CellKind::Value, "The series key the value is held under, as the dataset's key describes it").label("Key");

fn reading_specs(descriptor: &Descriptor) -> Vec<&'static ColumnSpec> {
    match descriptor.shape {
        Shape::Series => [&dataset::PAINT, &dataset::ART].into_iter().chain(descriptor.columns.iter()).chain([&SERIES_SLOT, &SERIES_PART, &SERIES_KEY]).collect(),
        Shape::Table | Shape::Countries(_) | Shape::History | Shape::Log => descriptor.columns.iter().filter(|column| column.key != dataset::NAME.key).collect(),
    }
}

fn spec_json(c: &ColumnSpec) -> Value {
    column_json(c, c.key, c.label)
}

fn column_json(spec: &ColumnSpec, key: &str, label: &str) -> Value {
    json!({ "key": key, "label": label, "kind": cell_kind(spec.kind), "unit": spec.unit, "decimals": spec.decimals })
}

fn descriptor_json(descriptor: &Descriptor) -> Value {
    json!({
        "name": descriptor.name,
        "title": descriptor.title,
        "kind": kind(descriptor.shape),
        "version": descriptor.version,
        "cadence": match descriptor.cadence { dataset::Cadence::Hourly => "hourly", dataset::Cadence::Daily => "daily" },
        "content": descriptor.content,
        "key": descriptor.key,
        "missing": descriptor.missing,
        "parameters": descriptor.params.iter().map(|p| json!({ "name": p.name, "default": p.default, "choices": p.choices, "meaning": p.meaning })).collect::<Vec<_>>(),
        "columns": descriptor.columns.iter().map(|c| json!({ "key": c.key, "label": c.label, "kind": cell_kind(c.kind), "unit": c.unit, "decimals": c.decimals, "family": c.family, "indexed": c.indexed, "meaning": c.meaning })).collect::<Vec<_>>(),
    })
}

pub fn datasets(matching: Option<&str>, only: Option<&str>) -> Value {
    let mut all: Vec<&'static Descriptor> = catalogue::datasets().map(|d| d.descriptor()).collect();
    all.sort_by_key(|d| d.name);
    let needle = matching.map(str::to_lowercase);
    let listed: Vec<Value> = all
        .into_iter()
        .filter(|d| needle.as_ref().is_none_or(|needle| d.name.to_lowercase().contains(needle) || d.title.to_lowercase().contains(needle)))
        .filter(|d| only.is_none_or(|only| kind(d.shape) == only))
        .map(|d| json!({ "name": d.name, "title": d.title, "kind": kind(d.shape), "version": d.version, "cadence": match d.cadence { dataset::Cadence::Hourly => "hourly", dataset::Cadence::Daily => "daily" }, "parameters": d.params.len() }))
        .collect();
    json!({ "datasets": listed })
}

pub fn describe(name: &str) -> Result<Value, Failure> {
    Ok(descriptor_json(instance(name, &[])?.descriptor))
}

pub trait Reads {
    fn ask(&mut self, instance: &Instance, request: &Request) -> Found;

    fn shown(&self, _instance: &Instance, _state: &State) -> Result<(), Failure> {
        Ok(())
    }
}

fn names_for(descriptor: &Descriptor) -> &'static Descriptor {
    if descriptor.name == dataset::factions::STRENGTH { &dataset::factions::FACTION_NAMES } else { &dataset::holders::HOLDERS }
}

fn request(hour: i32, generation: u64, window: Option<Scope>) -> Request {
    Request { source: 0, hour, generation, stretch: 0, serial: 0, window }
}

fn refusal(instance: &Instance, hour: i32, found: Found) -> Failure {
    match found {
        Found::Reading { .. } => Failure::failed("data.unreadable", format!("{instance} gave a reading this command does not know at hour {hour}")),
        Found::Nothing => Failure::failed("data.notRecorded", format!("{instance} was not recorded at hour {}.", dated(hour))),
        Found::Outside => Failure::usage("hour.outside", format!("Hour {} {OUTSIDE}", dated(hour))),
        Found::Gap(gap) => Failure::failed("data.notRecorded", gap.reason.to_string()),
        Found::Failed(why) | Found::NotOverTime(why) | Found::NotShown(why) => Failure::failed("data.unreadable", why),
        Found::NotUpToDate(reason) => Failure::failed("data.notUpToDate", reason),
    }
}

pub struct TableReading {
    pub shows: i32,
    pub quality: Quality,
    pub state: Arc<State>,
}

pub enum Table {
    Read(TableReading),
    Nothing(String),
}

pub fn table_at(store: &mut dyn Reads, instance: &Instance, hour: i32) -> Result<Table, Failure> {
    let (shows, quality, state) = match store.ask(instance, &request(hour, 0, None)) {
        Found::Reading { shows, quality, content: Content::Table(state) } => (shows, quality, state),
        Found::Gap(gap) => (hour, Quality::Exact, Arc::new(State::with_missing(widget_core::model::Table::default(), gap.reason))),
        Found::Nothing => return Ok(Table::Nothing(format!("{instance} was not recorded at this hour."))),
        found => return Err(refusal(instance, hour, found)),
    };
    if instance.descriptor.shape != Shape::Series && !named_by_holders(instance.descriptor, &state) {
        return Ok(Table::Read(TableReading { shows, quality, state }));
    }
    let names = names_for(instance.descriptor);
    let side = match store.ask(&names.instance(names.defaults()), &request(hour, 0, None)) {
        Found::Reading { content: Content::Table(held), .. } => Side::Read(held),
        Found::Nothing => Side::Without(format!("{} was not recorded at this hour.", names.name).into()),
        Found::Failed(why) | Found::NotOverTime(why) | Found::NotShown(why) | Found::NotUpToDate(why) => Side::Without(why.into()),
        Found::Gap(gap) => Side::Without(gap.reason.into()),
        Found::Outside | Found::Reading { .. } => Side::Without(format!("{} gave no table at this hour.", names.name).into()),
    };
    let named = views::series::label_every_row(&state, &Beside::new(&[views::Read { dataset: names, params: &[] }], &[side]));
    store.shown(instance, &named)?;
    Ok(Table::Read(TableReading { shows, quality, state: named }))
}

fn named_by_holders(descriptor: &Descriptor, state: &State) -> bool {
    let table = &state.table;
    let slotted = descriptor.columns.iter().any(|column| column.key == views::series::SLOT && column.kind == CellKind::Value);
    let unnamed = table.column(dataset::NAME.key).is_some_and(|name| table.rows().iter().all(|row| matches!(row.cells[name], Cell::Empty)));
    let by_slot = table.rows().iter().all(|row| row.key.as_str().starts_with('#'));
    slotted && unnamed && by_slot && !table.rows().is_empty()
}

pub(crate) fn log_page(store: &mut dyn Reads, instance: &Instance, hour: i32, offset: u64, limit: u32, generation: u64) -> Result<Page, Failure> {
    log_page_shallow(store, instance, hour, offset, limit, generation, false)
}

pub(crate) fn log_page_shallow(store: &mut dyn Reads, instance: &Instance, hour: i32, offset: u64, limit: u32, generation: u64, shallow: bool) -> Result<Page, Failure> {
    let offset = u32::try_from(offset).map_err(|_| Failure::failed("data.unreadable", format!("{instance} holds more occurrences after the hours asked than the store's log read can skip ({offset})")))?;
    let scope = Scope { trailing: None, px: 0, zoom: None, log: Some(LogAsk { offset, limit, filter: None, shallow, feed_kinds: None, sift: Default::default() }) };
    match store.ask(instance, &request(hour, generation, Some(scope))) {
        Found::Reading { shows, content: Content::Window(slice), .. } if shows == hour => match &slice.window.base {
            Base::Log(page) => Ok(page.as_ref().clone()),
            Base::Series(_) | Base::History { .. } => Err(Failure::failed("data.unreadable", format!("{instance} did not read as a log"))),
        },
        Found::Reading { shows, .. } => Err(Failure::failed("data.notRecorded", format!("{instance} is recorded only through hour {}, before the requested hour {}.", dated(shows), dated(hour)))),
        other => Err(refusal(instance, hour, other)),
    }
}

fn number_json(value: Fixed) -> Value {
    Value::Number(value.to_string().parse().expect("Fixed prints a finite decimal"))
}

fn paint(paint: Paint) -> String {
    match paint {
        Paint::Recorded(c) => format!("#{:02x}{:02x}{:02x}{:02x}", c.r(), c.g(), c.b(), c.a()),
        Paint::Series(slot) => format!("series {slot}"),
        Paint::Role(role) => role.name().to_owned(),
        Paint::UnknownRole(role) => role.name().to_owned(),
    }
}

pub fn bound(bound: Bound) -> CellState {
    match bound {
        Bound::Partial => CellState::Partial,
        Bound::AtLeast => CellState::AtLeast,
    }
}

pub fn cell(cell: &Cell, reasons: &mut Reasons) -> Value {
    match cell {
        Cell::Empty => Value::Null,
        Cell::Value(Number::Known(n)) => number_json(n.get()),
        Cell::Value(Number::Zero) => json!(0),
        Cell::Value(Number::Partial { value, reason, bound: b }) => envelope::cell(bound(*b), Some(number_json(*value)), reasons.index(reason.as_str())),
        Cell::Value(Number::NotRecorded(reason)) | Cell::Text(TextValue::NotRecorded(reason)) => envelope::cell(CellState::NotRecorded, None, reasons.index(reason.as_str())),
        Cell::Value(Number::NotApplicable(reason)) | Cell::Text(TextValue::NotApplicable(reason)) => envelope::cell(CellState::NotApplicable, None, reasons.index(reason.as_str())),
        Cell::Value(Number::Pending(reason)) | Cell::Text(TextValue::Pending(reason)) => envelope::cell(CellState::Pending, None, reasons.index(reason.as_str())),
        Cell::Text(TextValue::Known(t)) => Value::String(t.as_str().to_owned()),
        Cell::Text(TextValue::Partial { text: t, reason, bound: b }) => envelope::cell(bound(*b), Some(Value::String(t.as_str().to_owned())), reasons.index(reason.as_str())),
        Cell::Art(art) => Value::String(art.handle.to_string()),
        Cell::Paint(p) => Value::String(paint(*p)),
        Cell::Key(key) => Value::String(key.as_str().to_owned()),
        Cell::Int(n) => json!(n),
        Cell::List(items) => Value::Array(items.iter().map(|item| self::cell(&Cell::Text(item.clone()), reasons)).collect()),
    }
}

fn quality(quality: Quality) -> &'static str {
    match quality {
        Quality::Exact => "exact",
        Quality::Coarse => "coarse",
        Quality::Beyond => "beyond",
    }
}

fn notes(state: &State, reasons: &mut Reasons) -> Map<String, Value> {
    let mut notes = Map::new();
    if let Some(missing) = &state.missing {
        let said = if missing.in_part() { envelope::cell(CellState::Partial, Some(Value::Null), reasons.index(missing)) } else { envelope::cell(CellState::NotRecorded, None, reasons.index(missing)) };
        notes.insert("missing".into(), said);
    }
    let population = &state.population;
    if let Some(why) = &population.refused {
        notes.insert("refused".into(), envelope::cell(CellState::NotRecorded, None, reasons.index(why.as_str())));
    }
    if population.unplaced > 0 {
        notes.insert("unplaced".into(), json!(population.unplaced));
    }
    if let Some(why) = &population.breakdown {
        notes.insert("breakdown".into(), envelope::cell(CellState::NotRecorded, None, reasons.index(why.as_str())));
    }
    notes
}

#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub from: i32,
    pub to: i32,
    pub every: Option<u32>,
    pub columns: Vec<String>,
    pub keys: Vec<String>,
    pub sort: Option<String>,
    pub desc: bool,
    pub found: RefCell<BTreeSet<usize>>,
}

pub struct Header {
    pub recording: String,
    pub branch: u64,
    pub warnings: Vec<Warning>,
}

pub(crate) fn refresh_warning(replaced_in_place: bool) -> Option<Warning> {
    replaced_in_place.then(|| Warning::new("recording.refreshed", "BattlePlan updated the recording’s saved analytics."))
}

impl Header {
    pub(crate) fn stream_prefix(&self, command: &str) -> String {
        let mut prefix = format!("{{\"schemaVersion\":{SCHEMA_VERSION},\"ok\":true,\"command\":{}", json!(command));
        if command.starts_with("dev ") {
            prefix.push_str(",\"unstable\":true");
        }
        if !self.warnings.is_empty() {
            let warnings = self.warnings.iter().map(|warning| json!({ "code": warning.code, "message": warning.message })).collect::<Vec<_>>();
            prefix.push_str(",\"warnings\":");
            prefix.push_str(&Value::Array(warnings).to_string());
        }
        prefix.push_str(",\"result\":");
        prefix
    }
}

impl Ask {
    pub fn hours(&self) -> Vec<i32> {
        let step = self.every.unwrap_or(1).max(1) as usize;
        let mut hours: Vec<i32> = (self.from..=self.to).step_by(step).collect();
        if hours.last() != Some(&self.to) {
            hours.push(self.to);
        }
        hours
    }

    fn keeps_key(&self, key: &str) -> bool {
        let held: Vec<usize> = self.keys.iter().enumerate().filter(|(_, wanted)| key == *wanted || key.strip_prefix(wanted.as_str()).is_some_and(|rest| rest.starts_with('#') || rest.starts_with(':'))).map(|(at, _)| at).collect();
        self.found.borrow_mut().extend(&held);
        self.keys.is_empty() || !held.is_empty()
    }

    fn unmatched(&self, cut: bool) -> Vec<String> {
        let found = self.found.borrow();
        self.keys.iter().enumerate().filter(|(at, _)| !cut && !found.contains(at)).map(|(_, key)| key.clone()).collect()
    }

    fn keeps_column(&self, key: &str) -> bool {
        self.columns.is_empty() || self.columns.iter().any(|wanted| wanted == key)
    }
}

fn header(instance: &Instance, ask: &Ask, header: &Header) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("recording".into(), json!(header.recording));
    out.insert("branch".into(), json!(header.branch));
    out.insert("dataset".into(), json!(instance.name()));
    out.insert("instance".into(), json!(instance.to_string()));
    out.insert("kind".into(), json!(kind(instance.descriptor.shape)));
    out.insert("version".into(), json!(instance.descriptor.version));
    out.insert("from".into(), time(ask.from));
    out.insert("to".into(), time(ask.to));
    out
}

pub(crate) fn check_selection(instance: &Instance, ask: &Ask) -> Result<(), Failure> {
    let specs = reading_specs(instance.descriptor);
    for wanted in &ask.columns {
        if !specs.iter().any(|spec| spec.key == wanted || (spec.family && wanted.starts_with(spec.key))) {
            return Err(Failure::usage("column.unknown", format!("{} has no column {wanted}.", instance.name())).hint(format!("Its columns: {}.", specs.iter().map(|spec| spec.key).collect::<Vec<_>>().join(", "))));
        }
    }
    if let Some(sort) = &ask.sort
        && !specs.iter().any(|spec| spec.key == sort || (spec.family && sort.starts_with(spec.key)))
    {
        return Err(Failure::usage("column.unknown", format!("--sort names {sort}, which {} doesn't have.", instance.name())));
    }
    if instance.descriptor.shape == Shape::Log && (!ask.keys.is_empty() || ask.sort.is_some() || ask.desc) {
        return Err(Failure::usage("args.invalid", format!("{} is a log. Logs return occurrences in recorded order and don't support --keys, --sort or --desc.", instance.name())));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageAsk {
    pub limit: usize,
    pub after: usize,
}

impl PageAsk {
    fn end(self) -> usize {
        if self.limit == 0 { usize::MAX } else { self.after.saturating_add(self.limit) }
    }
}

struct TablePage {
    bounds: PageAsk,
    seen: usize,
    cut: bool,
}

impl TablePage {
    fn new(bounds: PageAsk) -> Self {
        Self { bounds, seen: 0, cut: false }
    }

    fn rows(&mut self, count: usize) -> Option<std::ops::Range<usize>> {
        let first = self.seen;
        self.seen += count;
        let after = self.bounds.after;
        let end = self.bounds.end();
        if first < after && self.seen <= after {
            return None;
        }
        if first >= end {
            self.cut = true;
            return None;
        }
        self.cut = self.seen > end;
        Some(after.saturating_sub(first)..(end - first).min(count))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StreamSummary {
    pub readings: usize,
    pub rows: usize,
    pub unmatched: Vec<String>,
}

#[derive(Debug)]
pub enum StreamError {
    BeforeOutput(Failure),
    MidStream(Failure),
}

impl StreamError {
    pub(crate) fn into_failure(self) -> Failure {
        match self {
            StreamError::BeforeOutput(failure) | StreamError::MidStream(failure) => failure,
        }
    }
}

fn write_failure(error: io::Error) -> Failure {
    Failure::failed("write.failed", error.to_string())
}

pub fn read(store: &mut dyn Reads, instance: &Instance, ask: &Ask, head: &Header, progress: &dyn Fn(usize, usize)) -> Result<Value, Failure> {
    read_paged(store, instance, ask, head, PageAsk::default(), progress)
}

pub fn read_paged(store: &mut dyn Reads, instance: &Instance, ask: &Ask, head: &Header, page_ask: PageAsk, progress: &dyn Fn(usize, usize)) -> Result<Value, Failure> {
    check_selection(instance, ask)?;
    let mut reasons = Reasons::default();
    let mut out = header(instance, ask, head);
    let cut = match instance.descriptor.shape {
        Shape::Table | Shape::Countries(_) | Shape::Series => tables_paged(store, instance, ask, page_ask, &mut reasons, &mut out, progress)?,
        Shape::Log => log_paged(store, instance, ask, page_ask, &mut reasons, &mut out)?,
        Shape::History => history_paged(store, instance, ask, page_ask, &mut reasons, &mut out)?,
    };
    out.insert("reasons".into(), reasons.into_json());
    out.insert("truncated".into(), json!(cut));
    if cut {
        out.insert("next".into(), json!(format!("r{}", page_ask.end())));
    }
    let unmatched = ask.unmatched(cut);
    if !unmatched.is_empty() {
        out.insert("unmatchedKeys".into(), json!(unmatched));
    }
    Ok(Value::Object(out))
}

struct Written<'t> {
    key: String,
    cells: Vec<(&'t str, &'t Cell)>,
}

fn written_cell<'t>(cells: &[(&str, &'t Cell)], key: &str) -> &'t Cell {
    cells.iter().find(|(column, _)| *column == key).map_or(&Cell::Empty, |(_, value)| *value)
}

type TableColumns = Vec<(String, Value)>;

fn include_family_columns(descriptor: &Descriptor, ask: &Ask, table: &widget_core::model::Table, columns: &mut TableColumns) {
    for column in table.columns() {
        let Some(family) = descriptor.column(&column.key).filter(|spec| spec.family) else { continue };
        if !ask.keeps_column(family.key) && !ask.keeps_column(&column.key) {
            continue;
        }
        if !columns.iter().any(|(key, _)| key == column.key.as_ref()) {
            columns.push((column.key.to_string(), column_json(family, &column.key, &column.label)));
        }
    }
}

fn table_readings(
    store: &mut dyn Reads,
    instance: &Instance,
    ask: &Ask,
    page: PageAsk,
    progress: &dyn Fn(usize, usize),
) -> Result<(TableColumns, impl Iterator<Item = Result<(i32, Table), Failure>>), Failure> {
    let descriptor = instance.descriptor;
    let hours = ask.hours();
    let total = hours.len();
    progress(0, total);
    let first = table_at(store, instance, hours[0])?;
    let mut columns: TableColumns = reading_specs(descriptor).into_iter().filter(|spec| !spec.family && ask.keeps_column(spec.key)).map(|spec| (spec.key.to_owned(), spec_json(spec))).collect();
    if descriptor.columns.iter().any(|spec| spec.family && (ask.columns.is_empty() || ask.columns.iter().any(|key| key.starts_with(spec.key)))) {
        let mut seen = 0;
        for &hour in &hours {
            let later;
            let table = if hour == hours[0] {
                &first
            } else {
                later = table_at(store, instance, hour)?;
                &later
            };
            let Table::Read(read) = table else { continue };
            let table = &read.state.table;
            include_family_columns(descriptor, ask, table, &mut columns);
            if page.limit > 0 {
                seen += if ask.keys.is_empty() {
                    table.rows().len()
                } else {
                    (0..table.rows().len()).filter(|&at| ask.keeps_key(&written(descriptor, table, at).key)).count()
                };
                if seen >= page.end() {
                    break;
                }
            }
        }
    }
    let start = std::iter::once(Ok((hours[0], first)));
    let rest = hours.into_iter().enumerate().skip(1).map(move |(done, hour)| {
        progress(done, total);
        table_at(store, instance, hour).map(|table| (hour, table))
    });
    Ok((columns, start.chain(rest)))
}

fn measure_of(descriptor: &Descriptor, table: &widget_core::model::Table, row: usize) -> Option<(u64, &'static ColumnSpec)> {
    if descriptor.shape != Shape::Series || descriptor.columns.len() < 2 {
        return None;
    }
    let part = table.column(views::series::PART).and_then(|column| table.cell(row, column).int()).and_then(|part| u64::try_from(part).ok())?;
    Some((part, descriptor.columns.get(usize::try_from(part).ok()?)?))
}

fn written<'t>(descriptor: &Descriptor, table: &'t widget_core::model::Table, row: usize) -> Written<'t> {
    let key = table.rows()[row].key.as_str();
    let cells = table.columns().iter().zip(&table.rows()[row].cells).map(|(column, cell)| (&*column.key, cell));
    let Some((part, measure)) = measure_of(descriptor, table, row) else {
        return Written { key: key.to_owned(), cells: cells.collect() };
    };
    let first = descriptor.columns[0].key;
    let key = match key.strip_suffix(&format!(":{part}")) {
        Some(base) => format!("{base}:{}", measure.key),
        None => format!("{key}:{}", measure.key),
    };
    Written { key, cells: cells.map(|(column, cell)| (if column == first { measure.key } else { column }, cell)).collect() }
}

fn name_of(state: &State, row: usize, reasons: &mut Reasons) -> Value {
    match state.table.column(dataset::NAME.key) {
        Some(column) => cell(state.table.cell(row, column), reasons),
        None => envelope::cell(CellState::NotApplicable, None, reasons.index(NO_NAME)),
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum SortValue<'a> {
    Number(Fixed),
    Text(Cow<'a, str>),
    Empty,
}

fn sort_key(cell: &Cell) -> (u8, SortValue<'_>) {
    match cell {
        Cell::Int(n) => (0, SortValue::Number(Fixed::from(*n))),
        Cell::Value(Number::Known(n)) => (0, SortValue::Number(n.get())),
        Cell::Value(Number::Zero) => (0, SortValue::Number(Fixed::ZERO)),
        Cell::Text(TextValue::Known(text)) => (0, SortValue::Text(text.as_str().into())),
        Cell::Key(key) => (0, SortValue::Text(key.as_str().into())),
        Cell::Art(art) => (0, SortValue::Text(art.handle.as_ref().into())),
        Cell::Paint(p) => (0, SortValue::Text(paint(*p).into())),
        Cell::Value(Number::Partial { value, bound: b, .. }) => (bound(*b).rank(), SortValue::Number(*value)),
        Cell::Text(TextValue::Partial { text, bound: b, .. }) => (bound(*b).rank(), SortValue::Text(text.as_str().into())),
        Cell::Value(Number::NotRecorded(_)) | Cell::Text(TextValue::NotRecorded(_)) => (CellState::NotRecorded.rank(), SortValue::Empty),
        Cell::Value(Number::NotApplicable(_)) | Cell::Text(TextValue::NotApplicable(_)) => (CellState::NotApplicable.rank(), SortValue::Empty),
        Cell::Value(Number::Pending(_)) | Cell::Text(TextValue::Pending(_)) => (CellState::Pending.rank(), SortValue::Empty),
        Cell::List(items) => match items.first() {
            Some(first) => sort_key_of_text(first),
            None => (u8::MAX, SortValue::Empty),
        },
        Cell::Empty => (u8::MAX, SortValue::Empty),
    }
}

fn sort_key_of_text(text: &TextValue) -> (u8, SortValue<'_>) {
    match text {
        TextValue::Known(text) => (0, SortValue::Text(text.as_str().into())),
        TextValue::Partial { text, bound: b, .. } => (bound(*b).rank(), SortValue::Text(text.as_str().into())),
        TextValue::NotRecorded(_) => (CellState::NotRecorded.rank(), SortValue::Empty),
        TextValue::NotApplicable(_) => (CellState::NotApplicable.rank(), SortValue::Empty),
        TextValue::Pending(_) => (CellState::Pending.rank(), SortValue::Empty),
    }
}

fn build_table_reading(
    descriptor: &Descriptor,
    ask: &Ask,
    hour: i32,
    table: &Table,
    columns: &[(String, Value)],
    reasons: &mut Reasons,
    page: &mut TablePage,
) -> Option<(Value, usize)> {
    let read = match table {
        Table::Read(read) => read,
        Table::Nothing(why) => {
            page.rows(0)?;
            return Some((json!({ "hour": hour, "date": date(hour), "notRecorded": reasons.index(why) }), 0));
        }
    };
    let state = &read.state;
    let table = &state.table;
    let mut matching: Vec<_> = (0..table.rows().len())
        .filter_map(|at| {
            let row = written(descriptor, table, at);
            if !ask.keeps_key(&row.key) {
                return None;
            }
            Some((at, ask.sort.as_deref().map_or(&Cell::Empty, |key| written_cell(&row.cells, key))))
        })
        .collect();
    let range = page.rows(matching.len())?;
    if ask.sort.is_some() {
        if ask.desc {
            matching.sort_by_cached_key(|&(_, value)| {
                let (rank, key) = sort_key(value);
                (rank, Reverse(key))
            });
        } else {
            matching.sort_by_cached_key(|&(_, value)| sort_key(value));
        }
    }
    let slice = &matching[range];
    let mut rows = Vec::with_capacity(slice.len());
    for &(at, _) in slice {
        let row = written(descriptor, table, at);
        let mut cells = Vec::with_capacity(columns.len() + 2);
        cells.push(Value::String(row.key));
        cells.push(name_of(state, at, reasons));
        for (key, _) in columns {
            cells.push(cell(written_cell(&row.cells, key), reasons));
        }
        rows.push(Value::Array(cells));
    }
    let kept = rows.len();
    let mut reading = Map::new();
    reading.insert("hour".into(), json!(hour));
    reading.insert("date".into(), json!(date(hour)));
    reading.insert("shownDate".into(), shown_date(hour));
    reading.insert("shows".into(), json!(read.shows));
    reading.insert("quality".into(), json!(quality(read.quality)));
    let notes = notes(state, reasons);
    if !notes.is_empty() {
        reading.insert("notes".into(), Value::Object(notes));
    }
    reading.insert("rows".into(), Value::Array(rows));
    Some((Value::Object(reading), kept))
}

fn tables_paged(
    store: &mut dyn Reads,
    instance: &Instance,
    ask: &Ask,
    page_ask: PageAsk,
    reasons: &mut Reasons,
    out: &mut Map<String, Value>,
    progress: &dyn Fn(usize, usize),
) -> Result<bool, Failure> {
    let descriptor = instance.descriptor;
    let (columns, tables) = table_readings(store, instance, ask, page_ask, progress)?;
    let mut page = TablePage::new(page_ask);
    let mut readings = Vec::new();
    for next in tables {
        let (hour, table) = next?;
        if let Some((reading, _)) = build_table_reading(descriptor, ask, hour, &table, &columns, reasons, &mut page) {
            readings.push(reading);
        }
        if page.cut {
            break;
        }
    }
    if descriptor.shape == Shape::Series && descriptor.columns.len() > 1 {
        out.insert("note".into(), json!(SERIES_ROW));
    }
    out.insert("columns".into(), Value::Array(columns.into_iter().map(|(_, spec)| spec).collect()));
    out.insert("readings".into(), Value::Array(readings));
    Ok(page.cut)
}

fn dark(dark: &Dark) -> (&'static str, &str) {
    match dark {
        Dark::Gap(why) => ("gap", why),
        Dark::Blind(why) => ("blind", why),
    }
}

struct LogBounds {
    before: u64,
    total: u64,
    start_pos: u64,
    end_pos: u64,
    cut: bool,
    gaps: Vec<dataset::log::Run>,
    generation: u64,
}

fn log_bounds(store: &mut dyn Reads, instance: &Instance, ask: &Ask, page_ask: PageAsk) -> Result<LogBounds, Failure> {
    let (from, to) = (ask.from, ask.to);
    let mut generation = 0u64;
    let mut probe = |hour: i32, offset: u64, limit: u32| {
        generation += 1;
        log_page_shallow(store, instance, hour, offset, limit, generation, true)
    };
    let first = match probe(from - 1, 0, 1) {
        Ok(read) => read.total,
        Err(refused) if refused.class == app_agent::Class::Usage => 0,
        Err(refused) => return Err(Failure { message: format!("{instance} before hour {from}: {}", refused.message), ..refused }),
    };
    let head_page = probe(to, 0, 1)?;
    let total = head_page.total;
    let before = first.min(total);
    let start_pos = before.saturating_add(page_ask.after as u64).min(total);
    let end_pos = if page_ask.limit == 0 { total } else { start_pos.saturating_add(page_ask.limit as u64).min(total) };
    let cut = end_pos < total;
    let mut gaps = if total == 0 {
        head_page.gaps
    } else {
        probe(to, total - 1, 1)?.gaps
    };
    gaps.retain(|gap| gap.last >= from && gap.first <= to);
    gaps.sort_by_key(|gap| (gap.first, gap.last));
    Ok(LogBounds { before, total, start_pos, end_pos, cut, gaps, generation })
}

fn log_count_json(count: u64, gaps: &[dataset::log::Run], reasons: &mut Reasons) -> Value {
    if gaps.is_empty() {
        json!(count)
    } else if gaps.iter().all(|gap| matches!(gap.dark, Dark::Blind(_))) {
        envelope::cell(CellState::AtLeast, Some(json!(count)), reasons.index("Some hours asked were only partly recorded, so occurrences born in them may be missing"))
    } else {
        envelope::cell(CellState::AtLeast, Some(json!(count)), reasons.index("Some hours asked were not recorded, so occurrences born in them are not known"))
    }
}

fn log_gaps_json(gaps: &[dataset::log::Run], reasons: &mut Reasons) -> Value {
    Value::Array(
        gaps.iter()
            .map(|gap| {
                let (kind, why) = dark(&gap.dark);
                json!({ "first": time(gap.first), "last": time(gap.last), "kind": kind, "reason": reasons.index(why) })
            })
            .collect(),
    )
}

fn log_paged(store: &mut dyn Reads, instance: &Instance, ask: &Ask, page_ask: PageAsk, reasons: &mut Reasons, out: &mut Map<String, Value>) -> Result<bool, Failure> {
    let to = ask.to;
    let mut bounds = log_bounds(store, instance, ask, page_ask)?;
    let columns: Vec<(usize, &ColumnSpec)> = instance.descriptor.columns.iter().enumerate().filter(|(_, spec)| ask.keeps_column(spec.key)).collect();
    let cells = |all: &[Cell], reasons: &mut Reasons| columns.iter().map(|(at, _)| all.get(*at).map_or(Value::Null, |found| cell(found, reasons))).collect::<Vec<_>>();
    let mut occurrences = Vec::new();
    let mut hidden = 0;
    let mut at = bounds.start_pos;
    while at < bounds.end_pos {
        let end = at.saturating_add(u64::from(PAGE)).min(bounds.end_pos);
        let limit = u32::try_from(end - at).unwrap_or(PAGE);
        bounds.generation += 1;
        let read = log_page(store, instance, to, bounds.total - end, limit, bounds.generation)?;
        let mut rows: Vec<&dataset::log_read::Row> = read.rows.iter().filter(|row| row.position >= at && row.position < end).collect();
        rows.sort_by_key(|row| row.position);
        hidden += (end - at).saturating_sub(rows.len() as u64);
        for row in rows {
            let o = &row.occurrence;
            let children: Vec<Value> = o.children.iter().map(|child| json!({ "hour": child.hour, "date": date(child.hour), "cells": cells(&child.cells, reasons) })).collect();
            occurrences.push(json!({ "position": row.position, "born": o.born, "date": date(o.born), "id": o.id, "amended": o.amended, "cells": cells(&o.cells, reasons), "children": children }));
        }
        at = end;
    }
    let count = log_count_json(bounds.total - bounds.before, &bounds.gaps, reasons);
    out.insert("columns".into(), Value::Array(columns.iter().map(|(_, spec)| spec_json(spec)).collect()));
    out.insert("asOf".into(), time(to));
    out.insert("occurrences".into(), Value::Array(occurrences));
    out.insert("gaps".into(), log_gaps_json(&bounds.gaps, reasons));
    out.insert("count".into(), count);
    if hidden > 0 {
        out.insert("hidden".into(), json!({ "count": hidden, "reason": reasons.index(HELD_BACK) }));
    }
    Ok(bounds.cut)
}

fn history_slice(store: &mut dyn Reads, instance: &Instance, ask: &Ask) -> Result<(Vec<dataset::stream_replay::Run>, Vec<widget_models::timeline::Gap>), Failure> {
    let (from, to) = (ask.from, ask.to);
    let scope = Scope { trailing: None, px: 0, zoom: None, log: None };
    let slice = match store.ask(instance, &request(to, 1, Some(scope))) {
        Found::Reading { shows, content: Content::Window(slice), .. } if shows == to => slice,
        Found::Reading { shows, content: Content::Window(_), .. } => return Err(Failure::failed("data.notRecorded", format!("{instance} is recorded only through hour {}, before the requested hour {}.", dated(shows), dated(to)))),
        other => return Err(refusal(instance, to, other)),
    };
    let (runs, gaps, _) = views::history::runs(&slice, to).map_err(|why| Failure::failed("data.unreadable", format!("{instance} {why}")))?;
    let runs: Vec<_> = runs.into_iter().filter(|run| run.start <= to && run.end.is_none_or(|end| end >= from)).filter(|run| ask.keeps_key(&run.key.to_string())).collect();
    let gaps: Vec<_> = gaps.into_iter().filter(|gap| gap.first <= to && gap.last.is_none_or(|last| last >= from)).collect();
    Ok((runs, gaps))
}

fn darkness_name(kind: widget_core::model::Darkness) -> &'static str {
    match kind {
        widget_core::model::Darkness::Gap => "gap",
        widget_core::model::Darkness::Blind => "blind",
        widget_core::model::Darkness::Varies => "varies",
        widget_core::model::Darkness::Load => "load",
    }
}

fn history_paged(store: &mut dyn Reads, instance: &Instance, ask: &Ask, page_ask: PageAsk, reasons: &mut Reasons, out: &mut Map<String, Value>) -> Result<bool, Failure> {
    let to = ask.to;
    let (runs, gaps) = history_slice(store, instance, ask)?;
    let total = runs.len();
    let start = page_ask.after.min(total);
    let end = page_ask.end().min(total);
    let cut = end < total;
    let slice = &runs[start..end];
    out.insert("asOf".into(), time(to));
    out.insert("runFields".into(), json!(["key", "lane", "id", "start", "end", "heldBefore", "unseen"]));
    out.insert("runs".into(), Value::Array(slice.iter().map(|run| json!([run.key, run.lane, run.id, run.start, run.end, run.held_before, run.unseen])).collect()));
    out.insert("runDates".into(), Value::Array(slice.iter().map(|run| json!([date(run.start), run.end.and_then(date)])).collect()));
    out.insert("gaps".into(), Value::Array(gaps.iter().map(|gap| json!({ "first": time(gap.first), "last": gap.last.map(time), "kind": darkness_name(gap.kind), "reason": reasons.index(gap.reason.as_str()) })).collect()));
    out.insert("count".into(), json!(total));
    Ok(cut)
}

fn write_json_value(out: &mut dyn Write, value: &Value, pretty: bool) -> io::Result<()> {
    if pretty {
        serde_json::to_writer_pretty(out, value).map_err(io::Error::other)
    } else {
        serde_json::to_writer(out, value).map_err(io::Error::other)
    }
}

fn write_json_field(out: &mut dyn Write, comma: &mut bool, key: &str, value: &Value, pretty: bool) -> io::Result<()> {
    if *comma {
        out.write_all(b",")?;
    }
    *comma = true;
    serde_json::to_writer(&mut *out, key).map_err(io::Error::other)?;
    out.write_all(b":")?;
    write_json_value(out, value, pretty)
}

fn open_json_array(out: &mut dyn Write, comma: &mut bool, key: &str) -> io::Result<()> {
    if *comma {
        out.write_all(b",")?;
    }
    *comma = true;
    serde_json::to_writer(&mut *out, key).map_err(io::Error::other)?;
    out.write_all(b":[")
}

fn write_stream_head(out: &mut dyn Write, comma: &mut bool, instance: &Instance, ask: &Ask, head: &Header, envelope_command: Option<&str>, pretty: bool) -> io::Result<()> {
    if let Some(command) = envelope_command {
        out.write_all(head.stream_prefix(command).as_bytes())?;
    }
    out.write_all(b"{")?;
    for (key, value) in header(instance, ask, head) {
        write_json_field(out, comma, &key, &value, pretty)?;
    }
    Ok(())
}

fn write_stream_tail(out: &mut dyn Write, comma: &mut bool, reasons: Reasons, cut: bool, end: usize, envelope: bool, pretty: bool) -> io::Result<()> {
    write_json_field(out, comma, "reasons", &reasons.into_json(), pretty)?;
    write_json_field(out, comma, "truncated", &json!(cut), pretty)?;
    if cut {
        write_json_field(out, comma, "next", &json!(format!("r{end}")), pretty)?;
    }
    out.write_all(if envelope { b"}}\n" } else { b"}" })
}

#[expect(clippy::too_many_arguments, reason = "streaming JSON writes one reading or page at a time with optional CLI envelope and paging")]
pub fn stream_json(
    store: &mut dyn Reads,
    instance: &Instance,
    ask: &Ask,
    head: &Header,
    page_ask: PageAsk,
    envelope_command: Option<&str>,
    pretty: bool,
    out: &mut dyn Write,
    progress: &dyn Fn(usize, usize),
) -> Result<StreamSummary, StreamError> {
    check_selection(instance, ask).map_err(StreamError::BeforeOutput)?;
    let mut reasons = Reasons::default();
    let mut writer = BufWriter::with_capacity(64 << 10, out);
    let mut comma = false;
    let mut summary = StreamSummary::default();
    let end = page_ask.end();
    let envelope = envelope_command.is_some();

    let cut = match instance.descriptor.shape {
        Shape::Table | Shape::Countries(_) | Shape::Series => {
            let descriptor = instance.descriptor;
            let (columns, tables) = table_readings(store, instance, ask, page_ask, progress).map_err(StreamError::BeforeOutput)?;

            write_stream_head(&mut writer, &mut comma, instance, ask, head, envelope_command, pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            open_json_array(&mut writer, &mut comma, "readings").map_err(|e| StreamError::MidStream(write_failure(e)))?;
            let mut page = TablePage::new(page_ask);
            let mut first_item = true;
            for next in tables {
                let (hour, table) = next.map_err(StreamError::MidStream)?;
                if let Some((reading, kept)) = build_table_reading(descriptor, ask, hour, &table, &columns, &mut reasons, &mut page) {
                    if !first_item {
                        writer.write_all(b",").map_err(|e| StreamError::MidStream(write_failure(e)))?;
                    }
                    first_item = false;
                    write_json_value(&mut writer, &reading, pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
                    summary.readings += 1;
                    summary.rows += kept;
                }
                if page.cut {
                    break;
                }
            }
            writer.write_all(b"]").map_err(|e| StreamError::MidStream(write_failure(e)))?;
            if descriptor.shape == Shape::Series && descriptor.columns.len() > 1 {
                write_json_field(&mut writer, &mut comma, "note", &json!(SERIES_ROW), pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            }
            write_json_field(&mut writer, &mut comma, "columns", &Value::Array(columns.into_iter().map(|(_, spec)| spec).collect()), pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            page.cut
        }
        Shape::Log => {
            let to = ask.to;
            let mut bounds = log_bounds(store, instance, ask, page_ask).map_err(StreamError::BeforeOutput)?;
            let columns: Vec<(usize, &ColumnSpec)> = instance.descriptor.columns.iter().enumerate().filter(|(_, spec)| ask.keeps_column(spec.key)).collect();
            let cells = |all: &[Cell], reasons: &mut Reasons| columns.iter().map(|(at, _)| all.get(*at).map_or(Value::Null, |found| cell(found, reasons))).collect::<Vec<_>>();

            write_stream_head(&mut writer, &mut comma, instance, ask, head, envelope_command, pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            write_json_field(&mut writer, &mut comma, "columns", &Value::Array(columns.iter().map(|(_, spec)| spec_json(spec)).collect()), pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            write_json_field(&mut writer, &mut comma, "asOf", &time(to), pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            open_json_array(&mut writer, &mut comma, "occurrences").map_err(|e| StreamError::MidStream(write_failure(e)))?;

            let mut first_item = true;
            let mut hidden = 0;
            let mut at = bounds.start_pos;
            while at < bounds.end_pos {
                let chunk_end = at.saturating_add(u64::from(PAGE)).min(bounds.end_pos);
                let limit = u32::try_from(chunk_end - at).unwrap_or(PAGE);
                bounds.generation += 1;
                let read = log_page(store, instance, to, bounds.total - chunk_end, limit, bounds.generation).map_err(StreamError::MidStream)?;
                let mut rows: Vec<&dataset::log_read::Row> = read.rows.iter().filter(|row| row.position >= at && row.position < chunk_end).collect();
                rows.sort_by_key(|row| row.position);
                hidden += (chunk_end - at).saturating_sub(rows.len() as u64);
                for row in rows {
                    let o = &row.occurrence;
                    let children: Vec<Value> = o.children.iter().map(|child| json!({ "hour": child.hour, "date": date(child.hour), "cells": cells(&child.cells, &mut reasons) })).collect();
                    let item = json!({ "position": row.position, "born": o.born, "date": date(o.born), "id": o.id, "amended": o.amended, "cells": cells(&o.cells, &mut reasons), "children": children });
                    if !first_item {
                        writer.write_all(b",").map_err(|e| StreamError::MidStream(write_failure(e)))?;
                    }
                    first_item = false;
                    write_json_value(&mut writer, &item, pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
                    summary.rows += 1;
                }
                at = chunk_end;
            }
            writer.write_all(b"]").map_err(|e| StreamError::MidStream(write_failure(e)))?;
            let count_val = log_count_json(bounds.total - bounds.before, &bounds.gaps, &mut reasons);
            let gaps_val = log_gaps_json(&bounds.gaps, &mut reasons);
            write_json_field(&mut writer, &mut comma, "gaps", &gaps_val, pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            write_json_field(&mut writer, &mut comma, "count", &count_val, pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            if hidden > 0 {
                write_json_field(&mut writer, &mut comma, "hidden", &json!({ "count": hidden, "reason": reasons.index(HELD_BACK) }), pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            }
            bounds.cut
        }
        Shape::History => {
            let to = ask.to;
            let (runs, gaps) = history_slice(store, instance, ask).map_err(StreamError::BeforeOutput)?;
            let total = runs.len();
            let start = page_ask.after.min(total);
            let stop = end.min(total);
            let cut = stop < total;
            let slice = &runs[start..stop];
            summary.rows = slice.len();

            write_stream_head(&mut writer, &mut comma, instance, ask, head, envelope_command, pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            write_json_field(&mut writer, &mut comma, "asOf", &time(to), pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            write_json_field(&mut writer, &mut comma, "runFields", &json!(["key", "lane", "id", "start", "end", "heldBefore", "unseen"]), pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            open_json_array(&mut writer, &mut comma, "runs").map_err(|e| StreamError::MidStream(write_failure(e)))?;
            for (idx, run) in slice.iter().enumerate() {
                if idx > 0 {
                    writer.write_all(b",").map_err(|e| StreamError::MidStream(write_failure(e)))?;
                }
                let item = json!([run.key, run.lane, run.id, run.start, run.end, run.held_before, run.unseen]);
                write_json_value(&mut writer, &item, pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            }
            writer.write_all(b"]").map_err(|e| StreamError::MidStream(write_failure(e)))?;
            open_json_array(&mut writer, &mut comma, "runDates").map_err(|e| StreamError::MidStream(write_failure(e)))?;
            for (idx, run) in slice.iter().enumerate() {
                if idx > 0 {
                    writer.write_all(b",").map_err(|e| StreamError::MidStream(write_failure(e)))?;
                }
                let item = json!([date(run.start), run.end.and_then(date)]);
                write_json_value(&mut writer, &item, pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            }
            writer.write_all(b"]").map_err(|e| StreamError::MidStream(write_failure(e)))?;
            let gaps_val = Value::Array(gaps.iter().map(|gap| json!({ "first": time(gap.first), "last": gap.last.map(time), "kind": darkness_name(gap.kind), "reason": reasons.index(gap.reason.as_str()) })).collect());
            write_json_field(&mut writer, &mut comma, "gaps", &gaps_val, pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            write_json_field(&mut writer, &mut comma, "count", &json!(total), pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            cut
        }
    };

    summary.unmatched = ask.unmatched(cut);
    if !summary.unmatched.is_empty() {
        write_json_field(&mut writer, &mut comma, "unmatchedKeys", &json!(summary.unmatched), pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
    }
    write_stream_tail(&mut writer, &mut comma, reasons, cut, end, envelope, pretty).map_err(|e| StreamError::MidStream(write_failure(e)))?;
    writer.flush().map_err(|e| StreamError::MidStream(write_failure(e)))?;
    Ok(summary)
}

fn csv_cell_direct(found: &Cell) -> (String, String) {
    match found {
        Cell::Empty => (String::new(), "empty".into()),
        Cell::Value(Number::Known(n)) => (n.get().to_string(), "recorded".into()),
        Cell::Value(Number::Zero) => ("0".into(), "recorded".into()),
        Cell::Value(Number::Partial { value, reason, bound: b }) => (value.to_string(), format!("{}: {}", bound(*b).name(), reason.as_str())),
        Cell::Value(Number::NotRecorded(reason)) | Cell::Text(TextValue::NotRecorded(reason)) => ("notRecorded".into(), format!("notRecorded: {}", reason.as_str())),
        Cell::Value(Number::NotApplicable(reason)) | Cell::Text(TextValue::NotApplicable(reason)) => ("notApplicable".into(), format!("notApplicable: {}", reason.as_str())),
        Cell::Value(Number::Pending(reason)) | Cell::Text(TextValue::Pending(reason)) => ("pending".into(), format!("pending: {}", reason.as_str())),
        Cell::Text(TextValue::Known(t)) => (t.as_str().to_owned(), "recorded".into()),
        Cell::Text(TextValue::Partial { text: t, reason, bound: b }) => (t.as_str().to_owned(), format!("{}: {}", bound(*b).name(), reason.as_str())),
        Cell::Art(art) => (art.handle.to_string(), "recorded".into()),
        Cell::Paint(p) => (paint(*p), "recorded".into()),
        Cell::Key(key) => (key.as_str().to_owned(), "recorded".into()),
        Cell::Int(n) => (n.to_string(), "recorded".into()),
        Cell::List(items) => csv_list(items.iter().map(|item| csv_cell_direct(&Cell::Text(item.clone()))).collect()),
    }
}

fn csv_list(read: Vec<(String, String)>) -> (String, String) {
    let state = read.iter().map(|(_, state)| state.as_str()).find(|state| *state != "recorded").unwrap_or("recorded").to_owned();
    (read.into_iter().map(|(value, _)| value).collect::<Vec<_>>().join(LISTED), state)
}

const LISTED: &str = "; ";

fn csv_name_of(state: &State, row: usize) -> (String, String) {
    match state.table.column(dataset::NAME.key) {
        Some(column) => csv_cell_direct(state.table.cell(row, column)),
        None => ("notApplicable".into(), format!("notApplicable: {NO_NAME}")),
    }
}

fn csv_row_prefix(out: &mut dyn Write, lead: &str, key: &str, (name, state): (String, String)) -> io::Result<String> {
    let name = csv_field(&name);
    let prefix = format!("{lead},{},{name}", csv_field(key));
    if state != "recorded" {
        writeln!(out, "{prefix},name,{name},{}", csv_field(&state))?;
    }
    Ok(prefix)
}

pub fn stream_csv(
    store: &mut dyn Reads,
    instance: &Instance,
    ask: &Ask,
    page_ask: PageAsk,
    out: &mut dyn Write,
    progress: &dyn Fn(usize, usize),
) -> Result<StreamSummary, StreamError> {
    check_selection(instance, ask).map_err(StreamError::BeforeOutput)?;
    let mut writer = BufWriter::with_capacity(64 << 10, out);
    let mut summary = StreamSummary::default();
    let end = page_ask.end();
    let date_text = |hour: i32| date(hour).unwrap_or_else(|| "not a date".to_owned());

    let cut = match instance.descriptor.shape {
        Shape::Table | Shape::Countries(_) | Shape::Series => {
            let descriptor = instance.descriptor;
            let (columns, tables) = table_readings(store, instance, ask, page_ask, progress).map_err(StreamError::BeforeOutput)?;

            writeln!(writer, "hour,date,shows,key,name,column,value,state").map_err(|e| StreamError::MidStream(write_failure(e)))?;
            let mut page = TablePage::new(page_ask);
            for next in tables {
                let (hour, table) = next.map_err(StreamError::MidStream)?;
                match &table {
                    Table::Nothing(why) => {
                        if page.rows(0).is_some() {
                            let lead = format!("{hour},{},", csv_field(&date_text(hour)));
                            let state = format!("notRecorded: {why}");
                            writeln!(writer, "{lead},*,*,*,not recorded,{}", csv_field(&state)).map_err(|e| StreamError::MidStream(write_failure(e)))?;
                            summary.readings += 1;
                        }
                    }
                    Table::Read(read) => {
                        let lead = format!("{hour},{},{}", csv_field(&date_text(hour)), read.shows);
                        if ask.sort.is_some() {
                            let mut reasons = Reasons::default();
                            if let Some((reading, kept)) = build_table_reading(descriptor, ask, hour, &table, &columns, &mut reasons, &mut page) {
                                let reasons_arr = match reasons.into_json() {
                                    Value::Array(arr) => arr,
                                    _ => Vec::new(),
                                };
                                let keys = columns.iter().map(|(key, _)| key.as_str());
                                csv_table_rows(&mut writer, &lead, &reading, &reasons_arr, keys).map_err(|e| StreamError::MidStream(write_failure(e)))?;
                                summary.readings += 1;
                                summary.rows += kept;
                            }
                        } else {
                            let state = &read.state;
                            let tbl = &state.table;
                            let matching: Vec<usize> = (0..tbl.rows().len()).filter(|&at| ask.keeps_key(&written(descriptor, tbl, at).key)).collect();
                            let Some(range) = page.rows(matching.len()) else {
                                if page.cut {
                                    break;
                                }
                                continue;
                            };
                            let mut note_reasons = Reasons::default();
                            let note_map = notes(state, &mut note_reasons);
                            if !note_map.is_empty() {
                                let reasons_arr = match note_reasons.into_json() {
                                    Value::Array(arr) => arr,
                                    _ => Vec::new(),
                                };
                                for (note, said) in &note_map {
                                    let (shown, st) = csv_cell(said, &reasons_arr);
                                    writeln!(writer, "{lead},*,*,{note},{},{}", csv_field(&shown), csv_field(&st)).map_err(|e| StreamError::MidStream(write_failure(e)))?;
                                }
                            }
                            let slice = &matching[range];
                            for &at in slice {
                                let row = written(descriptor, tbl, at);
                                let prefix = csv_row_prefix(&mut writer, &lead, &row.key, csv_name_of(state, at)).map_err(|e| StreamError::MidStream(write_failure(e)))?;
                                for (column, _) in &columns {
                                    let (shown, st) = csv_cell_direct(written_cell(&row.cells, column));
                                    writeln!(writer, "{prefix},{},{},{}", csv_field(column), csv_field(&shown), csv_field(&st)).map_err(|e| StreamError::MidStream(write_failure(e)))?;
                                }
                            }
                            summary.readings += 1;
                            summary.rows += slice.len();
                        }
                    }
                }
                if page.cut {
                    break;
                }
            }
            page.cut
        }
        Shape::Log => {
            let to = ask.to;
            let mut bounds = log_bounds(store, instance, ask, page_ask).map_err(StreamError::BeforeOutput)?;
            let columns: Vec<(usize, &ColumnSpec)> = instance.descriptor.columns.iter().enumerate().filter(|(_, spec)| ask.keeps_column(spec.key)).collect();
            writeln!(writer, "record,position,born,id,hour,date,column,value,state").map_err(|e| StreamError::MidStream(write_failure(e)))?;
            let mut hidden = 0;
            let mut at = bounds.start_pos;
            while at < bounds.end_pos {
                let chunk_end = at.saturating_add(u64::from(PAGE)).min(bounds.end_pos);
                let limit = u32::try_from(chunk_end - at).unwrap_or(PAGE);
                bounds.generation += 1;
                let read = log_page(store, instance, to, bounds.total - chunk_end, limit, bounds.generation).map_err(StreamError::MidStream)?;
                let mut rows: Vec<&dataset::log_read::Row> = read.rows.iter().filter(|row| row.position >= at && row.position < chunk_end).collect();
                rows.sort_by_key(|row| row.position);
                hidden += (chunk_end - at).saturating_sub(rows.len() as u64);
                for row in rows {
                    let o = &row.occurrence;
                    let born_date = date_text(o.born);
                    for (col_at, spec) in &columns {
                        let (shown, st) = o.cells.get(*col_at).map_or_else(|| (String::new(), "empty".into()), csv_cell_direct);
                        writeln!(writer, "occurrence,{},{},{},{},{},{},{},{}", row.position, o.born, o.id, o.born, csv_field(&born_date), csv_field(spec.key), csv_field(&shown), csv_field(&st)).map_err(|e| StreamError::MidStream(write_failure(e)))?;
                    }
                    for child in &o.children {
                        let child_date = date_text(child.hour);
                        for (col_at, spec) in &columns {
                            let (shown, st) = child.cells.get(*col_at).map_or_else(|| (String::new(), "empty".into()), csv_cell_direct);
                            writeln!(writer, "child,{},{},{},{},{},{},{},{}", row.position, o.born, o.id, child.hour, csv_field(&child_date), csv_field(spec.key), csv_field(&shown), csv_field(&st)).map_err(|e| StreamError::MidStream(write_failure(e)))?;
                        }
                    }
                    summary.rows += 1;
                }
                at = chunk_end;
            }
            for gap in &bounds.gaps {
                let (kind, why) = dark(&gap.dark);
                let st = format!("notRecorded: {why}");
                writeln!(writer, "{kind},*,*,*,{},{},until,{},{}", gap.first, csv_field(&date_text(gap.first)), gap.last, csv_field(&st)).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            }
            let count = bounds.total - bounds.before;
            let (shown, st) = if bounds.gaps.is_empty() {
                (count.to_string(), "recorded".to_owned())
            } else if bounds.gaps.iter().all(|gap| matches!(gap.dark, Dark::Blind(_))) {
                (count.to_string(), "atLeast: Some hours asked were only partly recorded, so occurrences born in them may be missing".to_owned())
            } else {
                (count.to_string(), "atLeast: Some hours asked were not recorded, so occurrences born in them are not known".to_owned())
            };
            writeln!(writer, "count,*,*,*,{to},{},occurrences,{},{}", csv_field(&date_text(to)), csv_field(&shown), csv_field(&st)).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            if hidden > 0 {
                writeln!(writer, "hidden,*,*,*,{to},{},occurrences,{hidden},{}", csv_field(&date_text(to)), csv_field(&format!("notShown: {HELD_BACK}"))).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            }
            bounds.cut
        }
        Shape::History => {
            let (runs, gaps) = history_slice(store, instance, ask).map_err(StreamError::BeforeOutput)?;
            let total = runs.len();
            let start = page_ask.after.min(total);
            let stop = end.min(total);
            let slice = &runs[start..stop];
            summary.rows = slice.len();
            writeln!(writer, "record,key,lane,id,start,start_date,end,end_date,held_before,unseen,state").map_err(|e| StreamError::MidStream(write_failure(e)))?;
            for run in slice {
                let end_str = run.end.map_or_else(|| "open".to_owned(), |e| e.to_string());
                let end_date = run.end.and_then(date).unwrap_or_else(|| "open".to_owned());
                writeln!(writer, "run,{},{},{},{},{},{end_str},{},{},{},recorded", run.key, run.lane, run.id, run.start, csv_field(&date_text(run.start)), csv_field(&end_date), run.held_before, run.unseen).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            }
            for gap in &gaps {
                let last_str = gap.last.map_or_else(|| "open".to_owned(), |l| l.to_string());
                let last_date = gap.last.and_then(date).unwrap_or_else(|| "open".to_owned());
                let st = format!("notRecorded: {}", gap.reason.as_str());
                writeln!(writer, "{},*,*,*,{},{},{last_str},{},*,*,{}", darkness_name(gap.kind), gap.first, csv_field(&date_text(gap.first)), csv_field(&last_date), csv_field(&st)).map_err(|e| StreamError::MidStream(write_failure(e)))?;
            }
            stop < total
        }
    };
    summary.unmatched = ask.unmatched(cut);
    writer.flush().map_err(|e| StreamError::MidStream(write_failure(e)))?;
    Ok(summary)
}

fn list_of(value: &Value) -> Option<&'static str> {
    ["readings", "occurrences", "runs"].into_iter().find(|key| value.get(*key).is_some())
}

pub fn rows(value: &Value) -> usize {
    match list_of(value) {
        Some("readings") => value["readings"].as_array().map_or(0, |all| all.iter().map(|reading| reading["rows"].as_array().map_or(0, Vec::len)).sum()),
        Some(key) => value[key].as_array().map_or(0, Vec::len),
        None => 0,
    }
}

pub fn page(value: &mut Value, limit: usize, after: usize) {
    if limit == 0 && after == 0 {
        return;
    }
    let bounds = PageAsk { after, limit };
    let end = bounds.end();
    let cut = match list_of(value) {
        Some("readings") => {
            let mut page = TablePage::new(bounds);
            let readings = value["readings"].as_array_mut().expect("readings");
            readings.retain_mut(|reading| {
                let Some(rows) = reading.get_mut("rows").and_then(Value::as_array_mut) else { return page.rows(0).is_some() };
                let Some(range) = page.rows(rows.len()) else { return false };
                *rows = rows.drain(range).collect();
                true
            });
            page.cut
        }
        Some(key) => {
            let all = value[key].as_array_mut().expect("a list");
            let count = all.len();
            if key == "runs"
                && let Some(dates) = value.get_mut("runDates").and_then(Value::as_array_mut)
            {
                *dates = dates.drain(after.min(dates.len())..end.min(dates.len())).collect();
            }
            let all = value[key].as_array_mut().expect("a list");
            *all = all.drain(after.min(count)..end.min(count)).collect();
            end < count
        }
        None => false,
    };
    value["truncated"] = json!(cut);
    if cut {
        value["next"] = json!(format!("r{end}"));
    }
}

pub fn cursor(after: Option<&str>) -> Result<usize, Failure> {
    match after {
        None => Ok(0),
        Some(text) => text.strip_prefix('r').and_then(|n| n.parse().ok()).ok_or_else(|| Failure::usage("args.invalid", format!("--after takes the next cursor of a cut reply, not {text:?}."))),
    }
}

fn csv_field(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) { format!("\"{}\"", field.replace('"', "\"\"")) } else { field.to_owned() }
}

fn csv_cell(value: &Value, reasons: &[Value]) -> (String, String) {
    let reason = |at: &Value| at.as_u64().and_then(|at| reasons.get(at as usize)).and_then(Value::as_str).unwrap_or_default().to_owned();
    match value {
        Value::Null => (String::new(), "empty".into()),
        Value::String(text) => (text.clone(), "recorded".into()),
        Value::Number(n) => (n.to_string(), "recorded".into()),
        Value::Array(items) => csv_list(items.iter().map(|item| csv_cell(item, reasons)).collect()),
        Value::Object(object) => {
            let state = envelope::state_of(value).map_or("recorded", CellState::name);
            let shown = object.get("partial").or(object.get("atLeast")).map(|v| match v {
                Value::Null => String::new(),
                Value::String(text) => text.clone(),
                other => other.to_string(),
            });
            let shown = shown.unwrap_or_else(|| state.to_owned());
            let why = object.get("reason").or(object.get(state)).map(reason).unwrap_or_default();
            (shown, format!("{state}: {why}"))
        }
        other => (other.to_string(), "recorded".into()),
    }
}

fn csv_table_rows<'a>(out: &mut dyn Write, lead: &str, reading: &Value, reasons: &[Value], columns: impl Iterator<Item = &'a str> + Clone) -> io::Result<()> {
    for (note, said) in reading["notes"].as_object().into_iter().flatten() {
        let (shown, state) = csv_cell(said, reasons);
        writeln!(out, "{lead},*,*,{note},{},{}", csv_field(&shown), csv_field(&state))?;
    }
    for row in reading["rows"].as_array().into_iter().flatten() {
        let key = row[0].as_str().unwrap_or_default();
        let prefix = csv_row_prefix(out, lead, key, csv_cell(&row[1], reasons))?;
        let values = row.as_array().into_iter().flatten().skip(2);
        for (column, found) in columns.clone().zip(values) {
            let (shown, state) = csv_cell(found, reasons);
            writeln!(out, "{prefix},{},{},{}", csv_field(column), csv_field(&shown), csv_field(&state))?;
        }
    }
    Ok(())
}

pub fn csv(value: &Value, out: &mut dyn Write) -> io::Result<()> {
    let reasons = value["reasons"].as_array().cloned().unwrap_or_default();
    let date_of = |v: &Value| v.as_str().unwrap_or("not a date").to_owned();
    match list_of(value) {
        Some("readings") => {
            let columns: Vec<_> = value["columns"].as_array().into_iter().flatten().filter_map(|c| c["key"].as_str()).collect();
            writeln!(out, "hour,date,shows,key,name,column,value,state")?;
            for reading in value["readings"].as_array().into_iter().flatten() {
                let lead = format!("{},{},{}", reading["hour"], csv_field(&date_of(&reading["date"])), reading["shows"].as_i64().map_or_else(String::new, |s| s.to_string()));
                if let Some(at) = reading.get("notRecorded") {
                    let (_, state) = csv_cell(&json!({ "notRecorded": at }), &reasons);
                    writeln!(out, "{lead},*,*,*,not recorded,{}", csv_field(&state))?;
                    continue;
                }
                csv_table_rows(out, &lead, reading, &reasons, columns.iter().copied())?;
            }
        }
        Some("occurrences") => {
            let columns: Vec<String> = value["columns"].as_array().into_iter().flatten().filter_map(|c| c["key"].as_str().map(str::to_owned)).collect();
            writeln!(out, "record,position,born,id,hour,date,column,value,state")?;
            for o in value["occurrences"].as_array().into_iter().flatten() {
                let lead = |record: &str, hour: &Value, day: &Value| format!("{record},{},{},{},{hour},{}", o["position"], o["born"], o["id"], csv_field(&date_of(day)));
                for (column, found) in columns.iter().zip(o["cells"].as_array().into_iter().flatten()) {
                    let (shown, state) = csv_cell(found, &reasons);
                    writeln!(out, "{},{},{},{}", lead("occurrence", &o["born"], &o["date"]), csv_field(column), csv_field(&shown), csv_field(&state))?;
                }
                for child in o["children"].as_array().into_iter().flatten() {
                    for (column, found) in columns.iter().zip(child["cells"].as_array().into_iter().flatten()) {
                        let (shown, state) = csv_cell(found, &reasons);
                        writeln!(out, "{},{},{},{}", lead("child", &child["hour"], &child["date"]), csv_field(column), csv_field(&shown), csv_field(&state))?;
                    }
                }
            }
            for gap in value["gaps"].as_array().into_iter().flatten() {
                let (_, state) = csv_cell(&json!({ "notRecorded": gap["reason"] }), &reasons);
                writeln!(out, "{},*,*,*,{},{},until,{},{}", gap["kind"].as_str().unwrap_or("gap"), gap["first"]["hour"], csv_field(&date_of(&gap["first"]["date"])), gap["last"]["hour"], csv_field(&state))?;
            }
            let (count, state) = csv_cell(&value["count"], &reasons);
            writeln!(out, "count,*,*,*,{},{},occurrences,{},{}", value["asOf"]["hour"], csv_field(&date_of(&value["asOf"]["date"])), csv_field(&count), csv_field(&state))?;
            if let Some(hidden) = value["hidden"]["count"].as_u64() {
                writeln!(out, "hidden,*,*,*,{},{},occurrences,{hidden},{}", value["asOf"]["hour"], csv_field(&date_of(&value["asOf"]["date"])), csv_field(&format!("notShown: {HELD_BACK}")))?;
            }
        }
        Some("runs") => {
            writeln!(out, "record,key,lane,id,start,start_date,end,end_date,held_before,unseen,state")?;
            for (run, dates) in value["runs"].as_array().into_iter().flatten().zip(value["runDates"].as_array().into_iter().flatten()) {
                let end = if run[4].is_null() { "open".to_owned() } else { run[4].to_string() };
                let end_date = dates[1].as_str().map_or_else(|| "open".to_owned(), str::to_owned);
                writeln!(out, "run,{},{},{},{},{},{end},{},{},{},recorded", run[0], run[1], run[2], run[3], csv_field(&date_of(&dates[0])), csv_field(&end_date), run[5], run[6])?;
            }
            for gap in value["gaps"].as_array().into_iter().flatten() {
                let (_, state) = csv_cell(&json!({ "notRecorded": gap["reason"] }), &reasons);
                let last = if gap["last"].is_null() { "open".to_owned() } else { gap["last"]["hour"].to_string() };
                writeln!(out, "{},*,*,*,{},{},{last},{},*,*,{}", gap["kind"].as_str().unwrap_or("gap"), gap["first"]["hour"], csv_field(&date_of(&gap["first"]["date"])), csv_field(&gap["last"]["date"].as_str().map_or_else(|| "open".to_owned(), str::to_owned)), csv_field(&state))?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn outside(hour: i32, branch: u64, span: timeline::Span) -> Failure {
    let failure = Failure::usage("hour.outside", format!("Hour {} {OUTSIDE} (history {branch}), which holds hours {} to {}.", dated(hour), dated(span.first()), dated(span.last()))).details(json!({ "first": time(span.first()), "last": time(span.last()) }));
    if date(hour).is_none() { failure.hint("A bare number is a game hour; write a date as YEAR.MONTH.DAY, such as 1939.9.1.") } else { failure }
}

pub fn joins(texts: &[String]) -> Result<BTreeMap<u64, u64>, Failure> {
    let mut out = BTreeMap::new();
    for text in texts {
        let pair = text.split_once(':').and_then(|(child, parent)| Some((child.trim().parse::<u64>().ok()?, parent.trim().parse::<u64>().ok()?)));
        let (child, parent) = pair.ok_or_else(|| Failure::usage("join.invalid", format!("--join takes two history numbers, CHILD:PARENT, not {text:?}.")).hint("`recording branches` lists the history numbers."))?;
        out.insert(child, parent);
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unopened {
    DevelopmentBuild,
    NewerFormat,
    Unreadable,
}

impl Unopened {
    pub fn of(error: &std::io::Error) -> Self {
        Self::refused(error.get_ref().and_then(|inner| inner.downcast_ref::<recording_format::Refused>()))
    }

    pub(crate) fn of_file(path: &std::path::Path) -> Self {
        use std::io::Read;
        let mut header = Vec::with_capacity(recording_format::header::HEADER_BYTES);
        let read = std::fs::File::open(path).and_then(|file| file.take(recording_format::header::HEADER_BYTES as u64).read_to_end(&mut header));
        Self::refused(read.ok().and_then(|_| recording_format::header::check(&header).err()).as_ref())
    }

    fn refused(refused: Option<&recording_format::Refused>) -> Self {
        match refused {
            Some(recording_format::Refused::DevelopmentBuild | recording_format::Refused::OlderFormat { .. }) => Unopened::DevelopmentBuild,
            Some(recording_format::Refused::NewerFormat { .. }) => Unopened::NewerFormat,
            _ => Unopened::Unreadable,
        }
    }
}

pub fn open_failure(path: &std::path::Path, error: &str, unopened: Unopened) -> Failure {
    let code = match unopened {
        Unopened::DevelopmentBuild => "recording.olderFormat",
        Unopened::NewerFormat => "recording.newerFormat",
        Unopened::Unreadable => "recording.unreadable",
    };
    Failure::failed(code, format!("The recording {} {UNREADABLE}: {error}", path.display()))
}

pub(crate) fn recording_path(path: PathBuf) -> Result<PathBuf, Failure> {
    if !path.is_file() {
        return Err(Failure::usage("recording.notFound", format!("No recording is at {}.", path.display())));
    }
    if !replay_files::recording_files::is_recording(&path) {
        return Err(Failure::usage("recording.notARecording", format!("{} is not a .battleplan recording.", path.display())));
    }
    Ok(path)
}

#[path = "data_reader.rs"]
pub mod reader;
