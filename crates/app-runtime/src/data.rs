use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dashboard_engine::{Content, Found, Request};
use dataset::log_read::Page;
use dataset::stream::Dark;
use dataset::{CellKind, ColumnSpec, Descriptor, Instance, Shape, State};
use game_model::calendar::{GameDate, engine_hour, game_date};
use timeline::Quality;
use views::{Base, Beside, LogAsk, Scope, Side};
use widget_core::model::{Cell, Paint};
use widget_core::{Bound, TextValue, Value};

pub const COMMAND: &str = "data";

pub const USAGE: &str = "battleplan data datasets [--json]
battleplan data read RECORDING DATASET [--param NAME=VALUE]... (--hour WHEN | --from WHEN --to WHEN) [--format json|csv] [--out FILE] [--branch ID] [--join SEGMENT:PARENT]... [--show-hidden]

WHEN is one of the recording's game hours, or a game date YEAR.MONTH.DAY or YEAR.MONTH.DAY.HOUR (HOUR 1 to 24; a date without one is its first hour).
A table or a series is read at every hour asked; a log lists the occurrences born in the hours asked, as known at the last of them; a history lists its runs open at any hour asked, as known at the last of them, with the hours it was not recorded.
--branch picks a history (the main history when left out, as the app opens a recording); --join SEGMENT:PARENT picks where a history goes on from.
--show-hidden lists content the game never shows a player (ideas of a hidden category, hidden events, strategic regions with no provinces), named by their raw keys, as the app does with Show Hidden Game Content on.
Reads come directly from the recording.

exit status: 0 done; 1 the recording could not be read; 2 the request names a dataset, parameter, hour or argument it cannot have";

pub const UNKNOWN_DATASET: &str = "No dataset is named";
pub const NOT_A_PARAMETER: &str = "is not a parameter of";
pub const NOT_A_CHOICE: &str = "cannot be";
pub const OUTSIDE: &str = "is outside the history read";
pub const UNREADABLE: &str = "cannot be read";
pub const PAGE: u32 = 256;

const HOUR_NOTE: &str = "*";
const NO_NAME: &str = "This dataset holds no name column, so its rows are named by their key only.";

#[derive(Debug)]
pub struct Refused {
    pub code: i32,
    pub why: String,
}

impl Refused {
    fn asked(why: impl Into<String>) -> Self {
        Self { code: 2, why: why.into() }
    }

    fn failed(why: impl Into<String>) -> Self {
        Self { code: 1, why: why.into() }
    }
}

impl From<io::Error> for Refused {
    fn from(error: io::Error) -> Self {
        let code = if error.kind() == io::ErrorKind::BrokenPipe { CLOSED } else { 1 };
        Refused { code, why: format!("The output could not be written: {error}") }
    }
}

const CLOSED: i32 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Json,
    Csv,
}

pub struct Header {
    pub recording: String,
    pub branch: u64,
}

pub fn run(args: impl IntoIterator<Item = String>) -> i32 {
    reach_console();
    let args: Vec<String> = args.into_iter().collect();
    run_on(&args, &mut io::stdout().lock(), &mut io::stderr())
}

pub fn run_on(args: &[String], stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    let mut out = io::BufWriter::new(stdout);
    let result = command(args, &mut out).and_then(|()| out.flush().map_err(Refused::from));
    match result {
        Ok(()) => 0,
        Err(refused) if refused.code == CLOSED => 0,
        Err(refused) => {
            say(stderr, &refused.why);
            refused.code
        }
    }
}

fn say(stderr: &mut dyn Write, what: &str) {
    let _ = writeln!(stderr, "battleplan data: {what}");
}

