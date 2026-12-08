use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use app_state::details::{Area, DetailId, Details, Fit, Origin, Owner, Read, ReadKey, Reads, Shown, Ticket, Window};
use app_state::settings::DossierColumns;
use game_model::leader_career::KIND_NAVY;
use app_state::layout::{Countries, OptionValue, Placement, PlacementId, Reads as LayoutReads, TimeMode, ViewRef};
use app_state::pages::Pages;
use app_state::session::{Branch, Recording};
use dashboard_live::live::{Ask, Generation, Live, Refusal, WindowAsk};
use native_land::detail::leaders::{
    AssignmentEntry, CommanderDossier, ExperienceRead, ServiceStartRead, TrainingRead, TraitsRead, build_dossier,
};
use native_land::leader_career::LEADER_CAREER;
use native_land::leader_choices::LEADER_CHOICES;
use native_land::leader_commands::{LEADER_COMMAND_NAMES, LEADER_COMMANDS};
use scene_marks::{Build, ClipId, Color, Fades, Key, Point, Rect, RectStyle, Scene, SceneBuilder, TextMeasure};
use widget_core::icons::{self, Icon};
use scene_render::{Layer, Placement as RenderPlacement, Renderer, WidgetId};
use scene_style::{ColourRole, FamilyStyles, SpaceRole, Tokens, TypeRole};
use widget_data::art::ArtAtlas;
use widget_data::ctx::baseline;
use widget_data::date::{format_date_time, format_day};
use widget_data::format::format_shown;
use crate::missing::{BUSY, DASH, NOT_RECORDED};
use widget_data::{Art, Fixed, Format, TextValue, Value};

use super::host::pixels;
use super::plate;
use super::{Census, Spec};
use app_base::draw_pass::PixelClip;

pub const DETAIL: &str = native_land::detail::leaders::DETAIL;
pub const TITLE: &str = "General Career";
pub const NAVY_TITLE: &str = "Admiral Career";
pub const SIZE: (f32, f32) = (560.0, 820.0);
pub const TWO_SIZE: (f32, f32) = (900.0, 640.0);
pub const SPEC: Spec = Spec { endpoint: DETAIL, size: SIZE, fit: Fit::Anchored, pauses: false, facts: false };

pub const FOLLOW_NEAR_HOURS: i32 = 45 * 24;

pub const LIVE: &str = "Live";
pub const PIN_HERE: &str = "Pin To This Date";
pub const PINNED_AT: &str = "Pinned To";
pub const TIME_NAME: &str = "Time";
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
const SKILL_SPRITE: &str = "GFX_trait_";
const SKILL_BADGE: &str = "GFX_land_battle_leader_skill_bg";

pub const READING_DOSSIER: &str = BUSY;
pub const OUTSIDE_BRANCH: &str = "This date is outside the shown history.";
pub const NOT_ANSWERED: &str = "The recording’s reader gave no answer for this commander; try again.";
pub const PIN_NO_CAMPAIGN: &str = "Open a campaign first: there is no recorded history to pin.";
pub const PIN_HISTORY_CHANGED: &str = "The campaign history changed, so this commander cannot be pinned.";
pub const PIN_NO_REFERENCE: &str = "That commander has no recorded reference to pin.";
pub const PIN_EMPTY_HISTORY: &str = "This history holds no recorded hours, so there is nothing to pin.";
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
    Time,
    Gear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Title,
    Prev,
    Next,
    Time,
    Live,
    PinHere,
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
        Hit::Time => Key::of("leader dossier time"),
        Hit::Live => Key::of("leader dossier live"),
        Hit::PinHere => Key::of("leader dossier pin here"),
        Hit::Pin => Key::of("leader dossier pin"),
        Hit::Gear => Key::of("leader dossier gear"),
        Hit::Columns(columns) => Key::of(("leader dossier columns", columns as u8)),
        Hit::Fold(fold) => Key::of(("leader dossier fold", fold as u8)),
        Hit::Close => Key::of("leader dossier close"),
        Hit::Retry => Key::of("leader dossier retry"),
        Hit::Body => Key::of("leader dossier body"),
    }
}

