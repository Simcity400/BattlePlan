use std::collections::BTreeMap;
use std::sync::Arc;

use app_state::details::{DetailId, Details, Fit, Window};
use dataset::log_read::{Ask, Page};
use game_model::battle_link::{BattleKind, BattleSelection, HourSpan, LandBattleKey, LinkResolution, NavalBattleKey, OccurrenceId, Scope};
use scene_marks::{Color, Fades, Key, Point, Rect, RectStyle, Scene, SceneBuilder, TextMeasure};
use scene_render::{Layer, Placement, Renderer, WidgetId};
use scene_style::{ColourRole, FamilyStyles, SpaceRole, Tokens, TypeRole};
use viewer::battle as surface;

use super::{Spec, land_battle, naval_battle};
use crate::headless::draw::PixelClip;

pub const LAND: &str = native_land::battles_log_view::DETAIL;
pub const NAVAL: &str = native_naval::battles_log_view::DETAIL;
pub const SINKING: &str = native_naval::sinkings_log_view::DETAIL;
pub const SIZE: (f32, f32) = (1040.0, 760.0);
pub const LAND_SPEC: Spec = Spec { endpoint: LAND, size: SIZE, fit: Fit::Centred, pauses: true, facts: false };
pub const NAVAL_SPEC: Spec = Spec { endpoint: NAVAL, size: SIZE, fit: Fit::Centred, pauses: true, facts: false };
pub const SINKING_SPEC: Spec = Spec { endpoint: SINKING, size: SIZE, fit: Fit::Centred, pauses: true, facts: false };

pub const HEADER: f32 = app_state::details::HEADER;
pub const NOTES: f32 = 24.0;
pub const TRANSPORT: f32 = 40.0;
pub const TAB: f32 = 72.0;
pub const DAY: i32 = 24;
pub const PLAY_SECONDS: f64 = 12.0;

pub const LAND_TITLE: &str = "Land Battle";
pub const NAVAL_TITLE: &str = "Naval Battle";
pub const SINKING_TITLE: &str = "Ship Sunk";
pub const NOT_A_BATTLE: &str = "That row names no battle the window can open.";
pub const MAP_OTHER_WINDOW: &str = "The map is showing the battle in the window above. Raise this window to show it here.";
pub const MAP_LENT: &str = "The map is showing a battle in its window.";
pub const MAP_WAITS: &str = "The battle map waits for the campaign’s map to open.";
pub const MAP_PLACE: &str = crate::missing::LOCATION_UNKNOWN;
pub const BATTLE_TIME: &str = "Battle Time";
pub const PLAY: &str = "Play";
pub const PAUSE: &str = "Pause";
pub const CLOSE: &str = "Close Battle Viewer";
pub const BATTLE_TAB: &str = "Battle";
pub const MAP_TAB: &str = "Map";
pub const DETAILS_TAB: &str = land_battle::DETAILS_TAB;
pub const BATTLE_WINDOW: &str = "Battle Window";
pub const NOT_BAKED: &str = "The battle can't be found until this campaign's tables are built.";
pub const NOT_A_LOG: &str = "The battle links were not read as a log";
pub const LAND_COURSE_MISSING: &str = "The recording has no course rows for this battle at this date.";
pub const NAVAL_DETAIL_MISSING: &str = "The recording has no detail rows for this naval battle at this date.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tab {
    Battle,
    Map,
    Details,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Title,
    Close,
    Tab(Tab),
    Play,
    Scrub,
    Retry,
    Body,
    Notes,
}

pub fn key(hit: Hit) -> Key {
    match hit {
        Hit::Title => Key::of("battle title"),
        Hit::Close => Key::of("battle close"),
        Hit::Tab(tab) => Key::of(("battle tab", tab as u8)),
        Hit::Play => Key::of("battle play"),
        Hit::Scrub => Key::of("battle scrub"),
        Hit::Retry => Key::of("battle retry"),
        Hit::Body => Key::of("battle body"),
        Hit::Notes => Key::of("battle notes"),
    }
}

const FOCUS_ORDER: [Hit; 6] = [Hit::Close, Hit::Tab(Tab::Battle), Hit::Tab(Tab::Map), Hit::Tab(Tab::Details), Hit::Play, Hit::Scrub];

pub fn subject(key: &str, occurrence: OccurrenceId) -> String {
    format!("{key}@{}.{}", occurrence.born, occurrence.id)
}

pub fn parse(subject: &str) -> Option<(&str, OccurrenceId)> {
    let (key, occurrence) = subject.rsplit_once('@')?;
    let (born, id) = occurrence.split_once('.')?;
    Some((key, OccurrenceId { born: born.parse().ok()?, id: id.parse().ok()? }))
}

pub fn kind(endpoint: &str) -> Option<BattleKind> {
    match endpoint {
        LAND => Some(BattleKind::Land),
        NAVAL | SINKING => Some(BattleKind::Naval),
        _ => None,
    }
}

pub fn is_sinking(endpoint: &str) -> bool {
    endpoint == SINKING
}

pub fn title(kind: BattleKind) -> &'static str {
    match kind {
        BattleKind::Land => LAND_TITLE,
        BattleKind::Naval => NAVAL_TITLE,
    }
}

pub fn title_for(endpoint: &str) -> Option<&'static str> {
    match endpoint {
        LAND => Some(LAND_TITLE),
        NAVAL => Some(NAVAL_TITLE),
        SINKING => Some(SINKING_TITLE),
        _ => None,
    }
}

pub fn resolve(kind: BattleKind, subject: &str, scope: &Scope, as_of: i32, branch: HourSpan, read: &mut impl FnMut(i32, Ask) -> Result<Page, String>) -> Result<Result<BattleSelection, String>, String> {
    let Some((key, occurrence)) = parse(subject) else { return Ok(Err(NOT_A_BATTLE.into())) };
    let resolution = match kind {
        BattleKind::Land => match LandBattleKey::parse(key) {
            Some(key) => native_land::battle_link::resolve_key_with(read, scope, occurrence, key, as_of)?,
            None => return Ok(Err(game_model::battle_link::OCCURRENCE_KEY_MISSING.into())),
        },
        BattleKind::Naval => match NavalBattleKey::parse(key) {
            Some(key) => native_naval::battle_link::resolve_battle_key_with(read, scope, occurrence, key, as_of)?,
            None => return Ok(Err(game_model::battle_link::OCCURRENCE_KEY_MISSING.into())),
        },
    };
    Ok(match resolution {
        LinkResolution::Linked(link) => link.at_hour(as_of, branch, None),
        LinkResolution::Unlinked { reason, .. } => Err(reason),
    })
}

pub fn links(kind: BattleKind) -> &'static dataset::Descriptor {
    match kind {
        BattleKind::Land => &native_land::battle_link::BATTLE_LINKS,
        BattleKind::Naval => &native_naval::battle_link::BATTLE_LINKS,
    }
}

pub fn read_land_course(
    subject: &str,
    as_of: i32,
    read: &mut impl FnMut(i32, Ask) -> Result<Page, String>,
) -> Result<Option<game_model::land_battle::LandBattleCourse>, String> {
    let Some((key, _)) = parse(subject) else {
        return Ok(None);
    };
    let Some(key) = LandBattleKey::parse(key) else {
        return Ok(None);
    };
    native_land::detail::land_battle::read_course_with(read, key, as_of)
}

pub fn read_naval_detail(
    subject: &str,
    as_of: i32,
    read: &mut impl FnMut(i32, Ask) -> Result<Page, String>,
) -> Result<Option<game_model::naval_battle::NavalBattleDetail>, String> {
    let key_str = parse(subject).map_or(subject, |(key, _)| key);
    let Some(key) = NavalBattleKey::parse(key_str) else {
        return Ok(None);
    };
    native_naval::detail::naval_battle::read_detail_with(read, key, as_of)
}

#[derive(Clone, Debug, PartialEq)]
pub struct SinkingResolution {
    pub summary: Option<game_model::naval_battle::SinkingSummary>,
    pub linked: Result<(BattleSelection, NavalBattleKey), String>,
    pub retryable: bool,
}

