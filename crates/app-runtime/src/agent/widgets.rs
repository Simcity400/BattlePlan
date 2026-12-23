pub(crate) mod job;

use std::collections::{BTreeMap, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use app_agent::request::Request;
use app_agent::{Failure, Reply, Warning, sessions};
use app_state::layout::{Cell, Placement, Share};
use app_state::pages::PagesEvent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::Ctx;
use super::host::Headless;
use crate::data;
use crate::headless::{Driver, Woken};
use crate::measure::Standing;
use crate::shell::{Gpu, PrewarmedArt, Shell};

pub(crate) const HOVER_POINTS: [(&str, [f32; 2]); 2] = [("a", [0.4, 0.3]), ("b", [0.5, 0.55])];
pub(crate) const PLAYING_AT: [(&str, f64); 2] = [("a", 2.5), ("b", 0.7)];
const INDEX: &str = "index.md";
const MANIFEST: &str = "manifest.json";
const SHOWN_UNPICTURED: usize = 100;
const DEFAULT_PARALLEL: usize = 6;
const PLAYBACK_ROOM: i32 = 7 * 24;
const PNG_WORKERS: usize = 4;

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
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

pub(crate) fn hour_label(hour: i32) -> String {
    data::date(hour).map_or_else(|| hour.to_string(), |date| date.replace('.', "-"))
}

pub(crate) fn least_layout(placements: &[Placement], across: u32, least_rows: impl Fn(&Placement) -> u16) -> Vec<Placement> {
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
    pub country: Option<String>,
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

pub(super) fn relative_for(info: &PageInfo, placement: u32, title: Option<&str>, name: &str) -> String {
    let title = title.or_else(|| info.widgets.iter().find(|widget| widget.placement == placement).map(|widget| widget.title.as_str())).unwrap_or("widget");
    format!("{}/{name}", folder(&info.id, placement, title))
}

fn relative(pages: &[PageInfo], page: usize, placement: u32, title: Option<&str>, name: &str) -> String {
    relative_for(&pages[page], placement, title, name)
}

pub fn settle(job: &Job, pages: &[PageInfo], views: &[View], reply: Result<JobReply, String>, place: impl FnMut(&Path, &str) -> Result<(), String>) -> Done {
    let (reply, error) = match reply {
        Ok(reply) => (Some(reply), None),
        Err(why) => (None, Some(why)),
    };
    settle_outcome(job, pages, views, reply, error, &BTreeMap::new(), place)
}

pub(crate) fn settle_outcome(
    job: &Job,
    pages: &[PageInfo],
    views: &[View],
    reply: Option<JobReply>,
    error: Option<String>,
    state_errors: &BTreeMap<State, String>,
    mut place: impl FnMut(&Path, &str) -> Result<(), String>,
) -> Done {
    let plan = &job.plan;
    let label = views[job.view].label.as_deref();
    let blank = |placement: u32, state: State, frame: Option<String>| Placed { page: job.page, placement, state, frame, scheme: plan.scheme, view: job.view, file: None, size: None, body: None, reason: None, card: None, hour: None, country: None };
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
        placed.country = shot.country.clone();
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
            None => {
                let why = if !state_errors.is_empty() {
                    state_errors.get(&state).cloned().unwrap_or_else(|| "it wasn't on the page in its session".to_owned())
                } else {
                    error.clone().unwrap_or_else(|| "it wasn't on the page in its session".to_owned())
                };
                placed.reason = Some(why);
            }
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
            let country = if placed.body.is_some() { placed.country.clone() } else { country_of(finished) };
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
    game: Option<PathBuf>,
    user: Option<PathBuf>,
}

fn invalid(message: impl Into<String>) -> Failure {
    Failure::usage("args.invalid", message)
}

fn asked(request: &Request) -> Result<Asked, Failure> {
    let recording = super::recording_of(request)?;
    let (out, previous) = out_folder(request)?;
    let mut also = Vec::new();
    for text in request.list("alsoHour") {
        let parsed = data::when(&text)?;
        if !also.contains(&parsed) {
            also.push(parsed);
        }
    }
    let mut countries = Vec::new();
    for tag in request.list("country") {
        let tag = tag.trim().to_uppercase();
        if tag.is_empty() || !tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(invalid(format!("--country takes a country tag, not {tag:?}.")));
        }
        if !countries.contains(&tag) {
            countries.push(tag);
        }
    }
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
    let mut game = None;
    let mut user = None;
    for (slot, key) in [(&mut game, "game"), (&mut user, "user")] {
        if let Some(folder) = request.path(key) {
            if !folder.is_dir() {
                return Err(invalid(format!("--{key} names no folder: {}.", folder.display())));
            }
            *slot = Some(folder);
        }
    }
    Ok(Asked { recording, out, previous, hour: request.str("hour").map(data::when).transpose()?, also, countries, schemes, states, size, scale: scale as f32, parallel, branch, game, user })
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

fn history(path: &Path, branch: Option<u64>, cache_root: Option<&Path>) -> Result<History, Failure> {
    use recorder_forms::recorded::{Viewed, Views};
    let Viewed { recorded, views, .. } = recorder_forms::recorded::open_immediate(path, replay::campaign::recorded::Threads::Global, cache_root).map_err(|error| data::open_failure(path, &error.to_string(), data::Unopened::of(&error)))?;
    let reader = recorded.reader();
    let choices = data::reader::chosen(&reader.branches().runs, &BTreeMap::new()).unwrap_or_default();
    let lines = data::reader::lines(reader, &choices).map_err(|why| data::open_failure(path, &why, data::Unopened::Unreadable))?;
    let id = match branch {
        Some(branch) => branch,
        None => data::reader::main_of(&reader.branches().runs, &lines).ok_or_else(|| data::open_failure(path, "it holds no history", data::Unopened::Unreadable))?,
    };
    let line = lines.iter().find(|(held, _)| *held == id).map(|(_, line)| line).ok_or_else(|| Failure::usage("branch.unknown", format!("{} holds no history {id}.", path.display())).hint("`recording branches` lists them."))?;
    let (first, last) = match (line.stretches.first(), line.stretches.last()) {
        (Some(first), Some(last)) => (first.first, last.last),
        _ => return Err(data::open_failure(path, "its history holds no hours", data::Unopened::Unreadable)),
    };
    Ok(History { branch: id, first, last, stale: matches!(views, Views::Stale { .. }) })
}

fn pages_of(only_pages: &[String], only_widgets: &[String]) -> Result<Vec<(PageInfo, Vec<u32>)>, Failure> {
    let catalogue = crate::catalogue::build();
    let document = catalogue.document();
    let all: Vec<PageInfo> = document
        .pages
        .iter()
        .map(|page| PageInfo {
            id: page.id.0.clone(),
            title: catalogue.page_label(page).to_owned(),
            widgets: page
                .layout()
                .placements
                .iter()
                .map(|placement| WidgetInfo {
                    placement: placement.id.0,
                    title: catalogue.title(placement).into_owned(),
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

struct Seed {
    recording: app_state::session::Recording,
    reader: Arc<crate::io::Reader>,
    branch: u64,
    hour: i32,
    countries: Option<(Arc<[crate::header::Country]>, (i32, i32))>,
    groups: Option<crate::groups::Held>,
    art: Option<PrewarmedArt>,
    presets: Vec<app_state::layout::PresetEntry>,
    gpu: Gpu,
    instance: wgpu::Instance,
    text: Arc<scene_text::TextSystem>,
    content_cache: PathBuf,
    roots: Vec<PathBuf>,
    explicit_data: bool,
    recorder_settings: PathBuf,
    overrides: crate::shell::Overrides,
    work_root: PathBuf,
    guard: Vec<PathBuf>,
    size: [u32; 2],
    scale: f32,
    first_scheme: Scheme,
}

impl Seed {
    fn open(asked: &Asked, pictured: &Path, branch: u64, hour: i32, agent: &Path, work_root: PathBuf, guard: Vec<PathBuf>, cache_root: Option<&Path>) -> Result<Self, Failure> {
        let cache = sessions::shared_cache(agent);
        std::fs::create_dir_all(&cache).map_err(|error| Failure::failed("agent.folder", format!("{}: {error}", cache.display())))?;
        let data_root = work_root.join("data");
        std::fs::create_dir_all(&data_root).map_err(|error| Failure::failed("agent.folder", format!("{}: {error}", data_root.display())))?;
        let detected = if asked.game.is_none() || asked.user.is_none() { crate::detect::detect_folders(None) } else { crate::detect::Detected::default() };
        let game = asked.game.clone().or(detected.game);
        let user = asked.user.clone().or(detected.user);
        let chosen = platform::Folders::under(&data_root, &data_root).with_cache(&cache);
        let args = crate::args::Args { data: Some(data_root), headless: true, game: game.clone(), user: user.clone(), ..crate::args::Args::default() };
        let (folders, set_aside) = crate::entry::folders(&args, &chosen, crate::entry::NetworkFolders::CheckedNow).map_err(|why| Failure::failed("session.failedToStart", why))?;
        let overrides = crate::entry::overrides(&args, set_aside);
        let (recording, reader) = content_reader_layers::with_install_dirs(
            game.clone().unwrap_or_default(),
            user.clone().unwrap_or_default(),
            || crate::io::open_watched_immediate_in(pictured, &Default::default(), cache_root, || Ok(())),
        ).map_err(|why| data::open_failure(pictured, &why, data::Unopened::of_file(pictured)))?;
        let reader = Arc::new(reader);
        viewer_runtime::parallel::name_shared_pool();
        let instance = viewer::embed::instance();
        let (gpu, text, (countries, groups, presets), art) = std::thread::scope(|scope| {
            let t_gpu = scope.spawn(|| Gpu::new(&instance, None, None));
            let t_text = scope.spawn(Shell::shared_text);
            let t_reader = {
                let reader = Arc::clone(&reader);
                let game_dir = game.clone().unwrap_or_default();
                let user_dir = user.clone().unwrap_or_default();
                scope.spawn(move || {
                    content_reader_layers::with_install_dirs(game_dir, user_dir, || {
                        let countries = reader.countries(branch).ok().map(|c| (Arc::from(c.at(hour)), c.valid_range(hour)));
                        let groups = Some(reader.groups(branch));
                        let presets = reader.idea_presets(branch);
                        (countries, groups, presets)
                    })
                })
            };
            let t_art = match (&game, &user) {
                (Some(game), Some(user)) => {
                    let reader = Arc::clone(&reader);
                    let (game, user, cache) = (game.clone(), user.clone(), cache.clone());
                    Some(scope.spawn(move || {
                        let set = crate::art::Set { recording: Some(reader.path()), game: Some(game.clone()), user: Some(user.clone()) };
                        let started = platform::meter::thread_cpu_ns();
                        let loader = reader.native().scoped(|| crate::art::read_native(reader.native().recorded(), &game, &user, &cache));
                        (set, Ok(loader), platform::meter::thread_cpu_ns().saturating_sub(started))
                    }))
                }
                _ => None,
            };
            let gpu = t_gpu.join().map_err(|_| "GPU setup stopped unexpectedly".to_owned()).and_then(|res| res);
            let text = t_text.join().unwrap_or_else(|_| Shell::shared_text());
            let warmed = t_reader.join().unwrap_or((None, None, Vec::new()));
            let art = t_art.and_then(|t| t.join().ok());
            (gpu, text, warmed, art)
        });
        let gpu = gpu.map_err(|why| Failure::failed("session.failedToStart", why))?;
        Ok(Self {
            recording,
            reader,
            branch,
            hour,
            countries,
            groups,
            art,
            presets,
            gpu,
            instance,
            text,
            content_cache: folders.content_cache,
            roots: folders.roots,
            explicit_data: folders.explicit_data,
            recorder_settings: folders.recorder_settings,
            overrides,
            work_root,
            guard,
            size: asked.size,
            scale: asked.scale,
            first_scheme: asked.schemes[0],
        })
    }

    fn worker(&self, index: usize) -> Result<Headless, String> {
        let out = self.work_root.join(format!("w{index}"));
        let worker_data = out.join("data");
        std::fs::create_dir_all(&worker_data).map_err(|error| format!("{}: {error}", worker_data.display()))?;
        let chosen = platform::Folders::under(&worker_data, &worker_data).with_cache(&self.content_cache);
        let config = chosen.config().map_err(|error| error.to_string())?;
        let shared = replay_settings::shared_folders::Store::in_folders(&chosen).map_err(|error| error.to_string())?;
        let mut roots = self.roots.clone();
        roots.push(worker_data.clone());
        let folders = crate::shell::Folders {
            data: worker_data,
            content_cache: self.content_cache.clone(),
            documents: crate::io::Documents::under(&config),
            roots,
            explicit_data: self.explicit_data,
            recorder_settings: self.recorder_settings.clone(),
            shared,
        };
        let woken = Woken::default();
        let mut shell = Shell::new_shared(self.gpu.clone(), folders, &self.overrides, self.size, self.scale, woken.wake(), Arc::clone(&self.text))?;
        let mut driver = Driver::new(&shell, self.size, self.scale, woken, self.instance.clone());
        driver.drawing = false;
        let scheme = match self.first_scheme {
            Scheme::Light => app_state::settings::Scheme::Light,
            Scheme::Dark => app_state::settings::Scheme::Dark,
        };
        if shell.app.settings().value().appearance.scheme != scheme {
            let event = crate::script::scheme(&shell, scheme);
            let (mut app, mut events) = (vec![event], Vec::new());
            driver.turn(&mut shell, 0.0, &mut app, &mut events)?;
        }
        shell.seed_opened(self.recording.clone(), Arc::clone(&self.reader), self.branch, self.hour, self.countries.clone(), self.groups.clone(), self.art.clone(), self.presets.clone(), self.guard.clone());
        Ok(Headless { shell, driver, scale: self.scale, out, id: format!("widgets-{index}") })
    }
}

struct PageGroup {
    page: usize,
    view: usize,
    jobs: Vec<usize>,
}

fn group_by_page(jobs: &[Job], pages: &[PageInfo]) -> Vec<PageGroup> {
    let mut by_key: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (at, job) in jobs.iter().enumerate() {
        by_key.entry((job.page, job.view)).or_default().push(at);
    }
    let mut groups: Vec<PageGroup> = by_key.into_iter().map(|((page, view), jobs)| PageGroup { page, view, jobs }).collect();
    groups.sort_by_key(|group| {
        let info = &pages[group.page];
        let extra = group.view > 0;
        let heavy = match (info.id.as_str(), extra) {
            ("army", false) => 0_u8,
            ("economy", false) => 1,
            ("economy", true) => 2,
            ("politics", false) => 3,
            ("army", true) => 4,
            ("overview", false) => 5,
            ("diplomacy", false) => 6,
            ("politics", true) => 7,
            (_, false) => 8,
            (_, true) => 9,
        };
        (heavy, std::cmp::Reverse(info.widgets.len()), group.page, group.view)
    });
    groups
}

fn merge_reply(into: &mut Option<JobReply>, next: JobReply) {
    match into {
        Some(held) => {
            held.files.extend(next.files);
            if held.widgets.is_empty() {
                held.widgets = next.widgets;
            }
            if held.country.is_none() {
                held.country = next.country;
            }
        }
        None => *into = Some(next),
    }
}

fn run_page_group(
    frames: &mut Headless,
    group: &PageGroup,
    jobs: &[Job],
    pages: &[PageInfo],
    views: &[View],
    out: &Path,
    png: &app_capture::PngSender,
    first_scheme: Scheme,
    cancel: &Arc<AtomicBool>,
    mut on_done: impl FnMut(Done, &Job),
) {
    let page_info = &pages[group.page];
    let mut base_first = None;
    let mut base_others = Vec::new();
    let mut compacts = Vec::new();
    let mut extras = Vec::new();
    for &at in &group.jobs {
        let job = &jobs[at];
        if job.view > 0 {
            extras.push(at);
        } else if job.plan.least {
            compacts.push(at);
        } else if job.plan.scheme == first_scheme && base_first.is_none() {
            base_first = Some(at);
        } else {
            base_others.push(at);
        }
    }
    if let Some(&last_other) = base_others.last() {
        let active = jobs[last_other].plan.scheme;
        compacts.sort_by_key(|&at| usize::from(jobs[at].plan.scheme != active));
    }

    let run_one = |frames: &mut Headless, plan: &Plan, view: usize, skip_reseek: bool| -> job::PlanOutcome {
        let direct = job::DirectOut { root: out, page: page_info, label: views[view].label.as_deref(), scheme: plan.scheme };
        job::run_plan_partial(frames, cancel, plan, out, Some(png), Some(&direct), skip_reseek)
    };

    let split_base = base_first.filter(|&at| {
        let states = &jobs[at].plan.states;
        let has_others = !base_others.is_empty() || !compacts.is_empty() || !extras.is_empty();
        has_others && (states.contains(&State::Expanded) || states.contains(&State::Playing))
    });

    let mut base_acc: Option<JobReply> = None;
    let mut base_errors: Vec<String> = Vec::new();
    let mut state_errors: BTreeMap<State, String> = BTreeMap::new();
    let mut base_sec = 0.0_f64;

    let mut fold_phase = |states: &[State], outcome: job::PlanOutcome| {
        if let Some(reply) = outcome.reply {
            merge_reply(&mut base_acc, reply);
        }
        if let Some(why) = outcome.error {
            for &state in states {
                state_errors.entry(state).or_insert_with(|| why.clone());
            }
            if !base_errors.contains(&why) {
                base_errors.push(why);
            }
        }
    };

    if let Some(at) = split_base {
        let job = &jobs[at];
        let early: Vec<State> = job.plan.states.iter().copied().filter(|s| matches!(s, State::Default | State::Hover)).collect();
        if !early.is_empty() && !cancel.load(Ordering::Acquire) {
            let plan = Plan { states: early.clone(), ..job.plan.clone() };
            let t0 = Instant::now();
            fold_phase(&early, run_one(frames, &plan, job.view, true));
            base_sec += t0.elapsed().as_secs_f64();
        }
    } else if let Some(at) = base_first
        && !cancel.load(Ordering::Acquire)
    {
        let job = &jobs[at];
        let t0 = Instant::now();
        let outcome = run_one(frames, &job.plan, job.view, true);
        let mut finished = settle_outcome(job, pages, views, outcome.reply, outcome.error, &BTreeMap::new(), |_, _| Ok(()));
        finished.seconds = t0.elapsed().as_secs_f64();
        on_done(finished, job);
    }

    for at in base_others.into_iter().chain(compacts) {
        if cancel.load(Ordering::Acquire) {
            return;
        }
        let job = &jobs[at];
        let t0 = Instant::now();
        let outcome = run_one(frames, &job.plan, job.view, true);
        let mut finished = settle_outcome(job, pages, views, outcome.reply, outcome.error, &BTreeMap::new(), |_, _| Ok(()));
        finished.seconds = t0.elapsed().as_secs_f64();
        on_done(finished, job);
    }

    if let Some(at) = split_base
        && !cancel.load(Ordering::Acquire)
    {
        let job = &jobs[at];
        if job.plan.states.contains(&State::Expanded) {
            let plan = Plan { states: vec![State::Expanded], ..job.plan.clone() };
            let t0 = Instant::now();
            fold_phase(&[State::Expanded], run_one(frames, &plan, job.view, true));
            base_sec += t0.elapsed().as_secs_f64();
        }
    }

    for at in extras {
        if cancel.load(Ordering::Acquire) {
            return;
        }
        let job = &jobs[at];
        let t0 = Instant::now();
        let outcome = run_one(frames, &job.plan, job.view, true);
        let mut finished = settle_outcome(job, pages, views, outcome.reply, outcome.error, &BTreeMap::new(), |_, _| Ok(()));
        finished.seconds = t0.elapsed().as_secs_f64();
        on_done(finished, job);
    }

    if let Some(at) = split_base {
        let job = &jobs[at];
        if job.plan.states.contains(&State::Playing) && !cancel.load(Ordering::Acquire) {
            let plan = Plan { states: vec![State::Playing], ..job.plan.clone() };
            let t0 = Instant::now();
            fold_phase(&[State::Playing], run_one(frames, &plan, job.view, true));
            base_sec += t0.elapsed().as_secs_f64();
        }
        let summary = (!base_errors.is_empty()).then(|| base_errors.join("; "));
        let error = if base_acc.is_none() { Some(summary.unwrap_or_else(|| "no session ran it".to_owned())) } else { summary };
        let mut finished = settle_outcome(job, pages, views, base_acc, error, &state_errors, |_, _| Ok(()));
        finished.seconds = base_sec;
        on_done(finished, job);
    }
}

#[derive(Default)]
struct Shared {
    queue: VecDeque<PageGroup>,
    done: Vec<Done>,
    worker_error: Option<String>,
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "worker panicked".to_owned())
}

#[expect(clippy::too_many_arguments, reason = "worker pool takes jobs, metadata, worker count, lifecycle hooks, progress and cancel")]
fn work_with<W, Start, Run, Stop>(
    jobs: &[Job],
    pages: &[PageInfo],
    views: &[View],
    workers: usize,
    started: &AtomicUsize,
    progress: &(dyn Fn(Value) + Sync),
    cancel: &Arc<AtomicBool>,
    start: &Start,
    run_group: &Run,
    stop: &Stop,
) -> Vec<Done>
where
    Start: Fn(usize) -> Result<W, String> + Sync,
    Run: Fn(&mut W, &PageGroup, &mut dyn FnMut(Done, &Job)) + Sync,
    Stop: Fn(W) + Sync,
{
    let groups = group_by_page(jobs, pages);
    let workers = workers.min(groups.len()).max(1);
    let shared = Mutex::new(Shared { queue: groups.into(), ..Shared::default() });
    let total = jobs.len();
    let lock = || shared.lock().unwrap_or_else(PoisonError::into_inner);
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for index in 0..workers {
            match std::thread::Builder::new().name(format!("battleplan widgets {index}")).stack_size(crate::window::FRAME_STACK).spawn_scoped(scope, move || {
                let mut worker = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| start(index))) {
                    Ok(Ok(worker)) => {
                        started.fetch_add(1, Ordering::Relaxed);
                        worker
                    }
                    Ok(Err(why)) => {
                        lock().worker_error.get_or_insert_with(|| format!("no headless session could start: {why}"));
                        return;
                    }
                    Err(payload) => {
                        lock().worker_error.get_or_insert_with(|| format!("worker panicked while starting: {}", panic_message(payload.as_ref())));
                        return;
                    }
                };
                let mut seen_pages = Vec::new();
                loop {
                    if cancel.load(Ordering::Acquire) {
                        break;
                    }
                    let group = {
                        let mut held = lock();
                        let pick = held.queue.iter().position(|g| !seen_pages.contains(&g.page)).unwrap_or(0);
                        held.queue.remove(pick)
                    };
                    let Some(group) = group else { break };
                    seen_pages.push(group.page);
                    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let mut on_done = |finished: Done, job: &Job| {
                            let secs = finished.seconds;
                            let mut held = lock();
                            held.done.push(finished);
                            let done = held.done.len();
                            drop(held);
                            progress(json!({ "what": "pages", "done": done, "of": total, "page": job.plan.page, "scheme": job.plan.scheme.name(), "view": views[job.view].label, "seconds": secs }));
                        };
                        run_group(&mut worker, &group, &mut on_done);
                    }));
                    if let Err(payload) = ran {
                        let why = format!("worker panicked: {}", panic_message(payload.as_ref()));
                        let mut events = Vec::new();
                        {
                            let mut held = lock();
                            held.worker_error.get_or_insert_with(|| why.clone());
                            for &at in &group.jobs {
                                if !held.done.iter().any(|done| done.job == at) {
                                    let job = &jobs[at];
                                    held.done.push(settle(job, pages, views, Err(why.clone()), |_, _| Err("not pictured".to_owned())));
                                    let done = held.done.len();
                                    events.push(json!({ "what": "pages", "done": done, "of": total, "page": job.plan.page, "scheme": job.plan.scheme.name(), "view": views[job.view].label, "seconds": 0.0 }));
                                }
                            }
                        }
                        for event in events {
                            progress(event);
                        }
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| stop(worker)));
                        return;
                    }
                }
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| stop(worker)));
            }) {
                Ok(handle) => handles.push(handle),
                Err(error) => {
                    lock().worker_error.get_or_insert_with(|| format!("failed to spawn widget worker: {error}"));
                }
            }
        }
        for handle in handles {
            if let Err(payload) = handle.join() {
                lock().worker_error.get_or_insert_with(|| format!("worker panicked: {}", panic_message(payload.as_ref())));
            }
        }
    });
    let mut held = shared.into_inner().unwrap_or_else(PoisonError::into_inner);
    for group in std::mem::take(&mut held.queue) {
        let why = if cancel.load(Ordering::Acquire) {
            "the run was cancelled before it".to_owned()
        } else {
            held.worker_error.clone().unwrap_or_else(|| "no session ran it".to_owned())
        };
        for at in group.jobs {
            held.done.push(settle(&jobs[at], pages, views, Err(why.clone()), |_, _| Err("not pictured".to_owned())));
        }
    }
    held.done.sort_by_key(|done| done.job);
    held.done
}

