pub(crate) mod job;

use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use app_agent::request::Request;
use app_agent::{Failure, Reply, Warning, registry, sessions};
use app_state::layout::{Cell, Placement, Share};
use app_state::pages::PagesEvent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::Ctx;
use crate::data;
use crate::measure::Standing;

pub const HOVER_POINTS: [(&str, [f32; 2]); 2] = [("a", [0.4, 0.3]), ("b", [0.5, 0.55])];
pub const PLAYING_AT: [(&str, f64); 2] = [("a", 2.5), ("b", 0.7)];
const INDEX: &str = "index.md";
const MANIFEST: &str = "manifest.json";
const SHOWN_UNPICTURED: usize = 100;
const DEFAULT_PARALLEL: usize = 6;
const SESSION_IDLE_MINUTES: i64 = 10;
const PLAYBACK_ROOM: i32 = 7 * 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Default,
    Compact,
    Hover,
    Expanded,
    Playing,
}

impl State {
    const ALL: [State; 5] = [State::Default, State::Compact, State::Hover, State::Expanded, State::Playing];

    pub fn name(self) -> &'static str {
        match self {
            State::Default => "default",
            State::Compact => "compact",
            State::Hover => "hover",
            State::Expanded => "expanded",
            State::Playing => "playing",
        }
    }

    fn frames(self, hovers: usize) -> Vec<Option<&'static str>> {
        match self {
            State::Hover => HOVER_POINTS.iter().take(hovers).map(|(name, _)| Some(*name)).collect(),
            State::Playing => PLAYING_AT.iter().map(|(name, _)| Some(*name)).collect(),
            State::Default | State::Compact | State::Expanded => vec![None],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    Dark,
    Light,
}

