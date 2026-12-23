use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use app_agent::{Failure, Request};
use app_state::app::{AppEvent, Location};
use app_state::country::{Followed, HeaderEvent};
use app_state::layout::{Cell, PageId, Placement};
use app_state::pages::PagesEvent;
use app_state::playback::PlaybackEvent;
use serde_json::Value;

use super::{HOVER_POINTS, JobReply, PLAYING_AT, PageInfo, Plan, Scheme, Seen, Shot, State};
use crate::agent::host::Headless;
use crate::agent::ops::{Frames, Operator, crop, crop_bounds};
use crate::measure::Standing;

const OPEN: Duration = Duration::from_secs(180);
const SETTLE: Duration = Duration::from_secs(30);
const STILL: Duration = Duration::from_secs(5);
const STILL_FRAMES: u32 = 300;
const LIST: Duration = Duration::from_secs(30);
const TIP: Duration = Duration::from_secs(2);
const CARD_FRAMES: u32 = 2;
const PAD: f32 = 6.0;
const MARGIN: f32 = 16.0;

pub(crate) fn run(op: &mut Operator<'_>, request: &Request) -> Result<Value, Failure> {
    if op.frames.window() {
        return Err(Failure::refused("widgets.window", "A `dev widgets` job runs only in the headless session `dev widgets` started for it."));
    }
    let cancel = op.cancel_flag();
    let Some(headless) = op.frames.as_headless_mut() else {
        return Err(Failure::refused("widgets.window", "A `dev widgets` job runs only in the headless session `dev widgets` started for it."));
    };
    run_headless(headless, &cancel, request)
}

fn run_headless(frames: &mut Headless, cancel: &Arc<std::sync::atomic::AtomicBool>, request: &Request) -> Result<Value, Failure> {
    let plan: Plan = serde_json::from_value(request.get("plan").cloned().unwrap_or(Value::Null)).map_err(|error| Failure::usage("args.invalid", format!("The job plan isn't readable: {error}")))?;
    let out = frames.out().join("widgets").join(plan.job.to_string());
    std::fs::create_dir_all(&out).map_err(|error| Failure::failed("write.failed", format!("{}: {error}", out.display())))?;
    let writer = app_capture::PngWriter::new(2);
    let tx = writer.sender();
    let reply = run_plan(frames, cancel, &plan, &out, tx.as_ref(), None, false);
    drop(tx);
    let errors = writer.finish();
    let mut reply = reply?;
    if !errors.is_empty() {
        for shot in &mut reply.files {
            if let Some(path) = &shot.path
                && let Some(why) = errors.get(path)
            {
                shot.path = None;
                shot.size = None;
                shot.reason = Some(format!("its picture couldn't be written: {why}"));
            }
        }
    }
    serde_json::to_value(reply).map_err(|error| Failure::internal(error.to_string()))
}

pub(super) struct DirectOut<'a> {
    pub(super) root: &'a Path,
    pub(super) page: &'a PageInfo,
    pub(super) label: Option<&'a str>,
    pub(super) scheme: Scheme,
}

impl DirectOut<'_> {
    pub(super) fn path_for(&self, seen: &Seen, state: State, frame: Option<&str>) -> PathBuf {
        let known = self.page.widgets.iter().any(|widget| widget.placement == seen.placement);
        let title = if known { None } else { Some(seen.title.as_str()) };
        let name = super::file(state, frame, self.label, self.scheme);
        self.root.join(super::relative_for(self.page, seen.placement, title, &name))
    }
}

pub(super) struct PlanOutcome {
    pub(super) reply: Option<JobReply>,
    pub(super) error: Option<String>,
}

pub(super) fn run_plan(
    frames: &mut Headless,
    cancel: &Arc<std::sync::atomic::AtomicBool>,
    plan: &Plan,
    out: &Path,
    png: Option<&app_capture::PngSender>,
    direct: Option<&DirectOut<'_>>,
    skip_playing_reseek: bool,
) -> Result<JobReply, Failure> {
    let was_drawing = frames.drawing();
    frames.set_drawing(false);
    let mut job = Job { frames, cancel, plan, out: out.to_path_buf(), png, direct, skip_playing_reseek, files: Vec::new(), moving: false, pictured_ok: true, patience: SETTLE, still_country: None };
    let result = job.prepare().and_then(|()| job.shoot());
    job.frames.set_drawing(was_drawing);
    result
}

