use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Arc;

use app_agent::envelope::{self, Reasons, State as CellState};
use app_agent::Failure;
use dashboard_engine::{Content, Found, Request};
use dataset::log_read::Page;
use dataset::stream::Dark;
use dataset::{CellKind, ColumnSpec, Descriptor, Instance, Shape, State};
use game_model::calendar::{GameDate, engine_hour, game_date};
use serde_json::{Map, Value, json};
use timeline::Quality;
use views::{Base, Beside, LogAsk, Scope, Side};
use widget_core::model::{Cell, Paint};
use widget_core::{Bound, TextValue, Value as Number};

pub const UNKNOWN_DATASET: &str = "No dataset is named";
pub const NOT_A_PARAMETER: &str = "is not a parameter of";
pub const NOT_A_CHOICE: &str = "cannot be";
pub const OUTSIDE: &str = "is outside the history read";
pub const UNREADABLE: &str = "cannot be read";
pub const PAGE: u32 = 256;
pub const SERIES_ROW: &str = "A series row holds one measure; its other measure columns are null.";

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

pub fn shown_date(hour: i32) -> Value {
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
        Shape::Table => "table",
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
    }
}

const SERIES_SLOT: ColumnSpec = ColumnSpec::new(views::series::SLOT, CellKind::Value, "The holder's slot, the slot of world.countries' TAG#slot rows").label("Slot");
const SERIES_PART: ColumnSpec = ColumnSpec::new(views::series::PART, CellKind::Value, "The part of the series key; where the dataset has several measures, the measure's place among its columns, and the row's measure cell is that column").label("Part");
const SERIES_KEY: ColumnSpec = ColumnSpec::new(views::series::KEY, CellKind::Value, "The series key the value is held under, as the dataset's key describes it").label("Key");

fn reading_specs(descriptor: &Descriptor) -> Vec<&'static ColumnSpec> {
    match descriptor.shape {
        Shape::Series => [&dataset::PAINT, &dataset::ART].into_iter().chain(descriptor.columns.iter()).chain([&SERIES_SLOT, &SERIES_PART, &SERIES_KEY]).collect(),
        Shape::Table | Shape::History | Shape::Log => descriptor.columns.iter().filter(|column| column.key != dataset::NAME.key).collect(),
    }
}