pub fn resolve_sinking(
    subject: &str,
    scope: &Scope,
    as_of: i32,
    branch: HourSpan,
    read_sinkings: &mut impl FnMut(i32, Ask) -> Result<Page, String>,
    read_links: &mut impl FnMut(i32, Ask) -> Result<Page, String>,
) -> Result<SinkingResolution, String> {
    let Some((_sink_hour, occurrence)) = game_model::naval_battle::parse_sinking_subject(subject) else {
        return Ok(SinkingResolution {
            summary: None,
            linked: Err(NOT_A_BATTLE.to_owned()),
            retryable: false,
        });
    };
    let Some((summary, occ)) = native_naval::detail::naval_battle::read_sinking_summary_with(read_sinkings, occurrence, as_of)? else {
        return Ok(SinkingResolution {
            summary: None,
            linked: Err(game_model::battle_link::BATTLE_NOT_RECORDED_AT_HOUR.to_owned()),
            retryable: false,
        });
    };
    let linked = match native_naval::battle_link::resolve_sinking_occurrence_with(read_links, scope, &occ, as_of)? {
        LinkResolution::Linked(link) => {
            let key = if let Some(combat) = link.combat {
                Some(NavalBattleKey::Live { combat, first_hour: link.start_hour })
            } else {
                link.result.map(|res| NavalBattleKey::Result { id: res.id })
            };
            match (key, link.at_hour(as_of, branch, Some(summary.sink_hour))) {
                (Some(key), Ok(selection)) => Ok((selection, key)),
                (_, Err(why)) => Err(why),
                (None, Ok(_)) => Err(game_model::battle_link::BATTLE_NOT_RECORDED_AT_HOUR.to_owned()),
            }
        }
        LinkResolution::Unlinked { reason, .. } => Err(reason),
    };
    Ok(SinkingResolution { summary: Some(summary), linked, retryable: false })
}

pub enum Logs {
    Store(std::sync::Arc<std::sync::Mutex<dashboard_engine::store::Store>>),
    Live(std::sync::Arc<dashboard_engine::Live>),
}

pub const NO_ANSWER: &str = "The recording gave no answer for this battle's log";

pub fn read_log(logs: &Logs, descriptor: &'static dataset::Descriptor, hour: i32, ask: Ask) -> Result<Page, String> {
    use dashboard_engine::store::Read as _;
    let instance = descriptor.instance(descriptor.defaults());
    let limit = ask.limit;
    let log = views::LogAsk { offset: u32::try_from(ask.offset).unwrap_or(u32::MAX), limit, filter: ask.filter };
    let request = dashboard_engine::Request { source: 0, hour, generation: 0, serial: 0, window: Some(views::Scope { trailing: None, px: 0, zoom: None, log: Some(log) }) };
    let delivery = match logs {
        Logs::Store(store) => store.lock().unwrap_or_else(std::sync::PoisonError::into_inner).read(&instance, &request),
        Logs::Live(live) => {
            let wanted = dashboard_engine::Wanted::of([request.serial]);
            live.deliver(&[(instance, request)], &wanted).into_iter().next().ok_or(NO_ANSWER)?
        }
    };
    match delivery.found {
        dashboard_engine::Found::Reading { content: dashboard_engine::Content::Window(slice), .. } => match &slice.window.base {
            views::window::Base::Log(page) => Ok((**page).clone()),
            _ => Err(NOT_A_LOG.to_owned()),
        },
        dashboard_engine::Found::Reading { .. } => Err(NOT_A_LOG.to_owned()),
        dashboard_engine::Found::Nothing | dashboard_engine::Found::Outside => Err(NOT_BAKED.to_owned()),
        dashboard_engine::Found::Gap(gap) => Err(gap.reason.to_string()),
        dashboard_engine::Found::Failed(why) | dashboard_engine::Found::NotOverTime(why) | dashboard_engine::Found::NotShown(why) | dashboard_engine::Found::Damaged { why, .. } => Err(why),
    }
}

