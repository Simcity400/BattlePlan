use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use app_state::app::AppEvent;
use app_state::playback::{PlaybackEvent, Speed};
use app_state::session::Campaign;
use dashboard_engine::Shown;
use serde_json::{Map, Value, json};
use widget_core::Body;

use crate::headless::Woken;
use crate::passes::Pass;
use crate::shell::Shell;

pub const FRAME: Duration = Duration::from_nanos(16_666_667);
pub const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Current,
    Named(&'static str),
    Pending(&'static str),
}

pub fn standing(body: Option<&Body>, shown: Option<Shown>, wanted: impl Fn(i32) -> bool) -> Standing {
    match body {
        None => Standing::Pending("absent"),
        Some(Body::Picture) => match shown {
            Some(Shown::Fixed) => Standing::Current,
            Some(Shown::Hour(hour)) if wanted(hour) => Standing::Current,
            Some(Shown::Hour(_)) => Standing::Pending("other-hour"),
            None => Standing::Pending("unverified"),
        },
        Some(body @ (Body::Loading { .. } | Body::Waiting | Body::Held { .. })) => Standing::Pending(body.kind().name()),
        Some(body) => Standing::Named(body.kind().name()),
    }
}

impl Standing {
    pub fn name(self) -> &'static str {
        match self {
            Standing::Current => "picture",
            Standing::Named(name) | Standing::Pending(name) => name,
        }
    }

    pub fn settled(self) -> bool {
        !matches!(self, Standing::Pending(_))
    }
}

pub struct Census {
    pub widgets: Vec<(usize, Standing)>,
}

impl Census {
    pub fn visible(&self) -> usize {
        self.widgets.len()
    }

    pub fn pending(&self) -> usize {
        self.widgets.iter().filter(|(_, standing)| !standing.settled()).count()
    }

    pub fn states(&self) -> BTreeMap<&'static str, usize> {
        let mut states = BTreeMap::new();
        for (_, standing) in &self.widgets {
            *states.entry(standing.name()).or_default() += 1;
        }
        states
    }
}

pub const MAP: usize = usize::MAX;

fn on_map(shell: &Shell) -> bool {
    shell.app.page() == app_state::app::Location::Map
}

pub fn playhead(shell: &Shell) -> Option<playback_clock::Sample> {
    let shown = shell.app.campaigns().shown()?.0;
    let showing = if on_map(shell) {
        shell.map.showing().is_some_and(|showing| showing.recording == shown.id)
    } else {
        shell.app.page() == app_state::app::Location::Analytics && shell.dashboard.shown().is_some_and(|content| content.recording == shown.id)
    };
    showing.then(|| shell.app.sample()).flatten()
}

pub(crate) fn map_standing(shell: &Shell, wanted: impl Fn(i32) -> bool) -> Standing {
    if shell.map.refused.is_some() {
        return Standing::Named("map-refused");
    }
    if shell.map.loading() {
        return Standing::Pending("map-loading");
    }
    match shell.map.showing().and_then(|showing| showing.shown) {
        None => Standing::Pending("map-loading"),
        Some((_, _, true)) => Standing::Pending("map-stale"),
        Some((_, hour, false)) if wanted(hour) => Standing::Current,
        Some(_) => Standing::Pending("map-other-hour"),
    }
}

pub(crate) fn map_hour(shell: &Shell) -> Option<i32> {
    shell.map.showing().and_then(|showing| showing.shown).map(|(_, hour, _)| hour)
}

pub(crate) fn widget_standing(
    is_map: bool,
    map_live: bool,
    body: Option<&Body>,
    shown: Option<Shown>,
    map: impl FnOnce() -> Standing,
    wanted: impl Fn(i32) -> bool,
) -> Standing {
    if is_map && map_live && matches!(body, Some(Body::Picture)) {
        return map();
    }
    standing(body, shown, wanted)
}

pub fn census(shell: &Shell, wanted: impl Fn(i32) -> bool) -> Census {
    if on_map(shell) {
        let standing = match shell.lent_hour() {
            Some(lent) => map_standing(shell, |shown| shown == lent),
            None => map_standing(shell, wanted),
        };
        return Census { widgets: vec![(MAP, standing)] };
    }
    let dashboard = &shell.dashboard;
    let sample = shell.app.sample();
    let widgets = dashboard
        .widgets()
        .iter()
        .enumerate()
        .filter(|(_, widget)| !widget.hidden)
        .map(|(at, widget)| {
            let live = widget.map && shell.app.map_shows(app_state::map::MapSurface::Widget(widget.placement)) == app_state::map::Shows::Live;
            let offset = dashboard.hour_offset(at);
            let pinned_map = live
                && shell.app.pages().placement(widget.placement).is_some_and(|placement| placement.time != app_state::layout::TimeMode::Follow);
            let map_check = || {
                if pinned_map {
                    let expected = sample.map(|sample| shell.tile_sample(widget.placement, sample).hour());
                    map_standing(shell, |shown| expected.is_some_and(|hour| shown == hour))
                } else {
                    map_standing(shell, &wanted)
                }
            };
            (
                at,
                widget_standing(
                    widget.map,
                    live,
                    dashboard.body(at),
                    dashboard.shown_hour(at),
                    map_check,
                    |shown| wanted(shown.saturating_sub(offset)),
                ),
            )
        })
        .collect();
    Census { widgets }
}

pub fn widget(shell: &Shell, at: usize) -> Value {
    match shell.dashboard.widgets().get(at) {
        Some(widget) if at != MAP => json!({ "title": widget.title, "view": widget.name }),
        _ => json!({ "title": "Map", "view": "map" }),
    }
}

fn page(shell: &Shell) -> Option<String> {
    if on_map(shell) { Some("map".into()) } else { shell.dashboard.shown().map(|content| content.page.0.clone()) }
}