#[cfg(windows)]
fn reach_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
    // SAFETY: GetStdHandle only reads this process's standard handles.
    let unset = unsafe { GetStdHandle(STD_OUTPUT_HANDLE).is_null() || GetStdHandle(STD_ERROR_HANDLE).is_null() };
    if unset {
        // SAFETY: attaching to the parent's console changes nothing when there is none, and a handle already redirected to a pipe or file is kept.
        unsafe {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

#[cfg(not(windows))]
fn reach_console() {}

pub fn command(args: &[String], out: &mut dyn Write) -> Result<(), Refused> {
    match args.first().map(String::as_str) {
        Some("datasets") => {
            let json = match &args[1..] {
                [] => false,
                [flag] if flag == "--json" => true,
                _ => return Err(Refused::asked(format!("datasets takes only --json\n\n{USAGE}"))),
            };
            datasets(json, out)
        }
        Some("read") => read(&args[1..], out),
        Some("help" | "--help" | "-h") => Ok(writeln!(out, "{USAGE}")?),
        _ => Err(Refused::asked(USAGE)),
    }
}

struct Asked {
    recording: PathBuf,
    dataset: String,
    params: Vec<(String, String)>,
    from: i32,
    to: i32,
    format: Format,
    out: Option<PathBuf>,
    branch: Option<u64>,
    joins: BTreeMap<u64, u64>,
    show_hidden: bool,
}

fn parse(args: &[String]) -> Result<Asked, Refused> {
    let mut positional = Vec::new();
    let mut params = Vec::new();
    let (mut hour, mut from, mut to, mut format, mut out, mut branch) = (None, None, None, Format::Json, None, None);
    let mut joins = BTreeMap::new();
    let mut show_hidden = false;
    let mut at = 0;
    while at < args.len() {
        let flag = args[at].as_str();
        if !flag.starts_with("--") {
            positional.push(args[at].clone());
            at += 1;
            continue;
        }
        if flag == "--show-hidden" {
            show_hidden = true;
            at += 1;
            continue;
        }
        let value = args.get(at + 1).ok_or_else(|| Refused::asked(format!("{flag} takes a value\n\n{USAGE}")))?.clone();
        at += 2;
        match flag {
            "--param" => {
                let (name, value) = value.split_once('=').ok_or_else(|| Refused::asked(format!("--param takes NAME=VALUE, not {value:?}")))?;
                params.push((name.to_owned(), value.to_owned()));
            }
            "--hour" => hour = Some(when(&value)?),
            "--from" => from = Some(when(&value)?),
            "--to" => to = Some(when(&value)?),
            "--format" => {
                format = match value.as_str() {
                    "json" => Format::Json,
                    "csv" => Format::Csv,
                    other => return Err(Refused::asked(format!("--format is json or csv, not {other:?}"))),
                }
            }
            "--out" => out = Some(PathBuf::from(value)),
            "--branch" => branch = Some(value.parse::<u64>().map_err(|_| Refused::asked(format!("--branch takes a history's number, not {value:?}")))?),
            "--join" => {
                let pair = value.split_once(':').and_then(|(segment, parent)| Some((segment.parse::<u64>().ok()?, parent.parse::<u64>().ok()?)));
                let (segment, parent) = pair.ok_or_else(|| Refused::asked(format!("--join takes two history numbers, SEGMENT:PARENT, not {value:?}")))?;
                joins.insert(segment, parent);
            }
            other => return Err(Refused::asked(format!("read has no argument {other}\n\n{USAGE}"))),
        }
    }
    let [recording, dataset] = <[String; 2]>::try_from(positional).map_err(|_| Refused::asked(format!("read takes a recording and a dataset\n\n{USAGE}")))?;
    let (from, to) = match (hour, from, to) {
        (Some(hour), None, None) => (hour, hour),
        (None, Some(from), Some(to)) if from <= to => (from, to),
        (None, Some(from), Some(to)) => return Err(Refused::asked(format!("--from {from} comes after --to {to}"))),
        _ => return Err(Refused::asked(format!("read takes either --hour, or both --from and --to\n\n{USAGE}"))),
    };
    Ok(Asked { recording: PathBuf::from(recording), dataset, params, from, to, format, out, branch, joins, show_hidden })
}

pub fn when(text: &str) -> Result<i32, Refused> {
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
    date.ok_or_else(|| Refused::asked(format!("{text:?} is neither a game hour nor a game date YEAR.MONTH.DAY or YEAR.MONTH.DAY.HOUR (HOUR 1 to 24)")))
}

pub fn date(hour: i32) -> Option<String> {
    game_date(hour).map(|d| format!("{}.{}.{}.{}", d.year, d.month, d.day, d.hour))
}

fn dated(hour: i32) -> String {
    match date(hour) {
        Some(date) => format!("{hour} ({date})"),
        None => hour.to_string(),
    }
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1).min(row[j] + 1).min(diagonal + usize::from(ca != *cb));
            diagonal = above;
        }
    }
    row[b.len()]
}

pub fn nearest(name: &str) -> Vec<&'static str> {
    let mut all: Vec<(usize, &'static str)> = catalogue::datasets().map(|d| (if d.name().contains(name) { 0 } else { distance(name, d.name()) }, d.name())).collect();
    all.sort();
    all.into_iter().take(3).map(|(_, name)| name).collect()
}

fn parameters(descriptor: &Descriptor) -> String {
    if descriptor.params.is_empty() {
        return "none".to_owned();
    }
    descriptor.params.iter().map(|p| format!("{}={} (default {})", p.name, p.choices.join("|"), p.default)).collect::<Vec<_>>().join(", ")
}