pub(super) fn run_plan_partial(
    frames: &mut Headless,
    cancel: &Arc<std::sync::atomic::AtomicBool>,
    plan: &Plan,
    out: &Path,
    png: Option<&app_capture::PngSender>,
    direct: Option<&DirectOut<'_>>,
    skip_playing_reseek: bool,
) -> PlanOutcome {
    let was_drawing = frames.drawing();
    frames.set_drawing(false);
    let mut job = Job { frames, cancel, plan, out: out.to_path_buf(), png, direct, skip_playing_reseek, files: Vec::new(), moving: false, pictured_ok: true, patience: SETTLE, still_country: None };
    let result = job.prepare().and_then(|()| job.shoot());
    let partial = if result.is_err() && !job.files.is_empty() {
        Some(job.build_reply(job.seen().into_iter().map(|(_, widget, _)| widget).collect()))
    } else {
        None
    };
    job.frames.set_drawing(was_drawing);
    match result {
        Ok(reply) => PlanOutcome { reply: Some(reply), error: None },
        Err(failure) => PlanOutcome { reply: partial, error: Some(failure.message) },
    }
}

struct Job<'a> {
    frames: &'a mut Headless,
    cancel: &'a Arc<std::sync::atomic::AtomicBool>,
    plan: &'a Plan,
    out: PathBuf,
    png: Option<&'a app_capture::PngSender>,
    direct: Option<&'a DirectOut<'a>>,
    skip_playing_reseek: bool,
    files: Vec<Shot>,
    moving: bool,
    pictured_ok: bool,
    patience: Duration,
    still_country: Option<String>,
}

fn cells(placements: &[Placement]) -> BTreeMap<u32, Cell> {
    placements.iter().map(|placement| (placement.id.0, placement.cell)).collect()
}