impl Scheme {
    pub fn name(self) -> &'static str {
        match self {
            Scheme::Dark => "dark",
            Scheme::Light => "light",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub job: usize,
    pub recording: PathBuf,
    pub guard: Vec<PathBuf>,
    pub branch: Option<u64>,
    pub hour: i32,
    pub country: Option<String>,
    pub scheme: Scheme,
    pub least: bool,
    pub page: String,
    pub placements: Vec<u32>,
    pub states: Vec<State>,
    pub hovers: usize,
    pub size: [u32; 2],
    pub scale: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    pub placement: u32,
    pub title: String,
    pub kind: String,
    pub view: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shot {
    pub placement: u32,
    pub state: State,
    pub frame: Option<String>,
    pub path: Option<PathBuf>,
    pub size: Option<[u32; 2]>,
    pub standing: String,
    pub body: String,
    pub reason: Option<String>,
    pub card: Option<bool>,
    pub hour: Option<i32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobReply {
    pub page_title: String,
    pub country: Option<String>,
    pub frame: [u32; 2],
    pub widgets: Vec<Seen>,
    pub files: Vec<Shot>,
}

pub fn unpictured(standing: Standing, failed: Option<&str>, still: bool) -> Option<String> {
    if let Some(why) = failed {
        return Some(format!("it failed: {why}"));
    }
    match standing {
        Standing::Pending(name) if still => Some(format!("it still showed `{name}` when pictured")),
        Standing::Pending(name) if !matches!(name, "other-hour" | "unverified") => Some(format!("it showed `{name}` when pictured")),
        _ => None,
    }
}

pub fn slug(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let mut out = out.trim_end_matches('-').to_owned();
    if out.chars().count() > 40 {
        out = out.chars().take(40).collect::<String>();
        if let Some(cut) = out.rfind('-').filter(|cut| *cut > 0) {
            out.truncate(cut);
        }
        out = out.trim_end_matches('-').to_owned();
    }
    if out.is_empty() { "widget".to_owned() } else { out }
}

pub fn folder(page: &str, placement: u32, title: &str) -> String {
    format!("{}-{placement:02}-{}", slug(page), slug(title))
}

pub fn file(state: State, frame: Option<&str>, view: Option<&str>, scheme: Scheme) -> String {
    let mut name = state.name().to_owned();
    for part in [frame, view].into_iter().flatten() {
        name.push('-');
        name.push_str(part);
    }
    format!("{name}-{}.png", scheme.name())
}

pub fn hour_label(hour: i32) -> String {
    data::date(hour).map_or_else(|| hour.to_string(), |date| date.replace('.', "-"))
}

pub fn least_layout(placements: &[Placement], across: u32, least_rows: impl Fn(&Placement) -> u16) -> Vec<Placement> {
    let across = across.max(1);
    let mut order: Vec<&Placement> = placements.iter().collect();
    order.sort_by_key(|placement| (placement.cell.y, placement.cell.x, placement.id));
    let mut heights = vec![0_u16; across as usize];
    order
        .into_iter()
        .map(|placement| {
            let (column, top) = heights.iter().copied().enumerate().min_by_key(|(column, height)| (*height, *column)).unwrap_or((0, 0));
            let h = least_rows(placement).max(1);
            heights[column] = top.saturating_add(h);
            Placement { cell: Cell { x: Share::new(column as u32, across), y: top, w: Share::new(1, across), h }, ..placement.clone() }
        })
        .collect()
}

pub fn arranging(target: &[Placement]) -> Vec<PagesEvent> {
    let mut events = vec![PagesEvent::Edit];
    events.extend(target.iter().map(|placement| PagesEvent::Resize(placement.id, placement.cell.w, placement.cell.h)));
    events.extend(target.iter().map(|placement| PagesEvent::Move(placement.id, placement.cell.x, placement.cell.y)));
    events.push(PagesEvent::Done);
    events
}

#[derive(Clone, Debug, PartialEq)]
pub struct WidgetInfo {
    pub placement: u32,
    pub title: String,
    pub kind: String,
    pub view: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageInfo {
    pub id: String,
    pub title: String,
    pub widgets: Vec<WidgetInfo>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub country: Option<String>,
    pub hour: i32,
    pub label: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Job {
    pub plan: Plan,
    pub view: usize,
    pub page: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub page: usize,
    pub placement: u32,
    pub state: State,
    pub frame: Option<String>,
    pub scheme: Scheme,
    pub view: usize,
    pub file: Option<String>,
    pub size: Option<[u32; 2]>,
    pub body: Option<String>,
    pub reason: Option<String>,
    pub card: Option<bool>,
    pub hour: Option<i32>,
}

#[derive(Clone, Debug)]
pub struct Done {
    pub job: usize,
    pub country: Option<String>,
    pub widgets: Vec<Seen>,
    pub files: Vec<Placed>,
    pub error: Option<String>,
    pub seconds: f64,
}

fn owed(job: &Job, pages: &[PageInfo]) -> Vec<(u32, State, Option<&'static str>)> {
    let placements: Vec<u32> = if job.plan.placements.is_empty() { pages[job.page].widgets.iter().map(|widget| widget.placement).collect() } else { job.plan.placements.clone() };
    placements.iter().flat_map(|placement| job.plan.states.iter().flat_map(move |state| state.frames(job.plan.hovers).into_iter().map(move |frame| (*placement, *state, frame)))).collect()
}

fn relative(pages: &[PageInfo], page: usize, placement: u32, title: Option<&str>, name: &str) -> String {
    let info = &pages[page];
    let title = title.or_else(|| info.widgets.iter().find(|widget| widget.placement == placement).map(|widget| widget.title.as_str())).unwrap_or("widget");
    format!("{}/{name}", folder(&info.id, placement, title))
}

pub fn settle(job: &Job, pages: &[PageInfo], views: &[View], reply: Result<JobReply, String>, mut place: impl FnMut(&Path, &str) -> Result<(), String>) -> Done {
    let plan = &job.plan;
    let label = views[job.view].label.as_deref();
    let blank = |placement: u32, state: State, frame: Option<String>| Placed { page: job.page, placement, state, frame, scheme: plan.scheme, view: job.view, file: None, size: None, body: None, reason: None, card: None, hour: None };
    let (reply, error) = match reply {
        Ok(reply) => (Some(reply), None),
        Err(why) => (None, Some(why)),
    };
    let mut files = Vec::new();
    let mut delivered: BTreeMap<(u32, State, Option<String>), Shot> = reply.as_ref().map(|reply| reply.files.iter().map(|shot| ((shot.placement, shot.state, shot.frame.clone()), shot.clone())).collect()).unwrap_or_default();
    let titled = |placement: u32| reply.as_ref().and_then(|reply| reply.widgets.iter().find(|seen| seen.placement == placement)).map(|seen| seen.title.clone());
    let mut keep = |shot: Shot, placed: &mut Placed| {
        let name = file(shot.state, shot.frame.as_deref(), label, plan.scheme);
        let known = pages[job.page].widgets.iter().any(|widget| widget.placement == shot.placement);
        let title = if known { None } else { titled(shot.placement) };
        let target = relative(pages, job.page, shot.placement, title.as_deref(), &name);
        placed.body = Some(shot.body.clone());
        placed.reason = shot.reason.clone();
        placed.card = shot.card;
        placed.hour = shot.hour;
        let Some(path) = &shot.path else { return };
        match place(path, &target) {
            Ok(()) => {
                placed.file = Some(target);
                placed.size = shot.size;
            }
            Err(why) => placed.reason = Some(format!("its picture couldn't be written: {why}")),
        }
    };
    for (placement, state, frame) in owed(job, pages) {
        let mut placed = blank(placement, state, frame.map(str::to_owned));
        match delivered.remove(&(placement, state, frame.map(str::to_owned))) {
            Some(shot) => keep(shot, &mut placed),
            None => placed.reason = Some(error.clone().unwrap_or_else(|| "it wasn't on the page in its session".to_owned())),
        }
        files.push(placed);
    }
    for (_, shot) in delivered {
        let mut placed = blank(shot.placement, shot.state, shot.frame.clone());
        keep(shot, &mut placed);
        files.push(placed);
    }
    let (country, widgets) = reply.map(|reply| (reply.country, reply.widgets)).unwrap_or_default();
    Done { job: job.plan.job, country, widgets, files, error, seconds: 0.0 }
}

pub struct Header<'a> {
    pub recording: &'a Path,
    pub pictured: &'a Path,
    pub branch: u64,
    pub size: [u32; 2],
    pub scale: f32,
    pub schemes: &'a [Scheme],
    pub states: &'a [State],
    pub seconds: f64,
}

fn time_json(hour: i32) -> Value {
    let mut out = data::time(hour);
    out["shownDate"] = data::shown_date(hour);
    out
}

pub fn manifest(header: &Header<'_>, pages: &[PageInfo], views: &[View], jobs: &[Job], done: &[Done]) -> Value {
    let country_of = |done: &Done| views[jobs[done.job].view].country.clone().or_else(|| done.country.clone());
    let mut widgets: BTreeMap<(usize, u32), (Value, Vec<Value>)> = BTreeMap::new();
    let mut unpictured = Vec::new();
    for finished in done {
        let job = &jobs[finished.job];
        let page = &pages[job.page];
        let view = &views[job.view];
        for placed in &finished.files {
            let known = page.widgets.iter().find(|widget| widget.placement == placed.placement);
            let seen = finished.widgets.iter().find(|seen| seen.placement == placed.placement);
            let title = seen.map(|seen| seen.title.clone()).or_else(|| known.map(|widget| widget.title.clone())).unwrap_or_default();
            let entry = widgets.entry((job.page, placed.placement)).or_insert_with(|| {
                let (kind, view_name) = seen.map(|seen| (seen.kind.clone(), seen.view.clone())).or_else(|| known.map(|widget| (widget.kind.clone(), widget.view.clone()))).unwrap_or_default();
                let folder_name = folder(&page.id, placed.placement, known.map_or(title.as_str(), |widget| widget.title.as_str()));
                (json!({ "page": page.id, "pageTitle": page.title, "placement": placed.placement, "title": title, "kind": kind, "view": view_name, "folder": folder_name }), Vec::new())
            });
            let name = placed.file.as_deref().and_then(|file| file.rsplit('/').next()).map(str::to_owned);
            let owed = name.clone().unwrap_or_else(|| file(placed.state, placed.frame.as_deref(), view.label.as_deref(), placed.scheme));
            let hour = time_json(placed.hour.unwrap_or(view.hour));
            let country = country_of(finished);
            if let Some(name) = &name {
                entry.1.push(json!({ "file": name, "state": placed.state.name(), "frame": placed.frame, "scheme": placed.scheme.name(), "country": country, "hour": hour, "pictured": placed.reason.is_none(), "body": placed.body, "reason": placed.reason, "card": placed.card, "size": placed.size }));
            }
            if let Some(reason) = &placed.reason {
                unpictured.push(json!({ "widget": format!("{}/{}", page.id, placed.placement), "title": title, "file": owed, "state": placed.state.name(), "frame": placed.frame, "scheme": placed.scheme.name(), "country": country, "hour": hour, "reason": reason }));
            }
        }
    }
    let widgets: Vec<Value> = widgets.into_values().map(|(mut widget, files)| {
        widget["files"] = Value::Array(files);
        widget
    }).collect();
    let job_list: Vec<Value> = done.iter().map(|finished| {
        let job = &jobs[finished.job];
        json!({ "page": pages[job.page].id, "scheme": job.plan.scheme.name(), "view": views[job.view].label, "states": job.plan.states, "seconds": (finished.seconds * 10.0).round() / 10.0, "error": finished.error })
    }).collect();
    json!({
        "command": "dev widgets",
        "recording": header.recording,
        "pictured": header.pictured,
        "branch": header.branch,
        "size": header.size,
        "scale": header.scale,
        "schemes": header.schemes.iter().map(|scheme| scheme.name()).collect::<Vec<_>>(),
        "states": header.states.iter().map(|state| state.name()).collect::<Vec<_>>(),
        "views": views.iter().map(|view| json!({ "label": view.label, "country": view.country, "hour": time_json(view.hour) })).collect::<Vec<_>>(),
        "seconds": (header.seconds * 10.0).round() / 10.0,
        "widgets": widgets,
        "unpictured": unpictured,
        "jobs": job_list,
    })
}

fn legend(header: &Header<'_>, views: &[View]) -> Vec<String> {
    let first = header.schemes.first().copied().unwrap_or(Scheme::Dark);
    let all = header.schemes.iter().map(|scheme| scheme.name()).collect::<Vec<_>>().join(", ");
    let mut lines = Vec::new();
    let has = |state: State| header.states.contains(&state);
    if has(State::Default) {
        lines.push(format!("- `default-SCHEME.png` ({all}): the widget as its page shows it, cropped from a frame tall enough for the whole page."));
    }
    if has(State::Compact) {
        lines.push(format!("- `compact-SCHEME.png` ({all}): every widget on the page at its least size, one grid column wide and its view's least rows tall."));
    }
    if has(State::Hover) {
        lines.push(format!("- `hover-a-SCHEME.png`, `hover-b-SCHEME.png` ({all}): the pointer at 40%,30% (a) and 50%,55% (b) of the widget, cropped to the widget and its hover card. A manifest `card: false` means no card showed there."));
    }
    if has(State::Expanded) {
        lines.push(format!("- `expanded-{}.png`: the widget expanded, the whole {}x{} frame.", first.name(), header.size[0], header.size[1]));
    }
    if has(State::Playing) {
        lines.push(format!("- `playing-a-{0}.png`, `playing-b-{0}.png`: 2.5 s into playback from the hour and 0.7 s later (the manifest gives the playhead's hour).", first.name()));
    }
    for view in views.iter().filter(|view| view.label.is_some()) {
        let label = view.label.as_deref().unwrap_or_default();
        let what = match &view.country {
            Some(tag) => format!("with the header country set to {tag}"),
            None => format!("at {}", data::date(view.hour).unwrap_or_else(|| view.hour.to_string())),
        };
        lines.push(format!("- `STATE-…-{label}-{}.png`: default, hover-a and expanded {what}.", first.name()));
    }
    lines
}

fn index(header: &Header<'_>, views: &[View], manifest: &Value) -> String {
    let base = &views[0];
    let mut out = format!(
        "# Widget pictures\n\nRecording {} (history {}), pictured from {}. Hour {} ({}). Frame {}x{} at scale {}; pages grow taller until every widget shows.\n\nEach folder holds one widget's pictures:\n\n",
        header.recording.display(),
        header.branch,
        header.pictured.display(),
        data::date(base.hour).unwrap_or_else(|| base.hour.to_string()),
        data::shown_date(base.hour).as_str().unwrap_or_default(),
        header.size[0],
        header.size[1],
        header.scale,
    );
    for line in legend(header, views) {
        out.push_str(&line);
        out.push('\n');
    }
    out.push_str("\nmanifest.json lists every file with its state, scheme, country and hour, and what the widget showed.\n\n| Page | # | Widget | Kind | View | Folder |\n|---|---|---|---|---|---|\n");
    for widget in manifest["widgets"].as_array().into_iter().flatten() {
        out.push_str(&format!("| {} | {} | {} | {} | {} | {} |\n", widget["page"].as_str().unwrap_or_default(), widget["placement"], widget["title"].as_str().unwrap_or_default(), widget["kind"].as_str().unwrap_or_default(), widget["view"].as_str().unwrap_or_default(), widget["folder"].as_str().unwrap_or_default()));
    }
    let unpictured = manifest["unpictured"].as_array().map_or(&[][..], Vec::as_slice);
    if !unpictured.is_empty() {
        out.push_str(&format!("\n## Not pictured ({})\n\n", unpictured.len()));
        for entry in unpictured {
            out.push_str(&format!("- {} {}, {}: {}\n", entry["widget"].as_str().unwrap_or_default(), entry["title"].as_str().unwrap_or_default(), entry["file"].as_str().unwrap_or_default(), entry["reason"].as_str().unwrap_or_default()));
        }
    }
    out
}

struct Asked {
    recording: PathBuf,
    out: PathBuf,
    previous: Option<Value>,
    hour: Option<i32>,
    also: Vec<i32>,
    countries: Vec<String>,
    schemes: Vec<Scheme>,
    states: Vec<State>,
    size: [u32; 2],
    scale: f32,
    parallel: usize,
    branch: Option<u64>,
    host: Vec<OsString>,
}

fn invalid(message: impl Into<String>) -> Failure {
    Failure::usage("args.invalid", message)
}

fn asked(request: &Request) -> Result<Asked, Failure> {
    let recording = super::recording_of(request)?;
    let (out, previous) = out_folder(request)?;
    let also = request.list("alsoHour").iter().map(|text| data::when(text)).collect::<Result<Vec<_>, _>>()?;
    let countries = request.list("country").into_iter().map(|tag| {
        let tag = tag.trim().to_uppercase();
        if tag.is_empty() || !tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(invalid(format!("--country takes a country tag, not {tag:?}.")));
        }
        Ok(tag)
    }).collect::<Result<Vec<_>, _>>()?;
    let mut schemes = Vec::new();
    for scheme in request.list("scheme") {
        let scheme = if scheme == "light" { Scheme::Light } else { Scheme::Dark };
        if !schemes.contains(&scheme) {
            schemes.push(scheme);
        }
    }
    if schemes.is_empty() {
        schemes = vec![Scheme::Dark, Scheme::Light];
    }
    let named = request.list("state");
    let states: Vec<State> = State::ALL.into_iter().filter(|state| named.is_empty() || named.iter().any(|name| name == state.name())).collect();
    let size = request.str("size").map_or(Ok([1920, 1080]), super::ops::size_of)?;
    let scale = request.number("scale").unwrap_or(1.0);
    if !(scale.is_finite() && scale > 0.0) {
        return Err(invalid("--scale takes a number above zero."));
    }
    let parallel = request.int("parallel").map_or(Ok(DEFAULT_PARALLEL), |n| usize::try_from(n).ok().filter(|n| *n > 0).ok_or_else(|| invalid("--parallel takes a whole number above zero.")))?;
    let branch = request.int("branch").map(|branch| u64::try_from(branch).map_err(|_| invalid("--branch takes a history number."))).transpose()?;
    let mut host = Vec::new();
    for (flag, key) in [("--game", "game"), ("--user", "user")] {
        if let Some(folder) = request.path(key) {
            if !folder.is_dir() {
                return Err(invalid(format!("--{key} names no folder: {}.", folder.display())));
            }
            host.extend([OsString::from(flag), folder.into_os_string()]);
        }
    }
    Ok(Asked { recording, out, previous, hour: request.str("hour").map(data::when).transpose()?, also, countries, schemes, states, size, scale: scale as f32, parallel, branch, host })
}

fn out_folder(request: &Request) -> Result<(PathBuf, Option<Value>), Failure> {
    let out = request.path("out").ok_or_else(|| Failure::usage("args.missing", "--out names the folder to write."))?;
    let refuse = |code: &str, why: String| Failure::refused(code, why);
    if out.as_os_str().to_string_lossy().starts_with(r"\\.\") {
        return Err(refuse("path.protected", format!("{} is a device, not a folder.", out.display())));
    }
    if crate::publish::is_recording_name(&out) {
        return Err(refuse("path.isRecording", format!("{} is a recording name; BattlePlan never writes into a recording.", out.display())));
    }
    if out.exists() && !out.is_dir() {
        return Err(refuse("path.protected", format!("{} is a file, not a folder.", out.display())));
    }
    if !out.exists() && !out.parent().is_some_and(Path::is_dir) {
        return Err(Failure::usage("args.invalid", format!("{} is in a folder that doesn't exist.", out.display())));
    }
    let (protection, extra) = super::protected_roots(request.data.as_deref())?;
    if let Err(why) = crate::publish::judge(&protection, &out.join(MANIFEST)) {
        return Err(refuse("path.protected", format!("{why} (it is inside the game install or the Paradox folder, which BattlePlan never writes).")));
    }
    if let Some(parent) = crate::publish::nearest_existing(&out.join(MANIFEST))
        && crate::publish::within(&parent, &extra)
    {
        return Err(refuse("path.protected", format!("{} is inside the user's BattlePlan data or the agent's session folders, which agents never write.", out.display())));
    }
    let held = std::fs::read_dir(&out).map(|mut entries| entries.next().is_some()).unwrap_or(false);
    if !held {
        return Ok((out, None));
    }
    let exists = || Failure::refused("path.exists", format!("{} already holds files, so nothing was written.", out.display()));
    if !request.flag("overwrite") {
        return Err(exists().hint("Add --overwrite to replace an earlier `dev widgets` run's files, or name a new folder."));
    }
    let previous = std::fs::read(out.join(MANIFEST)).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()).filter(|manifest| manifest["command"] == "dev widgets");
    match previous {
        Some(previous) => Ok((out, Some(previous))),
        None => Err(exists().hint("--overwrite replaces only an earlier `dev widgets` run's files, and this folder has no manifest.json from one.")),
    }
}

fn inside(out: &Path, relative: &str) -> Option<PathBuf> {
    let path = Path::new(relative);
    path.components().all(|part| matches!(part, Component::Normal(_))).then(|| out.join(path))
}

fn clear_previous(out: &Path, previous: &Value) -> Result<(), Failure> {
    let failed = |path: &Path, error: std::io::Error| Failure::failed("write.failed", format!("{}: {error}", path.display()));
    for widget in previous["widgets"].as_array().into_iter().flatten() {
        let Some(folder) = widget["folder"].as_str().and_then(|folder| inside(out, folder)) else { continue };
        for listed in widget["files"].as_array().into_iter().flatten() {
            if let Some(path) = listed["file"].as_str().and_then(|name| inside(&folder, name))
                && let Err(error) = std::fs::remove_file(&path)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                return Err(failed(&path, error));
            }
        }
        if std::fs::read_dir(&folder).is_ok_and(|mut entries| entries.next().is_none()) {
            std::fs::remove_dir(&folder).map_err(|error| failed(&folder, error))?;
        }
    }
    for name in [INDEX, MANIFEST] {
        let path = out.join(name);
        if let Err(error) = std::fs::remove_file(&path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(failed(&path, error));
        }
    }
    Ok(())
}

struct History {
    branch: u64,
    first: i32,
    last: i32,
    stale: bool,
}

fn history(path: &Path, branch: Option<u64>) -> Result<History, Failure> {
    use replay::campaign::recorded::{Recorded, Threads, Views};
    let recorded = Recorded::open_path_immediate(path, Threads::Global).map_err(|error| data::open_failure(path, &error.to_string()))?;
    let reader = recorded.reader();
    let choices = data::reader::chosen(&reader.branches().runs, &BTreeMap::new()).unwrap_or_default();
    let lines = data::reader::lines(reader, &choices).map_err(|why| data::open_failure(path, &why))?;
    let id = match branch {
        Some(branch) => branch,
        None => data::reader::main_of(&reader.branches().runs, &lines).ok_or_else(|| data::open_failure(path, "it holds no history"))?,
    };
    let line = lines.iter().find(|(held, _)| *held == id).map(|(_, line)| line).ok_or_else(|| Failure::usage("branch.unknown", format!("{} holds no history {id}.", path.display())).hint("`recording branches` lists them."))?;
    let (first, last) = match (line.stretches.first(), line.stretches.last()) {
        (Some(first), Some(last)) => (first.first, last.last),
        _ => return Err(data::open_failure(path, "its history holds no hours")),
    };
    Ok(History { branch: id, first, last, stale: matches!(recorded.views, Views::Stale { .. }) })
}

fn pages_of(only_pages: &[String], only_widgets: &[String]) -> Result<Vec<(PageInfo, Vec<u32>)>, Failure> {
    let catalogue = crate::catalogue::build();
    let document = catalogue.document();
    let all: Vec<PageInfo> = document
        .pages
        .iter()
        .map(|page| PageInfo {
            id: page.id.0.clone(),
            title: page.label.clone(),
            widgets: page
                .layout()
                .placements
                .iter()
                .map(|placement| WidgetInfo {
                    placement: placement.id.0,
                    title: placement.title.clone().or_else(|| crate::catalogue::find(&placement.view).map(|view| view.title.to_owned())).unwrap_or_else(|| placement.view.view.clone()),
                    kind: placement.view.kind.clone(),
                    view: placement.view.view.clone(),
                })
                .collect(),
        })
        .collect();
    let find_page = |text: &str| all.iter().position(|page| page.id == text || page.title.eq_ignore_ascii_case(text));
    let names = || all.iter().map(|page| page.id.as_str()).collect::<Vec<_>>().join(", ");
    let mut chosen: BTreeMap<usize, Option<Vec<u32>>> = BTreeMap::new();
    for text in only_pages {
        let at = find_page(text).ok_or_else(|| Failure::usage("page.unknown", format!("No page is {text:?}.")).hint(format!("Pages: {}.", names())))?;
        chosen.insert(at, None);
    }
    for text in only_widgets {
        let mut found: Vec<(usize, u32)> = Vec::new();
        if let Some((page, number)) = text.rsplit_once('/')
            && let Ok(placement) = number.parse::<u32>()
        {
            let at = find_page(page).ok_or_else(|| Failure::usage("page.unknown", format!("No page is {page:?}.")).hint(format!("Pages: {}.", names())))?;
            if all[at].widgets.iter().any(|widget| widget.placement == placement) {
                found.push((at, placement));
            }
        } else {
            found.extend(all.iter().enumerate().flat_map(|(at, page)| page.widgets.iter().filter(|widget| widget.title == *text).map(move |widget| (at, widget.placement))));
        }
        if found.is_empty() {
            return Err(Failure::usage("widget.unknown", format!("No widget is {text:?}.")).hint("Name a widget PAGE/N, as `app state --fields page` numbers them, or by its exact title."));
        }
        for (at, placement) in found {
            if let Some(Some(list)) = chosen.get_mut(&at).map(Option::as_mut) {
                list.push(placement);
            } else {
                chosen.entry(at).or_insert_with(|| Some(vec![placement]));
            }
        }
    }
    if only_pages.is_empty() && only_widgets.is_empty() {
        return Ok(all.into_iter().map(|page| (page, Vec::new())).collect());
    }
    Ok(chosen.into_iter().map(|(at, placements)| (all[at].clone(), placements.unwrap_or_default())).collect())
}

fn plan_jobs(asked: &Asked, recording: &Path, guard: &[PathBuf], pages: &[(PageInfo, Vec<u32>)], views: &[View]) -> Vec<Job> {
    let mut jobs = Vec::new();
    let wanted = |states: &[State]| states.iter().copied().filter(|state| asked.states.contains(state)).collect::<Vec<_>>();
    let mut add = |view: usize, scheme: Scheme, states: Vec<State>, hovers: usize| {
        if states.is_empty() {
            return;
        }
        for (page, (info, placements)) in pages.iter().enumerate() {
            let plan = Plan {
                job: jobs.len(),
                recording: recording.to_owned(),
                guard: guard.to_vec(),
                branch: asked.branch,
                hour: views[view].hour,
                country: views[view].country.clone(),
                scheme,
                least: states == [State::Compact],
                page: info.id.clone(),
                placements: placements.clone(),
                states: states.clone(),
                hovers,
                size: asked.size,
                scale: asked.scale,
            };
            jobs.push(Job { plan, view, page });
        }
    };
    let first = asked.schemes[0];
    add(0, first, wanted(&[State::Default, State::Hover, State::Playing, State::Expanded]), 2);
    for scheme in &asked.schemes[1..] {
        add(0, *scheme, wanted(&[State::Default, State::Hover]), 2);
    }
    for scheme in &asked.schemes {
        add(0, *scheme, wanted(&[State::Compact]), 0);
    }
    for view in 1..views.len() {
        add(view, first, wanted(&[State::Default, State::Hover, State::Expanded]), 1);
    }
    jobs
}

fn place(from: &Path, out: &Path, relative: &str) -> Result<(), String> {
    let to = inside(out, relative).ok_or_else(|| format!("{relative} isn't a name inside --out"))?;
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    if std::fs::rename(from, &to).is_ok() {
        return Ok(());
    }
    let staged = to.with_extension("png.part");
    std::fs::copy(from, &staged).and_then(|_| std::fs::rename(&staged, &to)).map_err(|error| {
        let _ = std::fs::remove_file(&staged);
        format!("{}: {error}", to.display())
    })?;
    let _ = std::fs::remove_file(from);
    Ok(())
}

struct Session {
    id: String,
    record: sessions::Record,
}

struct Sessions<'a> {
    agent: PathBuf,
    request: Request,
    host: &'a [OsString],
    registered: Option<&'a super::StartedSessions>,
    next: AtomicUsize,
    started: AtomicUsize,
}