pub fn instance(name: &str, params: &[(String, String)]) -> Result<Instance, Refused> {
    let Some(registration) = crate::details::reading::registered(name) else {
        return Err(Refused::asked(format!("{UNKNOWN_DATASET} {name}. Nearest: {}.", nearest(name).join(", "))));
    };
    let descriptor = registration.descriptor();
    let given = params.iter().map(|(name, value)| (name.as_str(), value.as_str()));
    let chosen = descriptor.params(given).map_err(|error| match error {
        dataset::ParamError::Unknown { dataset, name } => Refused::asked(format!("{name:?} {NOT_A_PARAMETER} {dataset}; its parameters: {}", parameters(descriptor))),
        dataset::ParamError::Choice { dataset, name, value } => Refused::asked(format!("{dataset} parameter {name} {NOT_A_CHOICE} {value:?}; its parameters: {}", parameters(descriptor))),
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

fn cell_kind(kind: dataset::CellKind) -> &'static str {
    match kind {
        dataset::CellKind::Text => "text",
        dataset::CellKind::Value => "value",
        dataset::CellKind::Paint => "paint",
        dataset::CellKind::Art => "art",
    }
}

fn text(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

const SERIES_SLOT: ColumnSpec = ColumnSpec::new(views::series::SLOT, CellKind::Value, "The holder's slot, the slot of world.countries' TAG#slot rows").label("Slot");
const SERIES_PART: ColumnSpec = ColumnSpec::new(views::series::PART, CellKind::Value, "The part of the series key; where the dataset has several measures, the measure's place among its columns, and the row's measure cell is that column").label("Part");
const SERIES_KEY: ColumnSpec = ColumnSpec::new(views::series::KEY, CellKind::Value, "The series key the value is held under, as the dataset's key describes it").label("Key");

fn columns_json(descriptor: &Descriptor) -> String {
    specs_json(descriptor.columns.iter())
}

fn reading_columns_json(descriptor: &Descriptor) -> String {
    match descriptor.shape {
        Shape::Series => specs_json([&dataset::NAME, &dataset::PAINT, &dataset::ART].into_iter().chain(&descriptor.columns[..]).chain([&SERIES_SLOT, &SERIES_PART, &SERIES_KEY])),
        Shape::Table | Shape::History | Shape::Log => columns_json(descriptor),
    }
}

fn specs_json<'c>(specs: impl Iterator<Item = &'c ColumnSpec>) -> String {
    let columns: Vec<String> = specs
        .map(|c| {
            format!(
                "{{\"key\":{},\"label\":{},\"kind\":{},\"unit\":{},\"decimals\":{},\"family\":{},\"indexed\":{},\"meaning\":{}}}",
                text(c.key),
                text(c.label),
                text(cell_kind(c.kind)),
                c.unit.map_or_else(|| "null".to_owned(), text),
                c.decimals,
                c.family,
                c.indexed,
                text(c.meaning)
            )
        })
        .collect();
    format!("[{}]", columns.join(","))
}

fn descriptor_json(descriptor: &Descriptor) -> String {
    let params: Vec<String> = descriptor
        .params
        .iter()
        .map(|p| format!("{{\"name\":{},\"default\":{},\"choices\":[{}],\"meaning\":{}}}", text(p.name), text(p.default), p.choices.iter().map(|c| text(c)).collect::<Vec<_>>().join(","), text(p.meaning)))
        .collect();
    format!(
        "{{\"name\":{},\"title\":{},\"version\":{},\"kind\":{},\"cadence\":{},\"content\":{},\"key\":{},\"missing\":{},\"parameters\":[{}],\"columns\":{}}}",
        text(descriptor.name),
        text(descriptor.title),
        descriptor.version,
        text(kind(descriptor.shape)),
        text(match descriptor.cadence {
            dataset::Cadence::Hourly => "hourly",
            dataset::Cadence::Daily => "daily",
        }),
        descriptor.content,
        text(descriptor.key),
        text(descriptor.missing),
        params.join(","),
        columns_json(descriptor)
    )
}

pub fn datasets(json: bool, out: &mut dyn Write) -> Result<(), Refused> {
    let mut all: Vec<&'static Descriptor> = catalogue::datasets().map(|d| d.descriptor()).collect();
    all.sort_by_key(|d| d.name);
    if json {
        writeln!(out, "[")?;
        for (at, descriptor) in all.iter().enumerate() {
            writeln!(out, "{}{}", descriptor_json(descriptor), if at + 1 < all.len() { "," } else { "" })?;
        }
        writeln!(out, "]")?;
        return Ok(());
    }
    for descriptor in all {
        writeln!(out, "{}  v{}  {}  {}", descriptor.name, descriptor.version, kind(descriptor.shape), descriptor.title)?;
        writeln!(out, "  key: {}", descriptor.key)?;
        writeln!(out, "  missing: {}", descriptor.missing)?;
        writeln!(out, "  parameters: {}", parameters(descriptor))?;
        for p in descriptor.params {
            writeln!(out, "    {}: {}", p.name, p.meaning)?;
        }
        for c in descriptor.columns {
            let unit = c.unit.map_or_else(String::new, |unit| format!(", {unit}"));
            let family = if c.family { ", a family: one column per key starting with this" } else { "" };
            writeln!(out, "  {}{} ({}{unit}{family}): {}", c.key, if c.family { "*" } else { "" }, cell_kind(c.kind), c.meaning)?;
        }
    }
    Ok(())
}

fn read(args: &[String], out: &mut dyn Write) -> Result<(), Refused> {
    let asked = parse(args)?;
    let instance = instance(&asked.dataset, &asked.params)?;
    if let Some(file) = &asked.out
        && same_file(file, &asked.recording)
    {
        return Err(Refused::asked(format!("--out {} is the recording; BattlePlan never writes into a recording", file.display())));
    }
    let opened = reader::open(&asked.recording, asked.branch, &asked.joins, asked.show_hidden).map_err(|error| Refused::failed(format!("The recording {} {UNREADABLE}: {error}", asked.recording.display())))?;
    if let Some(hour) = [asked.from, asked.to].into_iter().find(|hour| !(opened.span.first()..=opened.span.last()).contains(hour)) {
        return Err(outside(hour, opened.branch, opened.span));
    }
    let mut reading = opened.reading;
    if matches!(instance.descriptor.shape, Shape::Table | Shape::Series) {
        table_at(&mut reading, &instance, asked.from)?;
    }
    emit(&mut reading, &instance, &asked, opened.branch, out)
}

fn emit(store: &mut dyn Reads, instance: &Instance, asked: &Asked, branch: u64, out: &mut dyn Write) -> Result<(), Refused> {
    let header = Header { recording: asked.recording.display().to_string(), branch };
    match &asked.out {
        Some(file) => {
            let created = std::fs::File::create(file).map_err(|error| Refused::failed(format!("--out {} cannot be written: {error}", file.display())))?;
            let mut file_out = io::BufWriter::new(created);
            write(store, instance, asked.from, asked.to, asked.format, &header, &mut file_out)?;
            file_out.flush()?;
            Ok(())
        }
        None => write(store, instance, asked.from, asked.to, asked.format, &header, out),
    }
}

fn outside(hour: i32, branch: u64, span: timeline::Span) -> Refused {
    Refused::asked(format!("Hour {} {OUTSIDE} (history {branch}), which holds hours {} to {}", dated(hour), dated(span.first()), dated(span.last())))
}

pub trait Reads {
    fn ask(&mut self, instance: &Instance, request: &Request) -> Found;

    fn shown(&self, _instance: &Instance, _state: &State) -> Result<(), Refused> {
        Ok(())
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn holders() -> Instance {
    dataset::holders::HOLDERS.instance(dataset::holders::HOLDERS.defaults())
}

static HOLDERS_READ: std::sync::LazyLock<views::Read> = std::sync::LazyLock::new(|| views::Read { dataset: &dataset::holders::HOLDERS, params: &[] });

fn request(hour: i32, generation: u64, window: Option<Scope>) -> Request {
    Request { source: 0, hour, generation, serial: 0, window }
}

fn refusal(instance: &Instance, hour: i32, found: Found) -> Refused {
    match found {
        Found::Reading { .. } => Refused::failed(format!("{instance} gave a reading this command does not know at hour {hour}")),
        Found::Nothing => Refused::failed(format!("{instance} was not recorded at hour {}.", dated(hour))),
        Found::Outside => Refused::asked(format!("Hour {} {OUTSIDE}", dated(hour))),
        Found::Gap(gap) => Refused::failed(gap.reason.to_string()),
        Found::Failed(why) | Found::NotOverTime(why) | Found::NotShown(why) => Refused::failed(why),
    }
}

pub struct TableReading {
    pub shows: i32,
    pub quality: Quality,
    pub state: Arc<State>,
}

pub fn table_at(store: &mut dyn Reads, instance: &Instance, hour: i32) -> Result<TableReading, Refused> {
    let (shows, quality, state) = match store.ask(instance, &request(hour, 0, None)) {
        Found::Reading { shows, quality, content: Content::Table(state) } => (shows, quality, state),
        Found::Gap(gap) => (hour, Quality::Exact, Arc::new(State::with_missing(widget_core::model::Table::default(), gap.reason))),
        found => return Err(refusal(instance, hour, found)),
    };
    if instance.descriptor.shape != Shape::Series && !named_by_holders(instance.descriptor, &state) {
        return Ok(TableReading { shows, quality, state });
    }
    let side = match store.ask(&holders(), &request(hour, 0, None)) {
        Found::Reading { content: Content::Table(held), .. } => Side::Read(held),
        Found::Nothing => Side::Without(Arc::from("world.holders was not recorded at this hour, so who held each slot is not known.")),
        Found::Failed(why) | Found::NotOverTime(why) | Found::NotShown(why) => Side::Without(Arc::from(why)),
        Found::Gap(gap) => Side::Without(gap.reason),
        Found::Outside | Found::Reading { .. } => Side::Without(Arc::from("world.holders gave no table at this hour.")),
    };
    let named = views::series::label_every_row(&state, &Beside::new(std::slice::from_ref(&*HOLDERS_READ), std::slice::from_ref(&side)));
    store.shown(instance, &named)?;
    Ok(TableReading { shows, quality, state: named })
}

fn named_by_holders(descriptor: &Descriptor, state: &State) -> bool {
    let table = &state.table;
    let slotted = descriptor.columns.iter().any(|column| column.key == views::series::SLOT && column.kind == CellKind::Value);
    let unnamed = table.column(dataset::NAME.key).is_some_and(|name| table.rows().iter().all(|row| matches!(row.cells[name], Cell::Empty)));
    slotted && unnamed && !table.rows().is_empty()
}

pub fn log_page(store: &mut dyn Reads, instance: &Instance, hour: i32, offset: u64, limit: u32, generation: u64) -> Result<Page, Refused> {
    let offset = u32::try_from(offset).map_err(|_| Refused::failed(format!("{instance} holds more occurrences after the hours asked than the store's log read can skip ({offset})")))?;
    let scope = Scope { trailing: None, px: 0, zoom: None, log: Some(LogAsk { offset, limit, filter: None }) };
    let found = store.ask(instance, &request(hour, generation, Some(scope)));
    match found {
        Found::Reading { shows, content: Content::Window(slice), .. } if shows == hour => match &slice.window.base {
            Base::Log(page) => Ok(page.as_ref().clone()),
            Base::Series(_) | Base::History { .. } => Err(Refused::failed(format!("{instance} did not read as a log"))),
        },
        Found::Reading { shows, .. } => Err(Refused::failed(format!("{instance} is recorded only through hour {}, before the requested hour {}.", dated(shows), dated(hour)))),
        other => Err(refusal(instance, hour, other)),
    }
}

struct Said {
    value: Option<String>,
    number: bool,
    state: &'static str,
    reason: Option<String>,
}

fn bound(bound: Bound) -> &'static str {
    match bound {
        Bound::Partial => "partial",
        Bound::AtLeast => "at least",
    }
}

fn number(value: String, state: &'static str, reason: Option<String>) -> Said {
    Said { value: Some(value), number: true, state, reason }
}

fn words(value: String) -> Said {
    Said { value: Some(value), number: false, state: "recorded", reason: None }
}

fn absent(state: &'static str, reason: &widget_core::Reason) -> Said {
    Said { value: None, number: false, state, reason: Some(reason.as_str().to_owned()) }
}

fn paint(paint: Paint) -> String {
    match paint {
        Paint::Recorded(c) => format!("#{:02x}{:02x}{:02x}{:02x}", c.r(), c.g(), c.b(), c.a()),
        Paint::Series(slot) => format!("series {slot}"),
        Paint::Role(role) => role.name().to_owned(),
        Paint::UnknownRole(role) => role.name().to_owned(),
    }
}

fn said(cell: &Cell) -> Said {
    match cell {
        Cell::Empty => Said { value: None, number: false, state: "empty", reason: None },
        Cell::Value(Value::Known(n)) => number(n.get().to_string(), "recorded", None),
        Cell::Value(Value::Zero) => number("0".to_owned(), "recorded", None),
        Cell::Value(Value::Partial { value, reason, bound: b }) => number(value.to_string(), bound(*b), Some(reason.as_str().to_owned())),
        Cell::Value(Value::NotRecorded(reason)) | Cell::Text(TextValue::NotRecorded(reason)) => absent("not recorded", reason),
        Cell::Value(Value::NotApplicable(reason)) | Cell::Text(TextValue::NotApplicable(reason)) => absent("not applicable", reason),
        Cell::Value(Value::Pending(reason)) | Cell::Text(TextValue::Pending(reason)) => absent("pending", reason),
        Cell::Text(TextValue::Known(t)) => words(t.as_str().to_owned()),
        Cell::Text(TextValue::Partial { text: t, reason, bound: b }) => Said { value: Some(t.as_str().to_owned()), number: false, state: bound(*b), reason: Some(reason.as_str().to_owned()) },
        Cell::Art(art) => words(art.handle.to_string()),
        Cell::Paint(p) => words(paint(*p)),
        Cell::Key(key) => words(key.as_str().to_owned()),
        Cell::Int(n) => number(n.to_string(), "recorded", None),
    }
}

fn said_json(said: &Said) -> String {
    let value = match &said.value {
        Some(value) if said.number => value.clone(),
        Some(value) => text(value),
        None => "null".to_owned(),
    };
    match &said.reason {
        Some(reason) => format!("{{\"value\":{value},\"state\":{},\"reason\":{}}}", text(said.state), text(reason)),
        None => format!("{{\"value\":{value},\"state\":{}}}", text(said.state)),
    }
}

fn csv(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) { format!("\"{}\"", field.replace('"', "\"\"")) } else { field.to_owned() }
}

fn said_csv(said: &Said) -> (String, String) {
    let value = said.value.clone().unwrap_or_else(|| said.state.to_owned());
    let state = match &said.reason {
        Some(reason) => format!("{}: {reason}", said.state),
        None => said.state.to_owned(),
    };
    (value, state)
}

fn quality(quality: Quality) -> &'static str {
    match quality {
        Quality::Exact => "exact",
        Quality::Coarse => "coarse",
        Quality::Beyond => "beyond",
    }
}

fn date_json(hour: i32) -> String {
    date(hour).map_or_else(|| "null".to_owned(), |d| text(&d))
}

fn date_csv(hour: i32) -> String {
    date(hour).unwrap_or_else(|| "not a date".to_owned())
}

fn name_of(state: &State, row: usize) -> Said {
    match state.table.column(dataset::NAME.key) {
        Some(column) => said(state.table.cell(row, column)),
        None => Said { value: None, number: false, state: "not applicable", reason: Some(NO_NAME.to_owned()) },
    }
}

fn notes(state: &State) -> Vec<(&'static str, Said)> {
    let mut notes = Vec::new();
    if let Some(missing) = &state.missing {
        notes.push(("missing", Said { value: None, number: false, state: "not recorded", reason: Some(missing.to_string()) }));
    }
    let population = &state.population;
    if let Some(why) = &population.refused {
        notes.push(("refused", Said { value: None, number: false, state: "not recorded", reason: Some(why.as_str().to_owned()) }));
    }
    if population.unplaced > 0 {
        notes.push(("unplaced", number(population.unplaced.to_string(), "recorded", Some("Readings that could not be placed on a row at this hour".to_owned()))));
    }
    if let Some(why) = &population.breakdown {
        notes.push(("breakdown", Said { value: None, number: false, state: "not recorded", reason: Some(why.as_str().to_owned()) }));
    }
    notes
}

pub fn write(store: &mut dyn Reads, instance: &Instance, from: i32, to: i32, format: Format, header: &Header, out: &mut dyn Write) -> Result<(), Refused> {
    match instance.descriptor.shape {
        Shape::Log => log(store, instance, from, to, format, header, out),
        Shape::Table | Shape::Series => tables(store, instance, from, to, format, header, out),
        Shape::History => history(store, instance, from, to, format, header, out),
    }
}

fn opening(instance: &Instance, from: i32, to: i32, header: &Header) -> String {
    format!(
        "{{\"recording\":{},\"branch\":{},\"dataset\":{},\"instance\":{},\"kind\":{},\"version\":{},\"from\":{from},\"to\":{to},\"columns\":{}",
        text(&header.recording),
        header.branch,
        text(instance.name()),
        text(&instance.to_string()),
        text(kind(instance.descriptor.shape)),
        instance.descriptor.version,
        reading_columns_json(instance.descriptor)
    )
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

fn tables(store: &mut dyn Reads, instance: &Instance, from: i32, to: i32, format: Format, header: &Header, out: &mut dyn Write) -> Result<(), Refused> {
    match format {
        Format::Json => write!(out, "{},\"readings\":[", opening(instance, from, to, header))?,
        Format::Csv => writeln!(out, "hour,date,shows,key,name,column,value,state")?,
    }
    for hour in from..=to {
        let read = table_at(store, instance, hour)?;
        let state = &read.state;
        let table = &state.table;
        match format {
            Format::Json => {
                let notes: Vec<String> = notes(state).iter().map(|(note, said)| format!("{}:{}", text(note), said_json(said))).collect();
                write!(
                    out,
                    "{}\n{{\"hour\":{hour},\"date\":{},\"shows\":{},\"quality\":{},\"notes\":{{{}}},\"rows\":[",
                    if hour == from { "" } else { "," },
                    date_json(hour),
                    read.shows,
                    text(quality(read.quality)),
                    notes.join(",")
                )?;
                for at in 0..table.rows().len() {
                    let row = written(instance.descriptor, table, at);
                    let cells: Vec<String> = row.cells.iter().map(|(column, cell)| format!("{}:{}", text(column), said_json(&said(cell)))).collect();
                    write!(out, "{}\n{{\"key\":{},\"name\":{},\"cells\":{{{}}}}}", if at == 0 { "" } else { "," }, text(&row.key), said_json(&name_of(state, at)), cells.join(","))?;
                }
                write!(out, "]}}")?;
            }
            Format::Csv => {
                let lead = format!("{hour},{},{}", csv(&date_csv(hour)), read.shows);
                for (note, said) in notes(state) {
                    let (value, state) = said_csv(&said);
                    writeln!(out, "{lead},{HOUR_NOTE},{HOUR_NOTE},{note},{},{}", csv(&value), csv(&state))?;
                }
                for at in 0..table.rows().len() {
                    let (name, _) = said_csv(&name_of(state, at));
                    let row = written(instance.descriptor, table, at);
                    for (column, cell) in &row.cells {
                        let (value, said_state) = said_csv(&said(cell));
                        writeln!(out, "{lead},{},{},{},{},{}", csv(&row.key), csv(&name), csv(column), csv(&value), csv(&said_state))?;
                    }
                }
            }
        }
    }
    if format == Format::Json {
        writeln!(out, "\n]}}")?;
    }
    Ok(())
}

fn dark(dark: &Dark) -> (&'static str, &str) {
    match dark {
        Dark::Gap(why) => ("gap", why),
        Dark::Blind(why) => ("blind", why),
    }
}

fn log(store: &mut dyn Reads, instance: &Instance, from: i32, to: i32, format: Format, header: &Header, out: &mut dyn Write) -> Result<(), Refused> {
    let mut generation = 0u64;
    let mut page = |hour: i32, offset: u64, limit: u32| {
        generation += 1;
        log_page(store, instance, hour, offset, limit, generation)
    };
    let first = store_first(instance, from, &mut page)?;
    let total = page(to, 0, 1)?.total;
    let before = first.min(total);
    let start = before.saturating_sub(1);
    let columns = instance.descriptor.columns;
    match format {
        Format::Json => write!(out, "{},\"asOf\":{to},\"occurrences\":[", opening(instance, from, to, header))?,
        Format::Csv => writeln!(out, "record,position,born,id,hour,date,column,value,state")?,
    }
    let mut gaps: Vec<dataset::log::Run> = Vec::new();
    let mut written = 0u64;
    let mut at = start;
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
            match format {
                Format::Json => {
                    let cells = |cells: &[Cell]| columns.iter().zip(cells).map(|(c, cell)| format!("{}:{}", text(c.key), said_json(&said(cell)))).collect::<Vec<_>>().join(",");
                    let children: Vec<String> = o.children.iter().map(|child| format!("{{\"hour\":{},\"date\":{},\"cells\":{{{}}}}}", child.hour, date_json(child.hour), cells(&child.cells))).collect();
                    write!(
                        out,
                        "{}\n{{\"position\":{},\"born\":{},\"date\":{},\"id\":{},\"amended\":{},\"cells\":{{{}}},\"children\":[{}]}}",
                        if written == 0 { "" } else { "," },
                        row.position,
                        o.born,
                        date_json(o.born),
                        o.id,
                        o.amended.map_or_else(|| "null".to_owned(), |h| h.to_string()),
                        cells(&o.cells),
                        children.join(",")
                    )?;
                }
                Format::Csv => {
                    let lead = |record: &str, hour: i32| format!("{record},{},{},{},{hour},{}", row.position, o.born, o.id, csv(&date_csv(hour)));
                    for (c, cell) in columns.iter().zip(&o.cells) {
                        let (value, state) = said_csv(&said(cell));
                        writeln!(out, "{},{},{},{}", lead("occurrence", o.born), csv(c.key), csv(&value), csv(&state))?;
                    }
                    for child in &o.children {
                        for (c, cell) in columns.iter().zip(&child.cells) {
                            let (value, state) = said_csv(&said(cell));
                            writeln!(out, "{},{},{},{}", lead("child", child.hour), csv(c.key), csv(&value), csv(&state))?;
                        }
                    }
                }
            }
            written += 1;
        }
        if end >= total {
            break;
        }
        at = end;
    }
    gaps.retain(|gap| gap.last >= from && gap.first <= to);
    gaps.sort_by_key(|gap| (gap.first, gap.last));
    let count = total - before;
    let lower = !gaps.is_empty();
    let count_said = if lower {
        number(count.to_string(), "at least", Some("Some hours asked were not recorded, so occurrences born in them are not known".to_owned()))
    } else {
        number(count.to_string(), "recorded", None)
    };
    match format {
        Format::Json => {
            let listed: Vec<String> = gaps
                .iter()
                .map(|gap| {
                    let (kind, why) = dark(&gap.dark);
                    format!("{{\"first\":{},\"last\":{},\"kind\":{},\"reason\":{}}}", gap.first, gap.last, text(kind), text(why))
                })
                .collect();
            writeln!(out, "\n],\"gaps\":[{}],\"count\":{}}}", listed.join(","), said_json(&count_said))?;
        }
        Format::Csv => {
            for gap in &gaps {
                let (kind, why) = dark(&gap.dark);
                writeln!(out, "{kind},{HOUR_NOTE},{HOUR_NOTE},{HOUR_NOTE},{},{},until,{},{}", gap.first, csv(&date_csv(gap.first)), gap.last, csv(&format!("not recorded: {why}")))?;
            }
            let (value, state) = said_csv(&count_said);
            writeln!(out, "count,{HOUR_NOTE},{HOUR_NOTE},{HOUR_NOTE},{to},{},occurrences,{},{}", csv(&date_csv(to)), csv(&value), csv(&state))?;
        }
    }
    Ok(())
}