impl Job<'_> {
    fn step(&mut self, dt: f64, app: Vec<AppEvent>, events: Vec<egui::Event>) -> Result<(), Failure> {
        if self.cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err(crate::agent::cancelled());
        }
        self.frames.turn(dt, app, events).map_err(|why| Failure::failed("gpu.lost", why))?;
        if self.cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err(crate::agent::cancelled());
        }
        Ok(())
    }

    fn draw_once(&mut self) -> Result<(), Failure> {
        if self.cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err(crate::agent::cancelled());
        }
        self.frames.draw_once().map_err(|why| Failure::failed("gpu.lost", why))?;
        if self.cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err(crate::agent::cancelled());
        }
        Ok(())
    }

    fn breathe(&self) {
        self.frames.wait_wake(Duration::from_millis(5));
    }

    fn turn(&mut self, app: Vec<AppEvent>) -> Result<(), Failure> {
        self.step(0.0, app, Vec::new())
    }

    fn until(&mut self, within: Duration, mut met: impl FnMut(&crate::shell::Shell) -> bool) -> Result<bool, Failure> {
        let deadline = Instant::now() + within;
        loop {
            if met(self.frames.view()) {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            self.step(1.0 / 60.0, vec![AppEvent::Tick(0.0)], Vec::new())?;
            self.breathe();
        }
    }

    fn is_pictured(&self) -> bool {
        let shell = self.frames.view();
        if shell.app.campaigns().shown().is_none() {
            return true;
        }
        let Some(sample) = crate::measure::playhead(shell) else { return false };
        let hour = sample.hour();
        let census = crate::measure::census(shell, |shown| shown == hour);
        let mut pictured = census.visible() > 0 && census.pending() == 0;
        if shell.app.page() == Location::Map && shell.map.loading() {
            pictured = false;
        }
        pictured
    }

    fn opened_role(&mut self, path: &PathBuf, deadline: Instant) -> Result<(), Failure> {
        use app_state::session::Campaign;
        let interrupted = || Failure::failed("recording.unreadable", format!("Opening {} was interrupted.", path.display()));
        let role = self.frames.view().app.campaigns().holding(path).ok_or_else(interrupted)?;
        loop {
            let app = &self.frames.view().app;
            let campaigns = app.campaigns();
            let slot = campaigns.slot(role).filter(|slot| slot.path() == Some(path)).ok_or_else(interrupted)?;
            match slot.state() {
                Campaign::Failed { why, .. } => return Err(crate::data::open_failure(path, why, crate::data::Unopened::of_file(path))),
                Campaign::Open { .. } if campaigns.shown_role() == Some(role) && app.sample().is_some() => return Ok(()),
                Campaign::Opening { .. } => {}
                _ => return Err(interrupted()),
            }
            if Instant::now() > deadline {
                return Err(Failure::timeout(format!("{} didn't open within the timeout.", path.display())));
            }
            self.step(1.0 / 60.0, Vec::new(), Vec::new())?;
            self.breathe();
        }
    }

    fn prepare(&mut self) -> Result<(), Failure> {
        let plan = self.plan;
        let [w, h] = plan.size;
        if self.frames.size() != [w, h] || self.frames.scale() != plan.scale {
            self.frames.resize([w, h], Some(plan.scale)).map_err(|why| Failure::failed("gpu.lost", why))?;
        }
        self.open()?;
        let want = match plan.scheme {
            Scheme::Dark => app_state::settings::Scheme::Dark,
            Scheme::Light => app_state::settings::Scheme::Light,
        };
        if self.frames.view().app.settings().value().appearance.scheme != want {
            let event = crate::script::scheme(self.frames.view(), want);
            self.turn(vec![event])?;
        }
        let page = PageId(plan.page.clone());
        let app = &self.frames.view().app;
        if app.pages().document().page(&page).is_none() {
            return Err(Failure::usage("page.unknown", format!("The session has no page {:?}.", plan.page)));
        }
        let mut events = Vec::new();
        if app.location() != Location::Analytics || app.pages().shown() != &page {
            events.extend([AppEvent::Go(Location::Analytics), AppEvent::Pages(PagesEvent::Show(page.clone()))]);
        }
        if app.sample().is_some_and(|sample| sample.playing) {
            events.push(AppEvent::Playback(PlaybackEvent::Pause));
        }
        if app.sample().map(|sample| sample.hour()) != Some(plan.hour) {
            events.push(AppEvent::Playback(PlaybackEvent::Seek(plan.hour)));
        }
        if !events.is_empty() {
            self.turn(events)?;
        }
        self.country()?;
        self.layout(&page)
    }

    fn open(&mut self) -> Result<(), Failure> {
        let plan = self.plan;
        let shown = self.frames.view().app.campaigns().shown().map(|(recording, branch)| (recording.path.clone(), branch.id));
        if shown.as_ref().is_some_and(|(path, id)| *path == plan.recording && plan.branch.is_none_or(|branch| branch == *id)) {
            return Ok(());
        }
        let guard = plan.guard.clone();
        self.frames.shell().guard_agent_open(plan.recording.clone(), Arc::new(move |folder: &Path| !guard.iter().any(|kept| crate::publish::overlaps(folder, kept))));
        let launch = app_state::app::Launch { recording: plan.recording.clone(), joins: Default::default(), branch: plan.branch, hour: Some(plan.hour), camera: None };
        self.turn(vec![AppEvent::Launch(Box::new(launch))])?;
        self.opened_role(&plan.recording, Instant::now() + OPEN)?;
        let shown = self.frames.view().app.campaigns().shown().map(|(_, branch)| branch.id);
        if let Some(branch) = plan.branch
            && shown != Some(branch)
        {
            return Err(Failure::usage("branch.unknown", format!("The recording holds no history {branch}.")));
        }
        Ok(())
    }

    fn country(&mut self) -> Result<(), Failure> {
        let role = self.frames.view().app.campaigns().shown_role().ok_or_else(|| Failure::internal("no recording is shown"))?;
        let Some(tag) = self.plan.country.clone() else {
            if !matches!(self.frames.view().app.followed(role), Followed::Player) {
                self.turn(vec![AppEvent::Header(role, HeaderEvent::Follow)])?;
            }
            return Ok(());
        };
        if matches!(self.frames.view().app.followed(role), Followed::Country { tag: shown, .. } if shown.eq_ignore_ascii_case(&tag)) {
            return Ok(());
        }
        let hour = self.plan.hour;
        let mut found = None;
        let listed = self.until(LIST, |shell| match shell.countries_shown() {
            Some(((_, list), at)) if at == hour => {
                found = list.iter().find(|country| country.tag.eq_ignore_ascii_case(&tag)).map(|country| (country.tag.clone(), country.slot));
                true
            }
            _ => false,
        })?;
        let date = crate::data::date(hour).unwrap_or_else(|| hour.to_string());
        if !listed {
            return Err(Failure::timeout(format!("The header's country list for {date} didn't load within {} s.", LIST.as_secs())));
        }
        let (tag, slot) = found.ok_or_else(|| Failure::usage("country.unknown", format!("{tag} isn't among the header's countries at {date}.")))?;
        self.turn(vec![AppEvent::Header(role, HeaderEvent::Pick { tag: tag.clone(), slot })])?;
        self.until(LIST, |shell| !shell.app.header_choosing(role))?;
        if !matches!(self.frames.view().app.followed(role), Followed::Country { tag: shown, .. } if shown == tag) {
            return Err(Failure::failed("country.notChosen", format!("The header didn't take {tag} at {date}.")));
        }
        Ok(())
    }

    fn layout(&mut self, page: &PageId) -> Result<(), Failure> {
        let app = &self.frames.view().app;
        let pages = app.pages();
        let placements = pages.placements_of(page).unwrap_or_default().to_vec();
        let target = if self.plan.least {
            super::least_layout(&placements, app.page_room().across(), |placement| pages.catalogue().least_rows(&placement.view))
        } else {
            pages.catalogue().defaults(page)
        };
        if cells(&placements) == cells(&target) {
            return Ok(());
        }
        let events = if self.plan.least { super::arranging(&target) } else { vec![PagesEvent::Edit, PagesEvent::Reset, PagesEvent::Done] };
        self.turn(events.into_iter().map(AppEvent::Pages).collect())?;
        let app = &self.frames.view().app;
        let now = if self.plan.least {
            cells(&app.pages().fitted(app.page_room()))
        } else {
            app.pages().placements_of(page).map(cells).unwrap_or_default()
        };
        if now != cells(&target) {
            let what = if self.plan.least { "every widget at its least size" } else { "its default layout" };
            return Err(Failure::failed("widgets.layout", format!("Page {} didn't take {what}.", page.0)));
        }
        Ok(())
    }

    fn fit(&mut self) -> Result<bool, Failure> {
        let base = self.plan.size;
        self.frames.shell().chrome.scroll_to(0.0);
        let mut resized = false;
        for _ in 0..4 {
            self.turn(Vec::new())?;
            let shell = self.frames.view();
            let most = shell.gpu().device().limits().max_texture_dimension_2d;
            let area = shell.points(shell.dashboard_area());
            let bottom = shell.dashboard.widgets().iter().filter(|widget| !widget.excluded).map(|widget| shell.points(widget.rect).max.y).fold(area.min.y, f32::max);
            let [w, h] = self.frames.size();
            let wanted = ((h as f32 + (bottom + MARGIN - area.max.y) * shell.pixels_per_point).ceil() as u32).max(base[1]).min(most);
            if wanted == h {
                break;
            }
            self.frames.resize([w, wanted], None).map_err(|why| Failure::failed("gpu.lost", why))?;
            resized = true;
        }
        Ok(resized)
    }

    fn pictured(&mut self) -> Result<bool, Failure> {
        self.turn(Vec::new())?;
        let deadline = Instant::now() + self.patience;
        while !self.is_pictured() && Instant::now() < deadline {
            self.step(1.0 / 60.0, vec![AppEvent::Tick(0.0)], Vec::new())?;
            self.breathe();
        }
        let pictured = self.is_pictured();
        self.still()?;
        Ok(pictured)
    }

    fn widget_pictured(&mut self, placement: u32) -> Result<(), Failure> {
        self.turn(Vec::new())?;
        let hour = self.plan.hour;
        let mut expanded_frames = 0_u32;
        let deadline = Instant::now() + self.patience;
        loop {
            let shell = self.frames.view();
            let census = crate::measure::census(shell, |shown| shown == hour);
            let main_ok = census.widgets.iter().any(|(at, standing)| shell.dashboard.widgets().get(*at).is_some_and(|widget| widget.placement.0 == placement) && standing.settled());
            let stack_pending = census
                .widgets
                .iter()
                .any(|(at, standing)| shell.dashboard.widgets().get(*at).is_some_and(|widget| crate::dashboard::stack_owner(widget.placement).is_some_and(|owner| owner.0 == placement)) && !standing.settled());
            let expanding = shell.app.expanded().is_some() && !shell.still() && expanded_frames < 30 && shell.in_flight() == 0 && !shell.dashboard.waiting();
            if main_ok && !stack_pending && !expanding {
                break;
            }
            if Instant::now() >= deadline {
                break;
            }
            self.step(1.0 / 60.0, vec![AppEvent::Tick(0.0)], Vec::new())?;
            if expanding {
                expanded_frames += 1;
            } else {
                self.breathe();
            }
        }
        self.still()
    }

    fn still(&mut self) -> Result<(), Failure> {
        let deadline = Instant::now() + STILL;
        let mut virtual_frames = 0_u32;
        loop {
            let shell = self.frames.view();
            if shell.still() {
                self.moving = false;
                return Ok(());
            }
            let busy = shell.awaits_art() || self.pictured_ok && (shell.in_flight() > 0 || shell.dashboard.waiting());
            if Instant::now() >= deadline || (!busy && virtual_frames >= STILL_FRAMES) {
                self.moving = true;
                return Ok(());
            }
            self.step(1.0 / 60.0, vec![AppEvent::Tick(0.0)], Vec::new())?;
            if busy {
                self.breathe();
            } else {
                virtual_frames += 1;
            }
        }
    }

    fn seen(&self) -> Vec<(usize, Seen, egui::Rect)> {
        let shell = self.frames.view();
        let pages = shell.app.pages();
        shell
            .dashboard
            .widgets()
            .iter()
            .enumerate()
            .filter(|(_, widget)| !widget.excluded && (self.plan.placements.is_empty() || self.plan.placements.contains(&widget.placement.0)))
            .map(|(at, widget)| {
                let view = pages.placement(widget.placement).map(|placement| placement.view.clone());
                let (kind, view) = view.map_or_else(|| (String::new(), widget.name.clone()), |view| (view.kind, view.view));
                let seen = Seen { placement: widget.placement.0, title: widget.title.clone(), kind, view };
                (at, seen, shell.points(shell.dashboard.shown_rect(widget)))
            })
            .collect()
    }

    fn standings(&self, hour: Option<i32>) -> BTreeMap<u32, (Standing, String, Option<String>)> {
        let shell = self.frames.view();
        let census = crate::measure::census(shell, |shown| hour.is_none_or(|hour| shown == hour));
        census
            .widgets
            .into_iter()
            .filter_map(|(at, standing)| {
                let widget = shell.dashboard.widgets().get(at)?;
                let body = shell.dashboard.body(at);
                let failed = match body {
                    Some(widget_core::Body::Failed { failure, .. }) => Some(failure.reason.clone().unwrap_or_else(|| failure.detail.clone())),
                    _ => None,
                };
                Some((widget.placement.0, (standing, body.map_or("absent", |body| body.kind().name()).to_owned(), failed)))
            })
            .collect()
    }

    fn frame(&mut self) -> Result<app_capture::Shot, Failure> {
        self.draw_once()?;
        self.frames.shot().map_err(|why| Failure::failed("gpu.lost", why))
    }

    fn emit(&self, shot: app_capture::Shot, seen: &Seen, state: State, frame: Option<&str>) -> Result<(PathBuf, [u32; 2]), Failure> {
        let size = [shot.width, shot.height];
        let path = match self.direct {
            Some(direct) => direct.path_for(seen, state, frame),
            None => self.out.join(format!("{}-{}{}.png", seen.placement, state.name(), frame.map(|frame| format!("-{frame}")).unwrap_or_default())),
        };
        if let Some(tx) = self.png {
            tx.send(path.clone(), shot).map_err(|why| Failure::failed("write.failed", why))?;
        } else {
            let mut bytes = Vec::new();
            shot.png_fast_into(&mut bytes).map_err(|error| Failure::failed("write.failed", error.to_string()))?;
            app_capture::write_atomic(&path, &bytes).map_err(|why| Failure::failed("write.failed", why))?;
        }
        Ok((path, size))
    }

    #[expect(clippy::too_many_arguments, reason = "one picture's facts, as the reply records them")]
    fn keep(&mut self, shot: &app_capture::Shot, region: Option<egui::Rect>, seen: &Seen, state: State, frame: Option<&str>, judged: Option<&(Standing, String, Option<String>)>, still: bool, card: Option<bool>, country: Option<String>) -> Result<(), Failure> {
        let ppp = self.frames.view().pixels_per_point;
        let [w, h] = self.frames.size();
        let whole = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32 / ppp, h as f32 / ppp));
        let inside = region.map(|rect| rect.expand(PAD).intersect(whole));
        let off = region.is_some_and(|rect| !whole.contains_rect(rect));
        let (standing, body, reason) = match judged {
            Some((standing, body, failed)) => (standing.name().to_owned(), body.clone(), super::unpictured(*standing, failed.as_deref(), still)),
            None => ("absent".to_owned(), "absent".to_owned(), Some("it wasn't on the page when pictured".to_owned())),
        };
        let reason = off
            .then(|| format!("part of it lay outside the {w}x{h} frame"))
            .or(reason)
            .or_else(|| (still && self.moving).then(|| format!("the page was still moving {} s later", STILL.as_secs())));
        let written = match inside {
            Some(rect) if !rect.is_positive() => None,
            Some(rect) => Some(self.emit(crop(shot, [rect.min.x, rect.min.y, rect.max.x, rect.max.y], ppp)?, seen, state, frame)?),
            None => Some(self.emit(shot.clone(), seen, state, frame)?),
        };
        let hour = (!still).then(|| self.frames.view().app.sample().map(|sample| sample.hour())).flatten();
        let (path, size) = written.unzip();
        self.files.push(Shot { placement: seen.placement, state, frame: frame.map(str::to_owned), path, size, standing, body, reason, card, hour, country });
        Ok(())
    }

    #[expect(clippy::too_many_arguments, reason = "one region picture's facts, as the reply records them")]
    fn keep_direct(&mut self, shot: Option<app_capture::Shot>, off: bool, seen: &Seen, state: State, frame: Option<&str>, judged: Option<&(Standing, String, Option<String>)>, still: bool, card: Option<bool>, country: Option<String>) -> Result<(), Failure> {
        let [w, h] = self.frames.size();
        let (standing, body, reason) = match judged {
            Some((standing, body, failed)) => (standing.name().to_owned(), body.clone(), super::unpictured(*standing, failed.as_deref(), still)),
            None => ("absent".to_owned(), "absent".to_owned(), Some("it wasn't on the page when pictured".to_owned())),
        };
        let reason = off
            .then(|| format!("part of it lay outside the {w}x{h} frame"))
            .or(reason)
            .or_else(|| (still && self.moving).then(|| format!("the page was still moving {} s later", STILL.as_secs())));
        let written = match shot {
            Some(shot) => Some(self.emit(shot, seen, state, frame)?),
            None => None,
        };
        let hour = (!still).then(|| self.frames.view().app.sample().map(|sample| sample.hour())).flatten();
        let (path, size) = written.unzip();
        self.files.push(Shot { placement: seen.placement, state, frame: frame.map(str::to_owned), path, size, standing, body, reason, card, hour, country });
        Ok(())
    }

    fn card(&self) -> Option<egui::Rect> {
        let shell = self.frames.view();
        let shown = shell.dashboard.tooltips().len();
        let context = shell.chrome.context();
        (0..shown).find_map(|at| {
            let id = app_base::chrome_host::tooltip_id(at);
            let layer = egui::LayerId::new(egui::Order::Tooltip, id);
            context.memory(|memory| memory.areas().visible_last_frame(&layer).then(|| memory.area_rect(id)).flatten())
        })
    }

    fn build_reply(&mut self, widgets: Vec<Seen>) -> JobReply {
        let pages = self.frames.view().app.pages();
        let page = pages.document().page(&PageId(self.plan.page.clone())).map(|page| pages.label(page).to_owned()).unwrap_or_default();
        let country = self.still_country.clone();
        JobReply { page_title: page, country, frame: self.frames.size(), widgets, files: std::mem::take(&mut self.files) }
    }

    fn restore_expanded(&mut self) -> Result<(), Failure> {
        if self.frames.view().app.expanded().is_some() {
            self.turn(vec![AppEvent::Expand(app_state::frame::Expand::Restore)])?;
            self.still()?;
        }
        Ok(())
    }

    fn shoot(&mut self) -> Result<JobReply, Failure> {
        let plan = self.plan;
        self.restore_expanded()?;
        let needs_tall = plan.states.iter().any(|state| !matches!(state, State::Expanded));
        if needs_tall {
            self.fit()?;
        }
        let mut pictured = self.pictured()?;
        if needs_tall && self.fit()? {
            pictured = self.pictured()?;
        }
        if !pictured {
            self.pictured_ok = false;
            self.patience = STILL;
        }
        if self.frames.view().needs_countries_table() {
            self.until(TIP, |shell| !shell.needs_countries_table())?;
        }
        self.still_country = self.country_at(Some(self.plan.hour));
        let seen = self.seen();
        if plan.states.iter().any(|state| matches!(state, State::Default | State::Compact)) {
            self.page(&seen)?;
        }
        if plan.states.contains(&State::Hover) {
            self.hover(&seen)?;
        }
        let has_expanded = plan.states.contains(&State::Expanded);
        if has_expanded {
            self.expanded(&seen)?;
        }
        if plan.states.contains(&State::Playing) {
            if has_expanded {
                self.still()?;
                self.fit()?;
                let mut pictured = self.pictured()?;
                if self.fit()? {
                    pictured = self.pictured()?;
                }
                if !pictured {
                    self.pictured_ok = false;
                    self.patience = STILL;
                }
            }
            let play_seen = if has_expanded { self.seen() } else { seen.clone() };
            self.playing(&play_seen)?;
        }
        let widgets = seen.into_iter().map(|(_, widget, _)| widget).collect();
        Ok(self.build_reply(widgets))
    }

    fn page(&mut self, seen: &[(usize, Seen, egui::Rect)]) -> Result<(), Failure> {
        let shot = self.frame()?;
        let judged = self.standings(Some(self.plan.hour));
        let country = self.still_country.clone();
        let state = if self.plan.least { State::Compact } else { State::Default };
        for (_, widget, rect) in seen {
            self.keep(&shot, Some(*rect), widget, state, None, judged.get(&widget.placement), true, None, country.clone())?;
        }
        Ok(())
    }

    fn hover(&mut self, seen: &[(usize, Seen, egui::Rect)]) -> Result<(), Failure> {
        let ppp = self.frames.view().pixels_per_point;
        let [w, h] = self.frames.size();
        let whole = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32 / ppp, h as f32 / ppp));
        for (at, widget, rect) in seen {
            for (name, [fx, fy]) in HOVER_POINTS.iter().take(self.plan.hovers) {
                let point = rect.min + egui::vec2(rect.width() * fx, rect.height() * fy);
                self.step(0.0, Vec::new(), vec![egui::Event::PointerMoved(point)])?;
                let at = *at;
                let has_tip = |shell: &crate::shell::Shell| shell.dashboard.tooltips().iter().any(|(tipped, tip)| *tipped == at && tip.adds());
                let mut tipped = has_tip(self.frames.view());
                if !tipped && self.pictured_ok {
                    let shell = self.frames.view();
                    if shell.in_flight() > 0 || shell.dashboard.waiting() {
                        self.until(TIP, |shell| has_tip(shell) || (shell.in_flight() == 0 && !shell.dashboard.waiting()))?;
                        tipped = has_tip(self.frames.view());
                    }
                }
                if tipped {
                    if self.pictured_ok && self.frames.view().in_flight() > 0 {
                        self.until(TIP, |shell| shell.in_flight() == 0)?;
                    }
                    for _ in 0..CARD_FRAMES {
                        self.step(1.0 / 30.0, Vec::new(), Vec::new())?;
                    }
                }
                self.still()?;
                self.draw_once()?;
                let card = self.card();
                let region = card.map_or(*rect, |card| rect.union(card));
                let inside = region.expand(PAD).intersect(whole);
                let off = !whole.contains_rect(region);
                let shot = if inside.is_positive() {
                    let clip = crop_bounds([w, h], [inside.min.x, inside.min.y, inside.max.x, inside.max.y], ppp)?;
                    Some(self.frames.shot_region(clip).map_err(|why| Failure::failed("gpu.lost", why))?)
                } else {
                    None
                };
                let judged = self.standings(Some(self.plan.hour));
                let country = self.still_country.clone();
                self.keep_direct(shot, off, widget, State::Hover, Some(name), judged.get(&widget.placement), true, Some(card.is_some()), country)?;
            }
        }
        self.step(0.0, Vec::new(), vec![egui::Event::PointerMoved(egui::Pos2::ZERO), egui::Event::PointerGone])?;
        self.step(1.0 / 60.0, Vec::new(), Vec::new())?;
        self.still()
    }

    fn playing(&mut self, seen: &[(usize, Seen, egui::Rect)]) -> Result<(), Failure> {
        self.turn(vec![AppEvent::Playback(PlaybackEvent::Play)])?;
        for (name, seconds) in PLAYING_AT {
            let until = Instant::now() + Duration::from_secs_f64(seconds);
            let mut last = Instant::now();
            while Instant::now() < until {
                self.breathe();
                let now = Instant::now();
                self.step((now - last).as_secs_f64(), Vec::new(), Vec::new())?;
                last = now;
            }
            let shot = self.frame()?;
            let playhead = self.frames.view().app.sample().map(|sample| sample.hour());
            let country = self.country_at(playhead);
            let judged = self.standings(playhead);
            for (_, widget, rect) in seen {
                self.keep(&shot, Some(*rect), widget, State::Playing, Some(name), judged.get(&widget.placement), false, None, country.clone())?;
            }
        }
        if self.skip_playing_reseek {
            self.turn(vec![AppEvent::Playback(PlaybackEvent::Pause)])
        } else {
            self.turn(vec![AppEvent::Playback(PlaybackEvent::Pause), AppEvent::Playback(PlaybackEvent::Seek(self.plan.hour))])?;
            self.pictured().map(drop)
        }
    }

    fn expanded(&mut self, seen: &[(usize, Seen, egui::Rect)]) -> Result<(), Failure> {
        if self.frames.size() != self.plan.size {
            self.frames.resize(self.plan.size, None).map_err(|why| Failure::failed("gpu.lost", why))?;
        }
        self.step(0.0, Vec::new(), vec![egui::Event::PointerMoved(egui::Pos2::ZERO), egui::Event::PointerGone])?;
        let outcome = (|| -> Result<(), Failure> {
            for (_, widget, _) in seen {
                let placement = app_state::layout::PlacementId(widget.placement);
                self.turn(vec![AppEvent::Expand(app_state::frame::Expand::Toggle(placement))])?;
                self.widget_pictured(widget.placement)?;
                let expanded = self.frames.view().app.expanded() == Some(placement);
                let shot = self.frame()?;
                let judged = self.standings(Some(self.plan.hour)).remove(&widget.placement).filter(|_| expanded);
                let country = self.still_country.clone();
                self.keep_direct(Some(shot), false, widget, State::Expanded, None, judged.as_ref(), true, None, country)?;
                if expanded {
                    self.turn(vec![AppEvent::Expand(app_state::frame::Expand::Restore)])?;
                } else if let Some(last) = self.files.last_mut() {
                    last.reason = Some("it didn't expand".to_owned());
                }
            }
            Ok(())
        })();
        let restored = self.restore_expanded();
        match (outcome, restored) {
            (Err(err), _) => Err(err),
            (Ok(()), Err(err)) => Err(err),
            (Ok(()), Ok(())) => self.still(),
        }
    }

    fn country_at(&self, hour: Option<i32>) -> Option<String> {
        let hour = hour?;
        self.frames.view().player_country_at(hour)
    }
}