#[expect(clippy::too_many_arguments, reason = "top-level worker runner takes jobs, metadata, output folder, worker count, seed, progress and cancel")]
fn work(
    jobs: &[Job],
    pages: &[PageInfo],
    views: &[View],
    out: &Path,
    workers: usize,
    seed: &Seed,
    started: &AtomicUsize,
    progress: &(dyn Fn(Value) + Sync),
    cancel: &Arc<AtomicBool>,
) -> Vec<Done> {
    let writer = app_capture::PngWriter::new(PNG_WORKERS);
    let Some(png) = writer.sender() else {
        let why = "PNG writer failed to start".to_owned();
        let mut done: Vec<Done> = jobs.iter().map(|job| settle(job, pages, views, Err(why.clone()), |_, _| Err("not pictured".to_owned()))).collect();
        done.sort_by_key(|done| done.job);
        return done;
    };
    let mut done = work_with(
        jobs,
        pages,
        views,
        workers,
        started,
        progress,
        cancel,
        &|index| seed.worker(index),
        &|frames, group, on_done| {
            run_page_group(frames, group, jobs, pages, views, out, &png, seed.first_scheme, cancel, |finished, job| on_done(finished, job));
        },
        &|mut frames| frames.shell.shutdown(),
    );
    drop(png);
    let errors = writer.finish();
    if !errors.is_empty() {
        for finished in &mut done {
            for placed in &mut finished.files {
                if let Some(rel) = placed.file.as_ref()
                    && let Some(why) = errors.get(&out.join(rel))
                {
                    placed.file = None;
                    placed.size = None;
                    placed.reason = Some(format!("its picture couldn't be written: {why}"));
                }
            }
        }
    }
    done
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

fn views_of(hour: i32, countries: &[String], also: &[i32]) -> Vec<View> {
    let mut views = vec![View { country: None, hour, label: None }];
    let mut labels = std::collections::BTreeSet::new();
    for tag in countries {
        let normalised = tag.trim().to_uppercase();
        let label = normalised.to_lowercase();
        if !normalised.is_empty() && labels.insert(label.clone()) {
            views.push(View { country: Some(normalised), hour, label: Some(label) });
        }
    }
    for &extra in also {
        let label = hour_label(extra);
        if labels.insert(label.clone()) {
            views.push(View { country: None, hour: extra, label: Some(label) });
        }
    }
    views
}

fn run_inner(request: &Request, ctx: &Ctx<'_>) -> Result<Reply, Failure> {
    let began = Instant::now();
    let asked = asked(request)?;
    let cache_root = super::cache_root_for(request);
    let history = history(&asked.recording, asked.branch, cache_root.as_deref())?;
    let span = timeline::Span::new(history.first, history.last).ok_or_else(|| data::open_failure(&asked.recording, "its history holds no hours", data::Unopened::Unreadable))?;
    let hour = asked.hour.unwrap_or((history.last - PLAYBACK_ROOM).max(history.first));
    for hour in std::iter::once(hour).chain(asked.also.iter().copied()) {
        if !(history.first..=history.last).contains(&hour) {
            return Err(data::outside(hour, history.branch, span));
        }
    }
    let pages = pages_of(&request.list("page"), &request.list("widget"))?;
    let views = views_of(hour, &asked.countries, &asked.also);
    let agent = sessions::agent_dir()?;
    let folder = agent.join("widgets").join(format!("{}-{}", std::process::id(), sessions::now().replace([':', '-'], "")));
    std::fs::create_dir_all(&folder).map_err(|error| Failure::failed("agent.folder", format!("{}: {error}", folder.display())))?;
    let work_folder = WorkFolder(Some(folder.clone()));
    let mut warnings = Vec::new();
    let original = asked.recording.parent().map(Path::to_owned).unwrap_or_default();
    let mut guard = vec![original];
    let pictured = if history.stale {
        let copy = folder.join(asked.recording.file_name().unwrap_or_else(|| "recording.battleplan".as_ref()));
        (ctx.progress)(json!({ "what": "rebuilding", "reason": "the recording's analytics are stale for this build" }));
        let options = recorder_forms::rebuild::RebuildOptions { cancel: Some(Arc::clone(ctx.cancel)), ..Default::default() };
        recorder_forms::recorded::rebuild_forms_file(&asked.recording, &copy, &options).map_err(|error| if ctx.cancel.load(Ordering::Acquire) { super::cancelled() } else { data::open_failure(&asked.recording, &error.to_string(), data::Unopened::of(&error)) })?;
        warnings.push(Warning::new("widgets.rebuiltCopy", "The recording's analytics were stale for this build, so a rebuilt copy in the agent folder was pictured; the recording itself is untouched."));
        guard.push(folder.clone());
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
    let seed = Seed::open(&asked, &pictured, history.branch, hour, &agent, folder, guard, cache_root.as_deref())?;
    let started = AtomicUsize::new(0);
    let done = work(&jobs, &page_infos, &views, &asked.out, asked.parallel, &seed, &started, ctx.progress, ctx.cancel);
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
        "sessions": started.load(Ordering::Relaxed),
        "hour": data::time(hour),
        "recording": { "path": asked.recording, "rebuiltCopy": history.stale },
        "unpictured": unpictured.into_iter().take(SHOWN_UNPICTURED).collect::<Vec<_>>(),
        "unpicturedTotal": total,
    }));
    reply.warnings.extend(warnings);
    if files == 0 && let Some(failure) = sessions_failure(&done, started.load(Ordering::Relaxed) == 0) {
        return Err(failure);
    }
    drop(seed);
    drop(work_folder);
    Ok(reply)
}

fn sessions_failure(done: &[Done], none_started: bool) -> Option<Failure> {
    let why = done.iter().find_map(|done| done.error.clone())?;
    Some(Failure::failed(if none_started { "session.failedToStart" } else { "widgets.failed" }, format!("Nothing was pictured: {why}")))
}