fn history(store: &mut dyn Reads, instance: &Instance, from: i32, to: i32, format: Format, header: &Header, out: &mut dyn Write) -> Result<(), Refused> {
    let scope = Scope { trailing: None, px: 0, zoom: None, log: None };
    let slice = match store.ask(instance, &request(to, 1, Some(scope))) {
        Found::Reading { shows, content: Content::Window(slice), .. } if shows == to => slice,
        Found::Reading { shows, content: Content::Window(_), .. } => return Err(Refused::failed(format!("{instance} is recorded only through hour {}, before the requested hour {}.", dated(shows), dated(to)))),
        other => return Err(refusal(instance, to, other)),
    };
    let (runs, gaps, _) = views::history::runs(&slice, to).map_err(|why| Refused::failed(format!("{instance} {why}")))?;
    let runs: Vec<_> = runs.into_iter().filter(|run| run.start <= to && run.end.is_none_or(|end| end >= from)).collect();
    let gaps: Vec<_> = gaps.into_iter().filter(|gap| gap.first <= to && gap.last.is_none_or(|last| last >= from)).collect();
    let darkness = |kind: widget_core::model::Darkness| match kind {
        widget_core::model::Darkness::Gap => "gap",
        widget_core::model::Darkness::Blind => "blind",
        widget_core::model::Darkness::Varies => "varies",
    };
    let end_json = |end: Option<i32>| end.map_or_else(|| "null".to_owned(), |end| end.to_string());
    let end_date = |end: Option<i32>| end.map_or_else(|| "null".to_owned(), date_json);
    match format {
        Format::Json => {
            write!(out, "{},\"asOf\":{to},\"runs\":[", opening(instance, from, to, header))?;
            for (at, run) in runs.iter().enumerate() {
                write!(
                    out,
                    "{}
{{\"key\":{},\"lane\":{},\"id\":{},\"start\":{},\"startDate\":{},\"end\":{},\"endDate\":{},\"heldBefore\":{},\"unseen\":{}}}",
                    if at == 0 { "" } else { "," },
                    run.key,
                    run.lane,
                    run.id,
                    run.start,
                    date_json(run.start),
                    end_json(run.end),
                    end_date(run.end),
                    run.held_before,
                    run.unseen
                )?;
            }
            let listed: Vec<String> = gaps.iter().map(|gap| format!("{{\"first\":{},\"last\":{},\"kind\":{},\"reason\":{}}}", gap.first, end_json(gap.last), text(darkness(gap.kind)), text(gap.reason.as_str()))).collect();
            writeln!(out, "
],\"gaps\":[{}],\"count\":{}}}", listed.join(","), runs.len())?;
        }
        Format::Csv => {
            writeln!(out, "record,key,lane,id,start,start_date,end,end_date,held_before,unseen,state")?;
            let end_csv = |end: Option<i32>| end.map_or_else(|| ("open".to_owned(), "open".to_owned()), |end| (end.to_string(), date_csv(end)));
            for run in &runs {
                let (end, end_date) = end_csv(run.end);
                writeln!(out, "run,{},{},{},{},{},{end},{},{},{},recorded", run.key, run.lane, run.id, run.start, csv(&date_csv(run.start)), csv(&end_date), run.held_before, run.unseen)?;
            }
            for gap in &gaps {
                let (last, last_date) = end_csv(gap.last);
                writeln!(out, "{},{HOUR_NOTE},{HOUR_NOTE},{HOUR_NOTE},{},{},{last},{},{HOUR_NOTE},{HOUR_NOTE},{}", darkness(gap.kind), gap.first, csv(&date_csv(gap.first)), csv(&last_date), csv(&format!("not recorded: {}", gap.reason.as_str())))?;
            }
        }
    }
    Ok(())
}

fn store_first(instance: &Instance, from: i32, page: &mut dyn FnMut(i32, u64, u32) -> Result<Page, Refused>) -> Result<u64, Refused> {
    match page(from - 1, 0, 1) {
        Ok(read) => Ok(read.total),
        Err(refused) if refused.code == 2 || refused.why.contains(OUTSIDE) => Ok(0),
        Err(refused) => Err(Refused { why: format!("{instance} before hour {from}: {}", refused.why), ..refused }),
    }
}

#[path = "data_reader.rs"]
pub mod reader;

#[cfg(test)]
#[path = "data_tests.rs"]
mod tests;