fn shows(shell: &Shell, at: usize) -> Option<i32> {
    if at == MAP {
        return map_hour(shell);
    }
    if let Some(widget) = shell.dashboard.widgets().get(at)
        && widget.map
        && shell.app.map_shows(app_state::map::MapSurface::Widget(widget.placement)) == app_state::map::Shows::Live
    {
        return map_hour(shell);
    }
    match (shell.dashboard.body(at), shell.dashboard.shown_hour(at)) {
        (Some(Body::Held { since }), _) => Some(*since),
        (_, Some(Shown::Hour(shown))) => Some(shown),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Reading {
    pub at: Instant,
    pub app_ns: u64,
    pub frame_ns: u64,
    pub pool_ns: u64,
    pub machine: Option<(u64, u64)>,
}

fn ms(ns: u64) -> f64 {
    (ns as f64 / 1e4).round() / 100.0
}

fn round(ms: f64) -> f64 {
    (ms * 100.0).round() / 100.0
}

impl Reading {
    pub fn now(shell: &Shell) -> Self {
        Reading {
            at: Instant::now(),
            app_ns: platform::meter::process_cpu_ns(),
            frame_ns: platform::meter::thread_cpu_ns(),
            pool_ns: shell.pool_cpu_ns(),
            machine: imp::machine(),
        }
    }

    pub fn wall_ms(&self, start: &Reading) -> f64 {
        round(self.at.duration_since(start.at).as_secs_f64() * 1000.0)
    }

    pub fn since(&self, start: &Reading) -> Value {
        let app = self.app_ns.saturating_sub(start.app_ns);
        let frame = self.frame_ns.saturating_sub(start.frame_ns);
        let pool = self.pool_ns.saturating_sub(start.pool_ns);
        let others = self.machine.zip(start.machine).and_then(|((busy, total), (busy0, total0))| {
            let total = total.saturating_sub(total0);
            (total > 0).then(|| busy.saturating_sub(busy0).saturating_sub(app) as f64 / total as f64)
        });
        json!({
            "wallMs": self.wall_ms(start),
            "appCpuMs": ms(app),
            "frameThreadCpuMs": ms(frame),
            "poolCpuMs": ms(pool),
            "otherThreadsCpuMs": ms(app.saturating_sub(frame).saturating_sub(pool)),
            "machineBusyOthers": others.map(|share| (share.clamp(0.0, 1.0) * 1000.0).round() / 1000.0),
        })
    }
}

pub fn percentile(sorted: &[f64], share: f64) -> Option<f64> {
    let rank = ((share * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len().max(1));
    sorted.get(rank - 1).copied().filter(|value| value.is_finite())
}

pub fn summary(samples: &[Option<f64>]) -> Value {
    let mut sorted: Vec<f64> = samples.iter().map(|sample| sample.unwrap_or(f64::INFINITY)).collect();
    sorted.sort_by(f64::total_cmp);
    json!({
        "ms": samples,
        "p50": percentile(&sorted, 0.5),
        "p95": percentile(&sorted, 0.95),
        "max": sorted.last().copied().filter(|value| value.is_finite()),
        "timedOut": samples.iter().filter(|sample| sample.is_none()).count(),
    })
}

pub struct Pace {
    next: Instant,
    last: Instant,
}

impl Pace {
    pub fn new() -> Self {
        let now = Instant::now();
        Pace { next: now, last: now }
    }

    pub fn wait(&mut self) -> f64 {
        let now = Instant::now();
        if self.next > now {
            std::thread::sleep(self.next - now);
        }
        let now = Instant::now();
        self.next = (self.next + FRAME).max(now);
        let dt = now.duration_since(self.last).as_secs_f64();
        self.last = now;
        dt
    }

    pub(crate) fn wait_woken(&mut self, woken: Option<&Woken>) -> f64 {
        let now = Instant::now();
        if self.next > now {
            match woken {
                Some(woken) => drop(woken.wait(self.next - now)),
                None => std::thread::sleep(self.next - now),
            }
        }
        let now = Instant::now();
        self.next = now + FRAME;
        let dt = now.duration_since(self.last).as_secs_f64();
        self.last = now;
        dt
    }
}

impl Default for Pace {
    fn default() -> Self {
        Self::new()
    }
}

pub type Turn<'a> = dyn FnMut(&mut Shell, f64, Vec<AppEvent>, Vec<egui::Event>) -> Result<(), String> + 'a;

fn presented(shell: &Shell) -> Result<(), String> {
    shell.gpu().device().poll(wgpu::PollType::wait_indefinitely()).map(drop).map_err(|error| error.to_string())
}

fn playback(event: PlaybackEvent) -> AppEvent {
    AppEvent::Playback(event)
}

fn failed_open(shell: &Shell) -> Option<String> {
    if on_map(shell)
        && let app_state::map::MapView::Failed { why, .. } = shell.app.map().state()
    {
        return Some(why.clone());
    }
    shell.app.campaigns().roles().find_map(|(_, slot)| match slot.state() {
        Campaign::Failed { why, .. } => Some(why.clone()),
        _ => None,
    })
}

fn extent(shell: &Shell) -> Result<(i32, i32), String> {
    let (_, branch) = shell.app.campaigns().shown().ok_or("A measurement step needs an open recording; load one first.")?;
    Ok((branch.extent.first, branch.extent.last))
}

fn hour_at(extent: (i32, i32), share: f64) -> i32 {
    let (first, last) = extent;
    first + (f64::from(last - first) * share.clamp(0.0, 1.0)).round() as i32
}

fn spread(values: &mut [f64]) -> Value {
    values.sort_by(f64::total_cmp);
    let at = |share| percentile(values, share).map(round);
    json!({ "p50": at(0.5), "p95": at(0.95), "p99": at(0.99), "max": values.last().copied().map(round) })
}

#[derive(Default)]
struct Work {
    requests: Vec<f64>,
    rebuilt: Vec<f64>,
    patch_bytes: Vec<f64>,
    rows_projected: Vec<f64>,
    model_ms: Vec<f64>,
    build_ms: Vec<f64>,
    chart_lines: Vec<f64>,
    chart_points: Vec<f64>,
}

impl Work {
    fn add(&mut self, shell: &Shell) {
        if on_map(shell) {
            return;
        }
        let stats = &shell.dashboard.stats;
        self.requests.push(stats.requests as f64);
        self.rebuilt.push(stats.rebuilt as f64);
        self.patch_bytes.push(stats.patch_bytes as f64);
        self.rows_projected.push(stats.rows_projected as f64);
        self.model_ms.push(stats.model_ns as f64 / 1e6);
        self.build_ms.push(stats.build_ns as f64 / 1e6);
        let charts: Vec<(usize, u64)> = (0..shell.dashboard.widgets().len()).filter_map(|at| shell.dashboard.chart(at)).collect();
        if !charts.is_empty() {
            self.chart_lines.push(charts.iter().map(|(lines, _)| *lines as f64).sum());
            self.chart_points.push(charts.iter().map(|(_, points)| *points as f64).sum());
        }
    }

    fn report(mut self) -> Value {
        json!({
            "requestsPerFrame": spread(&mut self.requests),
            "modelsRebuiltPerFrame": spread(&mut self.rebuilt),
            "patchBytesPerFrame": spread(&mut self.patch_bytes),
            "rowsProjectedPerFrame": spread(&mut self.rows_projected),
            "modelMsPerFrame": spread(&mut self.model_ms),
            "buildMsPerFrame": spread(&mut self.build_ms),
            "chartLinesDrawn": (!self.chart_lines.is_empty()).then(|| spread(&mut self.chart_lines)),
            "chartPointsDrawn": (!self.chart_points.is_empty()).then(|| spread(&mut self.chart_points)),
        })
    }
}

#[derive(Default)]
struct Passes {
    rows: Vec<Value>,
    columns: Vec<Vec<f64>>,
    reads: u32,
}

impl Passes {
    fn columns() -> Vec<String> {
        let passes = Pass::ALL.iter().map(|pass| format!("{}CpuMs", pass.name()));
        std::iter::once("frameCpuMs".to_owned()).chain(passes).chain(std::iter::once("answerWaitWallMs".to_owned())).collect()
    }

    fn add(&mut self, shell: &Shell) {
        let passes = shell.passes();
        let fine = |ns: u64| (ns as f64 / 1e3).round() / 1e3;
        let cpu = std::iter::once(passes.frame_ns()).chain(Pass::ALL.iter().map(|pass| passes.cpu_ns(*pass))).map(fine);
        let mut row: Vec<Option<f64>> = cpu.map(Some).collect();
        row.push(passes.answer_wait().map(|wall| fine(u64::try_from(wall.as_nanos()).unwrap_or(u64::MAX))));
        self.columns.resize_with(row.len(), Vec::new);
        for (column, value) in self.columns.iter_mut().zip(&row) {
            column.extend(*value);
        }
        self.reads = self.reads.max(passes.reads());
        self.rows.push(json!(row));
    }

    fn report(mut self) -> Value {
        let spreads: Map<String, Value> = Self::columns().into_iter().zip(self.columns.iter_mut()).map(|(name, column)| (name, spread(column))).collect();
        json!({ "rowColumns": Self::columns(), "rows": self.rows, "spread": spreads, "clockReadsPerFrame": self.reads })
    }
}

pub(crate) fn clock_read_ns() -> f64 {
    const READS: u32 = 10_000;
    let began = Instant::now();
    let mut last = 0;
    for _ in 0..READS {
        last = std::hint::black_box(platform::meter::precise_thread_ns()).max(last);
    }
    std::hint::black_box(last);
    began.elapsed().as_nanos() as f64 / f64::from(READS)
}

fn pending(shell: &Shell, census: Option<&Census>) -> Vec<Value> {
    let Some(census) = census else { return Vec::new() };
    let content = shell.dashboard.shown();
    census
        .widgets
        .iter()
        .filter(|(_, standing)| !standing.settled())
        .map(|(at, standing)| {
            let instances = content.zip(shell.dashboard.widgets().get(*at)).and_then(|(content, widget)| widget_columns(content, widget.placement)).map(|(instances, _)| instances);
            json!({ "widget": widget(shell, *at), "state": standing.name(), "instances": instances })
        })
        .collect()
}

fn within(lags: &[Option<usize>]) -> Value {
    let reach = |frames: usize| share(lags.iter().filter(|lag| lag.is_some_and(|lag| lag <= frames)).count(), lags.len());
    json!({ "0": reach(0), "1": reach(1), "2": reach(2), "3": reach(3), "5": reach(5) })
}

fn share(part: usize, whole: usize) -> Option<f64> {
    (whole > 0).then(|| (part as f64 / whole as f64 * 10_000.0).round() / 10_000.0)
}

struct Settled {
    frames: u32,
    passes: Passes,
    first_frame_ms: Option<f64>,
    same_frame: Option<(usize, usize)>,
    done_ms: Option<f64>,
    failed: Option<String>,
    since: BTreeMap<usize, f64>,
    last: Option<(i32, Census)>,
}

fn settle(shell: &mut Shell, turn: &mut Turn<'_>, woken: Option<&Woken>, start: &Reading, seconds: f64, target: Option<i32>, first: Vec<AppEvent>) -> Result<Settled, String> {
    let mut pace = Pace::new();
    let mut first = Some(first);
    let mut out = Settled { frames: 0, passes: Passes::default(), first_frame_ms: None, same_frame: None, done_ms: None, failed: None, since: BTreeMap::new(), last: None };
    loop {
        let dt = pace.wait_woken(woken);
        turn(shell, dt, first.take().unwrap_or_default(), Vec::new())?;
        let _ = shell.take_gpu_frame_ms();
        out.frames += 1;
        out.passes.add(shell);
        let elapsed = round(start.at.elapsed().as_secs_f64() * 1000.0);
        if let Some(why) = failed_open(shell) {
            out.failed = Some(why);
            return Ok(out);
        }
        if let Some(sample) = playhead(shell)
            && target.is_none_or(|hour| sample.hour() == hour)
        {
            let hour = sample.hour();
            let census = census(shell, |shown| shown == hour);
            if census.visible() > 0 {
                out.first_frame_ms.get_or_insert(elapsed);
                out.same_frame.get_or_insert((census.visible() - census.pending(), census.visible()));
            }
            for (at, standing) in &census.widgets {
                if standing.settled() {
                    out.since.entry(*at).or_insert(elapsed);
                } else {
                    out.since.remove(at);
                }
            }
            let done = census.visible() > 0 && census.pending() == 0;
            if census.widgets.iter().any(|(_, standing)| *standing == Standing::Current) {
                dashboard_base::stamps::first("first widget at the hour");
            }
            if done {
                dashboard_base::stamps::first("every visible widget at the hour");
            }
            out.last = Some((hour, census));
            if done {
                presented(shell)?;
                out.done_ms = Some(round(start.at.elapsed().as_secs_f64() * 1000.0));
                return Ok(out);
            }
        }
        if elapsed > seconds * 1000.0 {
            return Ok(out);
        }
    }
}

#[derive(Default)]
struct Lag {
    frames: usize,
    exact: usize,
    lag_frames: usize,
    lag_hours: i32,
}

pub(crate) fn tree_bytes(path: &Path, skip: Option<&Path>) -> (u64, u64) {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return (0, 0) };
    if skip.is_some_and(|skip| skip == path) || meta.file_type().is_symlink() {
        return (0, 0);
    }
    if !meta.is_dir() {
        return (meta.len(), 1);
    }
    let Ok(entries) = std::fs::read_dir(path) else { return (0, 0) };
    entries.flatten().map(|entry| tree_bytes(&entry.path(), skip)).fold((0, 0), |(bytes, files), (more, count)| (bytes + more, files + count))
}

fn outermost(roots: &[PathBuf]) -> Vec<&Path> {
    roots.iter().filter(|root| !roots.iter().any(|other| other != *root && root.starts_with(other))).map(PathBuf::as_path).collect()
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Bytes {
    pub data: (u64, u64),
    pub beside: Option<(u64, u64)>,
}

impl Bytes {
    pub fn now(shell: &Shell, recording: Option<&Path>) -> Self {
        let data = outermost(shell.data_roots()).into_iter().map(|root| tree_bytes(root, None)).fold((0, 0), |(bytes, files), (more, count)| (bytes + more, files + count));
        let beside = recording.and_then(|recording| Some(tree_bytes(recording.parent()?, Some(recording))));
        Bytes { data, beside }
    }

    pub fn since(&self, start: &Bytes) -> Value {
        let delta = |now: (u64, u64), then: (u64, u64)| json!({ "bytes": now.0, "files": now.1, "addedBytes": now.0 as i64 - then.0 as i64, "addedFiles": now.1 as i64 - then.1 as i64 });
        json!({
            "dataFolder": delta(self.data, start.data),
            "besideRecording": self.beside.zip(start.beside).map(|(now, then)| delta(now, then)),
        })
    }
}

fn recording(shell: &Shell) -> Option<PathBuf> {
    shell.app.campaigns().shown().map(|(recording, _)| recording.path.clone())
}

struct Start {
    reading: Reading,
    bytes: Bytes,
    beside: Option<PathBuf>,
}

type Column = (String, &'static str);

fn widget_columns(content: &crate::dashboard::Content, placement: app_state::layout::PlacementId) -> Option<(Vec<String>, std::collections::BTreeSet<Column>)> {
    let placed = content.placements.iter().find(|placed| placed.id == placement)?;
    let view = crate::catalogue::find(&placed.view)?;
    let given = content.effective_options.get(&placement).unwrap_or(&placed.options);
    let instances = crate::catalogue::options(view, given).ok().and_then(|options| view.sources(&options).ok())?;
    let mut columns = std::collections::BTreeSet::new();
    for instance in &instances {
        if let Some(registration) = ::catalogue::dataset(instance.name()) {
            for input in registration.inputs() {
                columns.extend(input.columns.iter().map(|column| (format!("{:?}", input.table), *column)));
            }
        }
    }
    Some((instances.iter().map(ToString::to_string).collect(), columns))
}

pub fn reads(shell: &Shell) -> Value {
    if on_map(shell) {
        let decoded = dashboard_base::map_tables::selected_tables();
        return json!({
            "decodedTables": decoded.len(),
            "decodedColumns": decoded.iter().map(|table| table.field_count()).sum::<usize>(),
            "perLayer": "not counted: which of the decoded tables and columns each layer uses needs a per-layer log in the viewer crates",
        });
    }
    let Some(content) = shell.dashboard.shown() else { return Value::Null };
    let holders: std::collections::BTreeSet<Column> = dataset::fold::HOLDER_TABLES.iter().flat_map(|input| input.columns.iter().map(|column| (format!("{:?}", input.table), *column))).collect();
    let mut distinct: std::collections::BTreeSet<Column> = std::collections::BTreeSet::new();
    let (mut per, mut widgets) = (Vec::new(), Vec::new());
    for (at, widget) in shell.dashboard.widgets().iter().enumerate().filter(|(_, widget)| !widget.hidden) {
        let Some((instances, columns)) = widget_columns(content, widget.placement) else {
            widgets.push(json!({ "widget": self::widget(shell, at), "columns": Value::Null }));
            continue;
        };
        let own: std::collections::BTreeSet<Column> = columns.difference(&holders).cloned().collect();
        let tables: std::collections::BTreeSet<_> = own.iter().map(|(table, _)| table).collect();
        per.push(own.len() as f64);
        distinct.extend(own.iter().cloned());
        widgets.push(json!({ "widget": self::widget(shell, at), "instances": instances, "columns": own.len(), "tables": tables.len() }));
    }
    let sum: f64 = per.iter().sum();
    let tables: std::collections::BTreeSet<_> = distinct.iter().map(|(table, _)| table).collect();
    let mut sorted = per.clone();
    json!({
        "distinctColumns": distinct.len(),
        "distinctTables": tables.len(),
        "sumOfWidgetColumns": sum,
        "sharing": (sum > 0.0).then(|| (distinct.len() as f64 / sum * 1000.0).round() / 1000.0),
        "holderColumnsBesides": holders.len(),
        "columnsPerWidget": { "each": per, "spread": spread(&mut sorted), "min": sorted.first() },
        "widgets": widgets,
        "cacheHitRate": "no cache",
    })
}

#[derive(Default)]
pub struct PeakState {
    since: Option<Instant>,
    private: u64,
    working: u64,
    private_working: u64,
    at_peak: Value,
}

pub type Peak = std::rc::Rc<std::cell::RefCell<PeakState>>;

pub fn sample_memory(peak: &Peak, shell: &Shell) {
    let now = platform::meter::memory();
    let mut state = peak.borrow_mut();
    let since = *state.since.get_or_insert_with(Instant::now);
    state.working = state.working.max(now.working_set);
    state.private_working = state.private_working.max(now.private_working_set);
    if now.private > state.private {
        state.private = now.private;
        state.at_peak = json!({
            "ms": round(since.elapsed().as_secs_f64() * 1000.0),
            "appPrivateBytes": now.private,
            "workingSetBytes": now.working_set,
            "privateWorkingSetBytes": now.private_working_set,
            "allocatorCommittedBytes": engine_heap::committed_fast(),
            "rendererGpuBytes": shell.renderer_memory().gpu.tracked_total(),
            "rendererCpuBytes": shell.renderer_memory().cpu.tracked_total(),
            "openReaders": shell.readers.len(),
        });
    }
}

fn reader_owners(shell: &Shell) -> Vec<Value> {
    shell
        .readers
        .iter()
        .map(|(role, reader)| {
            let native = reader.native();
            let (memory, followers_kept) = native.memory();
            let live = native.live_memory();
            json!({
                "role": role.0,
                "directory": memory.directory,
                "cache": memory.cache,
                "cacheCap": memory.cache_cap,
                "blockCache": memory.block_cache,
                "blockCacheCap": memory.block_cache_cap,
                "materialised": memory.materialised,
                "materialisedCap": memory.materialised_cap,
                "kept": memory.kept,
                "keptEpochs": memory.kept_epochs,
                "followedOwn": memory.followed_own,
                "followersKept": followers_kept,
                "lexicons": memory.lexicons,
                "facts": memory.facts,
                "marks": memory.marks,
                "hasMapReader": native.has_map_reader(),
                "live": {
                    "followedBytes": live.followed_bytes,
                    "formedCount": live.formed_count,
                    "formedBytes": live.formed_bytes,
                    "scriptedBytes": live.scripted_bytes,
                    "standingsBytes": live.standings_bytes,
                    "walksKept": live.walks_kept,
                    "windowsStocks": live.windows_stocks,
                    "windowsShutBuckets": live.windows_shut_buckets,
                    "windowsShutEntries": live.windows_shut_entries,
                    "windowsShutBytes": live.windows_shut_bytes,
                    "windowsOpenEntries": live.windows_open_entries,
                    "windowsOpenBytes": live.windows_open_bytes,
                    "windowsKeptHeld": live.windows_kept_held,
                    "windowsKeptBytes": live.windows_kept_bytes,
                    "windowsCursorBytes": live.windows_cursor_bytes,
                    "spansCount": live.spans_count,
                    "logsCount": live.logs_count,
                    "rawLogsCount": live.raw_logs_count,
                },
            })
        })
        .collect()
}

fn memory(shell: &Shell, state: &PeakState) -> Value {
    let peak = (state.private, state.working, state.private_working);
    let now = platform::meter::memory();
    let renderer = shell.renderer_memory();
    let heap_stats = engine_heap::stats();
    let heap_committed = heap_stats.map(engine_heap::HeapStats::total_committed);
    let heap = heap_stats.map(|s| {
        json!({
            "mimallocCommittedBytes": s.mimalloc_committed,
            "pagesCommittedBytes": s.pages_committed,
            "pagesKeptBytes": s.pages_kept,
            "windowsHeapCommittedBytes": s.windows_heap_committed,
            "totalCommittedBytes": s.total_committed(),
        })
    });
    json!({
        "privateBytes": now.private,
        "workingSetBytes": now.working_set,
        "privateWorkingSetBytes": now.private_working_set,
        "peakPrivateBytes": peak.0.max(now.private),
        "peakWorkingSetBytes": peak.1.max(now.working_set),
        "peakPrivateWorkingSetBytes": peak.2.max(now.private_working_set),
        "processPeakPrivateBytes": now.peak_private,
        "atPeak": state.at_peak,
        "owners": {
            "gpu": gpu_by_label(shell),
            "rendererGpuBytes": renderer.gpu.tracked_total(),
            "rendererCpuBytes": renderer.cpu.tracked_total(),
            "openReaders": shell.readers.len(),
            "allocatorCommittedBytes": heap_committed,
            "heap": heap,
            "readers": reader_owners(shell),
            "notNamed": NOT_NAMED,
        },
    })
}

pub const NOT_NAMED: &[&str] = &[
    "the floor's split (device and driver, egui and fonts, pool stacks, swapchain): no counters",
    "the map's CPU owners: no typed census, only per-subsystem counters in viewer crates",
    "copies of the recording's facts and the art catalogue: not counted",
    "widget models: not sized",
];

fn gpu_by_label(shell: &Shell) -> Value {
    let Some(report) = shell.gpu().device().generate_allocator_report() else { return Value::Null };
    let mut groups: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    for allocation in &report.allocations {
        let label = allocation.name.split([':', '#', '[']).next().unwrap_or("").trim();
        let group = groups.entry(if label.is_empty() { "unlabelled" } else { label }).or_default();
        *group = (group.0 + allocation.size, group.1 + 1);
    }
    let mut ranked: Vec<(&str, (u64, u64))> = groups.into_iter().collect();
    ranked.sort_by(|a, b| b.1.0.cmp(&a.1.0));
    json!({
        "allocatedBytes": report.total_allocated_bytes,
        "reservedBytes": report.total_reserved_bytes,
        "largest": ranked.iter().take(20).map(|(label, (bytes, count))| json!({ "label": label, "bytes": bytes, "allocations": count })).collect::<Vec<_>>(),
    })
}

#[derive(Default)]
pub struct Session {
    watches: BTreeMap<String, Start>,
    report: Map<String, Value>,
    peak: Peak,
    woken: Option<Woken>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    SeekNear,
    SeekFar,
    Page,
    Place,
}

impl Change {
    const ALL: [Change; 4] = [Change::SeekNear, Change::SeekFar, Change::Page, Change::Place];

    fn name(self) -> &'static str {
        match self {
            Change::SeekNear => "seek-near",
            Change::SeekFar => "seek-far",
            Change::Page => "page",
            Change::Place => "place",
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Mix {
    #[serde(default)]
    pub seek_near: u32,
    #[serde(default)]
    pub seek_far: u32,
    #[serde(default)]
    pub page: u32,
    #[serde(default)]
    pub place: u32,
}

impl Mix {
    fn weight(&self, change: Change) -> u32 {
        match change {
            Change::SeekNear => self.seek_near,
            Change::SeekFar => self.seek_far,
            Change::Page => self.page,
            Change::Place => self.place,
        }
    }
}

struct Wanted {
    hour: i32,
    page: Option<String>,
    map: bool,
}

impl Wanted {
    fn shown(&self, shell: &Shell) -> bool {
        if on_map(shell) != self.map || playhead(shell).is_none_or(|sample| sample.hour() != self.hour) {
            return false;
        }
        if !self.map && self.page.as_ref().is_some_and(|wanted| page(shell).as_ref() != Some(wanted)) {
            return false;
        }
        let census = census(shell, |shown| shown == self.hour);
        census.visible() > 0 && census.pending() == 0
    }
}

#[derive(Default)]
struct Tally {
    wall_ms: Vec<f64>,
    frame_cpu_ms: Vec<f64>,
    frames: Vec<f64>,
    timed_out: usize,
}

impl Tally {
    fn report(&mut self) -> Value {
        json!({
            "transitions": self.wall_ms.len() + self.timed_out,
            "timedOut": self.timed_out,
            "wallMs": fine_spread(&mut self.wall_ms),
            "frameThreadCpuMs": fine_spread(&mut self.frame_cpu_ms),
            "frames": spread(&mut self.frames),
        })
    }
}

fn fine_spread(values: &mut [f64]) -> Value {
    values.sort_by(f64::total_cmp);
    let fine = |value: f64| (value * 1000.0).round() / 1000.0;
    let at = |share| percentile(values, share).map(fine);
    json!({ "p50": at(0.5), "p95": at(0.95), "p99": at(0.99), "max": values.last().copied().map(fine) })
}

fn next_random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut mixed = *state;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^ (mixed >> 31)
}

impl Session {
    pub fn peak(&self) -> Peak {
        std::rc::Rc::clone(&self.peak)
    }

    pub(crate) fn wake_with(&mut self, woken: Woken) {
        self.woken = Some(woken);
    }

    #[expect(clippy::too_many_arguments, reason = "a storm takes the shell, turn driver, step label, seed, count, pages, mix and per-transition limit")]
    pub fn storm(&mut self, shell: &mut Shell, turn: &mut Turn<'_>, name: String, seed: u64, transitions: u32, pages: &[String], mix: Mix, seconds: f64) -> Result<(), String> {
        let start = self.begun(shell, &name);
        let woken = self.woken.clone();
        turn(shell, 0.0, vec![playback(PlaybackEvent::Pause)], vec![egui::Event::PointerGone])?;
        let ready = settle(shell, turn, woken.as_ref(), &Reading::now(shell), seconds.max(60.0), None, Vec::new())?;
        if let Some(why) = ready.failed {
            return Err(why);
        }
        if ready.done_ms.is_none() {
            return Err(format!("The storm “{name}” needs a finished picture to start from; none came within {} s.", seconds.max(60.0)));
        }
        let extent = extent(shell)?;
        let span = i64::from(extent.1) - i64::from(extent.0);
        let mut state = seed;
        let mut tallies: BTreeMap<Change, Tally> = BTreeMap::new();
        let mut all = Tally::default();
        let mut stuck = Vec::new();
        let begun = Instant::now();
        for index in 0..transitions {
            let on_map_now = on_map(shell);
            let hour = playhead(shell).map_or(extent.0, |sample| sample.hour());
            let current = page(shell);
            let others: Vec<&String> = pages.iter().filter(|candidate| Some(*candidate) != current.as_ref()).collect();
            let open: Vec<Change> = Change::ALL
                .into_iter()
                .filter(|change| mix.weight(*change) > 0)
                .filter(|change| match change {
                    Change::SeekNear | Change::SeekFar => span > 0,
                    Change::Page => !on_map_now && !others.is_empty(),
                    Change::Place => true,
                })
                .collect();
            let total: u64 = open.iter().map(|change| u64::from(mix.weight(*change))).sum();
            if total == 0 {
                return Err(format!("The storm “{name}” has no transition it can make here: give it a mix, and another page for page switches."));
            }
            let mut pick = next_random(&mut state) % total;
            let change = open
                .iter()
                .copied()
                .find(|change| {
                    let weight = u64::from(mix.weight(*change));
                    if pick < weight {
                        return true;
                    }
                    pick -= weight;
                    false
                })
                .unwrap_or(open[0]);
            let roll = next_random(&mut state);
            let (events, wanted) = match change {
                Change::SeekNear | Change::SeekFar => {
                    let reach = if change == Change::SeekNear { span.min(24) } else { span };
                    let step = 1 + (roll >> 1) as i64 % reach;
                    let forward = i64::from(hour) + step <= i64::from(extent.1);
                    let back = i64::from(hour) - step >= i64::from(extent.0);
                    let to = if forward && (roll & 1 == 0 || !back) { i64::from(hour) + step } else if back { i64::from(hour) - step } else { i64::from(extent.0) + step };
                    let to = to as i32;
                    (vec![playback(PlaybackEvent::Seek(to))], Wanted { hour: to, page: None, map: on_map_now })
                }
                Change::Page => {
                    let to = others[roll as usize % others.len()].clone();
                    let event = AppEvent::from_json(json!({ "Pages": { "Show": to } })).map_err(|error| error.to_string())?;
                    (vec![event], Wanted { hour, page: Some(to), map: false })
                }
                Change::Place => {
                    let to = if on_map_now { app_state::app::Location::Analytics } else { app_state::app::Location::Map };
                    (vec![AppEvent::Go(to)], Wanted { hour, page: None, map: !on_map_now })
                }
            };
            let frames_before = shell.frames_drawn();
            let cpu_before = platform::meter::precise_thread_ns();
            let asked = Instant::now();
            let mut pace = Pace::new();
            let mut events = Some(events);
            let wall = loop {
                let dt = pace.wait_woken(woken.as_ref());
                turn(shell, dt, events.take().unwrap_or_default(), Vec::new())?;
                if let Some(why) = failed_open(shell) {
                    return Err(why);
                }
                if wanted.shown(shell) {
                    presented(shell)?;
                    break Some(asked.elapsed().as_secs_f64() * 1000.0);
                }
                if asked.elapsed().as_secs_f64() > seconds {
                    break None;
                }
            };
            let _ = shell.take_gpu_frame_ms();
            let cpu = platform::meter::precise_thread_ns().saturating_sub(cpu_before) as f64 / 1e6;
            let frames = shell.frames_drawn().saturating_sub(frames_before) as f64;
            for tally in [tallies.entry(change).or_default(), &mut all] {
                match wall {
                    Some(wall) => {
                        tally.wall_ms.push(wall);
                        tally.frame_cpu_ms.push(cpu);
                        tally.frames.push(frames);
                    }
                    None => tally.timed_out += 1,
                }
            }
            if wall.is_none() {
                let census = census(shell, |shown| shown == wanted.hour);
                stuck.push(json!({ "index": index, "change": change.name(), "hour": wanted.hour, "page": wanted.page, "map": wanted.map, "pending": pending(shell, Some(&census)) }));
                break;
            }
        }
        let wall = begun.elapsed().as_secs_f64();
        let made = all.wall_ms.len() + all.timed_out;
        let mut entry = all.report();
        entry["seed"] = json!(seed);
        entry["asked"] = json!(transitions);
        entry["seconds"] = json!(round(wall));
        entry["perSecond"] = json!((wall > 0.0 && all.timed_out == 0).then(|| round(made as f64 / wall)));
        entry["changes"] = Value::Object(tallies.iter_mut().map(|(change, tally)| (change.name().to_owned(), tally.report())).collect());
        entry["timedOutPending"] = json!(stuck);
        entry["page"] = json!(page(shell));
        self.insert(shell, name, &start, entry);
        Ok(())
    }

    pub fn start(&mut self, shell: &Shell, name: String, beside: Option<PathBuf>) {
        let beside = beside.or_else(|| recording(shell));
        let bytes = Bytes::now(shell, beside.as_deref());
        let reading = Reading::now(shell);
        if std::env::var_os("BATTLEPLAN_MAP_LOAD_RECORD").is_some_and(|v| !v.is_empty()) {
            viewer_runtime::load_record::begin(reading.at);
        }
        self.watches.insert(name, Start { reading, bytes, beside });
    }

    fn begun(&mut self, shell: &Shell, name: &str) -> Start {
        *self.peak.borrow_mut() = PeakState::default();
        self.watches.remove(name).unwrap_or_else(|| {
            let beside = recording(shell);
            let bytes = Bytes::now(shell, beside.as_deref());
            let reading = Reading::now(shell);
            if !viewer_runtime::load_record::on()
                && std::env::var_os("BATTLEPLAN_MAP_LOAD_RECORD").is_some_and(|v| !v.is_empty())
            {
                viewer_runtime::load_record::begin(reading.at);
            }
            Start { reading, bytes, beside }
        })
    }

    fn insert(&mut self, shell: &Shell, name: String, start: &Start, mut entry: Value) {
        let end = Reading::now(shell);
        entry["cpu"] = end.since(&start.reading);
        entry["disk"] = Bytes::now(shell, start.beside.as_deref()).since(&start.bytes);
        entry["memory"] = memory(shell, &self.peak.borrow());
        self.report.insert(name, entry);
    }

    pub fn lap(&mut self, shell: &Shell, name: String) {
        let start = self.begun(shell, &name);
        let entry = json!({ "ms": round(start.reading.at.elapsed().as_secs_f64() * 1000.0), "page": page(shell) });
        self.insert(shell, name, &start, entry);
    }

    pub(crate) fn until_pictured(&mut self, shell: &mut Shell, turn: &mut Turn<'_>, name: String, seconds: f64) -> Result<(), String> {
        let start = self.begun(shell, &name);
        let settled = settle(shell, turn, self.woken.clone().as_ref(), &start.reading, seconds, None, Vec::new())?;
        let (stages, counts) = if on_map(shell) {
            viewer_runtime::load_record::take()
        } else {
            (Vec::new(), Vec::new())
        };
        let (hour, census) = settled.last.as_ref().map_or((None, None), |(hour, census)| (Some(*hour), Some(census)));
        let widgets: Vec<Value> = census
            .map(|census| census.widgets.iter().map(|(at, standing)| json!({ "widget": widget(shell, *at), "state": standing.name(), "ms": settled.since.get(at) })).collect())
            .unwrap_or_default();
        let load_stages: Vec<Value> = stages
            .into_iter()
            .map(|stage| json!({
                "name": stage.name,
                "thread": stage.thread,
                "startMs": round(stage.start_us / 1000.0),
                "wallMs": round(stage.wall_us / 1000.0),
                "cpuMs": stage.cpu_us.map(|cpu| round(cpu / 1000.0)),
            }))
            .collect();
        let load_counts: Vec<Value> = counts
            .into_iter()
            .map(|count| json!({ "kind": count.kind, "n": count.n, "bytes": count.bytes }))
            .collect();
        let entry = json!({
            "done": settled.done_ms.is_some(),
            "failed": settled.failed,
            "firstFrameMs": settled.first_frame_ms,
            "picturedMs": settled.done_ms,
            "frames": settled.frames,
            "page": page(shell),
            "hour": hour,
            "visible": census.map(Census::visible),
            "pending": census.map(Census::pending),
            "states": census.map(Census::states),
            "widgets": widgets,
            "reads": reads(shell),
            "passes": settled.passes.report(),
            "loadStages": load_stages,
            "loadCounts": load_counts,
        });
        self.insert(shell, name, &start, entry);
        Ok(())
    }

    pub fn seeks(&mut self, shell: &mut Shell, turn: &mut Turn<'_>, name: String, at: &[f64], seconds: f64, release_caches: bool) -> Result<(), String> {
        let start = self.begun(shell, &name);
        turn(shell, 0.0, vec![playback(PlaybackEvent::Pause)], Vec::new())?;
        let extent = extent(shell)?;
        let hours: Vec<i32> = at.iter().map(|share| hour_at(extent, *share)).collect();
        let mut passes = Map::new();
        for pass in ["cold", "warm"] {
            let (mut ms, mut frames, mut same, mut visible, mut stuck) = (Vec::new(), Vec::new(), 0, 0, Vec::new());
            let mut frames_by_hour = Vec::new();
            for &hour in &hours {
                if release_caches && pass == "cold" {
                    shell.release_all_caches();
                }
                let begun = Reading::now(shell);
                let settled = settle(shell, turn, self.woken.clone().as_ref(), &begun, seconds, Some(hour), vec![playback(PlaybackEvent::Seek(hour))])?;
                if let Some(why) = settled.failed {
                    return Err(why);
                }
                if settled.done_ms.is_none() {
                    stuck.push(json!({ "hour": hour, "pending": pending(shell, settled.last.as_ref().map(|(_, census)| census)) }));
                }
                ms.push(settled.done_ms);
                frames.push(settled.done_ms.map(|_| settled.frames));
                frames_by_hour.push(settled.passes.report());
                let (now, shown) = settled.same_frame.unwrap_or((0, 0));
                same += now;
                visible += shown;
            }
            let mut entry = summary(&ms);
            entry["frames"] = json!(frames);
            entry["sameFrameShare"] = json!(share(same, visible));
            entry["timedOutPending"] = json!(stuck);
            entry["passes"] = json!(frames_by_hour);
            passes.insert(pass.into(), entry);
        }
        let mut entry = Value::Object(passes);
        entry["page"] = json!(page(shell));
        entry["hours"] = json!(hours);
        self.insert(shell, name, &start, entry);
        Ok(())
    }

    pub fn drag(&mut self, shell: &mut Shell, turn: &mut Turn<'_>, name: String, sweeps: &[u32], seconds: f64) -> Result<(), String> {
        let start = self.begun(shell, &name);
        turn(shell, 0.0, vec![playback(PlaybackEvent::Pause)], Vec::new())?;
        let extent = extent(shell)?;
        let mut runs = Vec::new();
        let (mut all_exact, mut all_frames) = (0usize, 0usize);
        for (frames, forward) in sweeps.iter().flat_map(|frames| [(*frames, true), (*frames, false)]) {
            let frames = frames.max(2);
            let begun = Reading::now(shell);
            let hours: Vec<i32> = (0..frames).map(|i| hour_at(extent, f64::from(if forward { i } else { frames - 1 - i }) / f64::from(frames - 1))).collect();
            turn(shell, 0.0, vec![playback(PlaybackEvent::ScrubBegin(f64::from(hours[0])))], Vec::new())?;
            let mut pace = Pace::new();
            let mut seen: BTreeMap<i32, usize> = BTreeMap::new();
            let mut distinct_shown: std::collections::BTreeSet<i32> = std::collections::BTreeSet::new();
            let (mut frame_ms, mut gpu_ms, mut lag_frames, mut lag_hours) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            let (mut exact, mut widget_frames, mut blank, mut unknown) = (0usize, 0usize, 0usize, 0usize);
            let (mut exact_moving, mut moving_widget_frames) = (0usize, 0usize);
            let (mut over_budget, mut over_120hz, mut cur_streak, mut longest_streak) = (0usize, 0usize, 0usize, 0usize);
            let mut per: BTreeMap<usize, Lag> = BTreeMap::new();
            let mut work = Work::default();
            let mut passes = Passes::default();
            let mut lags: Vec<Option<usize>> = Vec::new();
            for (index, &hour) in hours.iter().enumerate() {
                let dt = pace.wait();
                let began = Instant::now();
                turn(shell, dt, vec![playback(PlaybackEvent::ScrubMove(f64::from(hour)))], Vec::new())?;
                presented(shell)?;
                let wall = began.elapsed();
                if let Some(gpu) = shell.take_gpu_frame_ms() {
                    gpu_ms.push(gpu);
                }
                frame_ms.push(wall.as_secs_f64() * 1000.0);
                if wall > FRAME {
                    over_budget += 1;
                    cur_streak += 1;
                    longest_streak = longest_streak.max(cur_streak);
                } else {
                    cur_streak = 0;
                }
                if wall > FRAME / 2 {
                    over_120hz += 1;
                }
                work.add(shell);
                passes.add(shell);
                seen.insert(hour, index);
                let census = census(shell, |shown| shown == hour);
                for (at, standing) in &census.widgets {
                    widget_frames += 1;
                    if index > 0 {
                        moving_widget_frames += 1;
                    }
                    let lag = per.entry(*at).or_default();
                    lag.frames += 1;
                    if standing.settled() {
                        exact += 1;
                        if index > 0 {
                            exact_moving += 1;
                            distinct_shown.insert(hour);
                        }
                        lag.exact += 1;
                        lags.push(Some(0));
                        continue;
                    }
                    let Some(shown) = shows(shell, *at) else {
                        blank += 1;
                        lags.push(None);
                        continue;
                    };
                    if index > 0 {
                        distinct_shown.insert(shown);
                    }
                    let behind = (hour - shown).abs();
                    lag_hours.push(f64::from(behind));
                    lag.lag_hours = lag.lag_hours.max(behind);
                    match seen.get(&shown) {
                        Some(&then) => {
                            lag_frames.push((index - then) as f64);
                            lag.lag_frames = lag.lag_frames.max(index - then);
                            lags.push(Some(index - then));
                        }
                        None => {
                            unknown += 1;
                            lags.push(None);
                        }
                    }
                }
            }
            let released = Reading::now(shell);
            let after = settle(shell, turn, self.woken.clone().as_ref(), &released, seconds, None, vec![playback(PlaybackEvent::ScrubEnd)])?;
            all_exact += exact;
            all_frames += widget_frames;
            let end = Reading::now(shell);
            runs.push(json!({
                "direction": if forward { "forward" } else { "backward" },
                "frames": frames,
                "hoursPerFrame": round(f64::from(extent.1 - extent.0) / f64::from(frames - 1)),
                "widgetFrames": widget_frames,
                "exact": exact,
                "exactShare": share(exact, widget_frames),
                "exactMoving": exact_moving,
                "exactMovingShare": share(exact_moving, moving_widget_frames),
                "distinctShownHours": distinct_shown.len(),
                "framesOverBudget": over_budget,
                "framesOver120Hz": over_120hz,
                "longestDroppedStreak": longest_streak,
                "withinFrames": within(&lags),
                "blank": blank,
                "lagFrames": spread(&mut lag_frames),
                "lagFramesUnknown": unknown,
                "lagHours": spread(&mut lag_hours),
                "presentMs": spread(&mut frame_ms),
                "gpuMs": spread(&mut gpu_ms),
                "work": work.report(),
                "passes": passes.report(),
                "widgets": per.iter().map(|(at, lag)| json!({ "widget": widget(shell, *at), "exactShare": share(lag.exact, lag.frames), "maxLagFrames": lag.lag_frames, "maxLagHours": lag.lag_hours })).collect::<Vec<_>>(),
                "settledAfterMs": after.done_ms,
                "cpu": end.since(&begun),
            }));
        }
        self.insert(shell, name, &start, json!({ "page": page(shell), "exactShare": share(all_exact, all_frames), "widgetFrames": all_frames, "sweeps": runs }));
        Ok(())
    }

    #[expect(clippy::too_many_arguments, reason = "playback run takes the shell, turn driver, step label, speed list, start position, duration and optional hover sweep")]
    pub fn play(&mut self, shell: &mut Shell, turn: &mut Turn<'_>, name: String, speeds: &[u8], from: f64, seconds: f64, hover: &[[f32; 2]]) -> Result<(), String> {
        let start = self.begun(shell, &name);
        let extent = extent(shell)?;
        let from = hour_at(extent, from);
        let mut runs = Vec::new();
        for &index in speeds {
            let speed = Speed::try_from(index)?;
            turn(shell, 0.0, vec![playback(PlaybackEvent::Pause)], Vec::new())?;
            let ready = settle(shell, turn, self.woken.clone().as_ref(), &Reading::now(shell), seconds.max(60.0), Some(from), vec![playback(PlaybackEvent::Seek(from))])?;
            let begun = Reading::now(shell);
            let mut pace = Pace::new();
            let mut first = Some(vec![playback(PlaybackEvent::Speed(speed)), playback(PlaybackEvent::Play)]);
            let (mut frame_ms, mut frame_cpu_ms, mut gpu_ms) = (Vec::new(), Vec::new(), Vec::new());
            let (mut over, mut behind_frames, mut behind, mut widget_frames, mut frames) = (0usize, 0usize, 0usize, 0usize, 0usize);
            let (mut cur_streak, mut longest_streak) = (0usize, 0usize);
            let mut start_ms: Option<f64> = None;
            let mut first_advance_ms: Option<f64> = None;
            let mut last = from;
            let mut work = Work::default();
            let mut passes = Passes::default();
            while begun.at.elapsed().as_secs_f64() < seconds {
                let dt = pace.wait();
                let pointer = if !hover.is_empty() && frames % 4 == 0 {
                    let [x, y] = hover[(frames / 4) % hover.len()];
                    vec![egui::Event::PointerMoved(egui::pos2(x, y))]
                } else {
                    Vec::new()
                };
                let began = Instant::now();
                turn(shell, dt, first.take().unwrap_or_default(), pointer)?;
                presented(shell)?;
                let wall = began.elapsed();
                if let Some(gpu) = shell.take_gpu_frame_ms() {
                    gpu_ms.push(gpu);
                }
                frames += 1;
                if start_ms.is_none() {
                    start_ms = Some(round(wall.as_secs_f64() * 1000.0));
                }
                frame_ms.push(wall.as_secs_f64() * 1000.0);
                frame_cpu_ms.push(shell.frame_cpu_ns() as f64 / 1e6);
                work.add(shell);
                passes.add(shell);
                if wall > FRAME {
                    over += 1;
                    cur_streak += 1;
                    longest_streak = longest_streak.max(cur_streak);
                } else {
                    cur_streak = 0;
                }
                let Some(sample) = playhead(shell) else { continue };
                last = sample.hour();
                let stride = dashboard_engine::cadence::stride(sample.hours_per_second, crate::shell::frame_rate(shell.app.settings().value(), None));
                let slot = dashboard_engine::cadence::on_grid(last, stride);
                let census = census(shell, |shown| (slot..=last).contains(&shown));
                if first_advance_ms.is_none() && last != from && census.visible() > 0 && census.pending() == 0 {
                    first_advance_ms = Some(round(begun.at.elapsed().as_secs_f64() * 1000.0));
                }
                widget_frames += census.visible();
                behind += census.pending();
                behind_frames += usize::from(census.pending() > 0);
                if !sample.playing {
                    break;
                }
            }
            turn(shell, 0.0, vec![playback(PlaybackEvent::Pause)], if hover.is_empty() { Vec::new() } else { vec![egui::Event::PointerGone] })?;
            let _ = shell.take_gpu_frame_ms();
            let end = Reading::now(shell);
            let wall = end.at.duration_since(begun.at).as_secs_f64();
            let mut cpu = end.since(&begun);
            for key in ["appCpuMs", "frameThreadCpuMs", "poolCpuMs", "otherThreadsCpuMs"] {
                cpu[key.replace("CpuMs", "CpuMsPerSecond")] = json!(cpu[key].as_f64().map(|ms| round(ms / wall)));
            }
            runs.push(json!({
                "speed": index,
                "hoursPerSecond": speed.hours_per_second(),
                "readyMs": ready.done_ms,
                "startMs": start_ms,
                "firstAdvanceMs": first_advance_ms,
                "seconds": round(wall),
                "hoursAdvanced": last - from,
                "frames": frames,
                "framesOverBudget": over,
                "longestDroppedStreak": longest_streak,
                "framesWithWidgetsBehind": behind_frames,
                "widgetFramesBehind": behind,
                "widgetFrames": widget_frames,
                "frameMs": spread(&mut frame_ms),
                "frameThreadCpuMsPerFrame": spread(&mut frame_cpu_ms),
                "gpuMs": (!gpu_ms.is_empty()).then(|| spread(&mut gpu_ms)),
                "work": work.report(),
                "passes": passes.report(),
                "cpu": cpu,
            }));
        }
        self.insert(shell, name, &start, json!({ "page": page(shell), "from": from, "runs": runs }));
        Ok(())
    }

    pub(crate) fn startup_report(&mut self, shell: &Shell, name: String) -> Result<(), String> {
        presented(shell)?;
        dashboard_base::stamps::first("first frame presented");
        let start = self.begun(shell, &name);
        let adapter = shell.gpu().map.adapter.get_info();
        let entry = json!({
            "page": page(shell),
            "frames": shell.frames_drawn(),
            "adapter": { "name": adapter.name, "backend": format!("{:?}", adapter.backend), "deviceType": format!("{:?}", adapter.device_type) },
        });
        self.insert(shell, name, &start, entry);
        Ok(())
    }

    pub(crate) fn export_scrub(&mut self, shell: &mut Shell, turn: &mut Turn<'_>, name: String, at: &[f64], drag_steps: u32, seconds: f64, release_caches: bool) -> Result<(), String> {
        use app_state::export::{ExportEvent, Exporting, Preview};
        let start = self.begun(shell, &name);
        let live_before = shell.app.sample().map(|sample| sample.hour());
        let (from, to, target_kind) = match shell.app.export().state() {
            Exporting::Configuring { job, .. } => {
                let kind = match job.target {
                    app_state::export::Target::Map => "map",
                    app_state::export::Target::Page(_) => "page",
                    app_state::export::Target::Widget(..) => "widget",
                };
                (job.config.from, job.config.to, kind)
            }
            other => return Err(format!("export-scrub needs the export dialog configuring, found {other:?}")),
        };
        let preview_settled = |shell: &Shell, target: i32, after_gen: u64| -> Option<(i32, u64)> {
            let Exporting::Configuring { job, preview: Preview::Shown, .. } = shell.app.export().state() else { return None };
            if job.preview_hour() != target {
                return None;
            }
            let (shown, generation) = shell.export_preview_shown()?;
            (generation > after_gen).then_some((shown, generation))
        };
        let preview_failed = |shell: &Shell| match shell.app.export().state() {
            Exporting::Configuring { preview: Preview::Failed(why), .. } => Some(why.clone()),
            _ => None,
        };
        let run_jumps = |shell: &mut Shell, turn: &mut Turn<'_>, drop_caches: bool| -> Result<(Vec<Option<f64>>, Vec<Value>), String> {
            let mut jumps = Vec::new();
            let mut jump_ms = Vec::new();
            for &share in at {
                let hour = hour_at((from, to), share);
                if drop_caches {
                    shell.release_all_caches();
                }
                let before_gen = shell.export_preview_shown().map_or(0, |(_, generation)| generation);
                let before_shown = shell.export_preview_shown().map(|(shown, _)| shown);
                let begun = Instant::now();
                let mut pace = Pace::new();
                let mut first = Some(vec![AppEvent::Export(ExportEvent::Seek(hour))]);
                let mut frames = 0u32;
                let mut done = None;
                let mut failed = None;
                loop {
                    let dt = pace.wait();
                    turn(shell, dt, first.take().unwrap_or_default(), Vec::new())?;
                    presented(shell)?;
                    frames += 1;
                    let elapsed = round(begun.elapsed().as_secs_f64() * 1000.0);
                    if let Some((shown, _)) = preview_settled(shell, hour, before_gen) {
                        done = Some((elapsed, shown));
                        break;
                    }
                    failed = preview_failed(shell);
                    if failed.is_some() || elapsed > seconds * 1000.0 {
                        break;
                    }
                }
                jump_ms.push(done.map(|(ms, _)| ms));
                jumps.push(json!({
                    "share": share,
                    "targetHour": hour,
                    "beforeShownHour": before_shown,
                    "shownHour": done.map(|(_, shown)| shown),
                    "wallMs": done.map(|(ms, _)| ms),
                    "renderMs": done.and_then(|_| shell.export_preview_render_ms().map(round)),
                    "frames": frames,
                    "failed": failed,
                    "timedOut": done.is_none() && failed.is_none(),
                }));
            }
            Ok((jump_ms, jumps))
        };
        let (jump_ms, jumps) = run_jumps(shell, turn, release_caches)?;
        let (warm_jumps_summary, warm_jumps) = if release_caches {
            let (warm_ms, warm_jumps) = run_jumps(shell, turn, false)?;
            (summary(&warm_ms), warm_jumps)
        } else {
            (Value::Null, Vec::new())
        };
        let mut drag_report = Value::Null;
        if drag_steps > 0 {
            let slider = shell
                .chrome
                .tree()
                .iter()
                .find(|node| node.label.as_deref() == Some("Preview Date"))
                .and_then(|node| node.bounds)
                .ok_or_else(|| "export-scrub could not find the Preview Date slider".to_owned())?;
            let inset = slider.width() / 12.0;
            let (x0, x1, y) = (slider.min.x + inset, slider.max.x - inset, slider.center().y);
            let mut pace = Pace::new();
            let mut seen_preview_hours = Vec::new();
            let mut seen_shown_hours = Vec::new();
            let mut drag_frame_ms = Vec::new();
            let start_pos = egui::pos2(x0, y);
            turn(shell, 0.0, Vec::new(), crate::script::down(start_pos))?;
            presented(shell)?;
            for step in 1..=drag_steps {
                let dt = pace.wait();
                let x = x0 + (x1 - x0) * (step as f32 / drag_steps as f32);
                let frame_start = Instant::now();
                turn(shell, dt, Vec::new(), vec![egui::Event::PointerMoved(egui::pos2(x, y))])?;
                presented(shell)?;
                drag_frame_ms.push(frame_start.elapsed().as_secs_f64() * 1000.0);
                if let Exporting::Configuring { job, .. } = shell.app.export().state() {
                    let h = job.preview_hour();
                    if !seen_preview_hours.contains(&h) {
                        seen_preview_hours.push(h);
                    }
                }
                if let Some((shown, _)) = shell.export_preview_shown()
                    && !seen_shown_hours.contains(&shown)
                {
                    seen_shown_hours.push(shown);
                }
            }
            let up_started = Instant::now();
            let mut up_first = Some(crate::script::up(egui::pos2(x1, y)));
            let mut settle_ms = None;
            let mut final_target = None;
            let mut final_shown = None;
            let mut settle_failed = None;
            loop {
                let dt = pace.wait();
                turn(shell, dt, Vec::new(), up_first.take().unwrap_or_default())?;
                presented(shell)?;
                let elapsed = round(up_started.elapsed().as_secs_f64() * 1000.0);
                if let Exporting::Configuring { job, preview, .. } = shell.app.export().state() {
                    final_target = Some(job.preview_hour());
                    final_shown = shell.export_preview_shown().map(|(shown, _)| shown);
                    if *preview == Preview::Shown && final_shown.is_some() {
                        settle_ms = Some(elapsed);
                        break;
                    }
                }
                settle_failed = preview_failed(shell);
                if settle_failed.is_some() || elapsed > seconds * 1000.0 {
                    break;
                }
            }
            drag_report = json!({
                "steps": drag_steps,
                "distinctPreviewHoursDuringDrag": seen_preview_hours.len(),
                "distinctShownHoursDuringDrag": seen_shown_hours.len(),
                "finalTargetHour": final_target,
                "finalShownHour": final_shown,
                "settleAfterUpMs": settle_ms,
                "settleFailed": settle_failed,
                "frameMs": spread(&mut drag_frame_ms),
            });
        }
        let live_after = shell.app.sample().map(|sample| sample.hour());
        let entry = json!({
            "target": target_kind,
            "extent": [from, to],
            "jumpsSummary": summary(&jump_ms),
            "warmJumpsSummary": warm_jumps_summary,
            "jumps": jumps,
            "warmJumps": warm_jumps,
            "drag": drag_report,
            "livePlayheadBefore": live_before,
            "livePlayheadAfter": live_after,
            "livePlayheadUnchanged": live_before == live_after,
        });
        self.insert(shell, name, &start, entry);
        Ok(())
    }

    pub(crate) fn interactions(&mut self, shell: &mut Shell, turn: &mut Turn<'_>, name: String, seconds: f64) -> Result<(), String> {
        use app_state::frame::Expand;
        use widget_core::tooltip::Click;

        let start = self.begun(shell, &name);
        turn(shell, 0.0, vec![playback(PlaybackEvent::Pause)], vec![egui::Event::PointerGone])?;
        presented(shell)?;
        let ppp = shell.pixels_per_point.max(0.5);
        let visible: Vec<(usize, app_state::layout::PlacementId, egui::Rect)> = shell
            .dashboard
            .widgets()
            .iter()
            .enumerate()
            .filter(|(_, w)| !w.hidden && !w.map)
            .map(|(at, w)| {
                let r = shell.dashboard.shown_rect(w);
                let rect = egui::Rect::from_min_max(egui::pos2(r.x0 / ppp, r.y0 / ppp), egui::pos2(r.x1 / ppp, r.y1 / ppp));
                (at, w.placement, rect)
            })
            .filter(|(_, _, rect)| rect.is_positive())
            .collect();

        let wheel_event = |pt: egui::Pos2, dy: f32| {
            vec![
                egui::Event::PointerMoved(pt),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, dy),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };

        let probe_points = |shell: &Shell, at: usize, rect: egui::Rect| -> Vec<egui::Pos2> {
            let mut points = Vec::new();
            let clipped = rect.intersect(shell.central);
            if !clipped.is_positive() {
                return points;
            }
            for node in shell.dashboard.semantics(at) {
                if !matches!(node.role, scene_marks::Role::Row | scene_marks::Role::Cell | scene_marks::Role::ListItem | scene_marks::Role::Point | scene_marks::Role::Series) {
                    continue;
                }
                if node.bounds.is_empty() || node.bounds.y0 < 32.0 {
                    continue;
                }
                let cx = rect.min.x + (node.bounds.x0 + node.bounds.x1) * 0.5 / ppp;
                let cy = rect.min.y + (node.bounds.y0 + node.bounds.y1) * 0.5 / ppp;
                let pt = egui::pos2(cx, cy);
                if clipped.contains(pt) {
                    points.push(pt);
                    if points.len() >= 6 {
                        break;
                    }
                }
            }
            for [fx, fy] in [[0.35f32, 0.45], [0.5, 0.55], [0.65, 0.5], [0.25, 0.4], [0.4, 0.65]] {
                let pt = clipped.min + egui::vec2(clipped.width() * fx, clipped.height() * fy);
                if clipped.contains(pt) {
                    points.push(pt);
                }
            }
            points
        };

        let mut hover_targets: Vec<(usize, egui::Pos2)> = Vec::new();
        let mut drill_candidate: Option<(usize, app_state::layout::PlacementId, egui::Pos2, egui::Rect)> = None;
        for &(at, placement, rect) in &visible {
            let candidates = probe_points(shell, at, rect);
            let mut found_pt = None;
            for pt in candidates {
                turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerGone])?;
                turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerMoved(pt)])?;
                let mut tipped = shell.dashboard.tooltips().into_iter().find(|(idx, _)| *idx == at).map(|(_, t)| t);
                let deadline = Instant::now() + Duration::from_secs_f64(seconds.min(3.0));
                while tipped.is_none() && (shell.in_flight() > 0 || shell.dashboard.waiting()) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(2));
                    turn(shell, 1.0 / 60.0, Vec::new(), Vec::new())?;
                    tipped = shell.dashboard.tooltips().into_iter().find(|(idx, _)| *idx == at).map(|(_, t)| t);
                }
                if let Some(tip) = tipped {
                    if drill_candidate.is_none() && matches!(tip.click, Some(Click::Drill | Click::OverTime)) {
                        drill_candidate = Some((at, placement, pt, rect));
                    }
                    if found_pt.is_none() && tip.adds() {
                        found_pt = Some(pt);
                    }
                    if drill_candidate.is_some() && found_pt.is_some() {
                        break;
                    }
                }
            }
            if let Some(pt) = found_pt
                && hover_targets.len() < 4
            {
                hover_targets.push((at, pt));
            }
            if hover_targets.len() >= 4 && drill_candidate.is_some() {
                break;
            }
        }

        let measure_hover = |shell: &mut Shell, turn: &mut Turn<'_>, at: usize, pt: egui::Pos2, drop_caches: bool| -> Result<Option<f64>, String> {
            turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerMoved(egui::Pos2::ZERO), egui::Event::PointerGone])?;
            presented(shell)?;
            if drop_caches {
                shell.release_all_caches();
            }
            let begun = Instant::now();
            turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerMoved(pt)])?;
            let mut shown = shell.dashboard.tooltips().iter().any(|(idx, tip)| *idx == at && tip.adds());
            while !shown && (shell.in_flight() > 0 || shell.dashboard.waiting()) && begun.elapsed().as_secs_f64() < seconds {
                std::thread::sleep(Duration::from_millis(1));
                turn(shell, 1.0 / 60.0, Vec::new(), Vec::new())?;
                shown = shell.dashboard.tooltips().iter().any(|(idx, tip)| *idx == at && tip.adds());
            }
            presented(shell)?;
            Ok(shown.then(|| round(begun.elapsed().as_secs_f64() * 1000.0)))
        };

        let mut hover_cold: Vec<Option<f64>> = Vec::new();
        let mut hover_warm: Vec<Option<f64>> = Vec::new();
        let mut hover_widgets: Vec<Value> = Vec::new();
        for &(at, pt) in &hover_targets {
            let cold = measure_hover(shell, turn, at, pt, true)?;
            let warm = measure_hover(shell, turn, at, pt, false)?;
            hover_cold.push(cold);
            hover_warm.push(warm);
            hover_widgets.push(json!({ "widget": widget(shell, at), "coldMs": cold, "warmMs": warm }));
        }
        turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerMoved(egui::Pos2::ZERO), egui::Event::PointerGone])?;
        presented(shell)?;

        let mut expand_report = Value::Null;
        if let Some(&(at, placement, _)) = visible.first() {
            let target_hour = playhead(shell).map(|s| s.hour());
            let run_expand = |shell: &mut Shell, turn: &mut Turn<'_>, drop_caches: bool| -> Result<(Option<f64>, Option<f64>), String> {
                if drop_caches {
                    shell.release_all_caches();
                }
                let begun = Instant::now();
                turn(shell, 1.0 / 60.0, vec![AppEvent::Expand(Expand::Toggle(placement))], Vec::new())?;
                let mut done = None;
                loop {
                    presented(shell)?;
                    let expanded = shell.app.expanded() == Some(placement);
                    let ok = expanded && target_hour.is_none_or(|h| census(shell, |shown| shown == h).pending() == 0);
                    if ok {
                        done = Some(round(begun.elapsed().as_secs_f64() * 1000.0));
                        break;
                    }
                    if begun.elapsed().as_secs_f64() >= seconds {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                    turn(shell, 1.0 / 60.0, Vec::new(), Vec::new())?;
                }
                let restore_begun = Instant::now();
                turn(shell, 1.0 / 60.0, vec![AppEvent::Expand(Expand::Restore)], Vec::new())?;
                let mut restored = None;
                loop {
                    presented(shell)?;
                    let ok = shell.app.expanded().is_none() && target_hour.is_none_or(|h| census(shell, |shown| shown == h).pending() == 0);
                    if ok {
                        restored = Some(round(restore_begun.elapsed().as_secs_f64() * 1000.0));
                        break;
                    }
                    if restore_begun.elapsed().as_secs_f64() >= seconds {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                    turn(shell, 1.0 / 60.0, Vec::new(), Vec::new())?;
                }
                Ok((done, restored))
            };
            let (cold_ms, cold_restore) = run_expand(shell, turn, true)?;
            let (warm_ms, warm_restore) = run_expand(shell, turn, false)?;
            expand_report = json!({
                "widget": widget(shell, at),
                "coldMs": cold_ms,
                "warmMs": warm_ms,
                "expandMs": cold_ms,
                "restoreColdMs": cold_restore,
                "restoreWarmMs": warm_restore,
            });
        }

        let mut drill_report = Value::Null;
        if let Some((at, placement, pt, rect)) = drill_candidate {
            let target_hour = playhead(shell).map(|s| s.hour());
            let run_drill = |shell: &mut Shell, turn: &mut Turn<'_>, drop_caches: bool| -> Result<Option<f64>, String> {
                turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerMoved(egui::Pos2::ZERO), egui::Event::PointerGone])?;
                presented(shell)?;
                if drop_caches {
                    shell.release_all_caches();
                }
                let begun = Instant::now();
                turn(shell, 1.0 / 60.0, Vec::new(), crate::script::click(pt, egui::PointerButton::Primary))?;
                let mut drilled_ms = None;
                loop {
                    presented(shell)?;
                    let has_drill = shell.dashboard.drilling(placement).is_some_and(|d| !d.steps.is_empty());
                    let ok = has_drill && target_hour.is_none_or(|h| census(shell, |shown| shown == h).pending() == 0);
                    if ok {
                        drilled_ms = Some(round(begun.elapsed().as_secs_f64() * 1000.0));
                        break;
                    }
                    if begun.elapsed().as_secs_f64() >= seconds {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                    turn(shell, 1.0 / 60.0, Vec::new(), Vec::new())?;
                }
                turn(shell, 1.0 / 60.0, Vec::new(), Vec::new())?;
                presented(shell)?;
                let back_pt = shell.dashboard.semantics(at).into_iter().find_map(|node| {
                    let is_back = node.role == scene_marks::Role::Button
                        && !node.bounds.is_empty()
                        && (node.label.as_deref().is_some_and(|l| l.starts_with("Back")) || (node.bounds.y0 < 40.0 && node.bounds.x0 < 48.0));
                    is_back.then(|| {
                        egui::pos2(
                            rect.min.x + (node.bounds.x0 + node.bounds.x1) * 0.5 / ppp,
                            rect.min.y + (node.bounds.y0 + node.bounds.y1) * 0.5 / ppp,
                        )
                    })
                });
                if let Some(back) = back_pt {
                    turn(shell, 1.0 / 60.0, Vec::new(), crate::script::click(back, egui::PointerButton::Primary))?;
                }
                if shell.dashboard.drilling(placement).is_some_and(|d| !d.steps.is_empty()) {
                    let esc = egui::Key::Escape;
                    let key = |pressed| egui::Event::Key { key: esc, physical_key: Some(esc), pressed, repeat: false, modifiers: egui::Modifiers::NONE };
                    turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerMoved(pt), key(true), key(false)])?;
                }
                let back_deadline = Instant::now() + Duration::from_secs_f64(seconds.min(10.0));
                while Instant::now() < back_deadline {
                    presented(shell)?;
                    let still_drilled = shell.dashboard.drilling(placement).is_some_and(|d| !d.steps.is_empty());
                    let pending = target_hour.is_some_and(|h| census(shell, |shown| shown == h).pending() > 0);
                    if !still_drilled && !pending {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                    turn(shell, 1.0 / 60.0, Vec::new(), Vec::new())?;
                }
                turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerGone])?;
                presented(shell)?;
                Ok(drilled_ms)
            };
            let cold_ms = run_drill(shell, turn, true)?;
            let warm_ms = run_drill(shell, turn, false)?;
            drill_report = json!({
                "widget": widget(shell, at),
                "coldMs": cold_ms,
                "warmMs": warm_ms,
                "wallMs": cold_ms,
                "drilled": cold_ms.is_some() && warm_ms.is_some(),
            });
        }

        let scroll_pt = egui::pos2((shell.central.max.x - 16.0).max(shell.central.min.x + 8.0), shell.central.center().y);
        let mut scroll_cold = Vec::new();
        shell.release_all_caches();
        for _ in 0..6 {
            let begun = Instant::now();
            turn(shell, 1.0 / 60.0, Vec::new(), wheel_event(scroll_pt, -3.0))?;
            presented(shell)?;
            scroll_cold.push(begun.elapsed().as_secs_f64() * 1000.0);
        }
        let mut scroll_warm = Vec::new();
        for _ in 0..6 {
            let begun = Instant::now();
            turn(shell, 1.0 / 60.0, Vec::new(), wheel_event(scroll_pt, 3.0))?;
            presented(shell)?;
            scroll_warm.push(begun.elapsed().as_secs_f64() * 1000.0);
        }
        turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerGone])?;
        presented(shell)?;

        let chart_widget = visible
            .iter()
            .copied()
            .find(|&(at, _, rect)| {
                rect.intersect(shell.central).is_positive()
                    && shell.dashboard.semantics(at).iter().any(|n| matches!(n.role, scene_marks::Role::Series | scene_marks::Role::Point))
            })
            .or_else(|| visible.iter().copied().find(|&(_, _, rect)| rect.intersect(shell.central).is_positive()));
        let mut zoom_cold = Vec::new();
        let mut zoom_warm = Vec::new();
        let mut pan_cold = Vec::new();
        let mut pan_warm = Vec::new();
        let mut chart_name = Value::Null;
        if let Some((at, _, rect)) = chart_widget {
            let clipped = rect.intersect(shell.central);
            chart_name = json!(widget(shell, at));
            let plot_pt = egui::pos2(clipped.center().x, clipped.min.y + clipped.height() * 0.55);
            shell.release_all_caches();
            turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerMoved(plot_pt)])?;
            presented(shell)?;
            for _ in 0..5 {
                let begun = Instant::now();
                turn(shell, 1.0 / 60.0, Vec::new(), wheel_event(plot_pt, 3.0))?;
                presented(shell)?;
                zoom_cold.push(begun.elapsed().as_secs_f64() * 1000.0);
            }
            let step_dx = (clipped.width() * 0.05).clamp(8.0, 24.0);
            shell.release_all_caches();
            let mut cur = plot_pt;
            turn(shell, 1.0 / 60.0, Vec::new(), crate::script::down(cur))?;
            presented(shell)?;
            for _ in 0..6 {
                cur.x -= step_dx;
                let begun = Instant::now();
                turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerMoved(cur)])?;
                presented(shell)?;
                pan_cold.push(begun.elapsed().as_secs_f64() * 1000.0);
            }
            turn(shell, 1.0 / 60.0, Vec::new(), crate::script::up(cur))?;
            presented(shell)?;
            turn(shell, 1.0 / 60.0, Vec::new(), crate::script::down(cur))?;
            presented(shell)?;
            for _ in 0..6 {
                cur.x += step_dx;
                let begun = Instant::now();
                turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerMoved(cur)])?;
                presented(shell)?;
                pan_warm.push(begun.elapsed().as_secs_f64() * 1000.0);
            }
            turn(shell, 1.0 / 60.0, Vec::new(), crate::script::up(cur))?;
            presented(shell)?;
            for _ in 0..5 {
                let begun = Instant::now();
                turn(shell, 1.0 / 60.0, Vec::new(), wheel_event(plot_pt, -3.0))?;
                presented(shell)?;
                zoom_warm.push(begun.elapsed().as_secs_f64() * 1000.0);
            }
            turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerGone])?;
            presented(shell)?;
        }

        let entry = json!({
            "page": page(shell),
            "scroll": {
                "cold": spread(&mut scroll_cold),
                "warm": spread(&mut scroll_warm),
            },
            "zoom": {
                "widget": chart_name,
                "cold": spread(&mut zoom_cold),
                "warm": spread(&mut zoom_warm),
            },
            "pan": {
                "cold": spread(&mut pan_cold),
                "warm": spread(&mut pan_warm),
            },
            "hover": {
                "cold": summary(&hover_cold),
                "warm": summary(&hover_warm),
                "summary": summary(&hover_cold),
                "widgets": hover_widgets,
            },
            "expand": expand_report,
            "drill": drill_report,
        });
        self.insert(shell, name, &start, entry);
        Ok(())
    }

    pub(crate) fn map_interactions(&mut self, shell: &mut Shell, turn: &mut Turn<'_>, name: String, seconds: f64) -> Result<(), String> {
        let start = self.begun(shell, &name);
        turn(shell, 0.0, vec![playback(PlaybackEvent::Pause)], vec![egui::Event::PointerGone])?;
        presented(shell)?;
        let area = shell.central;
        let center = area.center();
        let wheel = |pt: egui::Pos2, dy: f32| {
            vec![
                egui::Event::PointerMoved(pt),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, dy),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        let middle = |pt: egui::Pos2, pressed: bool| {
            vec![
                egui::Event::PointerMoved(pt),
                egui::Event::PointerButton { pos: pt, button: egui::PointerButton::Middle, pressed, modifiers: egui::Modifiers::NONE },
            ]
        };

        let height_before = shell.map.camera().map(|c| c.height);
        shell.release_all_caches();
        turn(shell, 0.0, Vec::new(), vec![egui::Event::PointerMoved(center)])?;
        presented(shell)?;
        let mut zoom_cold = Vec::new();
        for _ in 0..6 {
            let begun = Instant::now();
            turn(shell, 1.0 / 60.0, Vec::new(), wheel(center, 2.0))?;
            presented(shell)?;
            zoom_cold.push(begun.elapsed().as_secs_f64() * 1000.0);
        }
        let height_zoomed = shell.map.camera().map(|c| c.height);
        let mut zoom_warm = Vec::new();
        for _ in 0..6 {
            let begun = Instant::now();
            turn(shell, 1.0 / 60.0, Vec::new(), wheel(center, -2.0))?;
            presented(shell)?;
            zoom_warm.push(begun.elapsed().as_secs_f64() * 1000.0);
        }

        let pos_before = shell.map.camera().map(|c| (c.x, c.z));
        shell.release_all_caches();
        let mut cur = center;
        turn(shell, 0.0, Vec::new(), middle(cur, true))?;
        presented(shell)?;
        let mut pan_cold = Vec::new();
        for _ in 0..8 {
            cur += egui::vec2(24.0, 10.0);
            let begun = Instant::now();
            turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerMoved(cur)])?;
            presented(shell)?;
            pan_cold.push(begun.elapsed().as_secs_f64() * 1000.0);
        }
        turn(shell, 0.0, Vec::new(), middle(cur, false))?;
        presented(shell)?;
        let pos_panned = shell.map.camera().map(|c| (c.x, c.z));

        turn(shell, 0.0, Vec::new(), middle(cur, true))?;
        presented(shell)?;
        let mut pan_warm = Vec::new();
        for _ in 0..8 {
            cur -= egui::vec2(24.0, 10.0);
            let begun = Instant::now();
            turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerMoved(cur)])?;
            presented(shell)?;
            pan_warm.push(begun.elapsed().as_secs_f64() * 1000.0);
        }
        turn(shell, 0.0, Vec::new(), middle(cur, false))?;
        presented(shell)?;

        let hover_pts = [
            center,
            center + egui::vec2(80.0, -30.0),
            center + egui::vec2(-90.0, 40.0),
            center + egui::vec2(50.0, 60.0),
        ];
        let mut hover_cold = Vec::new();
        for pt in hover_pts {
            shell.release_all_caches();
            let begun = Instant::now();
            turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerMoved(pt)])?;
            presented(shell)?;
            hover_cold.push(begun.elapsed().as_secs_f64() * 1000.0);
        }
        let mut hover_warm = Vec::new();
        for pt in hover_pts {
            let begun = Instant::now();
            turn(shell, 1.0 / 60.0, Vec::new(), vec![egui::Event::PointerMoved(pt)])?;
            presented(shell)?;
            hover_warm.push(begun.elapsed().as_secs_f64() * 1000.0);
        }

        let measure_click = |shell: &mut Shell, turn: &mut Turn<'_>, pt: egui::Pos2, drop_caches: bool| -> Result<Option<f64>, String> {
            turn(shell, 0.0, Vec::new(), vec![egui::Event::PointerGone])?;
            presented(shell)?;
            if drop_caches {
                shell.release_all_caches();
            }
            let begun = Instant::now();
            turn(shell, 0.0, Vec::new(), crate::script::click(pt, egui::PointerButton::Primary))?;
            let mut done = None;
            loop {
                presented(shell)?;
                if !shell.map.loading() && shell.in_flight() == 0 {
                    done = Some(round(begun.elapsed().as_secs_f64() * 1000.0));
                    break;
                }
                if begun.elapsed().as_secs_f64() >= seconds {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
                turn(shell, 1.0 / 60.0, Vec::new(), Vec::new())?;
            }
            Ok(done)
        };
        let click_cold = measure_click(shell, turn, center, true)?;
        let click_warm = measure_click(shell, turn, center + egui::vec2(40.0, -20.0), false)?;
        turn(shell, 0.0, Vec::new(), vec![egui::Event::PointerGone])?;
        presented(shell)?;

        let entry = json!({
            "page": page(shell),
            "zoom": {
                "cold": spread(&mut zoom_cold),
                "warm": spread(&mut zoom_warm),
                "heightBefore": height_before,
                "heightZoomed": height_zoomed,
                "moved": height_before != height_zoomed,
            },
            "pan": {
                "cold": spread(&mut pan_cold),
                "warm": spread(&mut pan_warm),
                "posBefore": pos_before,
                "posPanned": pos_panned,
                "moved": pos_before != pos_panned,
            },
            "hover": {
                "cold": spread(&mut hover_cold),
                "warm": spread(&mut hover_warm),
            },
            "click": {
                "coldMs": click_cold,
                "warmMs": click_warm,
            },
        });
        self.insert(shell, name, &start, entry);
        Ok(())
    }

    pub fn print(&self, shell: &Shell) -> Result<(), String> {
        if self.report.is_empty() {
            return Ok(());
        }
        let info = shell.gpu_info();
        let out = json!({
            "measure": VERSION,
            "build": if cfg!(debug_assertions) { "debug" } else { "release" },
            "cores": std::thread::available_parallelism().map(std::num::NonZero::get).ok(),
            "gpu": {
                "name": info.name,
                "deviceType": format!("{:?}", info.device_type),
                "backend": format!("{:?}", info.backend),
            },
            "clockReadNs": round(clock_read_ns()),
            "steps": self.report,
            "timeline": timeline(),
        });
        crate::script::say(&out.to_string())
    }

    pub fn surfaced(&mut self, shell: &mut Shell, turn: &mut Turn<'_>, name: String, seconds: f64) -> Result<(), String> {
        let start = self.begun(shell, &name);
        let (mut pace, mut passes, mut frames) = (Pace::new(), Passes::default(), 0u32);
        let mut turn_ms = Vec::new();
        let mut waited: BTreeMap<String, f64> = BTreeMap::new();
        let mut clear = None;
        let (finished, waiting) = loop {
            let dt = pace.wait_woken(self.woken.as_ref());
            let began = Instant::now();
            turn(shell, dt, Vec::new(), Vec::new())?;
            presented(shell)?;
            let elapsed = round(start.reading.at.elapsed().as_secs_f64() * 1000.0);
            turn_ms.push(began.elapsed().as_secs_f64() * 1000.0);
            passes.add(shell);
            frames += 1;
            let waiting = shell.unfinished_surfaces();
            match clear.filter(|_| waiting.is_empty()) {
                Some(first) => break (Some(if waited.is_empty() { first } else { elapsed }), waiting),
                None => clear = waiting.is_empty().then_some(elapsed),
            }
            for reason in &waiting {
                waited.insert(reason.clone(), elapsed);
            }
            if elapsed > seconds * 1000.0 {
                break (None, waiting);
            }
        };
        let entry = json!({
            "firstFrameMs": turn_ms.first().map(|ms| round(*ms)),
            "finishedMs": finished,
            "frames": frames,
            "frameMs": spread(&mut turn_ms),
            "waited": waited,
            "waiting": waiting,
            "passes": passes.report(),
            "page": page(shell),
        });
        self.insert(shell, name, &start, entry);
        Ok(())
    }
}

