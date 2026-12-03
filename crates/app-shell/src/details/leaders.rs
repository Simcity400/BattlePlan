use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, PoisonError};

use app_state::details::{DetailId, Details, Fit, Origin, Owner, Read, ReadKey, Reads, Shown, Ticket, Window};
use app_state::layout::{Countries, OptionValue, Placement, PlacementId, Reads as LayoutReads, TimeMode, ViewRef};
use app_state::pages::Pages;
use app_state::session::{Branch, Recording};
use dashboard_engine::store::{Read as _, Store};
use native_land::detail::leaders::{
    AssignmentEntry, CommanderDossier, ExperienceRead, ServiceStartRead, TrainingRead, TraitsRead, build_dossier,
};
use native_land::leader_career::LEADER_CAREER;
use native_land::leader_choices::LEADER_CHOICES;
use native_land::leader_commands::{LEADER_COMMAND_NAMES, LEADER_COMMANDS};
use scene_marks::{Build, ClipId, Color, Fades, Key, Point, Rect, RectStyle, Scene, SceneBuilder, TextMeasure};
use scene_render::{Layer, Placement as RenderPlacement, Renderer, WidgetId};
use scene_style::{ColourRole, FamilyStyles, SpaceRole, Tokens, TypeRole};
use widget_core::art::ArtAtlas;
use widget_core::ctx::baseline;
use widget_core::date::{format_date_time, format_day};
use widget_core::format::{LOADING_LABEL, NOT_RECORDED_LABEL, format_shown};
use widget_core::{Art, Fixed, Format, TextValue, Value};

use super::host::pixels;
use super::{Census, Spec};
use crate::headless::draw::PixelClip;

pub const DETAIL: &str = native_land::detail::leaders::DETAIL;
pub const TITLE: &str = "General career";
pub const SIZE: (f32, f32) = (440.0, 560.0);
pub const SPEC: Spec = Spec { endpoint: DETAIL, size: SIZE, fit: Fit::Anchored, pauses: false, facts: false };

pub const FOLLOW_NEAR_HOURS: i32 = 45 * 24;

pub const FOLLOW_LABEL: &str = "Follow";
pub const FOLLOW_NAME: &str = "Follow playback";
pub const PIN_LABEL: &str = "Pin";
pub const PIN_NAME: &str = "Pin as widget";
pub const CLOSE_NAME: &str = "Close";
pub const PREV_NAME: &str = "Previous commander";
pub const NEXT_NAME: &str = "Next commander";
pub const TRY_AGAIN: &str = "Try again";

pub const READING_DOSSIER: &str = "Reading the commander’s dossier…";
pub const NOT_BAKED: &str = "The commander’s dossier can’t be read until this campaign’s tables are built.";
pub const OUTSIDE_BRANCH: &str = "This date is outside the shown history.";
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Title,
    Follow,
    Pin,
    Close,
    Prev,
    Next,
    Retry,
    Body,
}

pub fn key(hit: Hit) -> Key {
    match hit {
        Hit::Title => Key::of("leader dossier title"),
        Hit::Follow => Key::of("leader dossier follow"),
        Hit::Pin => Key::of("leader dossier pin"),
        Hit::Close => Key::of("leader dossier close"),
        Hit::Prev => Key::of("leader dossier prev"),
        Hit::Next => Key::of("leader dossier next"),
        Hit::Retry => Key::of("leader dossier retry"),
        Hit::Body => Key::of("leader dossier body"),
    }
}

const FOCUS_ORDER: [Hit; 6] = [Hit::Close, Hit::Follow, Hit::Pin, Hit::Prev, Hit::Next, Hit::Retry];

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
    NotBaked,
    Outside,
    Failed(String),
}

enum HistoryRead {
    Ready(views::Slice),
    NotBaked,
    Outside,
    Failed(String),
}

fn read_table(store: &Mutex<Store>, descriptor: &'static dataset::Descriptor, hour: i32) -> TableRead {
    let instance = descriptor.instance(descriptor.defaults());
    let request = dashboard_engine::Request { source: 0, hour, generation: 0, serial: 0, window: None };
    let delivery = store.lock().unwrap_or_else(PoisonError::into_inner).read(&instance, &request);
    match delivery.found {
        dashboard_engine::Found::Reading { shows, quality, content: dashboard_engine::Content::Table(state) }
            if shows == hour && quality == timeline::Quality::Exact =>
        {
            TableRead::Ready(state)
        }
        dashboard_engine::Found::Reading { .. } | dashboard_engine::Found::Nothing => TableRead::NotBaked,
        dashboard_engine::Found::Outside => TableRead::Outside,
        dashboard_engine::Found::Failed(why) | dashboard_engine::Found::Damaged { why, .. } => TableRead::Failed(why),
    }
}

fn read_history(store: &Mutex<Store>, descriptor: &'static dataset::Descriptor, hour: i32) -> HistoryRead {
    let instance = descriptor.instance(descriptor.defaults());
    let scope = views::Scope { trailing: None, px: 0, zoom: None, log: None };
    let request = dashboard_engine::Request { source: 0, hour, generation: 0, serial: 0, window: Some(scope) };
    let delivery = store.lock().unwrap_or_else(PoisonError::into_inner).read(&instance, &request);
    match delivery.found {
        dashboard_engine::Found::Reading { content: dashboard_engine::Content::Window(slice), .. } => HistoryRead::Ready(slice),
        dashboard_engine::Found::Reading { .. } | dashboard_engine::Found::Nothing => HistoryRead::NotBaked,
        dashboard_engine::Found::Outside => HistoryRead::Outside,
        dashboard_engine::Found::Failed(why) | dashboard_engine::Found::Damaged { why, .. } => HistoryRead::Failed(why),
    }
}