pub fn play_rate(span: HourSpan) -> f64 {
    (f64::from(span.last - span.first) / PLAY_SECONDS).clamp(1.0, 24.0)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Local {
    span: HourSpan,
    rate: f64,
    position: f64,
    playing: bool,
    jumps: u64,
    from: i32,
    moved: u64,
    seen: Option<i32>,
    sequence: u64,
}

impl Local {
    pub fn new(span: HourSpan, start: i32) -> Self {
        let position = f64::from(start.clamp(span.first, span.last));
        Self { span, rate: play_rate(span), position, playing: false, jumps: 0, from: position as i32, moved: 0, seen: None, sequence: 1 }
    }

    pub fn span(&self) -> HourSpan {
        self.span
    }

    pub fn hour(&self) -> i32 {
        self.position.floor() as i32
    }

    pub fn position(&self) -> f64 {
        self.position
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn rate(&self) -> f64 {
        self.rate
    }

    pub fn jumps(&self) -> u64 {
        self.jumps
    }

    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn moved(&self) -> u64 {
        self.moved
    }

    pub fn resume_from(&self) -> i32 {
        self.seen.map_or(self.from, |seen| self.from.max(seen))
    }

    fn changed(&mut self) {
        self.sequence += 1;
    }

    pub fn play(&mut self) {
        if self.playing || self.span.last <= self.span.first {
            return;
        }
        if self.position >= f64::from(self.span.last) {
            self.position = f64::from(self.span.first);
            self.jumps += 1;
            self.from = self.span.first;
            self.moved = self.sequence + 1;
            self.seen = None;
        }
        self.playing = true;
        self.changed();
    }

    pub fn pause(&mut self) {
        if self.playing {
            self.playing = false;
            self.changed();
        }
    }

    pub fn toggle(&mut self) {
        if self.playing {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn seek(&mut self, position: f64) {
        let next = position.clamp(f64::from(self.span.first), f64::from(self.span.last));
        if next == self.position || !next.is_finite() {
            return;
        }
        self.position = next;
        self.jumps += 1;
        self.from = next.floor() as i32;
        self.moved = self.sequence + 1;
        self.seen = None;
        self.changed();
    }

    pub fn step(&mut self, hours: i32) {
        self.seek(f64::from(self.hour().saturating_add(hours)));
    }

    pub fn advance(&mut self, seconds: f64) -> bool {
        if !self.playing || !(seconds.is_finite() && seconds > 0.0) {
            return false;
        }
        let before = self.hour();
        let last = f64::from(self.span.last);
        self.position = (self.position + seconds * self.rate).min(last);
        if self.position >= last {
            self.playing = false;
            self.changed();
            return true;
        }
        if self.hour() != before {
            self.changed();
            return true;
        }
        false
    }

    pub fn acknowledge(&mut self, hour: i32, sequence: u64) {
        if sequence >= self.moved && hour <= self.hour() {
            self.seen = Some(self.seen.map_or(hour, |seen| seen.max(hour)));
        }
    }

    pub fn sample(&self, branch: u64) -> playback_clock::Sample {
        playback_clock::Sample { branch, position: self.position, playing: self.playing, hours_per_second: self.rate, generation: self.jumps }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ending {
    pub until: i32,
    pub from: i32,
    pub headline: String,
    pub detail: Option<String>,
}

impl Ending {
    pub fn of(selection: &BattleSelection) -> Option<Self> {
        let span = selection.playback_span?;
        let live = selection.live_spans.last().map(|live| live.last);
        match selection.kind {
            BattleKind::Land => {
                if !selection.end_seen {
                    return None;
                }
                let until = span.first.max(span.last.min(live.unwrap_or(span.last - 1)));
                let headline = match selection.end_hour {
                    Some(hour) => format!("The battle ended on {}.", widget_core::date::format_day(hour)),
                    None => format!("The battle ended on {}.", crate::missing::DASH),
                };
                Some(Self { until, from: span.last, headline, detail: None })
            }
            BattleKind::Naval => {
                if selection.result.is_some() {
                    return None;
                }
                let live = live?;
                if live >= selection.as_of_hour {
                    return None;
                }
                let ended = if selection.end_seen { widget_core::date::format_day(live + 1) } else { crate::missing::DASH.to_owned() };
                let headline = format!("The battle ended on {ended}.");
                Some(Self { until: span.first.max(live), from: span.last, headline, detail: Some(crate::missing::RESULT_UNKNOWN.to_owned()) })
            }
        }
    }
}

pub fn gaps(selection: &BattleSelection) -> Vec<HourSpan> {
    let Some(span) = selection.playback_span else { return Vec::new() };
    if selection.kind == BattleKind::Naval && selection.combat.is_none() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut at = span.first;
    for live in &selection.live_spans {
        if live.first > at {
            if let Some(gap) = HourSpan::new(at, (live.first - 1).min(span.last)) {
                out.push(gap);
            }
        }
        at = at.max(live.last + 1);
    }
    let end = match (selection.kind, selection.result) {
        (BattleKind::Naval, Some(result)) => result.from_hour - 1,
        (BattleKind::Naval, None) if selection.end_seen => span.last - 1,
        _ => span.last,
    };
    if at <= end.min(span.last)
        && let Some(gap) = HourSpan::new(at, end.min(span.last))
    {
        out.push(gap);
    }
    out
}

pub fn in_gap(gaps: &[HourSpan], hour: i32) -> bool {
    gaps.iter().any(|gap| gap.contains(hour))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    Wanted,
    Asked,
    Refused(String),
    Ready(Box<BattleSelection>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub id: DetailId,
    pub kind: BattleKind,
    pub sinking: bool,
    pub subject: String,
    pub as_of: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WantedCourse {
    pub id: DetailId,
    pub kind: BattleKind,
    pub subject: String,
    pub as_of: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lend {
    pub id: DetailId,
    pub body: Rect,
    pub sample: playback_clock::Sample,
    pub province: u32,
}

pub fn request(selection: &BattleSelection, clock: &Local, ending: Option<&Ending>) -> Result<surface::Request, String> {
    let observer = selection.observer().map_err(str::to_owned)?;
    let hour = match ending {
        Some(ending) if clock.hour() >= ending.from => clock.hour().min(ending.until),
        _ => clock.hour(),
    };
    Ok(surface::Request {
        branch: selection.scope.branch,
        hour,
        jump: clock.jumps(),
        sequence: clock.sequence(),
        played_from: clock.resume_from(),
        lead_slot: observer.slot,
        lead_tag: observer.tag,
        live: selection.live_spans.iter().map(|span| [span.first, span.last]).collect(),
    })
}

pub fn battle_of(selection: &BattleSelection) -> Option<surface::Battle> {
    match selection.kind {
        BattleKind::Land => selection.combat.map(surface::Battle::land),
        BattleKind::Naval => surface::Battle::naval(selection.combat, selection.result.map(|result| (result.id, result.from_hour))),
    }
}

pub struct Held {
    pub kind: BattleKind,
    pub sinking_window: bool,
    pub subject: String,
    pub link: Link,
    pub land_course: land_battle::CourseState,
    pub naval_detail: naval_battle::DetailState,
    pub sinking: naval_battle::SinkingState,
    pub detail_key: Option<NavalBattleKey>,
    pub tab: Tab,
    pub scroll: f32,
    pub content_height: f32,
    pub clock: Option<Local>,
    pub ending: Option<Ending>,
    pub gaps: Vec<HourSpan>,
    pub view: Option<surface::View>,
    pub presented: Option<(i32, u64)>,
    pub note: Option<String>,
    pub notes: Vec<String>,
    pub hover: Option<surface::Hover>,
    pub reached: bool,
    pub failed: bool,
    pub focus: Option<Hit>,
    pub scrubbing: bool,
    pub pointer: Option<surface::Pointer>,
    widget: Option<WidgetId>,
    scene: Scene,
    rect: Rect,
    laid: Option<Laid>,
    drawn: Option<u64>,
}

impl Held {
    #[cfg(test)]
    fn new(kind: BattleKind, subject: String) -> Self {
        Self::new_window(kind, false, subject)
    }

    fn new_window(kind: BattleKind, sinking_window: bool, subject: String) -> Self {
        Self {
            kind,
            sinking_window,
            subject,
            link: Link::Wanted,
            land_course: land_battle::CourseState::Wanted,
            naval_detail: naval_battle::DetailState::Wanted,
            sinking: if sinking_window { naval_battle::SinkingState::Loading } else { naval_battle::SinkingState::None },
            detail_key: None,
            tab: Tab::Battle,
            scroll: 0.0,
            content_height: 0.0,
            clock: None,
            ending: None,
            gaps: Vec::new(),
            view: None,
            presented: None,
            note: None,
            notes: Vec::new(),
            hover: None,
            reached: false,
            failed: false,
            focus: None,
            scrubbing: false,
            pointer: None,
            widget: None,
            scene: Scene::new(),
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            laid: None,
            drawn: None,
        }
    }

    pub fn land_course_loaded(&mut self, result: Result<Option<game_model::land_battle::LandBattleCourse>, String>) {
        self.land_course = match result {
            Ok(Some(course)) => land_battle::CourseState::Ready(Arc::new(course)),
            Ok(None) => land_battle::CourseState::Missing(LAND_COURSE_MISSING.to_owned()),
            Err(why) => land_battle::CourseState::Failed(why),
        };
    }

    pub fn naval_detail_loaded(&mut self, result: Result<Option<game_model::naval_battle::NavalBattleDetail>, String>) {
        self.naval_detail = match result {
            Ok(Some(detail)) => naval_battle::DetailState::Ready(Arc::new(detail)),
            Ok(None) => naval_battle::DetailState::Missing(NAVAL_DETAIL_MISSING.to_owned()),
            Err(why) => naval_battle::DetailState::Failed(why),
        };
    }

    pub fn sinking_resolved(&mut self, result: Result<SinkingResolution, String>) {
        match result {
            Ok(SinkingResolution { summary, linked: Ok((selection, key)), .. }) => {
                self.linked(Ok(selection));
                self.detail_key = Some(key);
                self.naval_detail = naval_battle::DetailState::Wanted;
                self.sinking = match summary {
                    Some(summary) => naval_battle::SinkingState::Linked { summary: Arc::new(summary), key },
                    None => naval_battle::SinkingState::None,
                };
            }
            Ok(SinkingResolution { summary, linked: Err(why), retryable }) => {
                self.link = Link::Refused(why.clone());
                self.sinking = naval_battle::SinkingState::Unlinked {
                    summary: summary.map(Arc::new),
                    reason: why,
                    retryable,
                };
            }
            Err(why) => {
                self.link = Link::Refused(why.clone());
                self.sinking = naval_battle::SinkingState::Unlinked {
                    summary: None,
                    reason: why,
                    retryable: true,
                };
            }
        }
    }

    pub fn showing_unlinked_sinking(&self) -> bool {
        self.sinking_window && matches!(self.sinking, naval_battle::SinkingState::Loading | naval_battle::SinkingState::Unlinked { .. })
    }

    pub fn max_scroll(&self) -> f32 {
        self.laid.as_ref().map_or(0.0, |laid| laid.max_scroll)
    }

    pub fn scroll_by(&mut self, dy: f32) {
        if !dy.is_finite() {
            return;
        }
        self.scroll = (self.scroll + dy).clamp(0.0, self.max_scroll());
    }

    pub fn selection(&self) -> Option<&BattleSelection> {
        match &self.link {
            Link::Ready(selection) => Some(selection),
            _ => None,
        }
    }

    pub fn linked(&mut self, result: Result<BattleSelection, String>) {
        match result {
            Ok(selection) => {
                self.ending = Ending::of(&selection);
                self.gaps = gaps(&selection);
                self.clock = selection.playback_span.map(|span| Local::new(span, selection.initial_hour));
                self.link = Link::Ready(Box::new(selection));
            }
            Err(why) => self.link = Link::Refused(why),
        }
    }

    pub fn past(&self) -> bool {
        self.ending.as_ref().zip(self.clock.as_ref()).is_some_and(|(ending, clock)| clock.hour() >= ending.from)
    }

    pub fn caught(&mut self) -> bool {
        let Some((ending, clock)) = self.ending.as_ref().zip(self.clock.as_ref()) else { return false };
        let past = clock.hour() >= ending.from;
        let at_end = past && self.presented.is_some_and(|(hour, sequence)| hour >= ending.until && sequence >= clock.moved());
        self.reached = past && (self.reached || at_end || self.failed);
        self.reached
    }

    pub fn battle_note(&self) -> Option<String> {
        let selection = match &self.link {
            Link::Wanted | Link::Asked => return Some(crate::missing::BUSY.into()),
            Link::Refused(why) => return Some(why.clone()),
            Link::Ready(selection) => selection,
        };
        let Some(clock) = &self.clock else { return Some(crate::missing::DATA_MISSING.into()) };
        if self.reached {
            let ending = self.ending.as_ref()?;
            return Some(ending.detail.as_ref().map_or_else(|| ending.headline.clone(), |detail| format!("{} {detail}", ending.headline)));
        }
        let hour = match &self.ending {
            Some(ending) if clock.hour() >= ending.from => clock.hour().min(ending.until),
            _ => clock.hour(),
        };
        match selection.battle_tab_refusal(hour) {
            Some(_) if selection.selection_at(hour).is_err() => Some(crate::missing::HOUR_MISSING.to_owned()),
            Some(_) => Some(crate::missing::DATA_MISSING.to_owned()),
            None => self.note.clone(),
        }
    }

    pub fn wants_view(&self) -> bool {
        !self.showing_unlinked_sinking()
            && self.tab == Tab::Battle
            && !self.reached
            && self.selection().zip(self.clock.as_ref()).is_some_and(|(selection, clock)| {
                let hour = match &self.ending {
                    Some(ending) if clock.hour() >= ending.from => clock.hour().min(ending.until),
                    _ => clock.hour(),
                };
                selection.battle_tab_refusal(hour).is_none()
            })
    }

    pub fn press(&mut self, hit: Hit) -> bool {
        match hit {
            Hit::Tab(tab) => {
                let changed = self.tab != tab;
                self.tab = tab;
                changed
            }
            Hit::Play => {
                if let Some(clock) = &mut self.clock {
                    clock.toggle();
                }
                true
            }
            Hit::Retry => {
                if self.kind == BattleKind::Land && matches!(self.land_course, land_battle::CourseState::Failed(_)) {
                    self.land_course = land_battle::CourseState::Wanted;
                    return true;
                }
                if self.kind == BattleKind::Naval && matches!(self.naval_detail, naval_battle::DetailState::Failed(_)) {
                    self.naval_detail = naval_battle::DetailState::Wanted;
                    return true;
                }
                if matches!(self.sinking, naval_battle::SinkingState::Unlinked { retryable: true, .. }) {
                    self.link = Link::Wanted;
                    self.sinking = naval_battle::SinkingState::Loading;
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    pub fn key(&mut self, key: egui::Key, shift: bool) -> bool {
        if self.tab == Tab::Details || self.showing_unlinked_sinking() {
            let page = self.laid.as_ref().map_or(240.0, |laid| laid.body.height().max(40.0));
            match key {
                egui::Key::ArrowUp => {
                    self.scroll_by(-40.0);
                    return true;
                }
                egui::Key::ArrowDown => {
                    self.scroll_by(40.0);
                    return true;
                }
                egui::Key::PageUp => {
                    self.scroll_by(-page);
                    return true;
                }
                egui::Key::PageDown => {
                    self.scroll_by(page);
                    return true;
                }
                _ => {}
            }
        }
        let Some(clock) = &mut self.clock else { return false };
        match key {
            egui::Key::Space => clock.toggle(),
            egui::Key::ArrowLeft => clock.step(if shift { -DAY } else { -1 }),
            egui::Key::ArrowRight => clock.step(if shift { DAY } else { 1 }),
            egui::Key::Home => clock.seek(f64::from(clock.span().first)),
            egui::Key::End => clock.seek(f64::from(clock.span().last)),
            _ => return false,
        }
        true
    }

    pub fn scrub_to(&mut self, x: f32) {
        let (Some(laid), Some(clock)) = (&self.laid, &mut self.clock) else { return };
        let track = laid.track;
        if track.width() <= 0.0 {
            return;
        }
        let span = clock.span();
        let at = ((x - self.rect.x0 - track.x0) / track.width()).clamp(0.0, 1.0);
        clock.seek((f64::from(span.first) + f64::from(at) * f64::from(span.last - span.first)).round());
    }

    pub fn body(&self) -> Option<Rect> {
        self.laid.as_ref().map(|laid| Rect::new(self.rect.x0 + laid.body.x0, self.rect.y0 + laid.body.y0, self.rect.x0 + laid.body.x1, self.rect.y0 + laid.body.y1))
    }

    pub fn focus_next(&mut self, back: bool) -> bool {
        let at = self.focus.and_then(|focus| FOCUS_ORDER.iter().position(|hit| *hit == focus));
        self.focus = match (at, back) {
            (None, false) => Some(FOCUS_ORDER[0]),
            (None, true) => None,
            (Some(at), false) => FOCUS_ORDER.get(at + 1).copied(),
            (Some(0), true) => None,
            (Some(at), true) => Some(FOCUS_ORDER[at - 1]),
        };
        self.focus.is_some()
    }
}

struct Laid {
    hits: Vec<(Rect, Hit)>,
    nodes: Vec<crate::access::Node>,
    body: Rect,
    track: Rect,
    content_height: f32,
    max_scroll: f32,
}

#[derive(Default)]
pub struct Battles {
    held: BTreeMap<DetailId, Held>,
    viewport: Option<Rect>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Census {
    pub windows: usize,
    pub targets: usize,
    pub gpu_bytes: u64,
    pub cpu_bytes: u64,
}

fn clip_of(rect: Rect, size: [u32; 2]) -> Option<PixelClip> {
    let x0 = rect.x0.max(0.0) as u32;
    let y0 = rect.y0.max(0.0) as u32;
    let x1 = (rect.x1.max(0.0) as u32).min(size[0]);
    let y1 = (rect.y1.max(0.0) as u32).min(size[1]);
    (x1 > x0 && y1 > y0).then_some(PixelClip { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
}

fn meet(a: Rect, b: Rect) -> Option<Rect> {
    let cut = Rect::new(a.x0.max(b.x0), a.y0.max(b.y0), a.x1.min(b.x1), a.y1.min(b.y1));
    (cut.x1 > cut.x0 && cut.y1 > cut.y0).then_some(cut)
}

pub enum Body<'a> {
    Battle(&'a mut surface::View, Rect, PixelClip),
    Map(PixelClip),
}

pub struct Pane<'a> {
    pub id: DetailId,
    pub widget: WidgetId,
    pub clip: PixelClip,
    pub body: Option<Body<'a>>,
}

impl Battles {
    pub fn has(&self, id: DetailId) -> bool {
        self.held.contains_key(&id)
    }

    pub fn get(&self, id: DetailId) -> Option<&Held> {
        self.held.get(&id)
    }

    pub fn get_mut(&mut self, id: DetailId) -> Option<&mut Held> {
        self.held.get_mut(&id)
    }

    pub fn ids(&self) -> Vec<DetailId> {
        self.held.keys().copied().collect()
    }

    pub fn follow(&mut self, details: &Details, renderer: &mut Renderer) -> Vec<Wanted> {
        let open: Vec<&Window> = details.windows().iter().filter(|window| kind(&window.endpoint).is_some()).collect();
        let gone: Vec<DetailId> = self.held.keys().filter(|id| !open.iter().any(|window| window.id == **id)).copied().collect();
        for id in gone {
            if let Some(held) = self.held.remove(&id)
                && let Some(widget) = held.widget
            {
                let _ = renderer.remove_widget(widget);
            }
        }
        let mut wanted = Vec::new();
        for window in open {
            let Some(kind) = kind(&window.endpoint) else { continue };
            let sinking = is_sinking(&window.endpoint);
            let held = self.held.entry(window.id).or_insert_with(|| Held::new_window(kind, sinking, window.subject.clone()));
            if held.link == Link::Wanted {
                held.link = Link::Asked;
                wanted.push(Wanted { id: window.id, kind, sinking, subject: window.subject.clone(), as_of: window.hour });
            }
        }
        wanted
    }

    pub fn linked(&mut self, id: DetailId, result: Result<BattleSelection, String>) {
        if let Some(held) = self.held.get_mut(&id) {
            held.linked(result);
        }
    }

    pub fn sinking_resolved(&mut self, id: DetailId, result: Result<SinkingResolution, String>) {
        if let Some(held) = self.held.get_mut(&id) {
            held.sinking_resolved(result);
        }
    }

    pub fn follow_courses(&mut self, details: &Details) -> Vec<WantedCourse> {
        let mut wanted = Vec::new();
        for window in details.windows() {
            let Some(held) = self.held.get_mut(&window.id) else { continue };
            match held.kind {
                BattleKind::Land if held.land_course == land_battle::CourseState::Wanted => {
                    held.land_course = land_battle::CourseState::Loading;
                    wanted.push(WantedCourse { id: window.id, kind: BattleKind::Land, subject: window.subject.clone(), as_of: window.hour });
                }
                BattleKind::Naval if held.naval_detail == naval_battle::DetailState::Wanted => {
                    if held.sinking_window {
                        if let Some(key) = held.detail_key {
                            held.naval_detail = naval_battle::DetailState::Loading;
                            wanted.push(WantedCourse {
                                id: window.id,
                                kind: BattleKind::Naval,
                                subject: key.encode(),
                                as_of: window.hour,
                            });
                        }
                    } else {
                        held.naval_detail = naval_battle::DetailState::Loading;
                        wanted.push(WantedCourse {
                            id: window.id,
                            kind: BattleKind::Naval,
                            subject: window.subject.clone(),
                            as_of: window.hour,
                        });
                    }
                }
                _ => {}
            }
        }
        wanted
    }

    pub fn land_course_loaded(&mut self, id: DetailId, result: Result<Option<game_model::land_battle::LandBattleCourse>, String>) {
        if let Some(held) = self.held.get_mut(&id) {
            held.land_course_loaded(result);
        }
    }

    pub fn naval_detail_loaded(&mut self, id: DetailId, result: Result<Option<game_model::naval_battle::NavalBattleDetail>, String>) {
        if let Some(held) = self.held.get_mut(&id) {
            held.naval_detail_loaded(result);
        }
    }

    pub fn advance(&mut self, seconds: f64) -> bool {
        let mut playing = false;
        for held in self.held.values_mut() {
            if let Some(clock) = &mut held.clock {
                clock.advance(seconds);
                playing |= clock.playing();
            }
        }
        playing
    }

    pub fn borrow_map(&self) -> bool {
        self.held.values().any(|held| held.tab != Tab::Details)
    }

    pub fn waiting(&self) -> bool {
        self.held.values().any(|held| held.tab == Tab::Battle && held.view.is_none() && held.note.as_deref() == Some(viewer::embed::BATTLE_WAITS))
    }

    pub fn lend(&self, details: &Details) -> Option<Lend> {
        let window = details.windows().iter().rev().find(|window| self.held.get(&window.id).is_some_and(|held| held.tab == Tab::Map))?;
        let held = self.held.get(&window.id)?;
        let selection = held.selection()?;
        let province = selection.province?;
        let clock = held.clock.as_ref()?;
        let body = held.body()?;
        let body = self.viewport.map_or(Some(body), |view| meet(body, view))?;
        Some(Lend { id: window.id, body, sample: clock.sample(selection.scope.branch), province })
    }

    #[expect(clippy::too_many_arguments, reason = "one pass over every battle window: its state, size, style and the shared renderer")]
    pub fn sync(&mut self, details: &Details, viewport: Rect, renderer: &mut Renderer, tokens: &Tokens, text: &dyn TextMeasure, ppp: f32, revision: u64, lent: Option<DetailId>, map_ready: bool) -> Result<(), String> {
        self.sync_with_countries(details, viewport, renderer, tokens, text, ppp, revision, lent, map_ready, &|_| None, 0)
    }

    #[expect(clippy::too_many_arguments, reason = "one pass over every battle window with country-name resolution")]
    pub fn sync_with_countries(
        &mut self,
        details: &Details,
        viewport: Rect,
        renderer: &mut Renderer,
        tokens: &Tokens,
        text: &dyn TextMeasure,
        ppp: f32,
        revision: u64,
        lent: Option<DetailId>,
        map_ready: bool,
        resolve_country: &dyn Fn(u32) -> Option<String>,
        country_revision: u64,
    ) -> Result<(), String> {
        self.viewport = Some(viewport);
        for window in details.windows() {
            let Some(held) = self.held.get_mut(&window.id) else { continue };
            let rect = super::host::pixels(window.rect, ppp);
            let widget = match held.widget {
                Some(widget) => widget,
                None => {
                    let widget = renderer.add_widget(Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                    held.widget = Some(widget);
                    widget
                }
            };
            if held.rect != rect {
                renderer.set_placement(widget, Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                held.rect = rect;
            }
            held.caught();
            let map_note = match (held.tab, held.selection()) {
                (Tab::Map, Some(selection)) if selection.province.is_none() => Some(MAP_PLACE.to_owned()),
                (Tab::Map, Some(_)) if lent != Some(window.id) && lent.is_some() => Some(MAP_OTHER_WINDOW.to_owned()),
                (Tab::Map, Some(_)) if !map_ready => Some(MAP_WAITS.to_owned()),
                (Tab::Map, None) => held.battle_note(),
                (Tab::Map, Some(_)) | (Tab::Details, _) => None,
                (Tab::Battle, _) => held.battle_note(),
            };
            let picture = held.tab == Tab::Battle && map_note.is_none() && held.view.as_ref().is_some_and(|view| view.cost().targets > 0);
            let (stamp, made) = {
                let look = Look { title: &window.title, as_of: window.hour, held, note: map_note.as_deref(), picture, resolve_country, country_revision };
                let stamp = look.stamp(rect, revision);
                (stamp, (held.drawn != Some(stamp)).then(|| lay(&look, (rect.width(), rect.height()), ppp, tokens, text)))
            };
            if let Some((build, laid)) = made {
                held.scene.reconcile(build, Fades::NONE);
                renderer.apply(widget, &held.scene.patch()).map_err(|why| why.to_string())?;
                held.content_height = laid.content_height;
                held.scroll = held.scroll.clamp(0.0, laid.max_scroll);
                held.laid = Some(laid);
                held.drawn = Some(stamp);
            }
        }
        Ok(())
    }

    pub fn at(&self, details: &Details, px: [f32; 2]) -> Option<(usize, DetailId, Hit)> {
        details.windows().iter().enumerate().rev().find_map(|(index, window)| {
            let held = self.held.get(&window.id)?;
            let r = self.viewport.map_or(Some(held.rect), |view| meet(held.rect, view))?;
            if !(px[0] >= r.x0 && px[0] < r.x1 && px[1] >= r.y0 && px[1] < r.y1) {
                return None;
            }
            let local = [px[0] - held.rect.x0, px[1] - held.rect.y0];
            let hit = held.laid.as_ref().and_then(|laid| laid.hits.iter().rev().find(|(hit, _)| local[0] >= hit.x0 && local[0] < hit.x1 && local[1] >= hit.y0 && local[1] < hit.y1).map(|(_, hit)| *hit));
            Some((index, window.id, hit.unwrap_or(Hit::Body)))
        })
    }

    pub fn hit_of(&self, id: DetailId, key: Key) -> Option<Hit> {
        let laid = self.held.get(&id)?.laid.as_ref()?;
        laid.nodes.iter().find(|node| node.key == key).and_then(|node| laid.hits.iter().find(|(_, hit)| self::key(*hit) == node.key).map(|(_, hit)| *hit))
    }

    pub fn panes<'a>(&'a mut self, details: &Details, size: [u32; 2], lent: Option<DetailId>) -> Vec<Pane<'a>> {
        let viewport = self.viewport;
        let order: Vec<DetailId> = details.windows().iter().map(|window| window.id).collect();
        let mut held: BTreeMap<DetailId, &'a mut Held> = self.held.iter_mut().map(|(id, held)| (*id, held)).collect();
        let mut out = Vec::new();
        for id in order {
            let Some(held) = held.remove(&id) else { continue };
            let Some(widget) = held.widget else { continue };
            let Some(clip) = viewport.map_or(Some(held.rect), |view| meet(held.rect, view)).and_then(|rect| clip_of(rect, size)) else { continue };
            let body_rect = held.body().and_then(|body| viewport.map_or(Some(body), |view| meet(body, view)));
            let body = match (held.tab, body_rect) {
                (Tab::Map, Some(body)) if lent == Some(id) => clip_of(body, size).map(Body::Map),
                (Tab::Battle, Some(body)) if !held.reached && held.note_free() => {
                    let origin = held.body().unwrap_or(body);
                    let clip = clip_of(body, size);
                    held.view.as_mut().zip(clip).map(|(view, clip)| Body::Battle(view, origin, clip))
                }
                _ => None,
            };
            out.push(Pane { id, widget, clip, body });
        }
        out
    }

    pub fn access(&self, details: &Details, ppp: f32) -> Vec<crate::access::Window> {
        details
            .windows()
            .iter()
            .filter_map(|window| {
                let held = self.held.get(&window.id)?;
                let laid = held.laid.as_ref()?;
                let rect = egui::Rect::from_min_max(egui::pos2(held.rect.x0 / ppp, held.rect.y0 / ppp), egui::pos2(held.rect.x1 / ppp, held.rect.y1 / ppp));
                let nodes = laid.nodes.iter().map(|node| crate::access::Node { key: node.key, parent: None, role: node.role, actionable: node.actionable, name: node.name.clone(), value: node.value.clone(), bounds: node.bounds }).collect();
                Some(crate::access::Window { id: window.id, stamp: window.stamp, title: window.title.clone(), rect, nodes })
            })
            .collect()
    }

    pub fn faults(&self, id: DetailId) -> Option<scene_marks::Faults> {
        self.held.get(&id).map(|held| held.scene.faults())
    }

    pub fn census(&self) -> Census {
        let mut census = Census { windows: self.held.len(), ..Census::default() };
        for held in self.held.values() {
            let (pool, order) = (held.scene.pool_len() as u64, held.scene.order_len() as u64);
            census.gpu_bytes += pool * 64 + order * 4;
            census.cpu_bytes += pool * 64 + order * 4 + held.scene.record_count() as u64 * 64;
            if let Some(view) = &held.view {
                let cost = view.cost();
                census.targets += cost.targets;
                census.gpu_bytes += cost.gpu_bytes;
            }
        }
        census
    }

    pub fn forget(&mut self) {
        for held in self.held.values_mut() {
            held.widget = None;
            held.laid = None;
            held.drawn = None;
            held.view = None;
            held.scene = Scene::new();
        }
    }

    pub fn drop_all(&mut self, renderer: &mut Renderer) {
        for (_, held) in std::mem::take(&mut self.held) {
            if let Some(widget) = held.widget {
                let _ = renderer.remove_widget(widget);
            }
        }
    }
}

impl Held {
    fn note_free(&self) -> bool {
        self.battle_note().is_none() || self.view.as_ref().is_some_and(|view| view.cost().targets > 0) && self.note.is_none()
    }
}

impl Held {
    pub fn point(&mut self, at: Option<[f32; 2]>, press: Option<bool>, wheel: f32, modifiers: egui::Modifiers) {
        let local = self.body().zip(at).map(|(body, at)| [at[0] - body.x0, at[1] - body.y0]);
        if at.is_none() {
            self.hover = None;
        }
        let pointer = self.pointer.get_or_insert_with(surface::Pointer::default);
        if let Some(local) = local {
            pointer.at = Some(local);
            if let Some(down) = press {
                pointer.presses.push((down, local));
                pointer.held = down;
            }
        } else if at.is_none() {
            pointer.at = None;
        }
        pointer.wheel += wheel;
        pointer.shift = modifiers.shift;
        pointer.ctrl = modifiers.ctrl;
    }
}

pub struct Pass<'a> {
    pub view: &'a mut surface::View,
    pub origin: [f32; 2],
    pub ppp: f32,
}

impl crate::headless::draw::PreparedPass for Pass<'_> {
    fn prepare(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target_size: [u32; 2], _layout: &crate::headless::draw::DrawLayout) -> Vec<wgpu::CommandBuffer> {
        self.view.prepare(encoder, target_size, self.origin, self.ppp)
    }

    fn render(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, target_size: [u32; 2], clip: Option<PixelClip>) {
        let clip = clip.unwrap_or(PixelClip { x: 0, y: 0, width: target_size[0], height: target_size[1] });
        self.view.render(encoder, target, [clip.x, clip.y, clip.width, clip.height]);
    }
}

struct Look<'a> {
    title: &'a str,
    as_of: i32,
    held: &'a Held,
    note: Option<&'a str>,
    picture: bool,
    resolve_country: &'a dyn Fn(u32) -> Option<String>,
    country_revision: u64,
}

impl Look<'_> {
    fn stamp(&self, rect: Rect, revision: u64) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.title.hash(&mut hasher);
        self.as_of.hash(&mut hasher);
        self.country_revision.hash(&mut hasher);
        [rect.width().to_bits(), rect.height().to_bits()].hash(&mut hasher);
        revision.hash(&mut hasher);
        self.held.tab.hash(&mut hasher);
        self.held.scroll.to_bits().hash(&mut hasher);
        self.held.focus.map(key).map(|key| key.0).hash(&mut hasher);
        self.note.hash(&mut hasher);
        self.picture.hash(&mut hasher);
        self.held.notes.hash(&mut hasher);
        self.held.hover.as_ref().map(|hover| (&hover.label, &hover.detail)).hash(&mut hasher);
        self.held.land_course.hash_into(&mut hasher);
        self.held.naval_detail.hash_into(&mut hasher);
        self.held.sinking.hash_into(&mut hasher);
        if let Some(clock) = &self.held.clock {
            [clock.hour(), clock.span().first, clock.span().last].hash(&mut hasher);
            clock.playing().hash(&mut hasher);
        }
        hasher.finish()
    }
}

fn hour_text(hour: i32, gaps: &[HourSpan]) -> String {
    let date = widget_core::date::format_date_time(hour);
    if in_gap(gaps, hour) { format!("{date} · {}", crate::missing::RECORDING_GAP) } else { date }
}

fn lay(look: &Look<'_>, size: (f32, f32), ppp: f32, tokens: &Tokens, text: &dyn TextMeasure) -> (scene_marks::Build, Laid) {
    let styles = FamilyStyles::at(tokens.scale);
    let c = &styles.chrome;
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let held = look.held;
    let (w, h) = size;
    let header = HEADER * ppp;
    let pad = tokens.space.get(SpaceRole::Sm);
    let half_pad = f32::midpoint(pad, 0.0);
    let mut b = SceneBuilder::new();
    let mut hits = Vec::new();
    let mut nodes = Vec::new();
    let focus_ring = |b: &mut SceneBuilder, hit: Hit, rect: Rect| {
        if held.focus == Some(hit) {
            b.rect(Key::of(("battle focus", key(hit).0)), rect, &RectStyle::fill(Color::TRANSPARENT).stroke(c.focus_stroke, ink(ColourRole::FocusRing)));
        }
    };
    super::panel(&mut b, Key::of("battle panel"), Rect::new(0.0, 0.0, w, h), pad, c.control_stroke, tokens);
    b.rect(Key::of("battle header"), Rect::new(0.0, 0.0, w, header), &RectStyle::fill(ink(ColourRole::FillControl)).radius(pad));
    let title_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let label_style = tokens.type_scale.get(TypeRole::Label);
    let body_style = tokens.type_scale.get(TypeRole::Body);
    let close = Rect::new(w - header, 0.0, w, header);
    let tabs_right = close.x0 - pad;
    let tab_w = c.battle_tab_width;
    let tab_rects = [
        (Tab::Battle, Rect::new(tabs_right - (tab_w + tab_w + tab_w), half_pad, tabs_right - (tab_w + tab_w), header - half_pad)),
        (Tab::Map, Rect::new(tabs_right - (tab_w + tab_w), half_pad, tabs_right - tab_w, header - half_pad)),
        (Tab::Details, Rect::new(tabs_right - tab_w, half_pad, tabs_right, header - half_pad)),
    ];
    let title_room = (tab_rects[0].1.x0 - (pad + pad)).max(0.0);
    let clock_span = held.clock.as_ref().map(Local::span);
    let (display_title, span_text) = match held.kind {
        BattleKind::Land => (
            land_battle::header_title(held.land_course.course(), look.title),
            land_battle::header_span(held.land_course.course(), look.as_of, clock_span),
        ),
        BattleKind::Naval => (
            naval_battle::header_title(held.naval_detail.detail(), &held.sinking, look.title),
            naval_battle::header_span(held.naval_detail.detail(), &held.sinking, look.as_of, clock_span),
        ),
    };
    let has_dynamic = (held.kind == BattleKind::Land && held.land_course.course().is_some())
        || (held.kind == BattleKind::Naval && (held.naval_detail.detail().is_some() || held.sinking.summary().is_some()));
    let title_line = match &span_text {
        Some(span) if has_dynamic => format!("{display_title} · {span}"),
        _ => display_title.clone(),
    };
    let shaped = text.shape(&title_line, &title_style, Some(title_room));
    b.text(key(Hit::Title), Point::new(pad, widget_core::ctx::baseline(0.0, header, &shaped)), &shaped, ink(ColourRole::TextPrimary));
    nodes.push(crate::access::Node { key: key(Hit::Title), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: display_title, value: span_text, bounds: Rect::new(0.0, 0.0, title_room, header) });
    hits.push((Rect::new(0.0, 0.0, tab_rects[0].1.x0, header), Hit::Title));
    for (tab, rect) in tab_rects {
        let on = held.tab == tab;
        b.rect(Key::of(("battle tab fill", tab as u8)), rect, &RectStyle::fill(ink(if on { ColourRole::FillControlHover } else { ColourRole::FillControl })).radius(half_pad));
        let name = match tab {
            Tab::Battle => BATTLE_TAB,
            Tab::Map => MAP_TAB,
            Tab::Details => DETAILS_TAB,
        };
        let shaped = text.shape(name, if on { &title_style } else { &body_style }, Some(rect.width()));
        b.text(key(Hit::Tab(tab)), Point::new(rect.x0 + f32::midpoint(rect.width() - shaped.width, 0.0), widget_core::ctx::baseline(rect.y0, rect.height(), &shaped)), &shaped, ink(if on { ColourRole::TextPrimary } else { ColourRole::TextSecondary }));
        focus_ring(&mut b, Hit::Tab(tab), rect);
        hits.push((rect, Hit::Tab(tab)));
        nodes.push(crate::access::Node { key: key(Hit::Tab(tab)), parent: None, role: egui::accesskit::Role::Tab, actionable: true, name: name.to_owned(), value: on.then(|| "selected".to_owned()), bounds: rect });
    }
    focus_ring(&mut b, Hit::Close, close);
    let cross = text.shape("×", &title_style, None);
    b.text(key(Hit::Close), Point::new(close.x0 + f32::midpoint(close.width() - cross.width, 0.0), widget_core::ctx::baseline(0.0, header, &cross)), &cross, ink(ColourRole::TextSecondary));
    hits.push((close, Hit::Close));
    nodes.push(crate::access::Node { key: key(Hit::Close), parent: None, role: egui::accesskit::Role::Button, actionable: true, name: CLOSE.to_owned(), value: None, bounds: close });

    let transport = Rect::new(0.0, (h - c.battle_transport_height).max(header), w, h);
    let notes_line = Rect::new(0.0, (transport.y0 - c.battle_notes_height).max(header), w, transport.y0);
    let local_hour = held.clock.as_ref().map_or(look.as_of, Local::hour);
    let unlinked_sinking = held.showing_unlinked_sinking();
    let body_top = if !unlinked_sinking && notes_line.y0 > header + c.battle_sides_height + pad {
        let sides_rect = Rect::new(0.0, header + half_pad, w, header + half_pad + c.battle_sides_height);
        match held.kind {
            BattleKind::Land => land_battle::lay_sides(&mut b, sides_rect, &held.land_course, local_hour, look.as_of, clock_span, look.resolve_country, tokens, text, &mut nodes),
            BattleKind::Naval => naval_battle::lay_sides(&mut b, sides_rect, &held.naval_detail, local_hour, look.as_of, clock_span, look.resolve_country, tokens, text, &mut nodes),
        }
        sides_rect.y1 + half_pad
    } else {
        header
    };
    let body = Rect::new(0.0, body_top, w, notes_line.y0.max(body_top));
    let mut content_height = 0.0;
    let mut max_scroll = 0.0;
    if unlinked_sinking {
        let inner = body.inset(pad);
        b.rect(Key::of("battle body"), inner, &RectStyle::fill(ink(ColourRole::SurfaceCanvas)).radius(half_pad));
        hits.push((body, Hit::Body));
        let laid = naval_battle::lay_unlinked_sinking(&mut b, inner, &held.sinking, held.scroll, look.resolve_country, tokens, text);
        content_height = laid.content_height;
        max_scroll = (laid.content_height - inner.height()).max(0.0);
        if let Some(retry) = laid.retry_rect {
            hits.push((retry, Hit::Retry));
        }
        nodes.extend(laid.nodes);
    } else if held.tab == Tab::Details {
        let inner = body.inset(pad);
        b.rect(Key::of("battle body"), inner, &RectStyle::fill(ink(ColourRole::SurfaceCanvas)).radius(half_pad));
        hits.push((body, Hit::Body));
        match held.kind {
            BattleKind::Land => {
                let laid = land_battle::lay_details(&mut b, inner, &held.land_course, local_hour, look.as_of, clock_span, held.scroll, tokens, text);
                content_height = laid.content_height;
                max_scroll = (laid.content_height - inner.height()).max(0.0);
                if let Some(retry) = laid.retry_rect {
                    hits.push((retry, Hit::Retry));
                }
                nodes.extend(laid.nodes);
            }
            BattleKind::Naval => {
                let laid = naval_battle::lay_details(&mut b, inner, &held.naval_detail, &held.sinking, local_hour, look.as_of, clock_span, held.scroll, tokens, text);
                content_height = laid.content_height;
                max_scroll = (laid.content_height - inner.height()).max(0.0);
                if let Some(retry) = laid.retry_rect {
                    hits.push((retry, Hit::Retry));
                }
                nodes.extend(laid.nodes);
            }
        }
    } else {
        if !look.picture {
            b.rect(Key::of("battle body"), body.inset(pad), &RectStyle::fill(ink(ColourRole::SurfaceCanvas)).radius(half_pad));
        }
        let note = look.note.map(str::to_owned);
        if let Some(note) = &note {
            let shaped = text.shape(note, &body_style, Some((body.width() - (pad + pad + pad + pad)).max(0.0)));
            b.text(key(Hit::Body).child("note"), Point::new(body.x0 + f32::midpoint(body.width() - shaped.width, 0.0), widget_core::ctx::baseline(body.y0, body.height(), &shaped)), &shaped, ink(ColourRole::TextSecondary));
        }
        hits.push((body, Hit::Body));
        nodes.push(crate::access::Node { key: key(Hit::Body), parent: None, role: egui::accesskit::Role::Group, actionable: false, name: BATTLE_WINDOW.to_owned(), value: note, bounds: body });
    }
    if unlinked_sinking {
        let line = "Recorded Sinking Facts".to_owned();
        let shaped = text.shape(&line, &label_style, Some((w - (pad + pad)).max(0.0)));
        b.text(key(Hit::Notes), Point::new(pad, widget_core::ctx::baseline(notes_line.y0, notes_line.height(), &shaped)), &shaped, ink(ColourRole::TextTertiary));
        nodes.push(crate::access::Node { key: key(Hit::Notes), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: line, value: None, bounds: notes_line });
        hits.push((notes_line, Hit::Notes));
    } else if let (Some(hover), true, false) = (&held.hover, look.picture, held.tab == Tab::Details) {
        let tip = [hover.label.as_deref(), hover.detail.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" — ");
        let shaped = text.shape(&tip, &label_style, Some((w - (pad + pad)).max(0.0)));
        b.text(Key::of("battle hover"), Point::new(pad, widget_core::ctx::baseline(notes_line.y0, notes_line.height(), &shaped)), &shaped, ink(ColourRole::TextPrimary));
    }

    b.rect(Key::of("battle transport"), transport, &RectStyle::fill(ink(ColourRole::FillControl)).radius(pad));
    let play = Rect::new(pad, transport.y0 + half_pad, pad + transport.height() - pad, transport.y1 - half_pad);
    let playing = held.clock.as_ref().is_some_and(Local::playing);
    let playable = held.clock.as_ref().is_some_and(|clock| clock.span().last > clock.span().first);
    let glyph = text.shape(if playing { "❚❚" } else { "▶" }, &title_style, None);
    b.text(key(Hit::Play), Point::new(play.x0 + f32::midpoint(play.width() - glyph.width, 0.0), widget_core::ctx::baseline(play.y0, play.height(), &glyph)), &glyph, ink(if playable { ColourRole::TextPrimary } else { ColourRole::TextTertiary }));
    focus_ring(&mut b, Hit::Play, play);
    hits.push((play, Hit::Play));
    nodes.push(crate::access::Node { key: key(Hit::Play), parent: None, role: egui::accesskit::Role::Button, actionable: playable, name: if playing { PAUSE } else { PLAY }.to_owned(), value: None, bounds: play });
    let mut track = Rect::new(play.x1 + pad, transport.y0, w - pad, transport.y1);
    if let Some(clock) = &held.clock {
        let date = hour_text(clock.hour(), &held.gaps);
        let shaped = text.shape(&date, &body_style, None);
        b.text(Key::of("battle date"), Point::new(track.x0, widget_core::ctx::baseline(transport.y0, transport.height(), &shaped)), &shaped, ink(ColourRole::TextPrimary));
        let first = text.shape(&widget_core::date::format_day(clock.span().first), &label_style, None);
        let last = text.shape(&widget_core::date::format_day(clock.span().last), &label_style, None);
        let left = track.x0 + shaped.width + pad + pad;
        b.text(Key::of("battle first day"), Point::new(left, widget_core::ctx::baseline(transport.y0, transport.height(), &first)), &first, ink(ColourRole::TextSecondary));
        b.text(Key::of("battle last day"), Point::new(track.x1 - last.width, widget_core::ctx::baseline(transport.y0, transport.height(), &last)), &last, ink(ColourRole::TextSecondary));
        track = Rect::new(left + first.width + pad, transport.y0, track.x1 - last.width - pad, transport.y1);
        let mid = f32::midpoint(track.y0, track.y1);
        let stroke = c.control_stroke;
        let line = Rect::new(track.x0, mid - stroke, track.x1.max(track.x0), mid + stroke);
        b.rect(Key::of("battle track"), line, &RectStyle::fill(ink(ColourRole::HairlineStrong)));
        let span = clock.span();
        let length = f64::from((span.last - span.first).max(1));
        let x_of = |hour: f64| track.x0 + ((hour - f64::from(span.first)) / length).clamp(0.0, 1.0) as f32 * track.width();
        let gap_half = c.battle_gap_band_half;
        for (at, gap) in held.gaps.iter().enumerate() {
            let x0 = x_of(f64::from(gap.first) - 0.5);
            let x1 = x_of(f64::from(gap.last) + 0.5);
            b.rect(Key::of(("battle gap", at)), Rect::new(x0, mid - gap_half, x1.max(x0 + stroke), mid + gap_half), &RectStyle::fill(ink(ColourRole::TextTertiary).with_alpha(c.disabled_opacity)));
        }
        let knob_x = if span.last > span.first { x_of(clock.position()) } else { track.x1 };
        let knob_r = c.battle_knob_radius;
        b.rect(Key::of("battle fill"), Rect::new(track.x0, mid - stroke, knob_x, mid + stroke), &RectStyle::fill(ink(ColourRole::FocusRing)));
        b.rect(Key::of("battle knob"), Rect::new(knob_x - knob_r, mid - knob_r, knob_x + knob_r, mid + knob_r), &RectStyle::fill(ink(ColourRole::TextPrimary)).radius(knob_r));
        focus_ring(&mut b, Hit::Scrub, track);
        hits.push((track, Hit::Scrub));
        nodes.push(crate::access::Node { key: key(Hit::Scrub), parent: None, role: egui::accesskit::Role::Slider, actionable: playable, name: BATTLE_TIME.to_owned(), value: Some(date), bounds: track });
    } else {
        let why = held.battle_note().unwrap_or_default();
        let shaped = text.shape(&why, &label_style, Some(track.width().max(0.0)));
        b.text(Key::of("battle unplayable"), Point::new(track.x0, widget_core::ctx::baseline(transport.y0, transport.height(), &shaped)), &shaped, ink(ColourRole::TextSecondary));
    }
    (b.finish(), Laid { hits, nodes, body, track, content_height, max_scroll })
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_model::battle_link::{Observer, ResultRef};

    fn selection(kind: BattleKind) -> BattleSelection {
        BattleSelection {
            scope: Scope::new("rev", 1),
            occurrence: OccurrenceId { born: 100, id: 7 },
            kind,
            combat: Some(42),
            live_spans: vec![HourSpan { first: 100, last: 110 }, HourSpan { first: 116, last: 130 }],
            province: Some(9),
            lead_slot: Some(3),
            lead_tag: Some("ATT".into()),
            lead_missing: None,
            result: None,
            start_hour: 100,
            end_hour: Some(131),
            end_seen: true,
            as_of_hour: 200,
            playback_span: HourSpan::new(100, 131),
            initial_hour: 100,
        }
    }

    #[test]
    fn a_battle_log_of_a_recording_in_the_new_format_is_read_through_its_branchs_reader() {
        struct Folder(std::path::PathBuf);
        impl Drop for Folder {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let folder = Folder(std::env::temp_dir().join(format!("bp-battle-logs-{}", std::process::id())));
        std::fs::create_dir_all(&folder.0).unwrap();
        let path = folder.0.join("native.battleplan");
        dashboard_base::test_fixtures::bakeable_native_recording(&path, dashboard_core::test_fixtures::CAMPAIGN, 48);
        let opened = crate::native::Native::open(&path, crate::native::campaign(&path).unwrap(), &app_state::session::Joins::new()).unwrap();
        let branch = opened.recording.branches[0].id;
        let logs = Logs::Live(opened.native.live(branch).unwrap());
        for kind in [BattleKind::Land, BattleKind::Naval] {
            let page = read_log(&logs, links(kind), 10, Ask { offset: 0, limit: 50, filter: None }).unwrap_or_else(|why| panic!("{kind:?}: the battle log is read through the reader: {why}"));
            assert_eq!((page.hour, page.total, page.rows.len()), (10, 0, 0), "{kind:?}: the campaign records no battle");
            let gaps = format!("{:?}", page.gaps);
            assert!(gaps.contains("not available") && gaps.contains("first: 0, last: 10"), "{kind:?}: hours without recorded combats are named, never an empty log: {gaps}");
        }
    }

    #[test]
    fn a_subject_round_trips_its_battle_key_and_occurrence() {
        let occurrence = OccurrenceId { born: -5, id: 12 };
        let made = subject("land:42:100", occurrence);
        assert_eq!(parse(&made), Some(("land:42:100", occurrence)));
        assert_eq!(parse("land:42:100"), None);
    }

    #[test]
    fn the_battle_window_opens_as_the_battles_lead_attacker_whatever_the_header_follows() {
        let chosen = selection(BattleKind::Land);
        let clock = Local::new(chosen.playback_span.unwrap(), chosen.initial_hour);
        let made = request(&chosen, &clock, None).unwrap();
        assert_eq!((made.lead_slot, made.lead_tag.as_str()), (3, "ATT"), "a header country outside the battle never becomes the window's perspective");
        assert_eq!(chosen.observer(), Ok(Observer { slot: 3, tag: "ATT".into() }));
        let mut unnamed = chosen;
        unnamed.lead_tag = None;
        assert_eq!(request(&unnamed, &clock, None).unwrap_err(), game_model::battle_link::LEAD_TAG_NOT_RECORDED);
    }

    #[test]
    fn a_seek_into_a_gap_names_the_missing_hour_and_asks_the_window_for_nothing() {
        let chosen = selection(BattleKind::Land);
        let mut held = Held::new(BattleKind::Land, "land:42:100@100.7".into());
        held.linked(Ok(chosen));
        assert_eq!(held.gaps, vec![HourSpan { first: 111, last: 115 }, HourSpan { first: 131, last: 131 }]);
        held.clock.as_mut().unwrap().seek(113.0);
        assert!(in_gap(&held.gaps, 113));
        assert_eq!(held.battle_note().as_deref(), Some(crate::missing::HOUR_MISSING));
        assert!(!held.wants_view(), "no read is asked for an hour the battle was not recorded");
        assert_eq!(hour_text(113, &held.gaps), format!("{} · {}", widget_core::date::format_date_time(113), crate::missing::RECORDING_GAP));
        held.clock.as_mut().unwrap().seek(120.0);
        assert!(held.wants_view());
    }

    #[test]
    fn the_last_live_hour_before_a_naval_result_shows_the_engagement_and_the_result_hour_the_result() {
        let mut chosen = selection(BattleKind::Naval);
        chosen.result = Some(ResultRef { id: 77, from_hour: 131, result_hour: 131 });
        assert_eq!(battle_of(&chosen), surface::Battle::naval(Some(42), Some((77, 131))), "the window hands over to the result at the result's first hour");
        assert_eq!(chosen.selection_at(130), Ok(game_model::battle_link::CombatSelection::Naval(42)));
        assert_eq!(Ending::of(&chosen), None, "a naval battle with a result ends in the game's own result window");
    }

    #[test]
    fn an_ended_land_battle_shows_its_ending_once_the_window_has_shown_its_last_live_hour() {
        let chosen = selection(BattleKind::Land);
        let mut held = Held::new(BattleKind::Land, "land:42:100@100.7".into());
        held.linked(Ok(chosen));
        let ending = held.ending.clone().unwrap();
        assert_eq!((ending.until, ending.from), (130, 131));
        held.clock.as_mut().unwrap().seek(131.0);
        let clock = held.clock.clone().unwrap();
        assert_eq!(request(held.selection().unwrap(), &clock, Some(&ending)).unwrap().hour, 130, "past the end the window is asked for its last live hour");
        assert!(!held.caught(), "the ending waits until the window has shown the last live hour");
        held.presented = Some((130, clock.moved()));
        assert!(held.caught());
        assert_eq!(held.battle_note().unwrap(), ending.headline);
        held.presented = None;
        assert!(held.caught(), "once reached the ending stays while the clock is past the end");
        held.clock.as_mut().unwrap().seek(120.0);
        assert!(!held.caught());
    }

    #[test]
    fn the_local_clock_plays_only_its_own_span_and_restarts_from_the_first_hour_at_the_end() {
        let span = HourSpan { first: 100, last: 124 };
        let mut clock = Local::new(span, 90);
        assert_eq!(clock.hour(), 100);
        assert_eq!(clock.rate(), 2.0);
        clock.play();
        assert!(clock.advance(1.0));
        assert_eq!(clock.hour(), 102);
        clock.advance(100.0);
        assert_eq!((clock.hour(), clock.playing()), (124, false));
        let jumps = clock.jumps();
        clock.play();
        assert_eq!((clock.hour(), clock.jumps()), (100, jumps + 1), "playing from the end starts over");
        clock.step(-DAY);
        assert_eq!(clock.hour(), 100);
        clock.acknowledge(100, clock.moved());
        clock.pause();
        clock.step(5);
        assert_eq!(clock.resume_from(), 105, "a seek reads again from where it landed");
        assert_eq!(clock.sample(1).generation, clock.jumps());
    }

    #[test]
    fn keys_drive_the_battle_clock_and_nothing_else() {
        let mut held = Held::new(BattleKind::Land, "land:42:100@100.7".into());
        held.linked(Ok(selection(BattleKind::Land)));
        assert!(held.key(egui::Key::ArrowRight, true));
        assert_eq!(held.clock.as_ref().unwrap().hour(), 124);
        assert!(held.key(egui::Key::Home, false));
        assert_eq!(held.clock.as_ref().unwrap().hour(), 100);
        assert!(held.key(egui::Key::End, false));
        assert_eq!(held.clock.as_ref().unwrap().hour(), 131);
        assert!(held.key(egui::Key::Space, false));
        assert!(held.clock.as_ref().unwrap().playing());
        assert!(!held.key(egui::Key::A, false));
    }
}