pub fn catalogue(shell: &Shell, path: &Path) -> Result<(), String> {
    shell.confine(path, false)?;
    let views: Vec<Value> = ::catalogue::views()
        .map(|view| {
            let options: Vec<Value> = view
                .options
                .iter()
                .map(|option| {
                    let kind = match option.kind.plain() {
                        views::OptionKind::Choice { .. } => "choice",
                        views::OptionKind::Toggle { .. } => "toggle",
                        views::OptionKind::Count { .. } => "count",
                        views::OptionKind::Number { .. } => "number",
                        views::OptionKind::Country => "country",
                        views::OptionKind::Countries => "countries",
                        views::OptionKind::Row(_) => "row",
                        views::OptionKind::Rows(_) => "rows",
                        views::OptionKind::Keys => "keys",
                        views::OptionKind::Text { .. } => "text",
                        views::OptionKind::Measure { .. } | views::OptionKind::Shown { .. } => unreachable!("expected a plain option"),
                    };
                    json!({ "name": option.name, "kind": kind })
                })
                .collect();
            json!({ "kind": view.kind, "view": view.view, "title": view.title, "options": options })
        })
        .collect();
    let countries: Vec<Value> = shell.countries_shown().map(|((_, list), _)| list.iter().map(|country| json!({ "tag": country.tag, "slot": country.slot, "name": country.name })).collect()).unwrap_or_default();
    let text = serde_json::to_string_pretty(&json!({ "views": views, "countries": countries })).map_err(|error| error.to_string())?;
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

pub fn timeline() -> Value {
    let since_start = dashboard_base::stamps::start().elapsed().as_nanos() as f64;
    let offset = imp::process_age_ns().map(|age| age as f64 - since_start);
    let stamps: Vec<Value> = dashboard_base::stamps::taken()
        .iter()
        .map(|stamp| {
            json!({
                "name": stamp.name,
                "msFromMain": round(stamp.at_ns as f64 / 1e6),
                "msFromProcessStart": offset.map(|offset| round((offset + stamp.at_ns as f64) / 1e6)),
                "tookMs": (stamp.took_ns > 0).then(|| round(stamp.took_ns as f64 / 1e6)),
                "threadCpuMs": (stamp.took_ns > 0).then(|| round(stamp.cpu_ns as f64 / 1e6)),
                "thread": stamp.thread,
            })
        })
        .collect();
    json!({ "mainMsFromProcessStart": offset.map(|offset| round(offset / 1e6)), "stamps": stamps })
}



#[cfg(windows)]
mod imp {

    use windows_sys::Win32::Foundation::{FILETIME};
    use windows_sys::Win32::System::Threading::{GetProcessTimes, GetSystemTimes, };


    fn ns(time: FILETIME) -> u64 {
        ((u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)) * 100
    }

    const ZERO: FILETIME = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };


    pub(crate) fn process_age_ns() -> Option<u64> {
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let mut times = [ZERO; 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: the pseudo-handle of the current process is always valid and the four out-pointers are distinct locals.
        let ok = unsafe { GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) };
        let since_1601 = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as u64 + 11_644_473_600_000_000_000;
        (ok != 0).then(|| since_1601.saturating_sub(ns(*created)))
    }

    pub fn machine() -> Option<(u64, u64)> {
        let mut times = [ZERO; 3];
        let [idle, kernel, user] = &mut times;
        // SAFETY: the three out-pointers are distinct locals.
        let ok = unsafe { GetSystemTimes(idle, kernel, user) };
        let total = ns(*kernel) + ns(*user);
        (ok != 0).then(|| (total.saturating_sub(ns(*idle)), total))
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn machine() -> Option<(u64, u64)> {
        None
    }

    pub(crate) fn process_age_ns() -> Option<u64> {
        None
    }
}
