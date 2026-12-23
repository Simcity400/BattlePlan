use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use app_state::details::{Area, DetailId, Details, Fit, Origin, Owner, Read, ReadKey, Reads, Shown, Ticket, Window};
use app_state::settings::DossierColumns;
use game_model::leader_career::KIND_NAVY;
use app_state::layout::{Countries, OptionValue, Placement, PlacementId, Reads as LayoutReads, TimeMode, ViewRef};
use app_state::pages::Pages;
use app_state::session::{Branch, Recording};
use content_reader_layers::parallel;
use dashboard_live::live::{Ask, Generation, Live, Refusal, WindowAsk};
use native_land::detail::leaders::{
    AssignmentEntry, CommanderDossier, ExperienceRead, ServiceStartRead, TrainingRead, build_dossier,
};
use native_land::leader_career::LEADER_CAREER;
use native_land::leader_choices::LEADER_CHOICES;
use native_land::leader_commands::{LEADER_COMMAND_NAMES, LEADER_COMMANDS};
use scene_marks::{Build, Fades, Key, Rect, Scene, TextMeasure};
use scene_render::{Layer, Placement as RenderPlacement, Renderer, WidgetId};
use scene_style::{FamilyStyles, Tokens};
use widget_data::art::ArtAtlas;
use widget_data::date::format_day;
use widget_data::format::format_shown;
use crate::missing::{BUSY, BLANK_VALUE};
use widget_data::{Fixed, Format, TextValue, Value};

use super::host::pixels;
use super::windows::{clip_of, points, seen, topmost};
use super::{Census, Spec};
use app_kit::draw_pass::PixelClip;

pub const DETAIL: &str = native_land::detail::leaders::DETAIL;
pub const TITLE: &str = "General Career";
pub(crate) const NAVY_TITLE: &str = "Admiral Career";
pub const SIZE: (f32, f32) = (560.0, 820.0);
pub const TWO_SIZE: (f32, f32) = (900.0, 640.0);
pub(crate) const SPEC: Spec = Spec { endpoint: DETAIL, size: SIZE, fit: Fit::Anchored, pauses: false };


pub const SETTINGS_NAME: &str = "Window Settings";
pub const PIN_NAME: &str = "Add Widget";
pub const CLOSE_NAME: &str = "Close";
pub const PREV_NAME: &str = "Previous Commander";
pub const NEXT_NAME: &str = "Next Commander";
pub const TRY_AGAIN: &str = "Try Again";
pub const COLUMNS: &str = "Columns";
pub const ONE: &str = "One";
pub const TWO: &str = "Two";
pub const TRAITS: &str = "Traits";
pub const TRAIT_EXPERIENCE: &str = "Trait Experience";
pub const SERVICE: &str = "Service";
pub const IN_SERVICE: &str = "In Service";
pub const COMMAND: &str = "Command";
pub const COMMANDING_SINCE: &str = "Commanding Since";
pub const EARLIER_COMMAND: &str = "Earlier Command";
pub const NO_COMMAND: &str = "None";
pub const NO_TRAITS: &str = "None";
pub const NO_TRAINING: &str = "None";
pub const EXPERIENCE: &str = "Experience";
pub const BATTLES: &str = "Battles";
pub const WON: &str = "Won";
pub const LOST: &str = "Lost";
pub const SKILL: &str = "Skill";
pub const COMMANDER: &str = "Commander";
pub const RANK: &str = "Rank";
pub const COUNTRY: &str = "Country";
pub const STATUS: &str = "Status";
pub const PORTRAIT: &str = "Portrait";

pub const READING_DOSSIER: &str = BUSY;
pub const OUTSIDE_BRANCH: &str = "This date is outside the shown history.";
pub(crate) const NOT_ANSWERED: &str = "The recording’s reader gave no answer for this commander; try again.";
pub const PIN_NO_CAMPAIGN: &str = "Open a campaign first: there is no recorded history to pin.";
pub const PIN_HISTORY_CHANGED: &str = "The campaign history changed, so this commander cannot be pinned.";
pub const PIN_NO_REFERENCE: &str = "That commander has no recorded reference to pin.";
pub(crate) const PIN_EMPTY_HISTORY: &str = "This history holds no recorded hours, so there is nothing to pin.";
pub const PIN_OUTSIDE_HISTORY: &str = "This time is outside the recorded history, so there is nothing to pin.";
pub const PIN_UNRECORDED_TIME: &str = "This time is not recorded, so there is nothing to pin.";
pub const PIN_NO_WIDGET: &str = "The source widget is no longer on this layout, so this commander cannot be pinned below it.";
pub const PIN_NOT_FROM_WIDGET: &str = "Open this dossier from a Generals or Admirals widget to pin it to the layout.";
pub const PINNED_NOTICE: &str = "Pinned General career below the table.";