impl Sessions<'_> {
    fn start(&self) -> Result<Session, Failure> {
        let id = format!("widgets-{}-{}", std::process::id(), self.next.fetch_add(1, Ordering::Relaxed));
        let _transition = super::session_transition(&self.agent, &id)?;
        let record = super::launch_session(&self.agent, &id, &self.request, self.registered, self.host)?;
        self.started.fetch_add(1, Ordering::Relaxed);
        Ok(Session { id, record })
    }

    fn stop(&self, session: Session) {
        if let Ok(_transition) = super::session_transition(&self.agent, &session.id) {
            let _ = super::stop_one(&self.agent, &session.id, &session.record, false);
        }
    }
}

fn ask_job(session: &Session, plan: &Plan, cancel: &AtomicBool) -> Result<Result<JobReply, String>, String> {
    let command = registry::find("dev widgets-job").expect("registered");
    let mut args = serde_json::Map::new();
    args.insert("plan".into(), serde_json::to_value(plan).map_err(|error| error.to_string())?);
    let mut wire = Request::new(command, args).wire();
    wire["agent"] = json!(sessions::agent_name());
    wire["wait"] = json!(super::WAIT.as_secs());
    let reply = app_agent::channel::ask_cancellable(&session.record.pipe, &wire, super::WAIT, &|_| {}, cancel).map_err(|error| format!("session {} stopped answering: {error}", session.id))?;
    let reply = Reply::from_envelope(&reply).ok_or_else(|| format!("session {} answered with something that isn't an envelope", session.id))?;
    Ok(match reply.result {
        Ok(value) => serde_json::from_value(value).map_err(|error| format!("session {}'s reply isn't readable: {error}", session.id)),
        Err(failure) => Err(failure.message),
    })
}