fn spec_json(c: &ColumnSpec) -> Value {
    json!({ "key": c.key, "label": c.label, "kind": cell_kind(c.kind), "unit": c.unit, "decimals": c.decimals })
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

fn holders() -> Instance {
    dataset::holders::HOLDERS.instance(dataset::holders::HOLDERS.defaults())
}

static HOLDERS_READ: std::sync::LazyLock<views::Read> = std::sync::LazyLock::new(|| views::Read { dataset: &dataset::holders::HOLDERS, params: &[] });

fn request(hour: i32, generation: u64, window: Option<Scope>) -> Request {
    Request { source: 0, hour, generation, serial: 0, window }
}

fn refusal(instance: &Instance, hour: i32, found: Found) -> Failure {
    match found {
        Found::Reading { .. } => Failure::failed("data.unreadable", format!("{instance} gave a reading this command does not know at hour {hour}")),
        Found::Nothing => Failure::failed("data.notRecorded", format!("{instance} was not recorded at hour {}.", dated(hour))),
        Found::Outside => Failure::usage("hour.outside", format!("Hour {} {OUTSIDE}", dated(hour))),
        Found::Gap(gap) => Failure::failed("data.notRecorded", gap.reason.to_string()),
        Found::Failed(why) | Found::NotOverTime(why) | Found::NotShown(why) => Failure::failed(if why.contains("was written without") { "facts.notGiven" } else { "data.unreadable" }, why),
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
    let side = match store.ask(&holders(), &request(hour, 0, None)) {
        Found::Reading { content: Content::Table(held), .. } => Side::Read(held),
        Found::Nothing => Side::Without(Arc::from("world.holders was not recorded at this hour, so who held each slot is not known.")),
        Found::Failed(why) | Found::NotOverTime(why) | Found::NotShown(why) | Found::NotUpToDate(why) => Side::Without(Arc::from(why)),
        Found::Gap(gap) => Side::Without(gap.reason),
        Found::Outside | Found::Reading { .. } => Side::Without(Arc::from("world.holders gave no table at this hour.")),
    };
    let named = views::series::label_every_row(&state, &Beside::new(std::slice::from_ref(&*HOLDERS_READ), std::slice::from_ref(&side)));
    store.shown(instance, &named)?;
    Ok(Table::Read(TableReading { shows, quality, state: named }))
}

fn named_by_holders(descriptor: &Descriptor, state: &State) -> bool {
    let table = &state.table;
    let slotted = descriptor.columns.iter().any(|column| column.key == views::series::SLOT && column.kind == CellKind::Value);
    let unnamed = table.column(dataset::NAME.key).is_some_and(|name| table.rows().iter().all(|row| matches!(row.cells[name], Cell::Empty)));
    slotted && unnamed && !table.rows().is_empty()
}

pub fn log_page(store: &mut dyn Reads, instance: &Instance, hour: i32, offset: u64, limit: u32, generation: u64) -> Result<Page, Failure> {
    let offset = u32::try_from(offset).map_err(|_| Failure::failed("data.unreadable", format!("{instance} holds more occurrences after the hours asked than the store's log read can skip ({offset})")))?;
    let scope = Scope { trailing: None, px: 0, zoom: None, log: Some(LogAsk { offset, limit, filter: None, shallow: false }) };
    match store.ask(instance, &request(hour, generation, Some(scope))) {
        Found::Reading { shows, content: Content::Window(slice), .. } if shows == hour => match &slice.window.base {
            Base::Log(page) => Ok(page.as_ref().clone()),
            Base::Series(_) | Base::History { .. } => Err(Failure::failed("data.unreadable", format!("{instance} did not read as a log"))),
        },
        Found::Reading { shows, .. } => Err(Failure::failed("data.notRecorded", format!("{instance} is recorded only through hour {}, before the requested hour {}.", dated(shows), dated(hour)))),
        other => Err(refusal(instance, hour, other)),
    }
}

fn number_json(text: String) -> Value {
    serde_json::from_str::<serde_json::Number>(&text).map(Value::Number).unwrap_or(Value::String(text))
}

fn paint(paint: Paint) -> String {
    match paint {
        Paint::Recorded(c) => format!("#{:02x}{:02x}{:02x}{:02x}", c.r(), c.g(), c.b(), c.a()),
        Paint::Series(slot) => format!("series {slot}"),
        Paint::Role(role) => role.name().to_owned(),
        Paint::UnknownRole(role) => role.name().to_owned(),
    }
}

fn bound(bound: Bound) -> CellState {
    match bound {
        Bound::Partial => CellState::Partial,
        Bound::AtLeast => CellState::AtLeast,
    }
}

pub fn cell(cell: &Cell, reasons: &mut Reasons) -> Value {
    match cell {
        Cell::Empty => Value::Null,
        Cell::Value(Number::Known(n)) => number_json(n.get().to_string()),
        Cell::Value(Number::Zero) => json!(0),
        Cell::Value(Number::Partial { value, reason, bound: b }) => envelope::cell(bound(*b), Some(number_json(value.to_string())), reasons.index(reason.as_str())),
        Cell::Value(Number::NotRecorded(reason)) | Cell::Text(TextValue::NotRecorded(reason)) => envelope::cell(CellState::NotRecorded, None, reasons.index(reason.as_str())),
        Cell::Value(Number::NotApplicable(reason)) | Cell::Text(TextValue::NotApplicable(reason)) => envelope::cell(CellState::NotApplicable, None, reasons.index(reason.as_str())),
        Cell::Value(Number::Pending(reason)) | Cell::Text(TextValue::Pending(reason)) => envelope::cell(CellState::Pending, None, reasons.index(reason.as_str())),
        Cell::Text(TextValue::Known(t)) => Value::String(t.as_str().to_owned()),
        Cell::Text(TextValue::Partial { text: t, reason, bound: b }) => envelope::cell(bound(*b), Some(Value::String(t.as_str().to_owned())), reasons.index(reason.as_str())),
        Cell::Art(art) => Value::String(art.handle.to_string()),
        Cell::Paint(p) => Value::String(paint(*p)),
        Cell::Key(key) => Value::String(key.as_str().to_owned()),
        Cell::Int(n) => json!(n),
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
        notes.insert("missing".into(), envelope::cell(CellState::NotRecorded, None, reasons.index(missing)));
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
}

pub struct Header {
    pub recording: String,
    pub branch: u64,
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
        self.keys.is_empty() || self.keys.iter().any(|wanted| key == wanted || key.strip_prefix(wanted.as_str()).is_some_and(|rest| rest.starts_with('#') || rest.starts_with(':')))
    }

    fn keeps_column(&self, key: &str, family: bool, shape: Shape) -> bool {
        self.columns.is_empty() || self.columns.iter().any(|wanted| wanted == key || (family && wanted.starts_with(key))) || (shape == Shape::Series && self.columns.is_empty())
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

fn check_columns(instance: &Instance, ask: &Ask) -> Result<(), Failure> {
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
    Ok(())
}

pub fn read(store: &mut dyn Reads, instance: &Instance, ask: &Ask, head: &Header, progress: &dyn Fn(usize, usize)) -> Result<Value, Failure> {
    check_columns(instance, ask)?;
    let mut reasons = Reasons::default();
    let mut out = header(instance, ask, head);
    match instance.descriptor.shape {
        Shape::Table | Shape::Series => tables(store, instance, ask, &mut reasons, &mut out, progress)?,
        Shape::Log => log(store, instance, ask, &mut reasons, &mut out)?,
        Shape::History => history(store, instance, ask, &mut reasons, &mut out)?,
    }
    out.insert("reasons".into(), reasons.into_json());
    out.insert("truncated".into(), json!(false));
    Ok(Value::Object(out))
}

struct Written<'t> {
    key: String,
    cells: Vec<(&'t str, &'t Cell)>,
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

fn sort_rows(rows: &mut [Value], at: usize, desc: bool) {
    let key = |row: &Value| row.get(at).cloned().unwrap_or(Value::Null);
    rows.sort_by(|a, b| {
        let (a, b) = (key(a), key(b));
        let (ra, rb) = (envelope::rank(&a), envelope::rank(&b));
        if ra != rb {
            return ra.cmp(&rb);
        }
        let value = |cell: &Value| match cell {
            Value::Object(object) => object.get("partial").or(object.get("atLeast")).cloned().unwrap_or(Value::Null),
            other => other.clone(),
        };
        let ordered = match (value(&a), value(&b)) {
            (Value::Number(x), Value::Number(y)) => x.as_f64().unwrap_or(0.0).total_cmp(&y.as_f64().unwrap_or(0.0)),
            (Value::String(x), Value::String(y)) => x.cmp(&y),
            (Value::Null, Value::Null) => std::cmp::Ordering::Equal,
            (Value::Null, _) => std::cmp::Ordering::Greater,
            (_, Value::Null) => std::cmp::Ordering::Less,
            _ => std::cmp::Ordering::Equal,
        };
        if desc { ordered.reverse() } else { ordered }
    });
}

fn tables(store: &mut dyn Reads, instance: &Instance, ask: &Ask, reasons: &mut Reasons, out: &mut Map<String, Value>, progress: &dyn Fn(usize, usize)) -> Result<(), Failure> {
    let descriptor = instance.descriptor;
    let specs: Vec<&ColumnSpec> = reading_specs(descriptor).into_iter().filter(|spec| ask.keeps_column(spec.key, spec.family, Shape::Table)).collect();
    let mut columns: Vec<(String, Value)> = specs.iter().map(|spec| (spec.key.to_owned(), spec_json(spec))).collect();
    let hours = ask.hours();
    let mut readings = Vec::with_capacity(hours.len());
    for (done, hour) in hours.iter().copied().enumerate() {
        progress(done, hours.len());
        let read = match table_at(store, instance, hour)? {
            Table::Read(read) => read,
            Table::Nothing(why) => {
                readings.push(json!({ "hour": hour, "date": date(hour), "notRecorded": reasons.index(&why) }));
                continue;
            }
        };
        let state = &read.state;
        let table = &state.table;
        let mut rows = Vec::with_capacity(table.rows().len());
        for at in 0..table.rows().len() {
            let row = written(descriptor, table, at);
            if !ask.keeps_key(&row.key) {
                continue;
            }
            for (column, _) in &row.cells {
                let family = descriptor.columns.iter().any(|spec| spec.family && column.starts_with(spec.key));
                if *column != dataset::NAME.key && family && ask.keeps_column(column, true, Shape::Table) && !columns.iter().any(|(key, _)| key == column) {
                    columns.push(((*column).to_owned(), json!({ "key": column, "label": column, "kind": "value", "unit": null, "decimals": 0 })));
                }
            }
            let mut cells = vec![Value::String(row.key.clone()), name_of(state, at, reasons)];
            for (key, _) in &columns {
                cells.push(row.cells.iter().find(|(column, _)| column == key).map_or(Value::Null, |(_, found)| cell(found, reasons)));
            }
            rows.push(Value::Array(cells));
        }
        if let Some(sort) = &ask.sort
            && let Some(at) = columns.iter().position(|(key, _)| key == sort)
        {
            sort_rows(&mut rows, at + 2, ask.desc);
        }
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
        readings.push(Value::Object(reading));
    }
    if descriptor.shape == Shape::Series && descriptor.columns.len() > 1 {
        out.insert("note".into(), json!(SERIES_ROW));
    }
    out.insert("columns".into(), Value::Array(columns.into_iter().map(|(_, spec)| spec).collect()));
    out.insert("readings".into(), Value::Array(readings));
    Ok(())
}

fn dark(dark: &Dark) -> (&'static str, &str) {
    match dark {
        Dark::Gap(why) => ("gap", why),
        Dark::Blind(why) => ("blind", why),
    }
}

fn log(store: &mut dyn Reads, instance: &Instance, ask: &Ask, reasons: &mut Reasons, out: &mut Map<String, Value>) -> Result<(), Failure> {
    let (from, to) = (ask.from, ask.to);
    let mut generation = 0u64;
    let mut page = |hour: i32, offset: u64, limit: u32| {
        generation += 1;
        log_page(store, instance, hour, offset, limit, generation)
    };
    let first = match page(from - 1, 0, 1) {
        Ok(read) => read.total,
        Err(refused) if refused.class == app_agent::Class::Usage || refused.message.contains(OUTSIDE) => 0,
        Err(refused) => return Err(Failure { message: format!("{instance} before hour {from}: {}", refused.message), ..refused }),
    };
    let total = page(to, 0, 1)?.total;
    let before = first.min(total);
    let columns: Vec<(usize, &ColumnSpec)> = instance.descriptor.columns.iter().enumerate().filter(|(_, spec)| ask.keeps_column(spec.key, spec.family, Shape::Log)).collect();
    let cells = |all: &[Cell], reasons: &mut Reasons| columns.iter().map(|(at, _)| all.get(*at).map_or(Value::Null, |found| cell(found, reasons))).collect::<Vec<_>>();
    let mut gaps: Vec<dataset::log::Run> = Vec::new();
    let mut occurrences = Vec::new();
    let mut at = before.saturating_sub(1);
    loop {
        let end = at.saturating_add(u64::from(PAGE)).min(total);
        let limit = u32::try_from(end - at).unwrap_or(PAGE);
        let read = page(to, total - end, limit.max(1))?;
        for gap in &read.gaps {
            if !gaps.contains(gap) {
                gaps.push(gap.clone());
            }
        }
        let mut rows: Vec<&dataset::log_read::Row> = read.rows.iter().filter(|row| row.position >= before && row.position < end).collect();
        rows.sort_by_key(|row| row.position);
        for row in rows {
            let o = &row.occurrence;
            let children: Vec<Value> = o.children.iter().map(|child| json!({ "hour": child.hour, "date": date(child.hour), "cells": cells(&child.cells, reasons) })).collect();
            occurrences.push(json!({ "position": row.position, "born": o.born, "date": date(o.born), "id": o.id, "amended": o.amended, "cells": cells(&o.cells, reasons), "children": children }));
        }
        if end >= total {
            break;
        }
        at = end;
    }
    gaps.retain(|gap| gap.last >= from && gap.first <= to);
    gaps.sort_by_key(|gap| (gap.first, gap.last));
    let count = total - before;
    let count = if gaps.is_empty() {
        json!(count)
    } else if gaps.iter().all(|gap| matches!(gap.dark, Dark::Blind(_))) {
        envelope::cell(CellState::AtLeast, Some(json!(count)), reasons.index("Some hours asked were read only in part, so occurrences born in them may be missing"))
    } else {
        envelope::cell(CellState::AtLeast, Some(json!(count)), reasons.index("Some hours asked were not recorded, so occurrences born in them are not known"))
    };
    out.insert("columns".into(), Value::Array(columns.iter().map(|(_, spec)| spec_json(spec)).collect()));
    out.insert("asOf".into(), time(to));
    out.insert("occurrences".into(), Value::Array(occurrences));
    out.insert("gaps".into(), Value::Array(gaps.iter().map(|gap| {
        let (kind, why) = dark(&gap.dark);
        json!({ "first": time(gap.first), "last": time(gap.last), "kind": kind, "reason": reasons.index(why) })
    }).collect()));
    out.insert("count".into(), count);
    Ok(())
}

fn history(store: &mut dyn Reads, instance: &Instance, ask: &Ask, reasons: &mut Reasons, out: &mut Map<String, Value>) -> Result<(), Failure> {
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
    let darkness = |kind: widget_core::model::Darkness| match kind {
        widget_core::model::Darkness::Gap => "gap",
        widget_core::model::Darkness::Blind => "blind",
        widget_core::model::Darkness::Varies => "varies",
        widget_core::model::Darkness::Load => "load",
    };
    out.insert("asOf".into(), time(to));
    out.insert("runFields".into(), json!(["key", "lane", "id", "start", "end", "heldBefore", "unseen"]));
    out.insert("runs".into(), Value::Array(runs.iter().map(|run| json!([run.key, run.lane, run.id, run.start, run.end, run.held_before, run.unseen])).collect()));
    out.insert("runDates".into(), Value::Array(runs.iter().map(|run| json!([date(run.start), run.end.and_then(date)])).collect()));
    out.insert("gaps".into(), Value::Array(gaps.iter().map(|gap| json!({ "first": time(gap.first), "last": gap.last.map(time), "kind": darkness(gap.kind), "reason": reasons.index(gap.reason.as_str()) })).collect()));
    out.insert("count".into(), json!(runs.len()));
    Ok(())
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
    let end = if limit == 0 { usize::MAX } else { after.saturating_add(limit) };
    let mut seen = 0usize;
    let mut cut = false;
    match list_of(value) {
        Some("readings") => {
            let readings = value["readings"].as_array_mut().expect("readings");
            readings.retain_mut(|reading| {
                let Some(rows) = reading.get_mut("rows").and_then(Value::as_array_mut) else { return seen >= after && seen < end };
                let (first, count) = (seen, rows.len());
                seen += count;
                if first + count <= after && count > 0 {
                    return false;
                }
                if first >= end {
                    cut = true;
                    return false;
                }
                let keep_from = after.saturating_sub(first);
                let keep_to = (end - first).min(count);
                if keep_to < count {
                    cut = true;
                }
                *rows = rows.drain(keep_from.min(count)..keep_to).collect();
                true
            });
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
            cut = end < count;
        }
        None => {}
    }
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
        Value::Object(object) => {
            let state = envelope::state_of(value).map_or("recorded", CellState::name);
            let shown = object.get("partial").or(object.get("atLeast")).map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned)).unwrap_or_else(|| state.to_owned());
            let why = object.get("reason").or(object.get(state)).map(reason).unwrap_or_default();
            (shown, format!("{state}: {why}"))
        }
        other => (other.to_string(), "recorded".into()),
    }
}

pub fn csv(value: &Value, out: &mut dyn Write) -> io::Result<()> {
    let reasons = value["reasons"].as_array().cloned().unwrap_or_default();
    let date_of = |v: &Value| v.as_str().unwrap_or("not a date").to_owned();
    match list_of(value) {
        Some("readings") => {
            let columns: Vec<String> = value["columns"].as_array().into_iter().flatten().filter_map(|c| c["key"].as_str().map(str::to_owned)).collect();
            writeln!(out, "hour,date,shows,key,name,column,value,state")?;
            for reading in value["readings"].as_array().into_iter().flatten() {
                let lead = format!("{},{},{}", reading["hour"], csv_field(&date_of(&reading["date"])), reading["shows"].as_i64().map_or_else(String::new, |s| s.to_string()));
                if let Some(at) = reading.get("notRecorded") {
                    let (_, state) = csv_cell(&json!({ "notRecorded": at }), &reasons);
                    writeln!(out, "{lead},*,*,*,not recorded,{}", csv_field(&state))?;
                    continue;
                }
                for (note, said) in reading["notes"].as_object().into_iter().flatten() {
                    let (shown, state) = csv_cell(said, &reasons);
                    writeln!(out, "{lead},*,*,{note},{},{}", csv_field(&shown), csv_field(&state))?;
                }
                for row in reading["rows"].as_array().into_iter().flatten() {
                    let row = row.as_array().cloned().unwrap_or_default();
                    let key = row.first().and_then(Value::as_str).unwrap_or_default().to_owned();
                    let (name, _) = csv_cell(row.get(1).unwrap_or(&Value::Null), &reasons);
                    for (column, found) in columns.iter().zip(row.iter().skip(2)) {
                        let (shown, state) = csv_cell(found, &reasons);
                        writeln!(out, "{lead},{},{},{},{},{}", csv_field(&key), csv_field(&name), csv_field(column), csv_field(&shown), csv_field(&state))?;
                    }
                }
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
    Failure::usage("hour.outside", format!("Hour {} {OUTSIDE} (history {branch}), which holds hours {} to {}.", dated(hour), dated(span.first()), dated(span.last()))).details(json!({ "first": time(span.first()), "last": time(span.last()) }))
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

pub fn open_failure(path: &std::path::Path, error: &str) -> Failure {
    let code = if error.contains(recording_format::refused::DEVELOPMENT_BUILD) {
        "recording.olderFormat"
    } else if error.contains("newer") {
        "recording.newerFormat"
    } else {
        "recording.unreadable"
    };
    Failure::failed(code, format!("The recording {} {UNREADABLE}: {error}", path.display()))
}

pub fn recording_path(path: PathBuf) -> Result<PathBuf, Failure> {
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

#[cfg(test)]
#[path = "data_tests.rs"]
mod tests;