const CAREER_KIND: &str = "general-career";
const CAREER_VIEW: &str = "timeline";
const LEADER_OPTION_NAME: &str = "leader";
const DESCRIPTOR_NAME: &str = "land.leader-dossier";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Fold {
    Traits,
    Training,
    Service,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Menu {
    Gear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Title,
    Prev,
    Next,
    Pin,
    Gear,
    Columns(DossierColumns),
    Fold(Fold),
    Close,
    Retry,
    Body,
}

impl Hit {
    pub fn presses(self) -> bool {
        !matches!(self, Hit::Title | Hit::Body)
    }
}

pub fn key(hit: Hit) -> Key {
    match hit {
        Hit::Title => Key::of("leader dossier title"),
        Hit::Prev => Key::of("leader dossier prev"),
        Hit::Next => Key::of("leader dossier next"),
        Hit::Pin => Key::of("leader dossier pin"),
        Hit::Gear => Key::of("leader dossier gear"),
        Hit::Columns(columns) => Key::of(("leader dossier columns", columns as u8)),
        Hit::Fold(fold) => Key::of(("leader dossier fold", fold as u8)),
        Hit::Close => Key::of("leader dossier close"),
        Hit::Retry => Key::of("leader dossier retry"),
        Hit::Body => Key::of("leader dossier body"),
    }
}

const FOCUS_ORDER: [Hit; 12] = [
    Hit::Prev,
    Hit::Next,
    Hit::Pin,
    Hit::Gear,
    Hit::Columns(DossierColumns::One),
    Hit::Columns(DossierColumns::Two),
    Hit::Close,
    Hit::Retry,
    Hit::Fold(Fold::Traits),
    Hit::Fold(Fold::Training),
    Hit::Fold(Fold::Service),
    Hit::Title,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinPlan {
    pub source: PlacementId,
    pub view: ViewRef,
    pub leader: String,
    pub time: TimeMode,
    pub countries: Countries,
    pub zoom: u16,
    pub reads: LayoutReads,
}

pub fn plan_pin(
    subject: &str,
    following: bool,
    hour: i32,
    from: Origin,
    window_shown: Option<&Shown>,
    active_shown: Option<(&Recording, &Branch)>,
    pages: &Pages,
) -> Result<PinPlan, String> {
    let trimmed = subject.trim();
    if trimmed.is_empty() || trimmed.parse::<u64>().is_err() {
        return Err(PIN_NO_REFERENCE.to_owned());
    }
    let Some((recording, branch)) = active_shown else {
        return Err(PIN_NO_CAMPAIGN.to_owned());
    };
    if let Some(bound) = window_shown
        && (bound.recording != recording.id || bound.revision != recording.revision || bound.branch != branch.id)
    {
        return Err(PIN_HISTORY_CHANGED.to_owned());
    }
    if branch.extent.first > branch.extent.last {
        return Err(PIN_EMPTY_HISTORY.to_owned());
    }
    if hour < branch.extent.first || hour > branch.extent.last {
        return Err(PIN_OUTSIDE_HISTORY.to_owned());
    }
    if branch.gaps.iter().any(|gap| gap.first <= hour && hour <= gap.last) {
        return Err(PIN_UNRECORDED_TIME.to_owned());
    }
    let Origin::Widget { placement: source, .. } = from else {
        return Err(PIN_NOT_FROM_WIDGET.to_owned());
    };
    let Some(source_placement) = pages.placement(source) else {
        return Err(PIN_NO_WIDGET.to_owned());
    };
    let view = ViewRef { kind: CAREER_KIND.to_owned(), view: CAREER_VIEW.to_owned() };
    if pages.catalogue().view(&view).is_none() {
        return Err(app_state::layout::not_installed(&view.kind));
    }
    let time = if following {
        TimeMode::Follow
    } else {
        TimeMode::Range { from: branch.extent.first, to: hour }
    };
    Ok(PinPlan {
        source,
        view,
        leader: trimmed.to_owned(),
        time,
        countries: source_placement.countries.clone(),
        zoom: source_placement.zoom,
        reads: source_placement.reads,
    })
}

pub fn configure_pinned(base: &Placement, plan: &PinPlan) -> Placement {
    let mut next = base.clone();
    next.options.insert(LEADER_OPTION_NAME.to_owned(), OptionValue::Row(Some(plan.leader.clone())));
    next.time = plan.time;
    next.countries = plan.countries.clone();
    next.zoom = plan.zoom;
    next.reads = plan.reads;
    next
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub id: DetailId,
    pub ticket: Ticket,
    pub subject: String,
    pub hour: i32,
    pub arrivals: u64,
}

enum TableRead {
    Ready(Arc<dataset::State>),
    Outside,
    Failed(String),
}

enum HistoryRead {
    Ready(views::Slice),
    Outside,
    Failed(String),
}

const HISTORY: views::Scope = views::Scope { trailing: None, px: 0, zoom: None, log: None };

fn refused(refusal: Refusal) -> Result<Arc<str>, TableRead> {
    match refusal {
        Refusal::Gap(gap) => Ok(gap.reason),
        Refusal::Outside { .. } => Err(TableRead::Outside),
        Refusal::Beyond { through } => Err(TableRead::Failed(format!("Hours after {through} are not recorded yet"))),
        Refusal::Refused { detail, .. } => Err(TableRead::Failed(detail.to_string())),
        Refusal::Cancelled | Refusal::Late | Refusal::Superseded => Err(TableRead::Failed(NOT_ANSWERED.to_owned())),
    }
}

const STORED: [&dataset::Descriptor; 4] = [&LEADER_CAREER, &LEADER_CHOICES, &LEADER_COMMAND_NAMES, &LEADER_COMMANDS];

pub fn groups() -> impl Iterator<Item = String> {
    STORED.iter().filter_map(|descriptor| recorder_forms::cache::group_for_instance(&descriptor.instance(descriptor.defaults())))
}

fn not_up_to_date<T>(answer: &Result<T, Refusal>) -> Option<String> {
    match answer {
        Err(Refusal::Refused { name: recorder_forms::back::NOT_CURRENT, detail }) => Some(detail.to_string()),
        _ => None,
    }
}

fn on_reader(live: &Live, hour: i32) -> Result<([TableRead; 3], HistoryRead), String> {
    let generation = Generation::new(0);
    let asks: Vec<Ask> = STORED[..3].iter().map(|descriptor| Ask { instance: descriptor.instance(descriptor.defaults()), at: live.at(hour) }).collect();
    let window = WindowAsk { instance: LEADER_COMMANDS.instance(LEADER_COMMANDS.defaults()), at: live.at(hour), scope: HISTORY };
    let (answers, history) = std::thread::scope(|scope| {
        let history = parallel::spawn(scope, || live.windows(&[window], &generation).pop());
        (live.answer(&asks, &generation), parallel::join(history))
    });
    if let Some(why) = answers.iter().find_map(not_up_to_date).or_else(|| history.as_ref().and_then(not_up_to_date)) {
        return Err(why);
    }
    let mut answers = answers.into_iter().map(|answer| match answer {
        Ok(answer) => TableRead::Ready(answer.state),
        Err(refusal) => refused(refusal).map_or_else(|read| read, |why| TableRead::Ready(Arc::new(dataset::State { missing: Some(why.into()), ..dataset::State::default() }))),
    });
    let mut next = || answers.next().unwrap_or_else(|| TableRead::Failed(NOT_ANSWERED.to_owned()));
    let tables = [next(), next(), next()];
    let history = match history {
        Some(Ok(answer)) => HistoryRead::Ready(answer.slice),
        Some(Err(refusal)) => match refused(refusal) {
            Ok(why) => HistoryRead::Failed(why.to_string()),
            Err(TableRead::Outside) => HistoryRead::Outside,
            Err(TableRead::Failed(why)) => HistoryRead::Failed(why),
            Err(TableRead::Ready(_)) => HistoryRead::Failed(NOT_ANSWERED.to_owned()),
        },
        None => HistoryRead::Failed(NOT_ANSWERED.to_owned()),
    };
    Ok((tables, history))
}

pub fn read_dossier(live: &Live, subject: &str, hour: i32) -> Read<CommanderDossier> {
    read_up_to_date(live, subject, hour).unwrap_or_else(Read::Failed)
}

pub fn read_up_to_date(live: &Live, subject: &str, hour: i32) -> Result<Read<CommanderDossier>, String> {
    let ([career_read, choices_read, names_read], commands_read) = on_reader(live, hour)?;
    let career_state = match career_read {
        TableRead::Ready(state) => state,
        TableRead::Outside => return Ok(Read::Missing(OUTSIDE_BRANCH.to_owned())),
        TableRead::Failed(why) => return Ok(Read::Failed(why)),
    };

    let choices_ref = match &choices_read {
        TableRead::Ready(state) => Some(Ok(state.as_ref())),
        TableRead::Outside => Some(Err(OUTSIDE_BRANCH)),
        TableRead::Failed(why) => Some(Err(why.as_str())),
    };
    let commands_ref = match &commands_read {
        HistoryRead::Ready(slice) => Some(Ok(slice)),
        HistoryRead::Outside => Some(Err(OUTSIDE_BRANCH)),
        HistoryRead::Failed(why) => Some(Err(why.as_str())),
    };
    let names_ref = match &names_read {
        TableRead::Ready(state) => Some(Ok(state.as_ref())),
        TableRead::Outside => Some(Err(OUTSIDE_BRANCH)),
        TableRead::Failed(why) => Some(Err(why.as_str())),
    };

    Ok(match build_dossier(subject, hour, Ok(career_state.as_ref()), choices_ref, commands_ref, names_ref) {
        Ok(dossier) => Read::Ready(Arc::new(dossier)),
        Err(why) => Read::Missing(why),
    })
}

pub struct Laid {
    pub build: Build,
    pub hits: Vec<(Rect, Hit)>,
    pub hints: Vec<(Rect, String)>,
    pub nodes: Vec<crate::access::Node>,
    pub states: Vec<crate::access::Control>,
    pub body: Rect,
    pub content_height: f32,
    pub wants: Vec<(Arc<str>, scene_marks::ArtSize)>,
}

pub struct Paint<'a> {
    pub held: &'a Held,
    pub read: Option<&'a Read<CommanderDossier>>,
    pub pin_refused: Option<&'a str>,
    pub country_name: Option<&'a str>,
    pub columns: DossierColumns,
}

pub type LayFn = fn(&Paint<'_>, (f32, f32), &Tokens, &FamilyStyles, &dyn TextMeasure, &dyn ArtAtlas) -> Laid;

static LAY_HOOK: std::sync::OnceLock<LayFn> = std::sync::OnceLock::new();

pub fn register_lay(f: LayFn) {
    let _ = LAY_HOOK.set(f);
}

#[expect(clippy::too_many_arguments, reason = "hands the dossier's held state, read and settings to the registered painter")]
fn lay(
    held: &Held,
    read: Option<&Read<CommanderDossier>>,
    pin_refused: Option<&str>,
    country_name: Option<&str>,
    columns: DossierColumns,
    size: (f32, f32),
    tokens: &Tokens,
    styles: &FamilyStyles,
    text: &dyn TextMeasure,
    art: &dyn ArtAtlas,
) -> Laid {
    let f = LAY_HOOK.get().expect("commander dossier painter was not registered; call app_details_ui::install()");
    f(&Paint { held, read, pin_refused, country_name, columns }, size, tokens, styles, text, art)
}

pub struct Held {
    pub subject: String,
    pub hour: i32,
    pub focus: Option<Hit>,
    pub keys: bool,
    pub scroll: f32,
    scroll_smooth: widget_core::list::SmoothScroll,
    pub pin_notice: Option<String>,
    pub menu: Option<Menu>,
    pub shut: BTreeSet<Fold>,
    pub pointer: Option<[f32; 2]>,
    laid_columns: Option<DossierColumns>,
    asked: Option<ReadKey>,
    shown: Option<ReadKey>,
    retry: bool,
    ticket: Option<Ticket>,
    waits: bool,
    widget: Option<WidgetId>,
    scene: Scene,
    rect: Rect,
    laid: Option<Laid>,
    drawn: Option<u64>,
    reading: Option<(u64, Arc<Live>)>,
    renewed: u32,
    resizing: bool,
}

impl Held {
    fn new(subject: String, hour: i32) -> Self {
        Self {
            subject,
            hour,
            focus: None,
            keys: false,
            scroll: 0.0,
            scroll_smooth: widget_core::list::SmoothScroll::default(),
            pin_notice: None,
            menu: None,
            shut: BTreeSet::new(),
            pointer: None,
            laid_columns: None,
            asked: None,
            shown: None,
            retry: false,
            ticket: None,
            waits: false,
            widget: None,
            scene: Scene::new(),
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            laid: None,
            drawn: None,
            reading: None,
            renewed: 0,
            resizing: false,
        }
    }

    fn renew(&mut self, reads: &mut Reads<CommanderDossier>) {
        self.reading = None;
        self.renewed += 1;
        if std::mem::take(&mut self.waits)
            && let Some(asked) = self.asked.take()
        {
            reads.forget(&asked);
        }
    }

    fn read_key(&self, id: DetailId) -> ReadKey {
        ReadKey {
            owner: Owner::Detail(id),
            descriptor: DESCRIPTOR_NAME.to_owned(),
            parameters: format!("{} {}", self.subject, self.renewed),
            hours: (self.hour, self.hour),
        }
    }

    pub(crate) fn has_hit(&self, hit: Hit) -> bool {
        self.laid.as_ref().is_some_and(|laid| laid.hits.iter().any(|(_, h)| *h == hit))
    }

    pub fn ring(&self, hit: Hit) -> bool {
        self.keys && self.focus == Some(hit)
    }

    pub fn focus_next(&mut self, reverse: bool) -> bool {
        self.keys = true;
        let available: Vec<Hit> = FOCUS_ORDER.into_iter().filter(|h| *h != Hit::Title && self.has_hit(*h)).collect();
        if available.is_empty() {
            self.focus = None;
            return false;
        }
        let next = match (self.focus, reverse) {
            (None, false) => Some(available[0]),
            (None, true) => available.last().copied(),
            (Some(current), false) => available.iter().position(|h| *h == current).and_then(|i| available.get(i + 1).copied()),
            (Some(current), true) => available.iter().position(|h| *h == current).and_then(|i| i.checked_sub(1).map(|j| available[j])),
        };
        self.focus = next;
        next.is_some()
    }
}

#[derive(Default)]
pub struct Leaders {
    held: BTreeMap<DetailId, Held>,
    reads: Reads<CommanderDossier>,
    viewport: Option<Rect>,
    columns: DossierColumns,
    resizes: Vec<(DetailId, Area)>,
    arrivals: u64,
}

impl Leaders {
    pub fn has(&self, id: DetailId) -> bool {
        self.held.contains_key(&id)
    }

    pub fn ready(&self, window: &Window) -> bool {
        self.held.get(&window.id).is_some_and(|held| held.widget.is_some() && !held.resizing)
    }

    pub fn get(&self, id: DetailId) -> Option<&Held> {
        self.held.get(&id)
    }

    pub fn get_mut(&mut self, id: DetailId) -> Option<&mut Held> {
        self.held.get_mut(&id)
    }

    pub fn read_of(&self, id: DetailId) -> Option<&Read<CommanderDossier>> {
        showing(&self.reads, self.held.get(&id)?, id)
    }

    pub fn dossier(&self, id: DetailId) -> Option<&Arc<CommanderDossier>> {
        match self.read_of(id) {
            Some(Read::Ready(dossier)) => Some(dossier),
            _ => None,
        }
    }

    pub fn find_for_widget(&self, details: &Details, placement: PlacementId) -> Option<DetailId> {
        details
            .windows()
            .iter()
            .rev()
            .find(|window| window.endpoint == DETAIL && matches!(window.from, Origin::Widget { placement: p, .. } if p == placement))
            .map(|window| window.id)
    }

    pub fn reading(&mut self, id: DetailId, branch: u64, made: impl FnOnce() -> Result<Arc<Live>, String>) -> Option<Result<Arc<Live>, String>> {
        let held = self.held.get_mut(&id)?;
        if let Some((kept, live)) = &held.reading
            && *kept == branch
        {
            return Some(Ok(Arc::clone(live)));
        }
        held.reading = None;
        Some(made().inspect(|live| held.reading = Some((branch, Arc::clone(live)))))
    }

    pub fn switch_commander(&mut self, id: DetailId, subject: String) -> bool {
        let Some(held) = self.held.get_mut(&id) else {
            return false;
        };
        if held.subject == subject {
            return false;
        }
        self.reads.release(&Owner::Detail(id));
        held.scroll = 0.0;
        held.subject = subject;
        held.pin_notice = None;
        held.asked = None;
        held.shown = None;
        held.retry = false;
        held.waits = false;
        held.drawn = None;
        true
    }

    pub fn step_commander(&mut self, id: DetailId, delta: isize) -> bool {
        let next = self.dossier(id).and_then(|dossier| dossier.adjacent(delta)).map(str::to_owned);
        match next {
            Some(reference) => self.switch_commander(id, reference),
            None => false,
        }
    }

    pub fn retry(&mut self, id: DetailId) {
        if let Some(held) = self.held.get_mut(&id) {
            held.retry = true;
            held.reading = None;
            held.drawn = None;
        }
    }

    pub fn results_arrived(&mut self) {
        self.arrivals += 1;
        for held in self.held.values_mut() {
            held.reading = None;
            if held.waits {
                held.renew(&mut self.reads);
            }
        }
    }

    pub fn waits_for_results(&mut self, id: DetailId, ticket: Ticket, arrivals: u64, more_come: bool) -> bool {
        let Some(held) = self.held.get_mut(&id).filter(|held| held.ticket == Some(ticket)) else { return true };
        if arrivals != self.arrivals {
            held.waits = true;
            held.renew(&mut self.reads);
            return true;
        }
        held.waits = more_come;
        more_come
    }

    pub fn set_pin_notice(&mut self, id: DetailId, notice: Option<String>) {
        if let Some(held) = self.held.get_mut(&id) {
            held.pin_notice = notice;
            held.drawn = None;
        }
    }

    pub fn toggle_menu(&mut self, id: DetailId, menu: Menu) {
        if let Some(held) = self.held.get_mut(&id) {
            held.menu = if held.menu == Some(menu) { None } else { Some(menu) };
            held.drawn = None;
        }
    }

    pub fn close_menu(&mut self, id: DetailId) -> bool {
        let Some(held) = self.held.get_mut(&id) else { return false };
        let open = held.menu.take().is_some();
        if open {
            held.drawn = None;
        }
        open
    }

    pub fn toggle_fold(&mut self, id: DetailId, fold: Fold) {
        if let Some(held) = self.held.get_mut(&id) {
            if !held.shut.remove(&fold) {
                held.shut.insert(fold);
            }
            held.drawn = None;
        }
    }

    pub fn hover(&mut self, id: DetailId, pointer: Option<[f32; 2]>) -> bool {
        let Some(held) = self.held.get_mut(&id) else { return false };
        let local = pointer.map(|[x, y]| [x - held.rect.x0, y - held.rect.y0]);
        let target = |point| {
            let laid = held.laid.as_ref()?;
            let hit = laid.hits.iter().rev().find(|(rect, _)| contains(*rect, point)).map(|(_, hit)| *hit);
            let hint = laid.hints.iter().position(|(rect, _)| contains(*rect, point));
            Some((hit, hint))
        };
        let before = held.pointer.and_then(target);
        let after = local.and_then(target);
        held.pointer = local;
        if before != after {
            held.drawn = None;
        }
        before != after
    }

    pub fn columns(&self) -> DossierColumns {
        self.columns
    }

    pub fn set_columns(&mut self, columns: DossierColumns) {
        if self.columns != columns {
            self.columns = columns;
            for held in self.held.values_mut() {
                held.drawn = None;
            }
        }
    }

    pub fn take_resizes(&mut self) -> Vec<(DetailId, Area)> {
        std::mem::take(&mut self.resizes)
    }

    pub fn forget(&mut self) {
        for held in self.held.values_mut() {
            held.widget = None;
            held.drawn = None;
            held.scene.reset_sent();
        }
    }

    pub fn renew(&mut self) {
        self.arrivals += 1;
        for held in self.held.values_mut() {
            held.renew(&mut self.reads);
        }
    }

    pub fn follow(&mut self, details: &Details, renderer: &mut Renderer) -> Vec<Wanted> {
        let open: Vec<&Window> = details.windows().iter().filter(|window| window.endpoint == DETAIL).collect();
        let gone: Vec<DetailId> = self.held.keys().filter(|id| !open.iter().any(|window| window.id == **id)).copied().collect();
        for id in gone {
            if let Some(held) = self.held.remove(&id)
                && let Some(widget) = held.widget
            {
                let _ = renderer.remove_widget(widget);
            }
            self.reads.release(&Owner::Detail(id));
        }

        let mut wanted = Vec::new();
        for window in open {
            let held = self.held.entry(window.id).or_insert_with(|| Held::new(window.subject.clone(), window.hour));
            if held.hour != window.hour {
                held.hour = window.hour;
                held.drawn = None;
            }
            let key = held.read_key(window.id);
            let in_flight = held.asked.as_ref().is_some_and(|asked| *asked != key && matches!(self.reads.get(asked), Some(Read::Loading)));
            let ask = !in_flight && (held.asked.as_ref() != Some(&key) || held.retry);
            if ask {
                if let Some(done) = held.asked.take().filter(|asked| *asked != key && self.reads.get(asked).is_some())
                    && let Some(old) = held.shown.replace(done)
                {
                    self.reads.forget(&old);
                }
                held.asked = Some(key.clone());
                held.retry = false;
                if let Some(ticket) = self.reads.want(key) {
                    held.ticket = Some(ticket);
                    wanted.push(Wanted { id: window.id, ticket, subject: held.subject.clone(), hour: held.hour, arrivals: self.arrivals });
                }
            }
        }
        wanted
    }

    pub fn loaded(&mut self, id: DetailId, ticket: Ticket, read: Read<CommanderDossier>) -> bool {
        let accepted = self.reads.arrived(ticket, read);
        if accepted
            && let Some(held) = self.held.get_mut(&id)
        {
            held.drawn = None;
        }
        accepted
    }

    pub fn opening(&self) -> bool {
        self.held.iter().any(|(id, held)| matches!(showing(&self.reads, held, *id), None | Some(Read::Loading)))
    }

    pub fn unfinished(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.held.iter().filter(|(id, held)| matches!(self.reads.get(&held.read_key(**id)), None | Some(Read::Loading))).map(|_| "a commander's dossier is being read")
    }

    pub fn wanted_art(&self) -> Vec<(Arc<str>, scene_marks::ArtSize)> {
        let mut out: Vec<(Arc<str>, scene_marks::ArtSize)> = Vec::new();
        for want in self.held.values().filter_map(|held| held.laid.as_ref()).flat_map(|laid| &laid.wants) {
            if !out.contains(want) {
                out.push(want.clone());
            }
        }
        out
    }

    #[expect(clippy::too_many_arguments, reason = "syncs every open commander dossier window against renderer, theme tokens, family styles, text measurer, art atlas and pin validity")]
    pub fn sync(
        &mut self,
        details: &Details,
        viewport: Rect,
        renderer: &mut Renderer,
        tokens: &Tokens,
        styles: &FamilyStyles,
        text: &dyn TextMeasure,
        art: &dyn ArtAtlas,
        ppp: f32,
        revision: u64,
        country_name: &dyn Fn(&str) -> Option<String>,
        pin_state: impl Fn(&Window, &Held) -> Result<PinPlan, String>,
    ) -> Result<(), String> {
        self.viewport = Some(viewport);
        let open: Vec<&Window> = details.windows().iter().filter(|window| window.endpoint == DETAIL).collect();
        for window in open {
            let Some(held) = self.held.get_mut(&window.id) else { continue };
            let mut rect = pixels(window.rect, ppp);
            held.resizing = false;
            if held.laid_columns != Some(self.columns) {
                let (w, h) = if self.columns == DossierColumns::Two { TWO_SIZE } else { SIZE };
                if held.laid_columns.is_some() || (w, h) != (window.rect.w, window.rect.h) {
                    held.resizing = true;
                    self.resizes.push((window.id, Area::new(window.rect.x, window.rect.y, w, h)));
                }
                held.laid_columns = Some(self.columns);
            }
            let read = showing(&self.reads, held, window.id);
            let widget = match held.widget {
                Some(widget) => widget,
                None if matches!(read, None | Some(Read::Loading)) && window.withheld() => continue,
                None => {
                    let widget = renderer.add_widget(RenderPlacement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                    held.widget = Some(widget);
                    held.rect = rect;
                    widget
                }
            };
            let pin_result = pin_state(window, held);
            let pin_refused = pin_result.err();
            let size = (rect.width(), rect.height());
            let country = match read {
                Some(Read::Ready(dossier)) => dossier.country.text().and_then(|tag| country_name(tag.as_str())),
                _ => None,
            };

            let stamp = stamp_of(size, held, read, pin_refused.as_deref(), country.as_deref(), self.columns, revision, art.revision());
            if held.drawn != Some(stamp) {
                let paint = |held: &Held, height| lay(held, read, pin_refused.as_deref(), country.as_deref(), self.columns, (size.0, height), tokens, styles, text, art);
                let previous = held.laid.as_ref().map(|laid| laid.body.y1.min(size.1));
                let mut laid = paint(held, previous.unwrap_or(size.1));
                let mut height = (laid.body.y0 + laid.content_height).min(size.1);
                if matches!(read, None | Some(Read::Loading)) {
                    height = previous.unwrap_or(height);
                }
                let max_scroll = (laid.content_height + laid.body.y0 - height).max(0.0);
                held.scroll_smooth.current = held.scroll;
                held.scroll_smooth.clamp(max_scroll);
                let clamped = held.scroll_smooth.current;
                if (clamped - held.scroll).abs() > 0.5 || (height - laid.body.y1).abs() > 0.5 {
                    held.scroll = clamped;
                    laid = paint(held, height);
                }
                held.scene.reconcile(laid.build.clone(), Fades::NONE);
                renderer.apply(widget, &held.scene.patch()).map_err(|why| why.to_string())?;
                held.laid = Some(laid);
                held.drawn = Some(stamp);
            }
            if let Some(laid) = &held.laid {
                rect.y1 = rect.y0 + laid.body.y1;
            }
            if held.rect != rect {
                renderer.set_placement(widget, RenderPlacement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                held.rect = rect;
            }
        }
        Ok(())
    }

    pub fn order(&self, details: &Details, size: [u32; 2]) -> Vec<(DetailId, WidgetId, PixelClip)> {
        details
            .visible()
            .filter(|window| window.endpoint == DETAIL)
            .filter_map(|window| {
                let held = self.held.get(&window.id)?;
                let widget = held.widget?;
                let visible = seen(self.viewport, held.rect)?;
                clip_of(visible, size).map(|clip| (window.id, widget, clip))
            })
            .collect()
    }

    pub fn at(&self, details: &Details, px: [f32; 2]) -> Option<(usize, DetailId, Hit)> {
        let hit = |held: &Held, local| held.laid.as_ref().and_then(|laid| laid.hits.iter().rev().find(|(rect, _)| contains(*rect, local)).map(|(_, hit)| *hit)).unwrap_or(Hit::Body);
        topmost(details, px, self.viewport, &self.held, |window, held| (window.endpoint == DETAIL).then_some(held.rect), hit)
    }

    pub fn hit_of(&self, id: DetailId, k: Key) -> Option<Hit> {
        let held = self.held.get(&id)?;
        FOCUS_ORDER
            .into_iter()
            .chain([Hit::Body])
            .find(|hit| key(*hit) == k && held.has_hit(*hit))
    }

    pub fn scrollbar(&self, id: DetailId, styles: &scene_style::FamilyStyles) -> Option<widget_core::list::Rail> {
        let held = self.held.get(&id).filter(|held| held.menu.is_none())?;
        let laid = held.laid.as_ref()?;
        widget_core::list::Rail::inset_down(laid.body.translate(held.rect.x0, held.rect.y0), held.scroll, laid.content_height, styles)
    }

    pub fn scroll_by(&mut self, id: DetailId, by: f32) -> bool {
        let Some(held) = self.held.get_mut(&id) else { return false };
        let max_scroll = held.laid.as_ref().map_or(0.0, |laid| (laid.content_height - laid.body.height()).max(0.0));
        let before = held.scroll;
        held.scroll_smooth.current = held.scroll;
        held.scroll_smooth.add_direct(by, max_scroll);
        held.scroll = held.scroll_smooth.current;
        if (held.scroll - before).abs() <= f32::EPSILON {
            return false;
        }
        held.drawn = None;
        true
    }

    pub fn scroll_smooth_by(&mut self, id: DetailId, by: f32) -> bool {
        let Some(held) = self.held.get_mut(&id) else { return false };
        let max_scroll = held.laid.as_ref().map_or(0.0, |laid| (laid.content_height - laid.body.height()).max(0.0));
        let before = held.scroll_smooth.target;
        held.scroll_smooth.current = held.scroll;
        held.scroll_smooth.add_smooth(by, max_scroll);
        (held.scroll_smooth.target - before).abs() > f32::EPSILON || held.scroll_smooth.moving()
    }

    pub fn scroll_to(&mut self, id: DetailId, to: f32) {
        if let Some(held) = self.held.get_mut(&id) {
            let max_scroll = held.laid.as_ref().map_or(0.0, |laid| (laid.content_height - laid.body.height()).max(0.0));
            held.scroll_smooth.jump(to, max_scroll);
            held.scroll = held.scroll_smooth.current;
            held.drawn = None;
        }
    }

    pub fn scrolling(&self) -> bool {
        self.held.values().any(|held| held.scroll_smooth.moving())
    }

    pub fn tick_scroll(&mut self, dt: f32, reduced: bool, eps: f32) -> bool {
        let mut moving = false;
        for held in self.held.values_mut() {
            let max_scroll = held.laid.as_ref().map_or(0.0, |laid| (laid.content_height - laid.body.height()).max(0.0));
            held.scroll_smooth.current = held.scroll;
            if held.scroll_smooth.tick(dt, max_scroll, reduced, eps) {
                held.scroll = held.scroll_smooth.current;
                held.drawn = None;
            }
            moving |= held.scroll_smooth.moving();
        }
        moving
    }

    pub fn access(&self, details: &Details, ppp: f32) -> Vec<crate::access::Window> {
        details
            .visible()
            .filter(|window| window.endpoint == DETAIL)
            .filter_map(|window| {
                let held = self.held.get(&window.id)?;
                let laid = held.laid.as_ref()?;
                let rect = points(held.rect, ppp);
                let title = window_title(self.read_of(window.id));
                let nodes = laid
                    .nodes
                    .iter()
                    .filter(|node| node.bounds.y1 <= laid.body.y0 || (node.bounds.y1 > laid.body.y0 && node.bounds.y0 < laid.body.y1))
                    .map(|node| crate::access::Node { key: node.key, parent: node.parent, role: node.role, actionable: node.actionable, name: node.name.clone(), value: node.value.clone(), bounds: node.bounds })
                    .collect();
                Some(crate::access::Window { id: window.id, stamp: window.stamp, title, rect, nodes, controls: laid.states.clone() })
            })
            .collect()
    }

    pub fn census(&self) -> Census {
        let mut census = Census { windows: self.held.len(), targets: 0, ..Census::default() };
        for held in self.held.values() {
            census.count(&held.scene);
        }
        census
    }
}

pub fn contains(rect: Rect, point: [f32; 2]) -> bool {
    point[0] >= rect.x0 && point[0] < rect.x1 && point[1] >= rect.y0 && point[1] < rect.y1
}

pub fn window_title(read: Option<&Read<CommanderDossier>>) -> String {
    match read {
        Some(Read::Ready(dossier)) => dossier.name.text().map_or_else(|| TITLE.to_owned(), |t| t.as_str().to_owned()),
        _ => TITLE.to_owned(),
    }
}

fn showing<'a>(reads: &'a Reads<CommanderDossier>, held: &Held, id: DetailId) -> Option<&'a Read<CommanderDossier>> {
    let current = reads.get(&held.read_key(id));
    let finished = |key: Option<&ReadKey>| key.and_then(|key| reads.get(key)).filter(|read| !matches!(read, Read::Loading));
    current.filter(|read| !matches!(read, Read::Loading)).or_else(|| finished(held.asked.as_ref())).or_else(|| finished(held.shown.as_ref())).or(current)
}

fn stamp_of(
    size: (f32, f32),
    held: &Held,
    read: Option<&Read<CommanderDossier>>,
    pin_refused: Option<&str>,
    country_name: Option<&str>,
    columns: DossierColumns,
    revision: u64,
    art_revision: u64,
) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    size.0.to_bits().hash(&mut h);
    size.1.to_bits().hash(&mut h);
    held.subject.hash(&mut h);
    held.hour.hash(&mut h);
    held.focus.hash(&mut h);
    held.scroll.to_bits().hash(&mut h);
    held.pin_notice.hash(&mut h);
    held.menu.hash(&mut h);
    held.shut.hash(&mut h);
    held.laid.as_ref().and_then(|laid| held.pointer.and_then(|p| laid.hits.iter().rev().find(|(rect, _)| contains(*rect, p)).map(|(_, hit)| *hit))).hash(&mut h);
    columns.hash(&mut h);
    country_name.hash(&mut h);
    pin_refused.hash(&mut h);
    revision.hash(&mut h);
    art_revision.hash(&mut h);
    match read {
        None | Some(Read::Loading) => 0u8.hash(&mut h),
        Some(Read::Missing(why)) => {
            1u8.hash(&mut h);
            why.hash(&mut h);
        }
        Some(Read::Empty) => 2u8.hash(&mut h),
        Some(Read::Unsupported(why)) => {
            3u8.hash(&mut h);
            why.hash(&mut h);
        }
        Some(Read::Failed(why)) => {
            4u8.hash(&mut h);
            why.hash(&mut h);
        }
        Some(Read::Ready(dossier)) => {
            5u8.hash(&mut h);
            dossier.reference.hash(&mut h);
            dossier.hour.hash(&mut h);
            dossier.serving.hash(&mut h);
            dossier.status.hash(&mut h);
            dossier.name.hash(&mut h);
            dossier.portrait.hash(&mut h);
            dossier.rank.hash(&mut h);
            dossier.country.hash(&mut h);
            dossier.flag.hash(&mut h);
            dossier.skill.hash(&mut h);
            dossier.max_skill.hash(&mut h);
            dossier.components.hash(&mut h);
            dossier.service_start.hash(&mut h);
            dossier.combat.fought.hash(&mut h);
            dossier.combat.won.hash(&mut h);
            dossier.combat.lost.hash(&mut h);
            dossier.experience.raw.hash(&mut h);
            dossier.experience.required_raw.hash(&mut h);
            dossier.assignments.hash(&mut h);
            dossier.traits.hash(&mut h);
            dossier.training.len_tag().hash(&mut h);
            dossier.choices.len().hash(&mut h);
        }
    }
    h.finish()
}



trait TrainingTag {
    fn len_tag(&self) -> (u8, usize);
}

impl TrainingTag for TrainingRead {
    fn len_tag(&self) -> (u8, usize) {
        match self {
            TrainingRead::Available(items) => (1, items.len()),
            TrainingRead::Missing(_) => (2, 0),
        }
    }
}

pub fn format_int(n: i64) -> String {
    format_shown(Fixed::integer(i128::from(n)), &Format::Integer).unwrap_or_else(|_| n.to_string())
}

pub fn whole_of(value: &Value) -> Option<i64> {
    value.measured().and_then(|f| i64::try_from(f.trunc()).ok())
}

pub fn text_shown(data: &str, tv: &TextValue) -> (String, bool) {
    match tv {
        TextValue::Known(t) => (t.as_str().to_owned(), false),
        TextValue::Partial { text, reason, .. } => {
            crate::missing::met(data, reason.as_str(), None);
            (text.as_str().to_owned(), false)
        }
        TextValue::NotRecorded(reason) => {
            crate::missing::met(data, reason.as_str(), None);
            (BLANK_VALUE.to_owned(), true)
        }
        TextValue::NotApplicable(_) => (BLANK_VALUE.to_owned(), true),
        TextValue::Pending(_) => (BUSY.to_owned(), true),
    }
}


pub fn assignment_dates(entry: &AssignmentEntry) -> String {
    let start = format_day(entry.start);
    match entry.end {
        None => {
            if entry.after_gap {
                format!("first seen {start}, after a gap")
            } else {
                format!("since {start}")
            }
        }
        Some(end) => {
            let finish = format_day(end);
            if entry.after_gap {
                format!("after a gap, {start} – {finish}")
            } else {
                format!("{start} – {finish}")
            }
        }
    }
}

pub fn service_start(start: &ServiceStartRead) -> (String, bool) {
    match start {
        ServiceStartRead::Since(hour) => (format_day(*hour), false),
        ServiceStartRead::Before(hour) => (format!("Before {}", format_day(*hour)), false),
        ServiceStartRead::Unknown(why) => {
            crate::missing::met(IN_SERVICE, why.as_str(), None);
            (BLANK_VALUE.to_owned(), true)
        }
    }
}

pub fn experience_figure(label: &str, exp: &ExperienceRead) -> (String, bool) {
    match (exp.whole, exp.required_whole, exp.at_max) {
        (Some(cur), _, true) => (format_int(cur), false),
        (Some(cur), Some(req), false) => (format!("{} / {}", format_int(cur), format_int(req)), false),
        (Some(cur), None, false) => (format_int(cur), false),
        (None, _, _) => {
            if let Some(why) = exp.raw.reason() {
                crate::missing::met(label, why.as_str(), None);
            }
            (BLANK_VALUE.to_owned(), true)
        }
    }
}

pub fn spoken_experience(exp: &ExperienceRead, figure: &str) -> String {
    match (&exp.exact_text, &exp.required_exact_text, exp.at_max) {
        (Some(cur), _, true) => format!("{cur} XP, at the highest skill level"),
        (Some(cur), Some(req), false) => format!("{cur} / {req} XP"),
        (Some(cur), None, false) => format!("{cur} XP"),
        _ => figure.to_owned(),
    }
}

pub fn career_of(read: Option<&Read<CommanderDossier>>) -> &'static str {
    match read {
        Some(Read::Ready(dossier)) if dossier.kind == Some(KIND_NAVY) => NAVY_TITLE,
        _ => TITLE,
    }
}