#[derive(Default)]
struct Shared {
    queue: VecDeque<usize>,
    done: Vec<Done>,
}

fn work(jobs: &[Job], pages: &[PageInfo], views: &[View], out: &Path, workers: usize, sessions: &Sessions<'_>, progress: &(dyn Fn(Value) + Sync), cancel: &AtomicBool) -> Vec<Done> {
    let shared = Mutex::new(Shared { queue: (0..jobs.len()).collect(), ..Shared::default() });
    let total = jobs.len();
    let lock = || shared.lock().unwrap_or_else(PoisonError::into_inner);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let mut session: Option<Session> = None;
                loop {
                    if cancel.load(Ordering::Acquire) {
                        break;
                    }
                    let Some(at) = lock().queue.pop_front() else { break };
                    let job = &jobs[at];
                    let began = Instant::now();
                    let mut reply = Err("no session ran it".to_owned());
                    for _attempt in 0..2 {
                        if session.is_none() {
                            match sessions.start() {
                                Ok(started) => session = Some(started),
                                Err(failure) => {
                                    reply = Err(format!("no headless session could start: {}", failure.message));
                                    break;
                                }
                            }
                        }
                        let Some(running) = session.as_ref() else { break };
                        match ask_job(running, &job.plan, cancel) {
                            Ok(answer) => {
                                reply = answer;
                                break;
                            }
                            Err(lost) => {
                                reply = Err(lost);
                                if let Some(dead) = session.take() {
                                    sessions.stop(dead);
                                }
                            }
                        }
                    }
                    let mut finished = settle(job, pages, views, reply, |from, relative| place(from, out, relative));
                    finished.seconds = began.elapsed().as_secs_f64();
                    let mut held = lock();
                    held.done.push(finished);
                    let done = held.done.len();
                    drop(held);
                    progress(json!({ "what": "pages", "done": done, "of": total, "page": job.plan.page, "scheme": job.plan.scheme.name(), "view": views[job.view].label, "seconds": began.elapsed().as_secs_f64() }));
                }
                if let Some(session) = session {
                    sessions.stop(session);
                }
            });
        }
    });
    let mut held = shared.into_inner().unwrap_or_else(PoisonError::into_inner);
    for at in std::mem::take(&mut held.queue) {
        let why = if cancel.load(Ordering::Acquire) { "the run was cancelled before it".to_owned() } else { "no session ran it".to_owned() };
        held.done.push(settle(&jobs[at], pages, views, Err(why), |_, _| Err("not pictured".to_owned())));
    }
    held.done.sort_by_key(|done| done.job);
    held.done
}