const FOCUS_ORDER: [Hit; 15] = [
    Hit::Prev,
    Hit::Next,
    Hit::Time,
    Hit::Live,
    Hit::PinHere,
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

pub fn opens_following(source_time: Option<TimeMode>, hour: i32, playing: bool, playhead: i32) -> bool {
    let source_follows = matches!(source_time, None | Some(TimeMode::Follow));
    source_follows && (playing || hour.abs_diff(playhead) <= FOLLOW_NEAR_HOURS as u32)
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

fn on_reader(live: &Live, hour: i32) -> ([TableRead; 3], HistoryRead) {
    let generation = Generation::new(0);
    let asks: Vec<Ask> = [&LEADER_CAREER, &LEADER_CHOICES, &LEADER_COMMAND_NAMES].iter().map(|descriptor| Ask { instance: descriptor.instance(descriptor.defaults()), at: live.at(hour), sort: None, rows: None }).collect();
    let mut answers = live.answer(&asks, &generation).into_iter().map(|answer| match answer {
        Ok(answer) => TableRead::Ready(answer.state),
        Err(refusal) => refused(refusal).map_or_else(|read| read, |why| TableRead::Ready(Arc::new(dataset::State { missing: Some(why), ..dataset::State::default() }))),
    });
    let mut next = || answers.next().unwrap_or_else(|| TableRead::Failed(NOT_ANSWERED.to_owned()));
    let tables = [next(), next(), next()];
    let window = WindowAsk { instance: LEADER_COMMANDS.instance(LEADER_COMMANDS.defaults()), at: live.at(hour), scope: HISTORY };
    let history = match live.windows(&[window], &generation).pop() {
        Some(Ok(answer)) => HistoryRead::Ready(answer.slice),
        Some(Err(refusal)) => match refused(refusal) {
            Ok(why) => HistoryRead::Failed(why.to_string()),
            Err(TableRead::Outside) => HistoryRead::Outside,
            Err(TableRead::Failed(why)) => HistoryRead::Failed(why),
            Err(TableRead::Ready(_)) => HistoryRead::Failed(NOT_ANSWERED.to_owned()),
        },
        None => HistoryRead::Failed(NOT_ANSWERED.to_owned()),
    };
    (tables, history)
}

pub fn read_dossier(live: &Live, subject: &str, hour: i32) -> Read<CommanderDossier> {
    let ([career_read, choices_read, names_read], commands_read) = on_reader(live, hour);
    let career_state = match career_read {
        TableRead::Ready(state) => state,
        TableRead::Outside => return Read::Missing(OUTSIDE_BRANCH.to_owned()),
        TableRead::Failed(why) => return Read::Failed(why),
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

    match build_dossier(subject, hour, Ok(career_state.as_ref()), choices_ref, commands_ref, names_ref) {
        Ok(dossier) => Read::Ready(Arc::new(dossier)),
        Err(why) => Read::Missing(why),
    }
}

struct Laid {
    build: Build,
    hits: Vec<(Rect, Hit)>,
    nodes: Vec<crate::access::Node>,
    body: Rect,
    content_height: f32,
    wants: Vec<(Arc<str>, scene_marks::ArtSize)>,
}

pub struct Held {
    pub subject: String,
    pub hour: i32,
    pub following: bool,
    pub focus: Option<Hit>,
    pub scroll: f32,
    pub pin_notice: Option<String>,
    pub menu: Option<Menu>,
    pub shut: BTreeSet<Fold>,
    pub pointer: Option<[f32; 2]>,
    laid_columns: Option<DossierColumns>,
    asked: Option<ReadKey>,
    retry: bool,
    widget: Option<WidgetId>,
    scene: Scene,
    rect: Rect,
    laid: Option<Laid>,
    drawn: Option<u64>,
    reading: Option<(u64, Arc<Live>)>,
}

impl Held {
    fn new(subject: String, hour: i32, following: bool) -> Self {
        Self {
            subject,
            hour,
            following,
            focus: None,
            scroll: 0.0,
            pin_notice: None,
            menu: None,
            shut: BTreeSet::new(),
            pointer: None,
            laid_columns: None,
            asked: None,
            retry: false,
            widget: None,
            scene: Scene::new(),
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            laid: None,
            drawn: None,
            reading: None,
        }
    }

    fn read_key(&self, id: DetailId) -> ReadKey {
        ReadKey {
            owner: Owner::Detail(id),
            descriptor: DESCRIPTOR_NAME.to_owned(),
            parameters: self.subject.clone(),
            hours: (self.hour, self.hour),
        }
    }

    pub fn has_hit(&self, hit: Hit) -> bool {
        self.laid.as_ref().is_some_and(|laid| laid.hits.iter().any(|(_, h)| *h == hit))
    }

    pub fn focus_next(&mut self, reverse: bool) -> bool {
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
    initial_follow: BTreeMap<DetailId, bool>,
    viewport: Option<Rect>,
    columns: DossierColumns,
    resizes: Vec<(DetailId, Area)>,
}

fn clip_of(rect: Rect, size: [u32; 2]) -> Option<PixelClip> {
    let x0 = rect.x0.max(0.0) as u32;
    let y0 = rect.y0.max(0.0) as u32;
    let x1 = (rect.x1.max(0.0) as u32).min(size[0]);
    let y1 = (rect.y1.max(0.0) as u32).min(size[1]);
    (x1 > x0 && y1 > y0).then_some(PixelClip { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
}

impl Leaders {
    pub fn has(&self, id: DetailId) -> bool {
        self.held.contains_key(&id)
    }

    pub fn get(&self, id: DetailId) -> Option<&Held> {
        self.held.get(&id)
    }

    pub fn get_mut(&mut self, id: DetailId) -> Option<&mut Held> {
        self.held.get_mut(&id)
    }

    pub fn read_of(&self, id: DetailId) -> Option<&Read<CommanderDossier>> {
        let held = self.held.get(&id)?;
        let key = held.read_key(id);
        self.reads.get(&key)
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

    pub fn set_initial_follow(&mut self, id: DetailId, following: bool) {
        if let Some(held) = self.held.get_mut(&id) {
            held.following = following;
        } else {
            self.initial_follow.insert(id, following);
        }
    }

    pub fn switch_commander(&mut self, id: DetailId, subject: String, hour: Option<i32>, following: Option<bool>) -> bool {
        let Some(held) = self.held.get_mut(&id) else {
            return false;
        };
        let next_hour = hour.unwrap_or(held.hour);
        let next_follow = following.unwrap_or(held.following);
        if held.subject == subject && held.hour == next_hour && held.following == next_follow {
            return false;
        }
        if held.subject != subject {
            self.reads.release(&Owner::Detail(id));
            held.scroll = 0.0;
        }
        held.subject = subject;
        held.hour = next_hour;
        held.following = next_follow;
        held.pin_notice = None;
        held.asked = None;
        held.retry = false;
        held.drawn = None;
        true
    }

    pub fn toggle_follow(&mut self, id: DetailId, playhead: Option<i32>) -> bool {
        let Some(held) = self.held.get_mut(&id) else {
            return false;
        };
        held.following = !held.following;
        if held.following
            && let Some(hour) = playhead
        {
            held.hour = hour;
        }
        held.pin_notice = None;
        held.drawn = None;
        true
    }

    pub fn step_commander(&mut self, id: DetailId, delta: isize) -> bool {
        let next = self.dossier(id).and_then(|dossier| dossier.adjacent(delta)).map(str::to_owned);
        match next {
            Some(reference) => self.switch_commander(id, reference, None, None),
            None => false,
        }
    }

    pub fn retry(&mut self, id: DetailId) {
        if let Some(held) = self.held.get_mut(&id) {
            held.retry = true;
            held.drawn = None;
        }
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
        let before = held.laid.as_ref().and_then(|laid| held.pointer.and_then(|p| laid.hits.iter().rev().find(|(rect, _)| contains(*rect, p)).map(|(_, hit)| *hit)));
        let after = held.laid.as_ref().and_then(|laid| local.and_then(|p| laid.hits.iter().rev().find(|(rect, _)| contains(*rect, p)).map(|(_, hit)| *hit)));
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
        }
    }

    pub fn follow(&mut self, details: &Details, playhead: Option<i32>, renderer: &mut Renderer) -> Vec<Wanted> {
        let open: Vec<&Window> = details.windows().iter().filter(|window| window.endpoint == DETAIL).collect();
        let gone: Vec<DetailId> = self.held.keys().filter(|id| !open.iter().any(|window| window.id == **id)).copied().collect();
        for id in gone {
            if let Some(held) = self.held.remove(&id)
                && let Some(widget) = held.widget
            {
                let _ = renderer.remove_widget(widget);
            }
            self.reads.release(&Owner::Detail(id));
            self.initial_follow.remove(&id);
        }

        let mut wanted = Vec::new();
        for window in open {
            let held = self.held.entry(window.id).or_insert_with(|| {
                let follow = self.initial_follow.remove(&window.id).unwrap_or(false);
                Held::new(window.subject.clone(), window.hour, follow)
            });
            if held.following
                && let Some(hour) = playhead
                && held.hour != hour
            {
                held.hour = hour;
                held.drawn = None;
            }
            let key = held.read_key(window.id);
            let ask = held.asked.as_ref() != Some(&key) || held.retry;
            if ask {
                held.asked = Some(key.clone());
                held.retry = false;
                if let Some(ticket) = self.reads.want(key) {
                    wanted.push(Wanted { id: window.id, ticket, subject: held.subject.clone(), hour: held.hour });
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
            let rect = pixels(window.rect, ppp);
            let widget = match held.widget {
                Some(widget) => {
                    if held.rect != rect {
                        renderer.set_placement(widget, RenderPlacement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                        held.rect = rect;
                    }
                    widget
                }
                None => {
                    let widget = renderer.add_widget(RenderPlacement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                    held.widget = Some(widget);
                    held.rect = rect;
                    widget
                }
            };

            if held.laid_columns != Some(self.columns) {
                let (w, h) = if self.columns == DossierColumns::Two { TWO_SIZE } else { SIZE };
                if held.laid_columns.is_some() || (w, h) != (window.rect.w, window.rect.h) {
                    self.resizes.push((window.id, Area::new(window.rect.x, window.rect.y, w, h)));
                }
                held.laid_columns = Some(self.columns);
            }
            let read_key = held.read_key(window.id);
            let read = self.reads.get(&read_key);
            let pin_result = pin_state(window, held);
            let pin_refused = pin_result.err();
            let size = (rect.width(), rect.height());
            let country = match read {
                Some(Read::Ready(dossier)) => dossier.country.text().and_then(|tag| country_name(tag.as_str())),
                _ => None,
            };

            let stamp = stamp_of(size, held, read, pin_refused.as_deref(), country.as_deref(), self.columns, revision, art.revision());
            if held.drawn != Some(stamp) {
                let mut laid = lay(held, read, pin_refused.as_deref(), country.as_deref(), self.columns, size, tokens, styles, text, art);
                let max_scroll = (laid.content_height - laid.body.height()).max(0.0);
                let clamped = held.scroll.clamp(0.0, max_scroll);
                if (clamped - held.scroll).abs() > 0.5 {
                    held.scroll = clamped;
                    laid = lay(held, read, pin_refused.as_deref(), country.as_deref(), self.columns, size, tokens, styles, text, art);
                }
                held.scene.reconcile(laid.build.clone(), Fades::NONE);
                renderer.apply(widget, &held.scene.patch()).map_err(|why| why.to_string())?;
                held.laid = Some(laid);
                held.drawn = Some(stamp);
            }
        }
        Ok(())
    }

    pub fn order(&self, details: &Details, size: [u32; 2]) -> Vec<(DetailId, WidgetId, PixelClip)> {
        details
            .windows()
            .iter()
            .filter(|window| window.endpoint == DETAIL)
            .filter_map(|window| {
                let held = self.held.get(&window.id)?;
                let widget = held.widget?;
                let visible = self.visible(held.rect)?;
                clip_of(visible, size).map(|clip| (window.id, widget, clip))
            })
            .collect()
    }

    fn visible(&self, rect: Rect) -> Option<Rect> {
        let Some(view) = self.viewport else { return Some(rect) };
        let cut = Rect::new(rect.x0.max(view.x0), rect.y0.max(view.y0), rect.x1.min(view.x1), rect.y1.min(view.y1));
        (cut.x1 > cut.x0 && cut.y1 > cut.y0).then_some(cut)
    }

    pub fn at(&self, details: &Details, px: [f32; 2]) -> Option<(usize, DetailId, Hit)> {
        details.windows().iter().enumerate().rev().find_map(|(index, window)| {
            if window.endpoint != DETAIL {
                return None;
            }
            let held = self.held.get(&window.id)?;
            let r = self.visible(held.rect)?;
            if !(px[0] >= r.x0 && px[0] < r.x1 && px[1] >= r.y0 && px[1] < r.y1) {
                return None;
            }
            let local = [px[0] - held.rect.x0, px[1] - held.rect.y0];
            let hit = held
                .laid
                .as_ref()
                .and_then(|laid| laid.hits.iter().rev().find(|(rect, _)| contains(*rect, local)).map(|(_, hit)| *hit))
                .unwrap_or(Hit::Body);
            Some((index, window.id, hit))
        })
    }

    pub fn hit_of(&self, id: DetailId, k: Key) -> Option<Hit> {
        let held = self.held.get(&id)?;
        FOCUS_ORDER
            .into_iter()
            .chain([Hit::Body])
            .find(|hit| key(*hit) == k && held.has_hit(*hit))
    }

    pub fn scroll_by(&mut self, id: DetailId, by: f32) -> bool {
        let Some(held) = self.held.get_mut(&id) else { return false };
        let max_scroll = held.laid.as_ref().map_or(0.0, |laid| (laid.content_height - laid.body.height()).max(0.0));
        let next = (held.scroll + by).clamp(0.0, max_scroll);
        if (next - held.scroll).abs() <= f32::EPSILON {
            return false;
        }
        held.scroll = next;
        held.drawn = None;
        true
    }

    pub fn scroll_to(&mut self, id: DetailId, to: f32) {
        if let Some(held) = self.held.get_mut(&id) {
            let max_scroll = held.laid.as_ref().map_or(0.0, |laid| (laid.content_height - laid.body.height()).max(0.0));
            held.scroll = to.clamp(0.0, max_scroll);
            held.drawn = None;
        }
    }

    pub fn access(&self, details: &Details, ppp: f32) -> Vec<crate::access::Window> {
        details
            .windows()
            .iter()
            .filter(|window| window.endpoint == DETAIL)
            .filter_map(|window| {
                let held = self.held.get(&window.id)?;
                let laid = held.laid.as_ref()?;
                let rect = egui::Rect::from_min_max(
                    egui::pos2(held.rect.x0 / ppp, held.rect.y0 / ppp),
                    egui::pos2(held.rect.x1 / ppp, held.rect.y1 / ppp),
                );
                let title = window_title(self.read_of(window.id));
                let nodes = laid
                    .nodes
                    .iter()
                    .filter(|node| node.bounds.y1 <= laid.body.y0 || (node.bounds.y1 > laid.body.y0 && node.bounds.y0 < laid.body.y1))
                    .map(|node| crate::access::Node { key: node.key, parent: node.parent, role: node.role, actionable: node.actionable, name: node.name.clone(), value: node.value.clone(), bounds: node.bounds })
                    .collect();
                Some(crate::access::Window { id: window.id, stamp: window.stamp, title, rect, nodes })
            })
            .collect()
    }

    pub fn census(&self) -> Census {
        let mut census = Census { windows: self.held.len(), targets: 0, ..Census::default() };
        for held in self.held.values() {
            let (pool, order) = (held.scene.pool_len() as u64, held.scene.order_len() as u64);
            census.gpu_bytes += pool * 64 + order * 4;
            census.cpu_bytes += pool * 64 + order * 4 + held.scene.record_count() as u64 * 64;
        }
        census
    }
}

fn contains(rect: Rect, point: [f32; 2]) -> bool {
    point[0] >= rect.x0 && point[0] < rect.x1 && point[1] >= rect.y0 && point[1] < rect.y1
}

fn window_title(read: Option<&Read<CommanderDossier>>) -> String {
    match read {
        Some(Read::Ready(dossier)) => dossier.name.text().map_or_else(|| TITLE.to_owned(), |t| t.as_str().to_owned()),
        _ => TITLE.to_owned(),
    }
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
    held.following.hash(&mut h);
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

fn format_int(n: i64) -> String {
    format_shown(Fixed::integer(i128::from(n)), &Format::Integer).unwrap_or_else(|_| n.to_string())
}

fn whole_of(value: &Value) -> Option<i64> {
    value.measured().and_then(|f| i64::try_from(f.trunc()).ok())
}

fn text_shown(data: &str, tv: &TextValue) -> (String, bool) {
    match tv {
        TextValue::Known(t) => (t.as_str().to_owned(), false),
        TextValue::Partial { text, reason, .. } => {
            crate::missing::met(data, reason.as_str(), None);
            (text.as_str().to_owned(), false)
        }
        TextValue::NotRecorded(reason) => {
            crate::missing::met(data, reason.as_str(), None);
            (DASH.to_owned(), true)
        }
        TextValue::NotApplicable(_) => (DASH.to_owned(), true),
        TextValue::Pending(_) => (BUSY.to_owned(), true),
    }
}

fn half(v: f32) -> f32 {
    f32::midpoint(v, 0.0)
}

#[expect(clippy::too_many_arguments, reason = "draws a framed art sprite or named placeholder in one helper")]
fn draw_art(
    b: &mut SceneBuilder,
    k: Key,
    rect: Rect,
    art: Option<&Art>,
    fallback: &str,
    radius: f32,
    atlas: &dyn ArtAtlas,
    tokens: &Tokens,
    text: &dyn TextMeasure,
) -> Option<(Arc<str>, scene_marks::ArtSize)> {
    let size = widget_data::art::pixels(rect);
    let rect = widget_data::art::snapped(rect);
    let wanted = art.filter(|a| a.why_missing().is_none());
    match wanted.and_then(|a| atlas.sprite(&a.handle, size)) {
        Some(id) => {
            b.art(k, rect, id, radius, Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX));
            None
        }
        None => {
            let stroke = tokens.space.get(SpaceRole::Hair);
            b.rect(
                k,
                rect,
                &RectStyle::fill(tokens.colour(ColourRole::FillControl).into())
                    .radius(radius)
                    .stroke(stroke, tokens.colour(ColourRole::Hairline).into()),
            );
            let label_text = art.map_or(fallback, |a| &*a.short);
            let style = tokens.type_scale.get(TypeRole::Micro);
            let shaped = text.shape(label_text, &style, Some(rect.width()));
            let x = (rect.x0 + half(rect.width() - shaped.width)).max(rect.x0);
            b.text(
                k.child("short"),
                Point::new(x, baseline(rect.y0, rect.height(), &shaped)),
                &shaped,
                tokens.colour(ColourRole::TextSecondary).into(),
            );
            wanted.map(|a| (Arc::clone(&a.handle), size))
        }
    }
}

fn assignment_dates(entry: &AssignmentEntry) -> String {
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

fn service_start(start: &ServiceStartRead) -> (String, bool) {
    match start {
        ServiceStartRead::Since(hour) => (format_day(*hour), false),
        ServiceStartRead::Before(hour) => (format!("Before {}", format_day(*hour)), false),
        ServiceStartRead::Unknown(why) => {
            crate::missing::met(IN_SERVICE, why.as_str(), None);
            (NOT_RECORDED.to_owned(), true)
        }
    }
}

fn experience_figure(label: &str, exp: &ExperienceRead) -> (String, bool) {
    match (exp.whole, exp.required_whole, exp.at_max) {
        (Some(cur), _, true) => (format_int(cur), false),
        (Some(cur), Some(req), false) => (format!("{} / {}", format_int(cur), format_int(req)), false),
        (Some(cur), None, false) => (format_int(cur), false),
        (None, _, _) => {
            if let Some(why) = exp.raw.reason() {
                crate::missing::met(label, why.as_str(), None);
            }
            (NOT_RECORDED.to_owned(), true)
        }
    }
}

fn spoken_experience(exp: &ExperienceRead, figure: &str) -> String {
    match (&exp.exact_text, &exp.required_exact_text, exp.at_max) {
        (Some(cur), _, true) => format!("{cur} XP, at the highest skill level"),
        (Some(cur), Some(req), false) => format!("{cur} / {req} XP"),
        (Some(cur), None, false) => format!("{cur} XP"),
        _ => figure.to_owned(),
    }
}

struct Pen<'a> {
    b: SceneBuilder,
    hits: Vec<(Rect, Hit)>,
    nodes: Vec<crate::access::Node>,
    wants: Vec<(Arc<str>, scene_marks::ArtSize)>,
    tokens: &'a Tokens,
    text: &'a dyn TextMeasure,
    art: &'a dyn ArtAtlas,
}

impl Pen<'_> {
    fn ink(&self, role: ColourRole) -> Color {
        self.tokens.colour(role).into()
    }

    fn shape(&self, s: &str, role: TypeRole, room: Option<f32>) -> scene_marks::ShapedText {
        self.text.shape(s, &self.tokens.type_scale.get(role), room)
    }

    fn line(&mut self, k: Key, s: &str, role: TypeRole, ink: ColourRole, x: f32, y: f32, h: f32, room: Option<f32>) -> f32 {
        let shaped = self.shape(s, role, room);
        let colour = self.ink(ink);
        self.b.text(k, Point::new(x, baseline(y, h, &shaped)), &shaped, colour);
        shaped.width
    }

    fn right(&mut self, k: Key, s: &str, role: TypeRole, ink: ColourRole, x1: f32, y: f32, h: f32) -> f32 {
        let shaped = self.shape(s, role, None);
        let colour = self.ink(ink);
        self.b.text(k, Point::new(x1 - shaped.width, baseline(y, h, &shaped)), &shaped, colour);
        shaped.width
    }

    fn rule(&mut self, k: Key, x0: f32, x1: f32, y: f32) {
        let hair = self.tokens.space.get(SpaceRole::Hair);
        let colour = self.ink(ColourRole::Hairline);
        self.b.rect(k, Rect::new(x0, y, x1, y + hair), &RectStyle::fill(colour));
    }

    fn picture(&mut self, k: Key, rect: Rect, art: Option<&Art>, fallback: &str) {
        let radius = self.tokens.space.get(SpaceRole::Hair);
        self.wants.extend(draw_art(&mut self.b, k, rect, art, fallback, radius, self.art, self.tokens, self.text));
    }

    fn bar(&mut self, k: Key, rect: Rect, share: Option<f64>) {
        let radius = rect.height() / 2.0;
        let track = self.ink(ColourRole::BarTrack);
        self.b.rect(k.child("track"), rect, &RectStyle::fill(track).radius(radius));
        if let Some(share) = share {
            let w = (rect.width() * share as f32).clamp(0.0, rect.width());
            if w > 0.0 {
                let fill = self.ink(ColourRole::Accent);
                self.b.rect(k.child("fill"), Rect::new(rect.x0, rect.y0, rect.x0 + w, rect.y1), &RectStyle::fill(fill).radius(radius));
            }
        }
    }

    fn node(&mut self, k: Key, role: egui::accesskit::Role, actionable: bool, name: &str, value: Option<String>, bounds: Rect) {
        self.nodes.push(crate::access::Node { key: k, parent: None, role, actionable, name: name.to_owned(), value, bounds });
    }
}

struct Frame {
    focus: Option<Hit>,
    pointer: Option<[f32; 2]>,
}

impl Frame {
    fn hovered(&self, rect: Rect) -> bool {
        self.pointer.is_some_and(|p| contains(rect, p))
    }
}

fn icon_button(pen: &mut Pen<'_>, frame: &Frame, styles: &FamilyStyles, hit: Hit, rect: Rect, icon: Icon, on: bool, disabled: bool) {
    let c = &styles.chrome;
    let radius = pen.tokens.radius.get(c.control_radius);
    let band = if on { Some(c.button_press_band) } else if frame.hovered(rect) && !disabled { Some(c.button_hover_band) } else { None };
    if let Some(band) = band {
        let colour = pen.ink(band);
        pen.b.rect(key(hit).child("band"), rect, &RectStyle::fill(colour).radius(radius));
    }
    let glyph = styles.frame.icon_size;
    let inner = Rect::new(rect.x0 + (rect.width() - glyph) / 2.0, rect.y0 + (rect.height() - glyph) / 2.0, rect.x0 + (rect.width() + glyph) / 2.0, rect.y0 + (rect.height() + glyph) / 2.0);
    let mut colour = pen.ink(ColourRole::TextSecondary);
    if disabled {
        colour = colour.with_alpha(c.disabled_opacity);
    }
    icons::paint(&mut pen.b, key(hit), inner, icon, colour);
    focus_ring(pen, frame, styles, hit, rect);
}

fn focus_ring(pen: &mut Pen<'_>, frame: &Frame, styles: &FamilyStyles, hit: Hit, rect: Rect) {
    if frame.focus == Some(hit) {
        let c = &styles.chrome;
        let colour = pen.ink(c.focus_line);
        let radius = pen.tokens.radius.get(c.control_radius);
        pen.b.rect(key(hit).child("focus"), rect, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(c.focus_stroke, colour));
    }
}

fn career_of(read: Option<&Read<CommanderDossier>>) -> &'static str {
    match read {
        Some(Read::Ready(dossier)) if dossier.kind == Some(KIND_NAVY) => NAVY_TITLE,
        _ => TITLE,
    }
}

struct Header {
    height: f32,
}

#[expect(clippy::too_many_arguments, reason = "draws the dossier header from the held window, its read and the pin state")]
fn header(pen: &mut Pen<'_>, frame: &Frame, styles: &FamilyStyles, held: &Held, read: Option<&Read<CommanderDossier>>, pin_refused: Option<&str>, w: f32) -> Header {
    let f = &styles.frame;
    let c = &styles.chrome;
    let height = f.header_height;
    let control = f.control_height;
    let cy = (height - control) / 2.0;
    pen.rule(Key::of("leader dossier header rule"), 0.0, w, height - pen.tokens.space.get(SpaceRole::Hair));
    pen.hits.push((Rect::new(0.0, 0.0, w, height), Hit::Title));
    let mut right = w - f.header_pad_right;
    let place = |right: &mut f32| {
        let rect = Rect::new(*right - control, cy, *right, cy + control);
        *right = rect.x0 - f.control_gap;
        rect
    };
    let close = place(&mut right);
    icon_button(pen, frame, styles, Hit::Close, close, Icon::Close, false, false);
    pen.hits.push((close, Hit::Close));
    pen.node(key(Hit::Close), egui::accesskit::Role::Button, true, CLOSE_NAME, None, close);
    let gear = place(&mut right);
    icon_button(pen, frame, styles, Hit::Gear, gear, Icon::Settings, held.menu == Some(Menu::Gear), false);
    pen.hits.push((gear, Hit::Gear));
    pen.node(key(Hit::Gear), egui::accesskit::Role::Button, true, SETTINGS_NAME, None, gear);
    let pin = place(&mut right);
    icon_button(pen, frame, styles, Hit::Pin, pin, Icon::Plus, false, pin_refused.is_some());
    pen.hits.push((pin, Hit::Pin));
    let pin_name = pin_refused.map_or_else(|| PIN_NAME.to_owned(), |why| format!("Can’t pin: {why}"));
    pen.node(key(Hit::Pin), egui::accesskit::Role::Button, pin_refused.is_none(), &pin_name, pin_refused.map(str::to_owned), pin);
    right -= f.title_gap;

    let chip_label = if held.following { LIVE.to_owned() } else { format_day(held.hour) };
    let shaped = pen.shape(&chip_label, TypeRole::Ui, None);
    let dot = f.live_dot_size;
    let chevron = f.chevron_size;
    let chip_w = c.tab_pad_x + dot + c.tab_gap + shaped.width + c.tab_gap + chevron + c.tab_pad_x;
    let chip = Rect::new(right - chip_w, cy, right, cy + control);
    let pill = pen.tokens.radius.get(c.round_radius);
    let open = held.menu == Some(Menu::Time);
    let band = if open { c.button_press_band } else if frame.hovered(chip) { c.button_hover_band } else { c.button_band };
    let (band, line) = (pen.ink(band), pen.ink(c.control_line));
    pen.b.rect(key(Hit::Time).child("band"), chip, &RectStyle::fill(band).radius(pill).stroke(c.control_stroke, line));
    let dx = chip.x0 + c.tab_pad_x;
    let dot_rect = Rect::new(dx, chip.y0 + (control - dot) / 2.0, dx + dot, chip.y0 + (control + dot) / 2.0);
    let accent = pen.ink(ColourRole::Accent);
    if held.following {
        pen.b.rect(key(Hit::Time).child("dot"), dot_rect, &RectStyle::fill(accent).radius(dot / 2.0));
    } else {
        pen.b.rect(key(Hit::Time).child("dot"), dot_rect, &RectStyle::fill(Color::TRANSPARENT).radius(dot / 2.0).stroke(c.control_stroke, accent));
    }
    let primary = pen.ink(ColourRole::TextPrimary);
    pen.b.text(key(Hit::Time), Point::new(dot_rect.x1 + c.tab_gap, baseline(chip.y0, control, &shaped)), &shaped, primary);
    let cx = chip.x1 - c.tab_pad_x - chevron;
    let tertiary = pen.ink(ColourRole::TextTertiary);
    icons::paint(&mut pen.b, key(Hit::Time).child("chevron"), Rect::new(cx, chip.y0 + (control - chevron) / 2.0, cx + chevron, chip.y0 + (control + chevron) / 2.0), Icon::ChevronDown, tertiary);
    focus_ring(pen, frame, styles, Hit::Time, chip);
    pen.hits.push((chip, Hit::Time));
    pen.node(key(Hit::Time), egui::accesskit::Role::ComboBox, true, TIME_NAME, Some(chip_label), chip);
    right = chip.x0 - f.title_gap;

    if matches!(read, Some(Read::Ready(d)) if d.choices.len() > 1) {
        let next = place(&mut right);
        let prev = place(&mut right);
        icon_button(pen, frame, styles, Hit::Prev, prev, Icon::ChevronLeft, false, false);
        icon_button(pen, frame, styles, Hit::Next, next, Icon::ChevronRight, false, false);
        pen.hits.push((prev, Hit::Prev));
        pen.hits.push((next, Hit::Next));
        pen.node(key(Hit::Prev), egui::accesskit::Role::Button, true, PREV_NAME, None, prev);
        pen.node(key(Hit::Next), egui::accesskit::Role::Button, true, NEXT_NAME, None, next);
        right = prev.x0 - f.title_gap;
    }

    let glyph = f.icon_size;
    let mut x = f.header_pad_left;
    let secondary = pen.ink(ColourRole::TextSecondary);
    icons::paint(&mut pen.b, Key::of("leader dossier header icon"), Rect::new(x, (height - glyph) / 2.0, x + glyph, (height + glyph) / 2.0), Icon::Medal, secondary);
    x += glyph + f.title_gap;
    let title = window_title(read);
    let career = career_of(read);
    let room = (right - x).max(0.0);
    let used = pen.line(key(Hit::Title), &title, f.title_font, ColourRole::TextPrimary, x, 0.0, height, Some(room));
    if title != career {
        let after = x + used + f.title_gap;
        pen.line(Key::of("leader dossier career"), career, f.summary_font, f.summary_ink, after, 0.0, height, Some((right - after).max(0.0)));
    }
    pen.node(key(Hit::Title), egui::accesskit::Role::Label, false, &title, Some(format_date_time(held.hour)), Rect::new(0.0, 0.0, right, height));
    Header { height }
}

#[expect(clippy::too_many_arguments, reason = "draws the open header menu over the window from its held state")]
fn menu(pen: &mut Pen<'_>, frame: &Frame, styles: &FamilyStyles, held: &Held, columns: DossierColumns, career: &'static str, w: f32, top: f32) {
    let Some(which) = held.menu else { return };
    let c = &styles.chrome;
    let pad = c.widget_menu_pad;
    let row = c.widget_menu_row_height;
    let width = c.dossier_menu_width;
    let x1 = w - styles.frame.header_pad_right;
    let x0 = (x1 - width).max(0.0);
    let (heading, rows) = match which {
        Menu::Time => (TIME_NAME, 2.0),
        Menu::Gear => (career, 1.0),
    };
    let rect = Rect::new(x0, top, x1, top + pad * 2.0 + row * (rows + 1.0));
    plate(&mut pen.b, Key::of("leader dossier menu"), rect, pen.tokens, pen.tokens.radius.get(c.overlay_radius), true);
    pen.hits.push((rect, Hit::Body));
    let inner_x = x0 + pad + c.widget_menu_row_pad_x;
    let inner_x1 = x1 - pad - c.widget_menu_row_pad_x;
    let mut y = top + pad;
    pen.line(Key::of("leader dossier menu heading"), heading, c.group_font, c.group_ink, inner_x, y, row, Some(inner_x1 - inner_x));
    y += row;
    let radius = pen.tokens.radius.get(c.control_radius);
    match which {
        Menu::Time => {
            for (hit, label, on) in [(Hit::Live, LIVE, held.following), (Hit::PinHere, PIN_HERE, !held.following)] {
                let r = Rect::new(x0 + pad, y, x1 - pad, y + row);
                if on || frame.hovered(r) {
                    let band = pen.ink(if on { c.menu_selected_band } else { c.row_hover_band });
                    pen.b.rect(key(hit).child("band"), r, &RectStyle::fill(band).radius(radius));
                }
                let shown = if hit == Hit::PinHere && !held.following { format!("{PINNED_AT} {}", format_day(held.hour)) } else { label.to_owned() };
                pen.line(key(hit), &shown, c.button_font, c.row_ink, inner_x, y, row, Some(inner_x1 - inner_x));
                if on {
                    let glyph = c.widget_menu_icon_size;
                    let accent = pen.ink(ColourRole::Accent);
                    icons::paint(&mut pen.b, key(hit).child("check"), Rect::new(inner_x1 - glyph, y + (row - glyph) / 2.0, inner_x1, y + (row + glyph) / 2.0), Icon::Check, accent);
                }
                focus_ring(pen, frame, styles, hit, r);
                pen.hits.push((r, hit));
                pen.node(key(hit), egui::accesskit::Role::MenuItemRadio, true, &shown, on.then(|| "selected".to_owned()), r);
                y += row;
            }
        }
        Menu::Gear => {
            pen.line(Key::of("leader dossier columns label"), COLUMNS, c.button_font, c.row_ink, inner_x, y, row, None);
            let labels = [(DossierColumns::One, ONE), (DossierColumns::Two, TWO)];
            let widths: Vec<f32> = labels.iter().map(|(_, label)| pen.shape(label, c.tab_font, None).width + c.tab_pad_x * 2.0).collect();
            let total = widths.iter().sum::<f32>() + c.tab_gap + c.tab_track_pad * 2.0;
            let seg = row - c.tab_track_pad * 2.0;
            let track = Rect::new(inner_x1 - total, y, inner_x1, y + row);
            let chip = pen.tokens.radius.get(c.chip_radius);
            let band = pen.ink(c.tab_track_band);
            pen.b.rect(Key::of("leader dossier columns track"), track, &RectStyle::fill(band).radius(chip));
            let mut x = track.x0 + c.tab_track_pad;
            for ((which, label), width) in labels.into_iter().zip(widths) {
                let r = Rect::new(x, track.y0 + c.tab_track_pad, x + width, track.y0 + c.tab_track_pad + seg);
                let hit = Hit::Columns(which);
                let on = columns == which;
                if on || frame.hovered(r) {
                    let band = pen.ink(if on { c.tab_selected_band } else { c.row_hover_band });
                    pen.b.rect(key(hit).child("band"), r, &RectStyle::fill(band).radius(chip));
                }
                let shaped = pen.shape(label, c.tab_font, None);
                let colour = pen.ink(if on { c.tab_selected_ink } else { c.tab_ink });
                pen.b.text(key(hit), Point::new(r.x0 + (r.width() - shaped.width) / 2.0, baseline(r.y0, r.height(), &shaped)), &shaped, colour);
                focus_ring(pen, frame, styles, hit, r);
                pen.hits.push((r, hit));
                pen.node(key(hit), egui::accesskit::Role::RadioButton, true, label, on.then(|| "selected".to_owned()), r);
                x += width + c.tab_gap;
            }
        }
    }
}

struct Column {
    x0: f32,
    x1: f32,
    y: f32,
}

impl Column {
    fn w(&self) -> f32 {
        (self.x1 - self.x0).max(0.0)
    }
}

fn fold_head(pen: &mut Pen<'_>, frame: &Frame, styles: &FamilyStyles, held: &Held, col: &mut Column, which: Fold, title: &str, count: Option<usize>) -> bool {
    let c = &styles.chrome;
    let h = c.dossier_fold_height;
    pen.rule(Key::of(("leader dossier fold rule", which as u8)), col.x0, col.x1, col.y);
    let rect = Rect::new(col.x0, col.y, col.x1, col.y + h);
    let hit = Hit::Fold(which);
    let open = !held.shut.contains(&which);
    if frame.hovered(rect) {
        let band = pen.ink(c.row_hover_band);
        pen.b.rect(key(hit).child("band"), rect, &RectStyle::fill(band).radius(pen.tokens.radius.get(c.control_radius)));
    }
    pen.line(key(hit), title, TypeRole::LabelStrong, ColourRole::TextPrimary, col.x0, col.y, h, Some(col.w()));
    let chevron = styles.frame.chevron_size;
    let cx = col.x1 - chevron;
    let tertiary = pen.ink(ColourRole::TextTertiary);
    icons::paint(&mut pen.b, key(hit).child("chevron"), Rect::new(cx, col.y + (h - chevron) / 2.0, col.x1, col.y + (h + chevron) / 2.0), if open { Icon::ChevronDown } else { Icon::ChevronRight }, tertiary);
    if let Some(count) = count {
        pen.right(key(hit).child("count"), &format_int(count as i64), TypeRole::Label, ColourRole::TextTertiary, cx - styles.frame.title_gap, col.y, h);
    }
    focus_ring(pen, frame, styles, hit, rect);
    pen.hits.push((rect, hit));
    pen.node(key(hit), egui::accesskit::Role::Button, true, title, Some(if open { "expanded" } else { "collapsed" }.to_owned()), rect);
    col.y += h;
    open
}

fn missing_line(pen: &mut Pen<'_>, styles: &FamilyStyles, col: &mut Column, k: Key, name: &str, why: &str) {
    crate::missing::met(name, why, None);
    let h = styles.chrome.dossier_fact_height;
    pen.line(k, NOT_RECORDED, TypeRole::Label, ColourRole::TextTertiary, col.x0, col.y, h, Some(col.w()));
    pen.node(k, egui::accesskit::Role::ListItem, false, name, Some(NOT_RECORDED.to_owned()), Rect::new(col.x0, col.y, col.x1, col.y + h));
    col.y += h + styles.chrome.dossier_tile_row_gap;
}

fn traits(pen: &mut Pen<'_>, frame: &Frame, styles: &FamilyStyles, held: &Held, dossier: &CommanderDossier, col: &mut Column) {
    let c = &styles.chrome;
    let count = match &dossier.traits {
        TraitsRead::Available(items) => Some(items.len()),
        TraitsRead::Missing(_) => None,
    };
    if !fold_head(pen, frame, styles, held, col, Fold::Traits, TRAITS, count) {
        return;
    }
    match &dossier.traits {
        TraitsRead::Missing(why) => missing_line(pen, styles, col, Key::of("leader dossier traits missing"), TRAITS, why.as_str()),
        TraitsRead::Available(items) if items.is_empty() => {
            let h = c.dossier_fact_height;
            pen.line(Key::of("leader dossier no traits"), NO_TRAITS, TypeRole::Label, ColourRole::TextSecondary, col.x0, col.y, h, None);
            pen.node(Key::of("leader dossier no traits"), egui::accesskit::Role::ListItem, false, TRAITS, Some(NO_TRAITS.to_owned()), Rect::new(col.x0, col.y, col.x1, col.y + h));
            col.y += h + c.dossier_tile_row_gap;
        }
        TraitsRead::Available(items) => {
            let gap = c.dossier_column_gap / 2.0;
            let per_row = (((col.w() + gap) / (c.dossier_tile_width + gap)).floor() as usize).max(1);
            let tile_w = (col.w() - gap * (per_row as f32 - 1.0)) / per_row as f32;
            let h = c.dossier_tile_height;
            for (i, item) in items.iter().enumerate() {
                let x = col.x0 + (tile_w + gap) * (i % per_row) as f32;
                let y = col.y + (h + c.dossier_tile_row_gap) * (i / per_row) as f32;
                let icon = Rect::new(x, y, x + c.dossier_trait_icon_width, y + c.dossier_trait_icon_height);
                pen.picture(Key::of(("leader dossier trait art", i)), icon, item.art.as_ref(), "");
                let (name, missing) = text_shown(TRAITS, &item.name);
                let tx = icon.x1 + c.dossier_icon_gap;
                pen.line(Key::of(("leader dossier trait", i)), &name, TypeRole::Label, if missing { ColourRole::TextTertiary } else { ColourRole::TextSecondary }, tx, y, h, Some((x + tile_w - tx).max(0.0)));
                pen.node(Key::of(("leader dossier trait", i)), egui::accesskit::Role::ListItem, false, &name, Some(item.date.detail_label()), Rect::new(x, y, x + tile_w, y + h));
            }
            let rows = items.len().div_ceil(per_row) as f32;
            col.y += rows * h + (rows - 1.0).max(0.0) * c.dossier_tile_row_gap + c.dossier_fold_pad;
        }
    }
}

fn training(pen: &mut Pen<'_>, frame: &Frame, styles: &FamilyStyles, held: &Held, dossier: &CommanderDossier, col: &mut Column) {
    let c = &styles.chrome;
    let count = match &dossier.training {
        TrainingRead::Available(items) => Some(items.len()),
        TrainingRead::Missing(_) => None,
    };
    if !fold_head(pen, frame, styles, held, col, Fold::Training, TRAIT_EXPERIENCE, count) {
        return;
    }
    match &dossier.training {
        TrainingRead::Missing(why) => missing_line(pen, styles, col, Key::of("leader dossier training missing"), TRAIT_EXPERIENCE, why.as_str()),
        TrainingRead::Available(items) if items.is_empty() => {
            let h = c.dossier_fact_height;
            pen.line(Key::of("leader dossier no training"), NO_TRAINING, TypeRole::Label, ColourRole::TextSecondary, col.x0, col.y, h, None);
            pen.node(Key::of("leader dossier no training"), egui::accesskit::Role::ListItem, false, TRAIT_EXPERIENCE, Some(NO_TRAINING.to_owned()), Rect::new(col.x0, col.y, col.x1, col.y + h));
            col.y += h + c.dossier_tile_row_gap;
        }
        TrainingRead::Available(items) => {
            let h = c.dossier_band_height;
            let figure_w = c.dossier_figure_width;
            let gap = c.dossier_icon_gap;
            let icon_w = c.dossier_trait_icon_width;
            let flexible = (col.w() - icon_w - figure_w - gap * 3.0).max(0.0);
            let name_w = flexible * c.dossier_name_ratio;
            for (i, item) in items.iter().enumerate() {
                let y = col.y;
                let icon = Rect::new(col.x0, y + (h - c.dossier_trait_icon_height) / 2.0, col.x0 + icon_w, y + (h + c.dossier_trait_icon_height) / 2.0);
                pen.picture(Key::of(("leader dossier training art", i)), icon, item.art.as_ref(), "");
                let (name, missing) = text_shown(TRAIT_EXPERIENCE, &item.name);
                let nx = icon.x1 + gap;
                pen.line(Key::of(("leader dossier training", i)), &name, TypeRole::Label, if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }, nx, y, h, Some(name_w));
                let bar_x = nx + name_w + gap;
                let bar_x1 = col.x1 - figure_w - gap;
                let bar_h = c.dossier_bar_height;
                pen.bar(Key::of(("leader dossier training bar", i)), Rect::new(bar_x, y + (h - bar_h) / 2.0, bar_x1.max(bar_x), y + (h + bar_h) / 2.0), item.experience.progress);
                let (figure, fig_missing) = experience_figure(&name, &item.experience);
                pen.right(Key::of(("leader dossier training figure", i)), &figure, TypeRole::FigureStrong, if fig_missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }, col.x1, y, h);
                let spoken = spoken_experience(&item.experience, &figure);
                pen.node(Key::of(("leader dossier training", i)), egui::accesskit::Role::ListItem, false, &name, Some(spoken), Rect::new(col.x0, y, col.x1, y + h));
                col.y += h;
            }
            col.y += c.dossier_fold_pad / 2.0;
        }
    }
}

fn service(pen: &mut Pen<'_>, frame: &Frame, styles: &FamilyStyles, held: &Held, dossier: &CommanderDossier, col: &mut Column) {
    let c = &styles.chrome;
    if !fold_head(pen, frame, styles, held, col, Fold::Service, SERVICE, None) {
        return;
    }
    let mut facts: Vec<(String, String, bool)> = Vec::new();
    let (start, start_missing) = service_start(&dossier.service_start);
    facts.push((IN_SERVICE.to_owned(), start, start_missing));
    match &dossier.assignments.current_missing {
        Some(why) => {
            crate::missing::met(COMMAND, why.as_str(), None);
            facts.push((COMMAND.to_owned(), NOT_RECORDED.to_owned(), true));
        }
        None if dossier.assignments.current.is_empty() => facts.push((COMMAND.to_owned(), NO_COMMAND.to_owned(), false)),
        None => {
            for entry in &dossier.assignments.current {
                let (name, missing) = text_shown(COMMAND, &entry.name);
                facts.push((COMMAND.to_owned(), name, missing));
                facts.push((COMMANDING_SINCE.to_owned(), format_day(entry.start), false));
            }
        }
    }
    for entry in &dossier.assignments.past {
        let (name, missing) = text_shown(EARLIER_COMMAND, &entry.name);
        facts.push((name, assignment_dates(entry), missing));
    }
    let h = c.dossier_fact_height;
    let last = facts.len().saturating_sub(1);
    for (i, (label, value, missing)) in facts.into_iter().enumerate() {
        let y = col.y;
        let value_w = pen.right(Key::of(("leader dossier fact value", i)), &value, TypeRole::FigureStrong, if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }, col.x1, y, h);
        let label_x1 = col.x1 - value_w - c.dossier_column_gap / 2.0;
        pen.line(Key::of(("leader dossier fact", i)), &label, TypeRole::Label, ColourRole::TextSecondary, col.x0, y, h, Some((label_x1 - col.x0).max(0.0)));
        if i != last {
            pen.rule(Key::of(("leader dossier fact rule", i)), col.x0, label_x1, y + h);
            pen.rule(Key::of(("leader dossier fact value rule", i)), col.x1 - value_w, col.x1, y + h);
        }
        pen.node(Key::of(("leader dossier fact", i)), egui::accesskit::Role::ListItem, false, &label, Some(value), Rect::new(col.x0, y, col.x1, y + h));
        col.y += h;
    }
    col.y += c.dossier_fold_pad;
}

#[expect(clippy::too_many_arguments, reason = "lays the dossier hero from the dossier, the country's shown name and its column")]
fn hero(pen: &mut Pen<'_>, styles: &FamilyStyles, dossier: &CommanderDossier, country_name: Option<&str>, x0: f32, x1: f32, top: f32) -> f32 {
    let c = &styles.chrome;
    let f = &styles.frame;
    let portrait = Rect::new(x0, top, x0 + c.dossier_portrait_width, top + c.dossier_portrait_height);
    let radius = pen.tokens.radius.get(c.control_radius);
    pen.wants.extend(draw_art(&mut pen.b, Key::of("leader dossier portrait"), portrait, dossier.portrait.as_ref(), "", radius, pen.art, pen.tokens, pen.text));
    let portrait_value = dossier.portrait.as_ref().filter(|_| dossier.portrait_missing.is_none()).map(|a| a.short.to_string());
    pen.node(Key::of("leader dossier portrait"), egui::accesskit::Role::Image, false, PORTRAIT, portrait_value, portrait);

    let gap = c.dossier_skill_gap;
    let line_h = c.dossier_row_height;
    let name_h = c.dossier_name_height;
    let skills_y = top + (c.dossier_portrait_height / 2.0 - name_h) / 2.0;
    let battles_y = top + c.dossier_portrait_height / 2.0;
    let mut right = x1;
    let fought = whole_of(&dossier.combat.fought);
    let won = whole_of(&dossier.combat.won);
    let lost = whole_of(&dossier.combat.lost);
    if fought.is_none()
        && let Some(why) = dossier.combat.fought.reason()
    {
        crate::missing::met(BATTLES, why.as_str(), None);
    }
    let mut battles_left = x1;
    for (i, (value, label)) in [(lost, LOST), (won, WON), (fought, BATTLES)].into_iter().enumerate() {
        let k = Key::of(("leader dossier record", i));
        let lw = pen.right(k.child("label"), label, TypeRole::Label, ColourRole::TextTertiary, battles_left, battles_y, line_h);
        let shown = value.map_or_else(|| NOT_RECORDED.to_owned(), format_int);
        let vw = pen.right(k, &shown, TypeRole::LabelStrong, if value.is_some() { ColourRole::TextPrimary } else { ColourRole::TextTertiary }, battles_left - lw - c.dossier_word_gap, battles_y, line_h);
        let left = battles_left - lw - c.dossier_word_gap - vw;
        pen.node(k, egui::accesskit::Role::ListItem, false, label, Some(shown), Rect::new(left, battles_y, battles_left, battles_y + line_h));
        battles_left = left - gap;
    }
    let mut skills_left = x1;
    for (i, comp) in dossier.components.iter().enumerate().rev() {
        let k = Key::of(("leader dossier skill", i));
        let (shown, missing) = match whole_of(&comp.value) {
            Some(n) => (format_int(n), false),
            None => {
                if let Some(why) = comp.value.reason() {
                    crate::missing::met(comp.label, why.as_str(), None);
                }
                (NOT_RECORDED.to_owned(), true)
            }
        };
        let vw = pen.right(k, &shown, TypeRole::FigureStrong, if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }, skills_left, skills_y, name_h);
        let ix1 = skills_left - vw - c.dossier_word_gap;
        let icon = Rect::new(ix1 - c.dossier_skill_icon_width, skills_y + (name_h - c.dossier_skill_icon_height) / 2.0, ix1, skills_y + (name_h + c.dossier_skill_icon_height) / 2.0);
        let sprite = dataset::art::sprite(&format!("{SKILL_SPRITE}{}", comp.label.to_ascii_lowercase()), comp.label);
        pen.picture(k.child("icon"), icon, Some(&sprite), comp.label);
        pen.node(k, egui::accesskit::Role::ListItem, false, comp.label, Some(shown), Rect::new(icon.x0, skills_y, skills_left, skills_y + name_h));
        skills_left = icon.x0 - gap;
    }
    right = right.min(skills_left.min(battles_left) + gap);
    if let Some(skill) = whole_of(&dossier.skill) {
        let level = Rect::new(right - gap - c.dossier_level_width, top, right - gap, top + c.dossier_level_height);
        let badge = dataset::art::sprite(SKILL_BADGE, "");
        pen.picture(Key::of("leader dossier level"), level, Some(&badge), "");
        let face = Rect::new(level.x0, level.y0, level.x1, level.y0 + level.height() * c.dossier_level_face_ratio);
        let shaped = pen.shape(&skill.to_string(), TypeRole::FigureStrong, None);
        let on_badge = pen.ink(ColourRole::FillInkLight);
        pen.b.text(Key::of("leader dossier level value"), Point::new(face.x0 + (face.width() - shaped.width) / 2.0, baseline(face.y0, face.height(), &shaped)), &shaped, on_badge);
        let spoken = whole_of(&dossier.max_skill).map_or_else(|| skill.to_string(), |max| format!("{skill} / {max}"));
        pen.node(Key::of("leader dossier level"), egui::accesskit::Role::ListItem, false, SKILL, Some(spoken), level);
        right = level.x0;
    } else if let Some(why) = dossier.skill.reason() {
        crate::missing::met(SKILL, why.as_str(), None);
    }

    let id_x = portrait.x1 + gap;
    let id_w = (right - gap - id_x).max(0.0);
    let mut y = top;
    let (name, name_missing) = text_shown(COMMANDER, &dossier.name);
    pen.line(Key::of("leader dossier name"), &name, f.title_font, if name_missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }, id_x, y, name_h, Some(id_w));
    pen.node(Key::of("leader dossier name"), egui::accesskit::Role::ListItem, false, COMMANDER, Some(name), Rect::new(id_x, y, id_x + id_w, y + name_h));
    y += name_h;
    let (rank, rank_missing) = text_shown(RANK, &dossier.rank);
    let (country, country_missing) = match country_name {
        Some(name) => (name.to_owned(), false),
        None => text_shown(COUNTRY, &dossier.country),
    };
    let mut x = id_x;
    let rank_shown = format!("{rank} ·");
    let rw = pen.line(Key::of("leader dossier rank"), &rank_shown, TypeRole::Label, if rank_missing { ColourRole::Missing } else { ColourRole::TextTertiary }, x, y, line_h, Some(id_w));
    x += rw + c.dossier_word_gap;
    if let Some(flag) = &dossier.flag {
        let fy = y + (line_h - c.dossier_flag_height) / 2.0;
        let rect = Rect::new(x, fy, x + c.dossier_flag_width, fy + c.dossier_flag_height);
        pen.picture(Key::of("leader dossier flag"), rect, Some(flag), &flag.short);
        x = rect.x1 + c.dossier_word_gap;
    }
    pen.line(Key::of("leader dossier country"), &country, TypeRole::Label, if country_missing { ColourRole::Missing } else { ColourRole::TextTertiary }, x, y, line_h, Some((id_x + id_w - x).max(0.0)));
    pen.node(Key::of("leader dossier rank"), egui::accesskit::Role::ListItem, false, RANK, Some(rank), Rect::new(id_x, y, id_x + id_w, y + line_h));
    pen.node(Key::of("leader dossier country"), egui::accesskit::Role::ListItem, false, COUNTRY, Some(country), Rect::new(id_x, y, id_x + id_w, y + line_h));
    y += line_h;
    if let Some(status) = &dossier.status {
        let dot = f.live_dot_size;
        let dy = y + (line_h - dot) / 2.0;
        let accent = pen.ink(ColourRole::Accent);
        pen.b.rect(Key::of("leader dossier status dot"), Rect::new(id_x, dy, id_x + dot, dy + dot), &RectStyle::fill(accent).radius(dot / 2.0));
        pen.line(Key::of("leader dossier status"), status, TypeRole::Label, ColourRole::TextSecondary, id_x + dot + c.dossier_word_gap, y, line_h, Some(id_w));
        pen.node(Key::of("leader dossier status"), egui::accesskit::Role::Label, false, STATUS, Some(status.clone()), Rect::new(id_x, y, id_x + id_w, y + line_h));
        y += line_h;
    }
    y.max(portrait.y1).max(top + c.dossier_level_height)
}

fn experience(pen: &mut Pen<'_>, styles: &FamilyStyles, dossier: &CommanderDossier, x0: f32, x1: f32, y: f32) -> f32 {
    let c = &styles.chrome;
    let h = c.dossier_band_height;
    pen.rule(Key::of("leader dossier experience rule"), x0, x1, y);
    let k = Key::of("leader dossier experience");
    let lw = pen.line(k.child("label"), EXPERIENCE, TypeRole::Label, ColourRole::TextSecondary, x0, y, h, None);
    let (figure, missing) = experience_figure(EXPERIENCE, &dossier.experience);
    let fw = pen.right(k, &figure, TypeRole::FigureStrong, if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }, x1, y, h);
    let gap = c.dossier_column_gap / 2.0;
    let bar_h = c.dossier_bar_height;
    pen.bar(k.child("bar"), Rect::new(x0 + lw + gap, y + (h - bar_h) / 2.0, (x1 - fw - gap).max(x0 + lw + gap), y + (h + bar_h) / 2.0), dossier.experience.progress);
    let spoken = spoken_experience(&dossier.experience, &figure);
    pen.node(k, egui::accesskit::Role::ListItem, false, EXPERIENCE, Some(spoken), Rect::new(x0, y, x1, y + h));
    y + h
}

#[expect(clippy::too_many_arguments, reason = "lays out the entire commander dossier window into one scene, hit list and accessibility list")]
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
    let c = &styles.chrome;
    let (w, h) = size;
    let mut pen = Pen { b: SceneBuilder::new(), hits: Vec::new(), nodes: Vec::new(), wants: Vec::new(), tokens, text, art };
    let frame = Frame { focus: held.focus, pointer: held.pointer };
    plate(&mut pen.b, Key::of("leader dossier plate"), Rect::new(0.0, 0.0, w, h), tokens, tokens.radius.get(c.overlay_radius), true);
    let head = header(&mut pen, &frame, styles, held, read, pin_refused, w);
    let body = Rect::new(0.0, head.height, w, h);
    pen.hits.push((body, Hit::Body));
    let clip = pen.b.clip(body);
    pen.b.set_clip(clip);
    let pad = c.dossier_pad;
    let x0 = pad;
    let x1 = (w - pad).max(x0);
    let top = head.height + c.dossier_pad_top - held.scroll;
    let mut y = top;
    match read {
        None | Some(Read::Loading) => {
            pen.line(Key::of("leader dossier loading"), READING_DOSSIER, TypeRole::Body, ColourRole::TextSecondary, x0, y, c.dossier_fact_height, Some(x1 - x0));
            pen.node(Key::of("leader dossier loading"), egui::accesskit::Role::Label, false, BUSY, None, Rect::new(x0, y, x1, y + c.dossier_fact_height));
            y += c.dossier_fact_height;
        }
        Some(Read::Missing(why) | Read::Unsupported(why)) => {
            crate::missing::met("Commander Dossier", why, None);
            pen.line(Key::of("leader dossier missing"), NOT_RECORDED, TypeRole::Body, ColourRole::TextSecondary, x0, y, c.dossier_fact_height, Some(x1 - x0));
            pen.node(Key::of("leader dossier missing"), egui::accesskit::Role::Label, false, NOT_RECORDED, None, Rect::new(x0, y, x1, y + c.dossier_fact_height));
            y += c.dossier_fact_height;
        }
        Some(Read::Empty) => {
            pen.line(Key::of("leader dossier empty"), native_land::detail::leaders::NOT_SERVING, TypeRole::Body, ColourRole::TextSecondary, x0, y, c.dossier_fact_height, Some(x1 - x0));
            y += c.dossier_fact_height;
        }
        Some(Read::Failed(why)) => {
            pen.line(Key::of("leader dossier failed"), why, TypeRole::Body, ColourRole::TextNegative, x0, y, c.dossier_fact_height, Some(x1 - x0));
            pen.node(Key::of("leader dossier failed"), egui::accesskit::Role::Label, false, why, None, Rect::new(x0, y, x1, y + c.dossier_fact_height));
            y += c.dossier_fact_height + c.dossier_tile_row_gap;
            let retry = Rect::new(x0, y, (x0 + c.dossier_retry_width).min(x1), y + c.dossier_retry_height);
            let radius = tokens.radius.get(c.control_radius);
            let band = pen.ink(if frame.hovered(retry) { c.button_hover_band } else { c.button_band });
            let line = pen.ink(c.control_line);
            pen.b.rect(key(Hit::Retry).child("band"), retry, &RectStyle::fill(band).radius(radius).stroke(c.control_stroke, line));
            let shaped = pen.shape(TRY_AGAIN, c.button_font, None);
            let ink = pen.ink(c.button_ink);
            pen.b.text(key(Hit::Retry), Point::new(retry.x0 + (retry.width() - shaped.width) / 2.0, baseline(retry.y0, retry.height(), &shaped)), &shaped, ink);
            focus_ring(&mut pen, &frame, styles, Hit::Retry, retry);
            pen.hits.push((retry, Hit::Retry));
            pen.node(key(Hit::Retry), egui::accesskit::Role::Button, true, TRY_AGAIN, None, retry);
            y += c.dossier_retry_height;
        }
        Some(Read::Ready(dossier)) => {
            y = hero(&mut pen, styles, dossier, country_name, x0, x1, y) + c.dossier_pad_top;
            y = experience(&mut pen, styles, dossier, x0, x1, y);
            match columns {
                DossierColumns::One => {
                    let mut col = Column { x0, x1, y };
                    traits(&mut pen, &frame, styles, held, dossier, &mut col);
                    training(&mut pen, &frame, styles, held, dossier, &mut col);
                    service(&mut pen, &frame, styles, held, dossier, &mut col);
                    y = col.y;
                }
                DossierColumns::Two => {
                    let mid = (x0 + x1) / 2.0;
                    let half_gap = c.dossier_column_gap / 2.0;
                    let mut left = Column { x0, x1: mid - half_gap, y };
                    let mut right = Column { x0: mid + half_gap, x1, y };
                    traits(&mut pen, &frame, styles, held, dossier, &mut left);
                    training(&mut pen, &frame, styles, held, dossier, &mut right);
                    service(&mut pen, &frame, styles, held, dossier, &mut right);
                    y = left.y.max(right.y);
                }
            }
        }
    }
    let content_height = (y - top + c.dossier_pad_top).max(0.0);
    pen.b.set_clip(ClipId::WIDGET);
    menu(&mut pen, &frame, styles, held, columns, career_of(read), w, head.height - c.widget_menu_pad);
    Laid { build: pen.b.finish(), hits: pen.hits, nodes: pen.nodes, body, content_height, wants: pen.wants }
}