pub fn read_dossier(store: &Mutex<Store>, subject: &str, hour: i32) -> Read<CommanderDossier> {
    let career_state = match read_table(store, &LEADER_CAREER, hour) {
        TableRead::Ready(state) => state,
        TableRead::NotBaked => return Read::Failed(NOT_BAKED.to_owned()),
        TableRead::Outside => return Read::Missing(OUTSIDE_BRANCH.to_owned()),
        TableRead::Failed(why) => return Read::Failed(why),
    };
    let choices_read = read_table(store, &LEADER_CHOICES, hour);
    let commands_read = read_history(store, &LEADER_COMMANDS, hour);
    let names_read = read_table(store, &LEADER_COMMAND_NAMES, hour);

    let choices_ref = match &choices_read {
        TableRead::Ready(state) => Some(Ok(state.as_ref())),
        TableRead::NotBaked => Some(Err(NOT_BAKED)),
        TableRead::Outside => Some(Err(OUTSIDE_BRANCH)),
        TableRead::Failed(why) => Some(Err(why.as_str())),
    };
    let commands_ref = match &commands_read {
        HistoryRead::Ready(slice) => Some(Ok(slice)),
        HistoryRead::NotBaked => Some(Err(NOT_BAKED)),
        HistoryRead::Outside => Some(Err(OUTSIDE_BRANCH)),
        HistoryRead::Failed(why) => Some(Err(why.as_str())),
    };
    let names_ref = match &names_read {
        TableRead::Ready(state) => Some(Ok(state.as_ref())),
        TableRead::NotBaked => Some(Err(NOT_BAKED)),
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
}

pub struct Held {
    pub subject: String,
    pub hour: i32,
    pub following: bool,
    pub focus: Option<Hit>,
    pub scroll: f32,
    pub pin_notice: Option<String>,
    asked: Option<ReadKey>,
    retry: bool,
    widget: Option<WidgetId>,
    scene: Scene,
    rect: Rect,
    laid: Option<Laid>,
    drawn: Option<u64>,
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
            asked: None,
            retry: false,
            widget: None,
            scene: Scene::new(),
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            laid: None,
            drawn: None,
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
        let available: Vec<Hit> = FOCUS_ORDER.into_iter().filter(|h| self.has_hit(*h)).collect();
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

    pub fn wanted_art(&self) -> Vec<Arc<str>> {
        let mut out = Vec::new();
        for &id in self.held.keys() {
            if let Some(dossier) = self.dossier(id) {
                for handle in dossier.wanted_art() {
                    if !out.contains(&handle) {
                        out.push(handle);
                    }
                }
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

            let read_key = held.read_key(window.id);
            let read = self.reads.get(&read_key);
            let pin_result = pin_state(window, held);
            let pin_refused = pin_result.err();
            let size = (rect.width(), rect.height());

            let stamp = stamp_of(size, held, read, pin_refused.as_deref(), revision, art.revision());
            if held.drawn != Some(stamp) {
                let mut laid = lay(held, read, pin_refused.as_deref(), size, tokens, styles, text, art, ppp);
                let max_scroll = (laid.content_height - laid.body.height()).max(0.0);
                let clamped = held.scroll.clamp(0.0, max_scroll);
                if (clamped - held.scroll).abs() > 0.5 {
                    held.scroll = clamped;
                    laid = lay(held, read, pin_refused.as_deref(), size, tokens, styles, text, art, ppp);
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
        [Hit::Title, Hit::Follow, Hit::Pin, Hit::Close, Hit::Prev, Hit::Next, Hit::Retry, Hit::Body]
            .into_iter()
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

fn text_shown(tv: &TextValue) -> (String, Option<&str>, bool) {
    match tv {
        TextValue::Known(t) => (t.as_str().to_owned(), None, false),
        TextValue::Partial { text, reason, .. } => (text.as_str().to_owned(), Some(reason.as_str()), false),
        TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Pending(why) => {
            (NOT_RECORDED_LABEL.to_owned(), Some(why.as_str()), true)
        }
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
) {
    let sprite = art.filter(|a| a.why_missing().is_none()).and_then(|a| atlas.sprite(&a.handle));
    match sprite {
        Some(id) => {
            b.art(k, rect, id, radius, Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX));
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
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "draws a header or action button with focus ring and label")]
fn draw_button(
    b: &mut SceneBuilder,
    k: Key,
    rect: Rect,
    label: &str,
    selected: bool,
    disabled: bool,
    focused: bool,
    radius: f32,
    tokens: &Tokens,
    styles: &FamilyStyles,
    text: &dyn TextMeasure,
) {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let fill = if selected {
        ink(ColourRole::FillControlSelected)
    } else if disabled {
        ink(ColourRole::GlassPanelFlat)
    } else {
        ink(ColourRole::FillControl)
    };
    let border = if focused {
        ink(ColourRole::FocusRing)
    } else if selected {
        ink(ColourRole::Accent)
    } else {
        ink(ColourRole::HairlineStrong)
    };
    let stroke = if focused { styles.chrome.focus_stroke } else { styles.chrome.control_stroke };
    b.rect(k.child("bg"), rect, &RectStyle::fill(fill).radius(radius).stroke(stroke, border));
    let style = tokens.type_scale.get(TypeRole::Label);
    let shaped = text.shape(label, &style, Some(rect.width()));
    let x = rect.x0 + half(rect.width() - shaped.width).max(0.0);
    let label_ink = if disabled {
        ink(ColourRole::TextTertiary)
    } else if selected {
        ink(ColourRole::AccentInk)
    } else {
        ink(ColourRole::TextPrimary)
    };
    b.text(k, Point::new(x, baseline(rect.y0, rect.height(), &shaped)), &shaped, label_ink);
}

#[expect(clippy::too_many_arguments, reason = "draws a labelled experience meter row with progress fill and accessible text")]
fn draw_xp_meter(
    b: &mut SceneBuilder,
    nodes: &mut Vec<crate::access::Node>,
    k: Key,
    label: &str,
    exp: &ExperienceRead,
    x: f32,
    w: f32,
    y: &mut f32,
    row_h: f32,
    meter_h: f32,
    pad: f32,
    radius: f32,
    tokens: &Tokens,
    text: &dyn TextMeasure,
) {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let body_style = tokens.type_scale.get(TypeRole::Body);
    let fig_style = tokens.type_scale.get(TypeRole::Figure);
    let quiet_style = tokens.type_scale.get(TypeRole::Label);

    let (fig_text, missing_why, missing) = match (exp.whole, exp.required_whole, exp.at_max) {
        (Some(cur), _, true) => (format!("{} · Max skill", format_int(cur)), None, false),
        (Some(cur), Some(req), false) => (format!("{} / {}", format_int(cur), format_int(req)), None, false),
        (Some(cur), None, false) => (format_int(cur), exp.required_raw.reason().map(|r| r.as_str()), false),
        (None, _, _) => (NOT_RECORDED_LABEL.to_owned(), exp.raw.reason().map(|r| r.as_str()), true),
    };

    let shaped_fig = text.shape(&fig_text, &fig_style, None);
    let fig_x = (x + w - shaped_fig.width).max(x);
    let label_w = (fig_x - x - pad).max(0.0);
    let shaped_label = text.shape(label, &body_style, Some(label_w));
    b.text(k.child("label"), Point::new(x, baseline(*y, row_h, &shaped_label)), &shaped_label, ink(ColourRole::TextPrimary));
    b.text(
        k.child("fig"),
        Point::new(fig_x, baseline(*y, row_h, &shaped_fig)),
        &shaped_fig,
        ink(if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }),
    );
    let start_y = *y;
    *y += row_h;

    let track = Rect::new(x, *y, x + w, *y + meter_h);
    b.rect(k.child("track"), track, &RectStyle::fill(ink(ColourRole::BarTrack)).radius(radius));
    if let Some(progress) = exp.progress {
        let fill_w = (w * progress as f32).clamp(0.0, w);
        if fill_w > 0.0 {
            let fill_ink = if exp.at_max { ink(ColourRole::Positive) } else { ink(ColourRole::Accent) };
            b.rect(k.child("fill"), Rect::new(x, *y, x + fill_w, *y + meter_h), &RectStyle::fill(fill_ink).radius(radius));
        }
    }
    *y += meter_h + pad;

    if let Some(why) = missing_why {
        let shaped_why = text.shape(why, &quiet_style, Some(w));
        b.text(k.child("why"), Point::new(x, baseline(*y, row_h, &shaped_why)), &shaped_why, ink(ColourRole::TextSecondary));
        *y += row_h;
    }

    let spoken = match (&exp.exact_text, &exp.required_exact_text, exp.at_max, missing_why) {
        (Some(cur), _, true, _) => format!("{cur} XP, at the highest skill level"),
        (Some(cur), Some(req), false, _) => format!("{cur} / {req} XP"),
        (Some(cur), None, false, Some(why)) => format!("{cur} XP, {why}"),
        (_, _, _, Some(why)) => format!("{NOT_RECORDED_LABEL}, {why}"),
        _ => fig_text,
    };
    nodes.push(crate::access::Node {
        key: k,
        parent: None,
        role: egui::accesskit::Role::ListItem,
        actionable: false,
        name: label.to_owned(),
        value: Some(spoken),
        bounds: Rect::new(x, start_y, x + w, *y),
    });
}

fn assignment_dates(entry: &AssignmentEntry) -> String {
    let start = format_day(entry.start);
    match entry.end {
        None => {
            if entry.held_before {
                format!("held before {start}")
            } else {
                format!("since {start}")
            }
        }
        Some(end) => {
            let finish = format_day(end);
            let range = if entry.held_before {
                format!("before {start} – {finish}")
            } else {
                format!("{start} – {finish}")
            };
            if entry.unseen { format!("{range} · unseen end") } else { range }
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "lays out the entire commander dossier window into one scene, hit list and accessibility list")]
fn lay(
    held: &Held,
    read: Option<&Read<CommanderDossier>>,
    pin_refused: Option<&str>,
    size: (f32, f32),
    tokens: &Tokens,
    styles: &FamilyStyles,
    text: &dyn TextMeasure,
    art: &dyn ArtAtlas,
    ppp: f32,
) -> Laid {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let c = &styles.chrome;
    let (w, h) = size;
    let pad = tokens.space.get(SpaceRole::Sm);
    let gap = tokens.space.get(SpaceRole::Xs);
    let section_gap = c.dossier_section_gap;
    let radius = tokens.space.get(SpaceRole::Xs);
    let panel_radius = pad;
    let header_h = app_state::details::HEADER * ppp;
    let btn_gap = c.dossier_header_button_gap;
    let btn_w = c.dossier_header_button_width;
    let btn_h = (header_h - gap - gap).max(1.0);
    let close_w = header_h;

    let mut b = SceneBuilder::new();
    let frame = Rect::new(0.0, 0.0, w, h);
    b.rect(
        Key::of("leader dossier panel"),
        frame,
        &RectStyle::fill(ink(ColourRole::GlassPanelFlat))
            .radius(panel_radius)
            .stroke(c.control_stroke, ink(ColourRole::HairlineStrong)),
    );
    b.rect(Key::of("leader dossier header"), Rect::new(0.0, 0.0, w, header_h), &RectStyle::fill(ink(ColourRole::FillControl)).radius(panel_radius));

    let close_rect = Rect::new((w - close_w).max(0.0), 0.0, w, header_h);
    let pin_rect = Rect::new((close_rect.x0 - btn_gap - btn_w).max(0.0), gap, (close_rect.x0 - btn_gap).max(0.0), gap + btn_h);
    let follow_rect = Rect::new((pin_rect.x0 - btn_gap - btn_w).max(0.0), gap, (pin_rect.x0 - btn_gap).max(0.0), gap + btn_h);
    let title_rect = Rect::new(0.0, 0.0, (follow_rect.x0 - btn_gap).max(0.0), header_h);

    let title = window_title(read);
    let title_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let shaped_title = text.shape(&title, &title_style, Some((title_rect.width() - pad - pad).max(0.0)));
    b.text(key(Hit::Title), Point::new(pad, baseline(0.0, header_h, &shaped_title)), &shaped_title, ink(ColourRole::TextPrimary));

    draw_button(&mut b, key(Hit::Follow), follow_rect, FOLLOW_LABEL, held.following, false, held.focus == Some(Hit::Follow), radius, tokens, styles, text);
    draw_button(&mut b, key(Hit::Pin), pin_rect, PIN_LABEL, false, pin_refused.is_some(), held.focus == Some(Hit::Pin), radius, tokens, styles, text);

    if held.focus == Some(Hit::Close) {
        b.rect(
            Key::of("leader dossier close focus"),
            close_rect,
            &RectStyle::fill(ink(ColourRole::FillControlHover)).stroke(c.focus_stroke, ink(ColourRole::FocusRing)),
        );
    }
    let cross = text.shape("×", &title_style, None);
    b.text(
        key(Hit::Close),
        Point::new(close_rect.x0 + half(close_rect.width() - cross.width), baseline(0.0, header_h, &cross)),
        &cross,
        ink(ColourRole::TextSecondary),
    );

    let pin_access_name = match pin_refused {
        Some(why) => format!("Can’t pin: {why}"),
        None => PIN_NAME.to_owned(),
    };
    let mut nodes = vec![
        crate::access::Node {
            key: key(Hit::Title),
            parent: None,
            role: egui::accesskit::Role::Label,
            actionable: false,
            name: title,
            value: Some(format_date_time(held.hour)),
            bounds: title_rect,
        },
        crate::access::Node {
            key: key(Hit::Follow),
            parent: None,
            role: egui::accesskit::Role::Button,
            actionable: true,
            name: FOLLOW_NAME.to_owned(),
            value: Some(if held.following { "pressed".to_owned() } else { "paused".to_owned() }),
            bounds: follow_rect,
        },
        crate::access::Node {
            key: key(Hit::Pin),
            parent: None,
            role: egui::accesskit::Role::Button,
            actionable: pin_refused.is_none(),
            name: pin_access_name,
            value: pin_refused.map(str::to_owned),
            bounds: pin_rect,
        },
        crate::access::Node {
            key: key(Hit::Close),
            parent: None,
            role: egui::accesskit::Role::Button,
            actionable: true,
            name: CLOSE_NAME.to_owned(),
            value: None,
            bounds: close_rect,
        },
    ];
    let mut hits = vec![(title_rect, Hit::Title), (follow_rect, Hit::Follow), (pin_rect, Hit::Pin), (close_rect, Hit::Close)];

    let subbar_h = c.dossier_subbar_height;
    let subbar_y = header_h;
    let date_text = format!(
        "{} · {}",
        format_date_time(held.hour),
        if held.following { "Following" } else { "Pinned" }
    );
    let label_style = tokens.type_scale.get(TypeRole::Label);
    let has_switch = matches!(read, Some(Read::Ready(d)) if d.choices.len() > 1);
    let switch_w = c.dossier_switch_button_width;
    let switch_h = (subbar_h - gap - gap).max(1.0);
    let date_right = if has_switch {
        let next_rect = Rect::new((w - pad - switch_w).max(0.0), subbar_y + gap, (w - pad).max(0.0), subbar_y + gap + switch_h);
        let prev_rect = Rect::new((next_rect.x0 - btn_gap - switch_w).max(0.0), subbar_y + gap, (next_rect.x0 - btn_gap).max(0.0), subbar_y + gap + switch_h);
        draw_button(&mut b, key(Hit::Prev), prev_rect, "‹", false, false, held.focus == Some(Hit::Prev), radius, tokens, styles, text);
        draw_button(&mut b, key(Hit::Next), next_rect, "›", false, false, held.focus == Some(Hit::Next), radius, tokens, styles, text);
        hits.push((prev_rect, Hit::Prev));
        hits.push((next_rect, Hit::Next));
        nodes.push(crate::access::Node {
            key: key(Hit::Prev),
            parent: None,
            role: egui::accesskit::Role::Button,
            actionable: true,
            name: PREV_NAME.to_owned(),
            value: None,
            bounds: prev_rect,
        });
        nodes.push(crate::access::Node {
            key: key(Hit::Next),
            parent: None,
            role: egui::accesskit::Role::Button,
            actionable: true,
            name: NEXT_NAME.to_owned(),
            value: None,
            bounds: next_rect,
        });
        (prev_rect.x0 - pad).max(pad)
    } else {
        (w - pad).max(pad)
    };
    let shaped_date = text.shape(&date_text, &label_style, Some((date_right - pad).max(0.0)));
    b.text(
        Key::of("leader dossier date"),
        Point::new(pad, baseline(subbar_y, subbar_h, &shaped_date)),
        &shaped_date,
        ink(ColourRole::TextSecondary),
    );
    b.rect(
        Key::of("leader dossier subbar rule"),
        Rect::new(pad, subbar_y + subbar_h - tokens.space.get(SpaceRole::Hair), (w - pad).max(pad), subbar_y + subbar_h),
        &RectStyle::fill(ink(ColourRole::Hairline)),
    );

    let body_top = subbar_y + subbar_h;
    let body = Rect::new(0.0, body_top, w, (h - pad).max(body_top));
    hits.push((body, Hit::Body));

    let clip = b.clip(body);
    b.set_clip(clip);

    let row_h = c.dossier_row_height;
    let card_pad = c.dossier_card_pad;
    let inner_x = pad;
    let inner_w = (w - pad - pad).max(0.0);
    let mut y = body_top + pad - held.scroll;
    let content_start = y;

    let body_style = tokens.type_scale.get(TypeRole::Body);
    let strong_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let fig_style = tokens.type_scale.get(TypeRole::Figure);
    let fig_strong = tokens.type_scale.get(TypeRole::FigureStrong);
    let section_style = tokens.type_scale.get(TypeRole::LabelStrong);

    if let Some(notice) = &held.pin_notice {
        let notice_rect = Rect::new(inner_x, y, inner_x + inner_w, y + row_h + gap);
        b.rect(
            Key::of("leader dossier pin notice bg"),
            notice_rect,
            &RectStyle::fill(ink(ColourRole::FillControl)).radius(radius).stroke(c.control_stroke, ink(ColourRole::Hairline)),
        );
        let shaped = text.shape(notice, &label_style, Some((inner_w - card_pad - card_pad).max(0.0)));
        b.text(
            Key::of("leader dossier pin notice"),
            Point::new(inner_x + card_pad, baseline(y, row_h + gap, &shaped)),
            &shaped,
            ink(ColourRole::TextSecondary),
        );
        nodes.push(crate::access::Node {
            key: Key::of("leader dossier pin notice"),
            parent: None,
            role: egui::accesskit::Role::Label,
            actionable: false,
            name: notice.clone(),
            value: None,
            bounds: notice_rect,
        });
        y += row_h + gap + pad;
    }

    match read {
        None | Some(Read::Loading) => {
            let shaped = text.shape(READING_DOSSIER, &body_style, Some(inner_w));
            b.text(Key::of("leader dossier loading"), Point::new(inner_x, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
            nodes.push(crate::access::Node {
                key: Key::of("leader dossier loading"),
                parent: None,
                role: egui::accesskit::Role::Label,
                actionable: false,
                name: LOADING_LABEL.to_owned(),
                value: Some(READING_DOSSIER.to_owned()),
                bounds: Rect::new(inner_x, y, inner_x + inner_w, y + row_h),
            });
            y += row_h;
        }
        Some(Read::Missing(why) | Read::Unsupported(why)) => {
            let shaped = text.shape(why, &body_style, Some(inner_w));
            b.text(Key::of("leader dossier missing"), Point::new(inner_x, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
            nodes.push(crate::access::Node {
                key: Key::of("leader dossier missing"),
                parent: None,
                role: egui::accesskit::Role::Label,
                actionable: false,
                name: NOT_RECORDED_LABEL.to_owned(),
                value: Some(why.clone()),
                bounds: Rect::new(inner_x, y, inner_x + inner_w, y + row_h),
            });
            y += row_h;
        }
        Some(Read::Empty) => {
            let shaped = text.shape(native_land::detail::leaders::NOT_SERVING, &body_style, Some(inner_w));
            b.text(Key::of("leader dossier empty"), Point::new(inner_x, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
            y += row_h;
        }
        Some(Read::Failed(why)) => {
            let shaped = text.shape(why, &body_style, Some(inner_w));
            b.text(Key::of("leader dossier failed"), Point::new(inner_x, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextNegative));
            nodes.push(crate::access::Node {
                key: Key::of("leader dossier failed"),
                parent: None,
                role: egui::accesskit::Role::Label,
                actionable: false,
                name: why.clone(),
                value: None,
                bounds: Rect::new(inner_x, y, inner_x + inner_w, y + row_h),
            });
            y += row_h + pad;
            let retry_rect = Rect::new(inner_x, y, (inner_x + c.dossier_retry_width).min(inner_x + inner_w), y + c.dossier_retry_height);
            draw_button(&mut b, key(Hit::Retry), retry_rect, TRY_AGAIN, false, false, held.focus == Some(Hit::Retry), radius, tokens, styles, text);
            hits.push((retry_rect, Hit::Retry));
            nodes.push(crate::access::Node {
                key: key(Hit::Retry),
                parent: None,
                role: egui::accesskit::Role::Button,
                actionable: true,
                name: TRY_AGAIN.to_owned(),
                value: None,
                bounds: retry_rect,
            });
            y += c.dossier_retry_height;
        }
        Some(Read::Ready(dossier)) => {
            let portrait_w = c.dossier_portrait_width;
            let portrait_h = c.dossier_portrait_height;
            let portrait_rect = Rect::new(inner_x, y, inner_x + portrait_w, y + portrait_h);
            draw_art(&mut b, Key::of("leader dossier portrait"), portrait_rect, dossier.portrait.as_ref(), "LD", radius, art, tokens, text);
            let portrait_value = match &dossier.portrait_missing {
                Some(why) => Some(why.as_str().to_owned()),
                None => dossier.portrait.as_ref().map(|a| a.short.to_string()),
            };
            nodes.push(crate::access::Node {
                key: Key::of("leader dossier portrait"),
                parent: None,
                role: egui::accesskit::Role::Image,
                actionable: false,
                name: "Portrait".to_owned(),
                value: portrait_value,
                bounds: portrait_rect,
            });

            let meta_x = portrait_rect.x1 + pad;
            let meta_w = (inner_x + inner_w - meta_x).max(0.0);
            let mut my = y;
            let (name_text, name_why, name_missing) = text_shown(&dossier.name);
            let shaped_name = text.shape(&name_text, &strong_style, Some(meta_w));
            b.text(
                Key::of("leader dossier name"),
                Point::new(meta_x, baseline(my, row_h, &shaped_name)),
                &shaped_name,
                ink(if name_missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }),
            );
            nodes.push(crate::access::Node {
                key: Key::of("leader dossier name"),
                parent: None,
                role: egui::accesskit::Role::ListItem,
                actionable: false,
                name: "Commander".to_owned(),
                value: Some(match name_why {
                    Some(why) => format!("{name_text}, {why}"),
                    None => name_text,
                }),
                bounds: Rect::new(meta_x, my, meta_x + meta_w, my + row_h),
            });
            my += row_h;

            let (rank_text, rank_why, rank_missing) = text_shown(&dossier.rank);
            let skill_text = match (whole_of(&dossier.skill), whole_of(&dossier.max_skill)) {
                (Some(s), Some(m)) => format!("★ {s} / {m}"),
                (Some(s), None) => format!("★ {s}"),
                (None, _) => "skill not recorded".to_owned(),
            };
            let rank_line = format!("{rank_text} · {skill_text}");
            let shaped_rank = text.shape(&rank_line, &body_style, Some(meta_w));
            b.text(
                Key::of("leader dossier rank"),
                Point::new(meta_x, baseline(my, row_h, &shaped_rank)),
                &shaped_rank,
                ink(if rank_missing { ColourRole::TextTertiary } else { ColourRole::TextSecondary }),
            );
            nodes.push(crate::access::Node {
                key: Key::of("leader dossier rank"),
                parent: None,
                role: egui::accesskit::Role::ListItem,
                actionable: false,
                name: "Rank and skill".to_owned(),
                value: Some(match rank_why {
                    Some(why) => format!("{rank_line}, {why}"),
                    None => rank_line,
                }),
                bounds: Rect::new(meta_x, my, meta_x + meta_w, my + row_h),
            });
            my += row_h;

            let flag_w = c.dossier_flag_width;
            let flag_h = c.dossier_flag_height;
            let mut country_x = meta_x;
            if let Some(flag) = &dossier.flag {
                let flag_y = my + half((row_h - flag_h).max(0.0));
                let flag_rect = Rect::new(meta_x, flag_y, meta_x + flag_w, flag_y + flag_h);
                draw_art(&mut b, Key::of("leader dossier flag"), flag_rect, Some(flag), &flag.short, tokens.space.get(SpaceRole::Hair), art, tokens, text);
                country_x = flag_rect.x1 + gap;
            }
            let (country_text, country_why, country_missing) = text_shown(&dossier.country);
            let shaped_country = text.shape(&country_text, &body_style, Some((meta_x + meta_w - country_x).max(0.0)));
            b.text(
                Key::of("leader dossier country"),
                Point::new(country_x, baseline(my, row_h, &shaped_country)),
                &shaped_country,
                ink(if country_missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }),
            );
            nodes.push(crate::access::Node {
                key: Key::of("leader dossier country"),
                parent: None,
                role: egui::accesskit::Role::ListItem,
                actionable: false,
                name: "Country".to_owned(),
                value: Some(match country_why {
                    Some(why) => format!("{country_text}, {why}"),
                    None => country_text,
                }),
                bounds: Rect::new(meta_x, my, meta_x + meta_w, my + row_h),
            });
            my += row_h;

            if let Some(why) = &dossier.portrait_missing {
                let shaped_pw = text.shape(why.as_str(), &label_style, Some(meta_w));
                b.text(Key::of("leader dossier portrait why"), Point::new(meta_x, baseline(my, row_h, &shaped_pw)), &shaped_pw, ink(ColourRole::TextTertiary));
                my += row_h;
            }

            y = y.max(portrait_rect.y1).max(my) + section_gap;

            if let Some(status) = &dossier.status {
                let status_rect = Rect::new(inner_x, y, inner_x + inner_w, y + row_h + gap);
                b.rect(
                    Key::of("leader dossier status bg"),
                    status_rect,
                    &RectStyle::fill(ink(ColourRole::FillControl)).radius(radius).stroke(c.control_stroke, ink(ColourRole::HairlineStrong)),
                );
                let shaped = text.shape(status, &body_style, Some((inner_w - card_pad - card_pad).max(0.0)));
                b.text(Key::of("leader dossier status"), Point::new(inner_x + card_pad, baseline(y, row_h + gap, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                nodes.push(crate::access::Node {
                    key: Key::of("leader dossier status"),
                    parent: None,
                    role: egui::accesskit::Role::Label,
                    actionable: false,
                    name: "Status".to_owned(),
                    value: Some(status.clone()),
                    bounds: status_rect,
                });
                y += row_h + gap + section_gap;
            }

            let tile_count = dossier.components.len() as f32;
            let tile_w = ((inner_w - gap * (tile_count - 1.0)) / tile_count).max(0.0);
            let tile_h = c.dossier_skill_tile_height;
            for (i, comp) in dossier.components.iter().enumerate() {
                let tx = inner_x + (tile_w + gap) * (i as f32);
                let tile = Rect::new(tx, y, tx + tile_w, y + tile_h);
                b.rect(
                    Key::of(("leader dossier skill bg", i)),
                    tile,
                    &RectStyle::fill(ink(ColourRole::FillControl)).radius(radius),
                );
                let lbl = text.shape(comp.label, &label_style, Some((tile_w - gap - gap).max(0.0)));
                b.text(
                    Key::of(("leader dossier skill lbl", i)),
                    Point::new(tx + half(tile_w - lbl.width).max(0.0), baseline(y, half(tile_h), &lbl)),
                    &lbl,
                    ink(ColourRole::TextSecondary),
                );
                let (val_str, val_missing, val_why) = match whole_of(&comp.value) {
                    Some(n) => (format_int(n), false, None),
                    None => (NOT_RECORDED_LABEL.to_owned(), true, comp.value.reason().map(|r| r.as_str())),
                };
                let fig = text.shape(&val_str, &fig_strong, Some((tile_w - gap - gap).max(0.0)));
                b.text(
                    Key::of(("leader dossier skill val", i)),
                    Point::new(tx + half(tile_w - fig.width).max(0.0), baseline(y + half(tile_h), half(tile_h), &fig)),
                    &fig,
                    ink(if val_missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }),
                );
                nodes.push(crate::access::Node {
                    key: Key::of(("leader dossier skill", i)),
                    parent: None,
                    role: egui::accesskit::Role::ListItem,
                    actionable: false,
                    name: comp.label.to_owned(),
                    value: Some(match val_why {
                        Some(why) => format!("{val_str}, {why}"),
                        None => val_str,
                    }),
                    bounds: tile,
                });
            }
            y += tile_h + section_gap;

            let (svc_value, svc_why, svc_missing) = match &dossier.service_start {
                ServiceStartRead::Since(hour) => (format!("Serving since {}", format_day(*hour)), None, false),
                ServiceStartRead::Before(hour) => (format!("Serving before {}", format_day(*hour)), None, false),
                ServiceStartRead::Unknown(why) => (NOT_RECORDED_LABEL.to_owned(), Some(why.as_str()), true),
            };
            let svc_start = y;
            let shaped_svc_lbl = text.shape("Service", &section_style, Some(inner_w));
            let shaped_svc_val = text.shape(&svc_value, &body_style, None);
            b.text(Key::of("leader dossier service lbl"), Point::new(inner_x, baseline(y, row_h, &shaped_svc_lbl)), &shaped_svc_lbl, ink(ColourRole::TextSecondary));
            b.text(
                Key::of("leader dossier service val"),
                Point::new((inner_x + inner_w - shaped_svc_val.width).max(inner_x), baseline(y, row_h, &shaped_svc_val)),
                &shaped_svc_val,
                ink(if svc_missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }),
            );
            y += row_h;
            if let Some(why) = svc_why {
                let shaped = text.shape(why, &label_style, Some(inner_w));
                b.text(Key::of("leader dossier service why"), Point::new(inner_x, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                y += row_h;
            }
            nodes.push(crate::access::Node {
                key: Key::of("leader dossier service"),
                parent: None,
                role: egui::accesskit::Role::ListItem,
                actionable: false,
                name: "Service".to_owned(),
                value: Some(match svc_why {
                    Some(why) => format!("{svc_value}, {why}"),
                    None => svc_value,
                }),
                bounds: Rect::new(inner_x, svc_start, inner_x + inner_w, y),
            });
            y += section_gap;

            let combat_start = y;
            let shaped_cb_lbl = text.shape("Combat record", &section_style, Some(inner_w));
            let (cb_summary, cb_sub, cb_why, cb_missing) = match (whole_of(&dossier.combat.fought), whole_of(&dossier.combat.won), whole_of(&dossier.combat.lost)) {
                (Some(f), Some(w_cnt), Some(l_cnt)) => {
                    let decided = w_cnt.saturating_add(l_cnt);
                    let rate = if let Some(share) = dossier.combat.win_share {
                        format!("{}%", (share * 100.0).round() as i64)
                    } else {
                        "no results".to_owned()
                    };
                    let summary = format!("{} won · {} lost · {rate}", format_int(w_cnt), format_int(l_cnt));
                    let sub = if decided > 0 {
                        format!("{} fought · {} unresolved", format_int(f), format_int(dossier.combat.unresolved.unwrap_or(0)))
                    } else if f > 0 {
                        format!("{} fought, none with a result yet", format_int(f))
                    } else {
                        "No battles yet".to_owned()
                    };
                    (summary, Some(sub), None, false)
                }
                _ => {
                    let why = dossier
                        .combat
                        .fought
                        .reason()
                        .or_else(|| dossier.combat.won.reason())
                        .or_else(|| dossier.combat.lost.reason())
                        .map(|r| r.as_str());
                    (NOT_RECORDED_LABEL.to_owned(), None, why, true)
                }
            };
            let shaped_cb_val = text.shape(&cb_summary, &fig_style, None);
            b.text(Key::of("leader dossier combat lbl"), Point::new(inner_x, baseline(y, row_h, &shaped_cb_lbl)), &shaped_cb_lbl, ink(ColourRole::TextSecondary));
            b.text(
                Key::of("leader dossier combat val"),
                Point::new((inner_x + inner_w - shaped_cb_val.width).max(inner_x), baseline(y, row_h, &shaped_cb_val)),
                &shaped_cb_val,
                ink(if cb_missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }),
            );
            y += row_h;
            if let Some(share) = dossier.combat.win_share {
                let meter_h = c.dossier_meter_height;
                let bar = Rect::new(inner_x, y, inner_x + inner_w, y + meter_h);
                b.rect(Key::of("leader dossier combat lost"), bar, &RectStyle::fill(ink(ColourRole::Negative)).radius(radius));
                let won_w = (inner_w * share as f32).clamp(0.0, inner_w);
                if won_w > 0.0 {
                    b.rect(Key::of("leader dossier combat won"), Rect::new(inner_x, y, inner_x + won_w, y + meter_h), &RectStyle::fill(ink(ColourRole::Positive)).radius(radius));
                }
                y += meter_h + gap;
            }
            if let Some(sub) = &cb_sub {
                let shaped = text.shape(sub, &label_style, Some(inner_w));
                b.text(Key::of("leader dossier combat sub"), Point::new(inner_x, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                y += row_h;
            } else if let Some(why) = cb_why {
                let shaped = text.shape(why, &label_style, Some(inner_w));
                b.text(Key::of("leader dossier combat why"), Point::new(inner_x, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                y += row_h;
            }
            nodes.push(crate::access::Node {
                key: Key::of("leader dossier combat"),
                parent: None,
                role: egui::accesskit::Role::ListItem,
                actionable: false,
                name: "Combat record".to_owned(),
                value: Some(match (cb_sub.as_deref(), cb_why) {
                    (Some(sub), _) => format!("{cb_summary}, {sub}"),
                    (None, Some(why)) => format!("{cb_summary}, {why}"),
                    _ => cb_summary,
                }),
                bounds: Rect::new(inner_x, combat_start, inner_x + inner_w, y),
            });
            y += section_gap;

            draw_xp_meter(
                &mut b,
                &mut nodes,
                Key::of("leader dossier xp"),
                "XP",
                &dossier.experience,
                inner_x,
                inner_w,
                &mut y,
                row_h,
                c.dossier_meter_height,
                gap,
                radius,
                tokens,
                text,
            );
            y += section_gap;

            let shaped_asg = text.shape("Assignments", &section_style, Some(inner_w));
            b.text(Key::of("leader dossier assignments head"), Point::new(inner_x, baseline(y, row_h, &shaped_asg)), &shaped_asg, ink(ColourRole::TextSecondary));
            y += row_h;
            if let Some(why) = &dossier.assignments.current_missing {
                let miss_start = y;
                let shaped_m = text.shape(NOT_RECORDED_LABEL, &body_style, Some(inner_w));
                b.text(Key::of("leader dossier assignments miss"), Point::new(inner_x, baseline(y, row_h, &shaped_m)), &shaped_m, ink(ColourRole::TextTertiary));
                y += row_h;
                let shaped_w = text.shape(why.as_str(), &label_style, Some(inner_w));
                b.text(Key::of("leader dossier assignments why"), Point::new(inner_x, baseline(y, row_h, &shaped_w)), &shaped_w, ink(ColourRole::TextSecondary));
                y += row_h;
                nodes.push(crate::access::Node {
                    key: Key::of("leader dossier assignments miss"),
                    parent: None,
                    role: egui::accesskit::Role::ListItem,
                    actionable: false,
                    name: "Current assignment".to_owned(),
                    value: Some(format!("{NOT_RECORDED_LABEL}, {}", why.as_str())),
                    bounds: Rect::new(inner_x, miss_start, inner_x + inner_w, y),
                });
            } else if dossier.assignments.current.is_empty() {
                let shaped_none = text.shape("Unassigned", &body_style, Some(inner_w));
                b.text(Key::of("leader dossier unassigned"), Point::new(inner_x, baseline(y, row_h, &shaped_none)), &shaped_none, ink(ColourRole::TextSecondary));
                nodes.push(crate::access::Node {
                    key: Key::of("leader dossier unassigned"),
                    parent: None,
                    role: egui::accesskit::Role::ListItem,
                    actionable: false,
                    name: "Current assignment".to_owned(),
                    value: Some("Unassigned".to_owned()),
                    bounds: Rect::new(inner_x, y, inner_x + inner_w, y + row_h),
                });
                y += row_h;
            } else {
                for (i, entry) in dossier.assignments.current.iter().enumerate() {
                    let row_start = y;
                    let (aname, awhy, _) = text_shown(&entry.name);
                    let dates = assignment_dates(entry);
                    let line = format!("{aname} · {}", entry.kind_label);
                    let shaped_dates = text.shape(&dates, &label_style, None);
                    let dates_x = (inner_x + inner_w - shaped_dates.width).max(inner_x);
                    let shaped_line = text.shape(&line, &body_style, Some((dates_x - inner_x - gap).max(0.0)));
                    b.text(Key::of(("leader dossier cur asg", i)), Point::new(inner_x, baseline(y, row_h, &shaped_line)), &shaped_line, ink(ColourRole::TextPrimary));
                    b.text(Key::of(("leader dossier cur asg dt", i)), Point::new(dates_x, baseline(y, row_h, &shaped_dates)), &shaped_dates, ink(ColourRole::TextSecondary));
                    y += row_h;
                    if let Some(why) = awhy {
                        let shaped = text.shape(why, &label_style, Some(inner_w));
                        b.text(Key::of(("leader dossier cur asg why", i)), Point::new(inner_x, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                        y += row_h;
                    }
                    nodes.push(crate::access::Node {
                        key: Key::of(("leader dossier cur asg", i)),
                        parent: None,
                        role: egui::accesskit::Role::ListItem,
                        actionable: false,
                        name: line,
                        value: Some(match awhy {
                            Some(why) => format!("{dates}, {why}"),
                            None => dates,
                        }),
                        bounds: Rect::new(inner_x, row_start, inner_x + inner_w, y),
                    });
                }
            }
            if !dossier.assignments.past.is_empty() {
                let shaped_past = text.shape("Earlier assignments", &label_style, Some(inner_w));
                b.text(Key::of("leader dossier past asg head"), Point::new(inner_x, baseline(y, row_h, &shaped_past)), &shaped_past, ink(ColourRole::TextTertiary));
                y += row_h;
                for (i, entry) in dossier.assignments.past.iter().enumerate() {
                    let row_start = y;
                    let (aname, awhy, _) = text_shown(&entry.name);
                    let dates = assignment_dates(entry);
                    let line = format!("{aname} · {}", entry.kind_label);
                    let shaped_dates = text.shape(&dates, &label_style, None);
                    let dates_x = (inner_x + inner_w - shaped_dates.width).max(inner_x);
                    let shaped_line = text.shape(&line, &label_style, Some((dates_x - inner_x - gap).max(0.0)));
                    b.text(Key::of(("leader dossier past asg", i)), Point::new(inner_x, baseline(y, row_h, &shaped_line)), &shaped_line, ink(ColourRole::TextSecondary));
                    b.text(Key::of(("leader dossier past asg dt", i)), Point::new(dates_x, baseline(y, row_h, &shaped_dates)), &shaped_dates, ink(ColourRole::TextTertiary));
                    y += row_h;
                    nodes.push(crate::access::Node {
                        key: Key::of(("leader dossier past asg", i)),
                        parent: None,
                        role: egui::accesskit::Role::ListItem,
                        actionable: false,
                        name: line,
                        value: Some(match awhy {
                            Some(why) => format!("{dates}, {why}"),
                            None => dates,
                        }),
                        bounds: Rect::new(inner_x, row_start, inner_x + inner_w, y),
                    });
                }
            }
            y += section_gap;

            let shaped_tr = text.shape("Traits", &section_style, Some(inner_w));
            b.text(Key::of("leader dossier traits head"), Point::new(inner_x, baseline(y, row_h, &shaped_tr)), &shaped_tr, ink(ColourRole::TextSecondary));
            y += row_h;
            match &dossier.traits {
                TraitsRead::Missing(why) => {
                    let start = y;
                    let shaped_m = text.shape(NOT_RECORDED_LABEL, &body_style, Some(inner_w));
                    b.text(Key::of("leader dossier traits miss"), Point::new(inner_x, baseline(y, row_h, &shaped_m)), &shaped_m, ink(ColourRole::TextTertiary));
                    y += row_h;
                    let shaped_w = text.shape(why.as_str(), &label_style, Some(inner_w));
                    b.text(Key::of("leader dossier traits why"), Point::new(inner_x, baseline(y, row_h, &shaped_w)), &shaped_w, ink(ColourRole::TextSecondary));
                    y += row_h;
                    nodes.push(crate::access::Node {
                        key: Key::of("leader dossier traits miss"),
                        parent: None,
                        role: egui::accesskit::Role::ListItem,
                        actionable: false,
                        name: "Traits".to_owned(),
                        value: Some(format!("{NOT_RECORDED_LABEL}, {}", why.as_str())),
                        bounds: Rect::new(inner_x, start, inner_x + inner_w, y),
                    });
                }
                TraitsRead::Available(traits) if traits.is_empty() => {
                    let shaped = text.shape("No traits", &body_style, Some(inner_w));
                    b.text(Key::of("leader dossier no traits"), Point::new(inner_x, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                    nodes.push(crate::access::Node {
                        key: Key::of("leader dossier no traits"),
                        parent: None,
                        role: egui::accesskit::Role::ListItem,
                        actionable: false,
                        name: "Traits".to_owned(),
                        value: Some("No traits".to_owned()),
                        bounds: Rect::new(inner_x, y, inner_x + inner_w, y + row_h),
                    });
                    y += row_h;
                }
                TraitsRead::Available(traits) => {
                    let icon_size = c.dossier_trait_icon_size;
                    for (i, item) in traits.iter().enumerate() {
                        let (tname, twhy, tmissing) = text_shown(&item.name);
                        let date_short = item.date.short_label();
                        let shaped_date = text.shape(&date_short, &label_style, None);
                        let date_x = (inner_x + inner_w - shaped_date.width).max(inner_x);
                        let mut text_x = inner_x;
                        if let Some(tart) = &item.art {
                            let iy = y + half((row_h - icon_size).max(0.0));
                            let irect = Rect::new(inner_x, iy, inner_x + icon_size, iy + icon_size);
                            draw_art(&mut b, Key::of(("leader dossier trait art", i)), irect, Some(tart), &tart.short, tokens.space.get(SpaceRole::Hair), art, tokens, text);
                            text_x = irect.x1 + gap;
                        }
                        let shaped_name = text.shape(&tname, &body_style, Some((date_x - text_x - gap).max(0.0)));
                        b.text(
                            Key::of(("leader dossier trait", i)),
                            Point::new(text_x, baseline(y, row_h, &shaped_name)),
                            &shaped_name,
                            ink(if tmissing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }),
                        );
                        b.text(Key::of(("leader dossier trait dt", i)), Point::new(date_x, baseline(y, row_h, &shaped_date)), &shaped_date, ink(ColourRole::TextSecondary));
                        let detail = item.date.detail_label();
                        nodes.push(crate::access::Node {
                            key: Key::of(("leader dossier trait", i)),
                            parent: None,
                            role: egui::accesskit::Role::ListItem,
                            actionable: false,
                            name: tname,
                            value: Some(match twhy {
                                Some(why) => format!("{detail}, {why}"),
                                None => detail,
                            }),
                            bounds: Rect::new(inner_x, y, inner_x + inner_w, y + row_h),
                        });
                        y += row_h;
                    }
                }
            }
            y += section_gap;

            let shaped_tn = text.shape("Traits in training", &section_style, Some(inner_w));
            b.text(Key::of("leader dossier training head"), Point::new(inner_x, baseline(y, row_h, &shaped_tn)), &shaped_tn, ink(ColourRole::TextSecondary));
            y += row_h;
            match &dossier.training {
                TrainingRead::Missing(why) => {
                    let start = y;
                    let shaped_m = text.shape(NOT_RECORDED_LABEL, &body_style, Some(inner_w));
                    b.text(Key::of("leader dossier training miss"), Point::new(inner_x, baseline(y, row_h, &shaped_m)), &shaped_m, ink(ColourRole::TextTertiary));
                    y += row_h;
                    let shaped_w = text.shape(why.as_str(), &label_style, Some(inner_w));
                    b.text(Key::of("leader dossier training why"), Point::new(inner_x, baseline(y, row_h, &shaped_w)), &shaped_w, ink(ColourRole::TextSecondary));
                    y += row_h;
                    nodes.push(crate::access::Node {
                        key: Key::of("leader dossier training miss"),
                        parent: None,
                        role: egui::accesskit::Role::ListItem,
                        actionable: false,
                        name: "Traits in training".to_owned(),
                        value: Some(format!("{NOT_RECORDED_LABEL}, {}", why.as_str())),
                        bounds: Rect::new(inner_x, start, inner_x + inner_w, y),
                    });
                }
                TrainingRead::Available(items) if items.is_empty() => {
                    let shaped = text.shape("No traits in training", &body_style, Some(inner_w));
                    b.text(Key::of("leader dossier no training"), Point::new(inner_x, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                    nodes.push(crate::access::Node {
                        key: Key::of("leader dossier no training"),
                        parent: None,
                        role: egui::accesskit::Role::ListItem,
                        actionable: false,
                        name: "Traits in training".to_owned(),
                        value: Some("No traits in training".to_owned()),
                        bounds: Rect::new(inner_x, y, inner_x + inner_w, y + row_h),
                    });
                    y += row_h;
                }
                TrainingRead::Available(items) => {
                    for (i, item) in items.iter().enumerate() {
                        let (tname, _, _) = text_shown(&item.name);
                        draw_xp_meter(
                            &mut b,
                            &mut nodes,
                            Key::of(("leader dossier training", i)),
                            &tname,
                            &item.experience,
                            inner_x,
                            inner_w,
                            &mut y,
                            row_h,
                            c.dossier_meter_height,
                            gap,
                            radius,
                            tokens,
                            text,
                        );
                    }
                }
            }
        }
    }

    let content_height = (y - content_start + pad + pad).max(0.0);
    b.set_clip(ClipId::WIDGET);
    Laid { build: b.finish(), hits, nodes, body, content_height }
}