struct WorkFolder(Option<PathBuf>);

impl Drop for WorkFolder {
    fn drop(&mut self) {
        if let Some(folder) = self.0.take() {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

pub(super) fn run(request: &Request, ctx: &Ctx<'_>) -> Reply {
    match run_inner(request, ctx) {
        Ok(reply) => reply,
        Err(failure) => Reply::failed(failure),
    }
}

fn run_inner(request: &Request, ctx: &Ctx<'_>) -> Result<Reply, Failure> {
    let began = Instant::now();
    let asked = asked(request)?;
    let history = history(&asked.recording, asked.branch)?;
    let span = timeline::Span::new(history.first, history.last).ok_or_else(|| data::open_failure(&asked.recording, "its history holds no hours"))?;
    let hour = asked.hour.unwrap_or((history.last - PLAYBACK_ROOM).max(history.first));
    for hour in std::iter::once(hour).chain(asked.also.iter().copied()) {
        if !(history.first..=history.last).contains(&hour) {
            return Err(data::outside(hour, history.branch, span));
        }
    }
    let pages = pages_of(&request.list("page"), &request.list("widget"))?;
    let mut views = vec![View { country: None, hour, label: None }];
    views.extend(asked.countries.iter().map(|tag| View { country: Some(tag.clone()), hour, label: Some(tag.to_lowercase()) }));
    views.extend(asked.also.iter().map(|hour| View { country: None, hour: *hour, label: Some(hour_label(*hour)) }));
    let agent = sessions::agent_dir()?;
    let mut work_folder = WorkFolder(None);
    let mut warnings = Vec::new();
    let original = asked.recording.parent().map(Path::to_owned).unwrap_or_default();
    let mut guard = vec![original];
    let pictured = if history.stale {
        let folder = agent.join("widgets").join(format!("{}-{}", std::process::id(), sessions::now().replace([':', '-'], "")));
        std::fs::create_dir_all(&folder).map_err(|error| Failure::failed("agent.folder", format!("{}: {error}", folder.display())))?;
        work_folder.0 = Some(folder.clone());
        let copy = folder.join(asked.recording.file_name().unwrap_or_else(|| "recording.battleplan".as_ref()));
        (ctx.progress)(json!({ "what": "rebuilding", "reason": "the recording's analytics are stale for this build" }));
        let options = recorder_forms::rebuild::RebuildOptions { cancel: Some(Arc::clone(ctx.cancel)), ..Default::default() };
        replay::campaign::recorded::rebuild_forms_file(&asked.recording, &copy, &options).map_err(|error| if ctx.cancel.load(Ordering::Acquire) { super::cancelled() } else { data::open_failure(&asked.recording, &error.to_string()) })?;
        warnings.push(Warning::new("widgets.rebuiltCopy", "The recording's analytics were stale for this build, so a rebuilt copy in the agent folder was pictured; the recording itself is untouched."));
        guard.push(folder);
        copy
    } else {
        asked.recording.clone()
    };
    if let Some(previous) = &asked.previous {
        clear_previous(&asked.out, previous)?;
    }
    std::fs::create_dir_all(&asked.out).map_err(|error| Failure::failed("write.failed", format!("{}: {error}", asked.out.display())))?;
    let jobs = plan_jobs(&asked, &pictured, &guard, &pages, &views);
    let page_infos: Vec<PageInfo> = pages.into_iter().map(|(info, _)| info).collect();
    let mut start = serde_json::Map::new();
    start.insert("size".into(), json!(format!("{}x{}", asked.size[0], asked.size[1])));
    start.insert("scale".into(), json!(asked.scale));
    start.insert("scheme".into(), json!(asked.schemes[0].name()));
    start.insert("idle".into(), json!(SESSION_IDLE_MINUTES));
    let sessions = Sessions { agent, request: Request::new(registry::find("session start").expect("registered"), start), host: &asked.host, registered: ctx.started, next: AtomicUsize::new(1), started: AtomicUsize::new(0) };
    let done = work(&jobs, &page_infos, &views, &asked.out, asked.parallel.min(jobs.len()).max(1), &sessions, ctx.progress, ctx.cancel);
    if ctx.cancel.load(Ordering::Acquire) {
        return Err(super::cancelled());
    }
    let header = Header { recording: &asked.recording, pictured: &pictured, branch: history.branch, size: asked.size, scale: asked.scale, schemes: &asked.schemes, states: &asked.states, seconds: began.elapsed().as_secs_f64() };
    let manifest = manifest(&header, &page_infos, &views, &jobs, &done);
    let written = |name: &str, bytes: &[u8]| -> Result<PathBuf, Failure> {
        let path = asked.out.join(name);
        crate::publish::publish(&crate::publish::Published::default(), &path, None, &crate::publish::never(), |out| out.write_all(bytes)).map_err(|why| Failure::failed("write.failed", format!("{}: {why}", path.display())))?;
        Ok(path)
    };
    let manifest_path = written(MANIFEST, serde_json::to_string_pretty(&manifest).unwrap_or_default().as_bytes())?;
    let index_path = written(INDEX, index(&header, &views, &manifest).as_bytes())?;
    let widgets = manifest["widgets"].as_array().map_or(0, Vec::len);
    let files = manifest["widgets"].as_array().into_iter().flatten().map(|widget| widget["files"].as_array().map_or(0, Vec::len)).sum::<usize>();
    let unpictured: Vec<Value> = manifest["unpictured"].as_array().into_iter().flatten().map(|entry| json!({ "widget": entry["widget"], "title": entry["title"], "file": entry["file"], "reason": entry["reason"] })).collect();
    let total = unpictured.len();
    let mut reply = Reply::ok(json!({
        "out": asked.out,
        "index": index_path,
        "manifest": manifest_path,
        "widgets": widgets,
        "files": files,
        "seconds": (began.elapsed().as_secs_f64() * 10.0).round() / 10.0,
        "sessions": sessions.started.load(Ordering::Relaxed),
        "hour": data::time(hour),
        "recording": { "path": asked.recording, "rebuiltCopy": history.stale },
        "unpictured": unpictured.into_iter().take(SHOWN_UNPICTURED).collect::<Vec<_>>(),
        "unpicturedTotal": total,
    }));
    reply.warnings.extend(warnings);
    if files == 0 && let Some(failure) = sessions_failure(&done) {
        return Err(failure);
    }
    drop(work_folder);
    Ok(reply)
}

fn sessions_failure(done: &[Done]) -> Option<Failure> {
    let why = done.iter().find_map(|done| done.error.clone())?;
    Some(Failure::failed(if why.starts_with("no headless session could start") { "session.failedToStart" } else { "widgets.failed" }, format!("Nothing was pictured: {why}")))
}

#[cfg(test)]
mod tests;
