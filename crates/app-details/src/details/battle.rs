use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use app_state::details::{Area, DetailId, Details, Fit, Window};
use app_state::settings::{BattleSide, BattleView};
use dataset::log_read::{Ask, Page};
use game_model::battle_link::{BattleKind, BattleSelection, HourSpan, LandBattleKey, LinkResolution, NavalBattleKey, OccurrenceId, Scope};
use scene_marks::{Fades, Key, Rect, Scene, TextMeasure};
use scene_render::{Layer, Placement, Renderer, WidgetId};
use scene_style::{MotionRole, Motions, Tokens};
use std::time::Instant;
use viewer::battle as surface;
use widget_data::art::ArtAtlas;

use super::battle_layout::{self, Arranged, Form, Metrics};
use super::battle_rows::BattleRows;
use super::{Spec, land_battle, naval_battle};
use app_base::draw_pass::PixelClip;

pub const LAND: &str = native_land::battles_log_view::DETAIL;
pub const NAVAL: &str = native_naval::battles_log_view::DETAIL;
pub const SINKING: &str = native_naval::sinkings_log_view::DETAIL;
pub const SIZE: (f32, f32) = (1080.0, 709.0);
pub const LAND_SPEC: Spec = Spec { endpoint: LAND, size: SIZE, fit: Fit::Centred, pauses: true };
pub const NAVAL_SPEC: Spec = Spec { endpoint: NAVAL, size: SIZE, fit: Fit::Centred, pauses: true };
pub const SINKING_SPEC: Spec = Spec { endpoint: SINKING, size: SIZE, fit: Fit::Centred, pauses: true };

pub const DAY: i32 = 24;
pub const PLAY_SECONDS: f64 = 12.0;

pub const LAND_TITLE: &str = "Land Battle";
pub const NAVAL_TITLE: &str = "Naval Battle";
pub const SINKING_TITLE: &str = "Ship Sunk";
pub const NOT_A_BATTLE: &str = "That row names no battle the window can open.";
pub const MAP_OTHER_WINDOW: &str = "Showing In Another Battle Window";
pub const MAP_WAITS: &str = "Campaign Map Loading";
pub const MAP_PLACE: &str = crate::missing::BLANK_VALUE;
pub const BATTLE_TIME: &str = "Battle Time";
pub const PLAY: &str = "Play";
pub const PAUSE: &str = "Pause";
pub const CLOSE: &str = "Close";
pub const MAP_TAB: &str = "Map";
pub const DETAILS_TAB: &str = land_battle::DETAILS_TAB;
pub const HIDE_PANEL: &str = "Hide Panel";
pub const SHOW_PANEL: &str = "Show Panel";
pub const BATTLE_WINDOW: &str = "Battle Window";
pub const ATTACKER_WON: &str = "Attacker Won";
pub const DEFENDER_WON: &str = "Defender Won";
pub const WITHIN_HOUR: &str = "Fought Within The Hour";
pub const NOT_A_LOG: &str = "The battle links were not read as a log";
pub const LAND_COURSE_MISSING: &str = "The recording has no course rows for this battle at this date.";
pub const NAVAL_DETAIL_MISSING: &str = "The recording has no detail rows for this naval battle at this date.";
pub const ROWS_UNREAD: &str = "The battle's hours couldn't be read";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Details,
    Map,
}

impl Side {
    fn of(saved: BattleSide) -> Self {
        match saved {
            BattleSide::Details => Self::Details,
            BattleSide::Map => Self::Map,
        }
    }

    fn saved(self) -> BattleSide {
        match self {
            Self::Details => BattleSide::Details,
            Self::Map => BattleSide::Map,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    Course,
    Equipment,
    Forces,
    Reinforcements,
    Tactics,
    Ships,
    Damage,
    Sources,
    Sunk,
    Damaged,
    Fleet,
    Weather,
}

impl Section {
    pub const LAND: [Section; 6] = [Section::Course, Section::Equipment, Section::Forces, Section::Reinforcements, Section::Tactics, Section::Weather];
    pub const NAVAL: [Section; 7] = [Section::Ships, Section::Damage, Section::Sources, Section::Sunk, Section::Damaged, Section::Fleet, Section::Weather];

    pub fn of(kind: BattleKind) -> &'static [Section] {
        match kind {
            BattleKind::Land => &Self::LAND,
            BattleKind::Naval => &Self::NAVAL,
        }
    }

    pub fn saved_key(self, kind: BattleKind) -> String {
        let side = match kind {
            BattleKind::Land => "land",
            BattleKind::Naval => "naval",
        };
        format!("{side}.{self:?}")
    }

    pub fn open_at_first(self) -> bool {
        matches!(self, Section::Course | Section::Forces | Section::Damage | Section::Fleet)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Title,
    Result,
    Side(Side),
    Panel,
    Close,
    Play,
    Scrub,
    Retry,
    Game,
    Pane,
    Fold(Section),
    Segment(Section, u8),
    Overflow(Section),
    More(Section, u8),
    Item(Section, u16),
    Body,
}

pub fn key(hit: Hit) -> Key {
    match hit {
        Hit::Title => Key::of("battle title"),
        Hit::Result => Key::of("battle result"),
        Hit::Side(side) => Key::of(("battle side", side as u8)),
        Hit::Panel => Key::of("battle panel"),
        Hit::Close => Key::of("battle close"),
        Hit::Play => Key::of("battle play"),
        Hit::Scrub => Key::of("battle scrub"),
        Hit::Retry => Key::of("battle retry"),
        Hit::Game => Key::of("battle game"),
        Hit::Pane => Key::of("battle pane"),
        Hit::Fold(section) => Key::of(("battle fold", section as u8)),
        Hit::Segment(section, at) => Key::of(("battle segment", section as u8, at)),
        Hit::Overflow(section) => Key::of(("battle overflow", section as u8)),
        Hit::More(section, side) => Key::of(("battle more", section as u8, side)),
        Hit::Item(section, at) => Key::of(("battle item", section as u8, at)),
        Hit::Body => Key::of("battle body"),
    }
}

pub fn presses(hit: Hit) -> bool {
    matches!(hit, Hit::Close | Hit::Side(_) | Hit::Panel | Hit::Play | Hit::Retry | Hit::Fold(_) | Hit::Segment(..) | Hit::Overflow(_) | Hit::More(..))
}

const FOCUS_ORDER: [Hit; 6] = [Hit::Side(Side::Details), Hit::Side(Side::Map), Hit::Panel, Hit::Close, Hit::Play, Hit::Scrub];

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

pub type Logs = std::sync::Arc<dashboard_live::Live>;

pub const NO_ANSWER: &str = "The recording gave no answer for this battle's log";

pub fn read_log(logs: &Logs, descriptor: &'static dataset::Descriptor, hour: i32, ask: Ask) -> Result<Page, String> {
    let instance = descriptor.instance(descriptor.defaults());
    let limit = ask.limit;
    let log = views::LogAsk { offset: u32::try_from(ask.offset).unwrap_or(u32::MAX), limit, filter: ask.filter, shallow: false, feed_kinds: None, sift: Default::default() };
    let request = dashboard_live::Request { source: 0, hour, generation: 0, stretch: 0, serial: 0, window: Some(views::Scope { trailing: None, px: 0, zoom: None, log: Some(log) }) };
    let wanted = dashboard_live::Wanted::of([request.serial]);
    let delivery = logs.deliver(&[(instance, request)], &wanted).into_iter().next().ok_or(NO_ANSWER)?;
    match delivery.found {
        dashboard_live::Found::Reading { content: dashboard_live::Content::Window(slice), .. } => match &slice.window.base {
            views::window::Base::Log(page) => Ok((**page).clone()),
            _ => Err(NOT_A_LOG.to_owned()),
        },
        dashboard_live::Found::Reading { .. } => Err(NOT_A_LOG.to_owned()),
        dashboard_live::Found::Nothing | dashboard_live::Found::Outside => Err(game_model::battle_link::BATTLE_NOT_RECORDED_AT_HOUR.to_owned()),
        dashboard_live::Found::Gap(gap) => Err(gap.reason.to_string()),
        dashboard_live::Found::Failed(why) | dashboard_live::Found::NotOverTime(why) | dashboard_live::Found::NotShown(why) | dashboard_live::Found::NotUpToDate(why) => Err(why),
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
                Some(Self { until, from: span.last })
            }
            BattleKind::Naval => {
                if selection.result.is_some() {
                    return None;
                }
                let live = live?;
                if live >= selection.as_of_hour {
                    return None;
                }
                Some(Self { until: span.first.max(live), from: span.last })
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
    let ended = selection.end_hour == Some(span.last) && (!selection.live_spans.is_empty() || selection.within_hour);
    let end = match (selection.kind, selection.result) {
        (BattleKind::Naval, Some(result)) => result.from_hour - 1,
        (BattleKind::Naval, None) if selection.end_seen => span.last - 1,
        (BattleKind::Land, _) if ended => span.last - 1,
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
    pub combat: u64,
    pub naval: bool,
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

#[derive(Clone, Debug, PartialEq)]
pub enum RowsState {
    Wanted,
    Loading,
    Ready(Arc<BattleRows>),
    Failed(String),
}

impl RowsState {
    pub fn rows(&self) -> Option<&BattleRows> {
        match self {
            Self::Ready(rows) => Some(rows),
            _ => None,
        }
    }

    fn hash_into(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        std::mem::discriminant(self).hash(hasher);
        match self {
            Self::Ready(rows) => (rows.reached, rows.done, rows.land.hours().len(), rows.naval.hours().len(), rows.naval.ships().len()).hash(hasher),
            Self::Failed(why) => why.hash(hasher),
            Self::Wanted | Self::Loading => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackdropKey {
    pub size: [u32; 2],
    pub jumps: u64,
    pub province: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Backdrop {
    pub key: BackdropKey,
    pub tiles: Vec<(Rect, scene_marks::ArtId)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WantedBackdrop {
    pub id: DetailId,
    pub key: BackdropKey,
    pub hour: i32,
    pub branch: u64,
}

pub const BACKDROP_HEIGHT: f32 = 80.0;
pub const BACKDROP_TILE: u32 = 1024;

pub fn backdrop_tiles(size: [u32; 2]) -> Vec<(u32, u32, u32, u32)> {
    let mut out = Vec::new();
    let mut y = 0;
    while y < size[1] {
        let h = BACKDROP_TILE.min(size[1] - y);
        let mut x = 0;
        while x < size[0] {
            let w = BACKDROP_TILE.min(size[0] - x);
            out.push((y, x, w, h));
            x += w;
        }
        y += h;
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WantedRows {
    pub id: DetailId,
    pub kind: BattleKind,
    pub combat: u64,
    pub branch: u64,
    pub hours: HourSpan,
    pub province: Option<u32>,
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
    pub side: Side,
    pub collapsed: bool,
    pub open: BTreeMap<Section, bool>,
    pub choice: BTreeMap<Section, u8>,
    pub overflow: Option<Section>,
    pub expanded: BTreeSet<(Section, u8)>,
    fade: Option<MotionRole>,
    fading: bool,
    share: Spring,
    opened: Option<Instant>,
    folds: BTreeMap<Section, Spring>,
    pub fold_shares: BTreeMap<Section, f32>,
    pub fold_heights: BTreeMap<Section, f32>,
    pub rows: RowsState,
    pub scroll: f32,
    scroll_smooth: widget_core::list::SmoothScroll,
    pub content_height: f32,
    pub clock: Option<Local>,
    pub ending: Option<Ending>,
    pub gaps: Vec<HourSpan>,
    pub view: Option<surface::View>,
    pub presented: Option<(i32, u64)>,
    pub note: Option<String>,
    pub notes: Vec<String>,
    pub hover: Option<surface::Hover>,
    pub pane_pointer: Option<[f32; 2]>,
    pub native: Option<[f32; 2]>,
    pub reached: bool,
    pub failed: bool,
    pub focus: Option<Hit>,
    pub keys: bool,
    pub scrubbing: bool,
    pub pointer: Option<surface::Pointer>,
    pub arranged: Option<Arranged>,
    pub backdrop: Option<Backdrop>,
    backdrop_asked: Option<BackdropKey>,
    widget: Option<WidgetId>,
    scene: Scene,
    rect: Rect,
    laid: Option<Laid>,
    drawn: Option<u64>,
}

impl Held {
    #[cfg(test)]
    fn new(kind: BattleKind, subject: String) -> Self {
        Self::new_window(kind, false, subject, &BattleView::default())
    }

    fn new_window(kind: BattleKind, sinking_window: bool, subject: String, saved: &BattleView) -> Self {
        let side = Side::of(match kind {
            BattleKind::Land => saved.land,
            BattleKind::Naval => saved.naval,
        });
        let open = Section::of(kind).iter().map(|&section| (section, saved.folds.get(&section.saved_key(kind)).copied().unwrap_or(section.open_at_first()))).collect();
        let choice = Section::of(kind).iter().filter_map(|&section| saved.choices.get(&section.saved_key(kind)).map(|&at| (section, at))).collect();
        Self {
            kind,
            sinking_window,
            subject,
            link: Link::Wanted,
            land_course: land_battle::CourseState::Wanted,
            naval_detail: naval_battle::DetailState::Wanted,
            sinking: if sinking_window { naval_battle::SinkingState::Loading } else { naval_battle::SinkingState::None },
            detail_key: None,
            side,
            collapsed: saved.collapsed,
            open,
            choice,
            overflow: None,
            expanded: BTreeSet::new(),
            fade: None,
            fading: false,
            share: Spring::at(if saved.collapsed { 0.0 } else { 1.0 }),
            opened: None,
            folds: BTreeMap::new(),
            fold_shares: BTreeMap::new(),
            fold_heights: BTreeMap::new(),
            rows: RowsState::Wanted,
            scroll: 0.0,
            scroll_smooth: widget_core::list::SmoothScroll::default(),
            content_height: 0.0,
            clock: None,
            ending: None,
            gaps: Vec::new(),
            view: None,
            presented: None,
            note: None,
            notes: Vec::new(),
            hover: None,
            pane_pointer: None,
            native: None,
            reached: false,
            failed: false,
            focus: None,
            keys: false,
            scrubbing: false,
            pointer: None,
            arranged: None,
            backdrop: None,
            backdrop_asked: None,
            widget: None,
            scene: Scene::new(),
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            laid: None,
            drawn: None,
        }
    }

    pub fn saved(&self, base: &BattleView) -> BattleView {
        let mut next = base.clone();
        match self.kind {
            BattleKind::Land => next.land = self.side.saved(),
            BattleKind::Naval => next.naval = self.side.saved(),
        }
        next.collapsed = self.collapsed;
        for (&section, &open) in &self.open {
            next.folds.insert(section.saved_key(self.kind), open);
        }
        for (&section, &at) in &self.choice {
            next.choices.insert(section.saved_key(self.kind), at);
        }
        next
    }

    pub fn is_open(&self, section: Section) -> bool {
        self.open.get(&section).copied().unwrap_or(section.open_at_first())
    }

    pub fn chosen(&self, section: Section) -> u8 {
        self.choice.get(&section).copied().unwrap_or(0)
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

    pub fn rows_loaded(&mut self, result: Result<Arc<BattleRows>, String>) {
        self.rows = match result {
            Ok(rows) => RowsState::Ready(rows),
            Err(why) => RowsState::Failed(why),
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
                self.sinking = naval_battle::SinkingState::Unlinked { summary: summary.map(Arc::new), reason: why, retryable };
            }
            Err(why) => {
                self.link = Link::Refused(why.clone());
                self.sinking = naval_battle::SinkingState::Unlinked { summary: None, reason: why, retryable: true };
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
        self.scroll_smooth.current = self.scroll;
        self.scroll_smooth.add_direct(dy, self.max_scroll());
        self.scroll = self.scroll_smooth.current;
    }

    pub fn scroll_smooth_by(&mut self, dy: f32) {
        self.scroll_smooth.current = self.scroll;
        self.scroll_smooth.add_smooth(dy, self.max_scroll());
        self.scroll = self.scroll_smooth.current;
    }

    pub fn scroll_to(&mut self, to: f32) {
        self.scroll_smooth.jump(to, self.max_scroll());
        self.scroll = self.scroll_smooth.current;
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

    pub fn shown_hour(&self) -> Option<i32> {
        let clock = self.clock.as_ref()?;
        Some(match &self.ending {
            Some(ending) if clock.hour() >= ending.from => clock.hour().min(ending.until),
            _ => clock.hour(),
        })
    }

    pub fn battle_note(&self) -> Option<String> {
        let selection = match &self.link {
            Link::Wanted | Link::Asked => return Some(crate::missing::BUSY.into()),
            Link::Refused(_) => return Some(crate::missing::BLANK_VALUE.into()),
            Link::Ready(selection) => selection,
        };
        let Some(hour) = self.shown_hour() else { return Some(crate::missing::BLANK_VALUE.into()) };
        match selection.battle_tab_refusal(hour) {
            Some(_) => Some(crate::missing::BLANK_VALUE.to_owned()),
            None => self.note.clone(),
        }
    }

    pub fn hour_text(&self, hour: i32) -> String {
        let date = widget_data::date::format_date_time(hour);
        if in_gap(&self.gaps, hour) {
            format!("{date} · {}", widget_data::body::STATE_NOT_RECORDED)
        } else if self.selection().is_some_and(|selection| selection.within_hour) {
            format!("{date} · {WITHIN_HOUR}")
        } else {
            date
        }
    }

    pub fn wants_view(&self) -> bool {
        !self.showing_unlinked_sinking() && self.selection().zip(self.shown_hour()).is_some_and(|(selection, hour)| selection.battle_tab_refusal(hour).is_none())
    }

    pub fn wants_rows(&self) -> bool {
        self.rows == RowsState::Wanted && self.selection().is_some_and(|selection| selection.combat.is_some() && selection.playback_span.is_some())
    }

    pub fn press(&mut self, hit: Hit) -> bool {
        let menu = self.overflow.take();
        self.fade = match hit {
            Hit::Side(_) => Some(MotionRole::Page),
            Hit::Panel => Some(MotionRole::Exit),
            Hit::Fold(_) | Hit::More(..) => Some(MotionRole::Fold),
            Hit::Segment(..) | Hit::Overflow(_) => Some(MotionRole::Settle),
            _ => self.fade,
        };
        match hit {
            Hit::Overflow(section) => {
                self.overflow = (menu != Some(section)).then_some(section);
                true
            }
            Hit::More(section, side) => {
                if !self.expanded.remove(&(section, side)) {
                    self.expanded.insert((section, side));
                }
                true
            }
            Hit::Side(side) => {
                let changed = self.side != side;
                self.side = side;
                changed
            }
            Hit::Panel => {
                self.collapsed = !self.collapsed;
                true
            }
            Hit::Fold(section) => {
                let open = !self.is_open(section);
                self.open.insert(section, open);
                true
            }
            Hit::Segment(section, at) => {
                let changed = self.chosen(section) != at;
                self.choice.insert(section, at);
                changed || menu.is_some()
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
                if matches!(self.rows, RowsState::Failed(_)) {
                    self.rows = RowsState::Wanted;
                    return true;
                }
                if matches!(self.sinking, naval_battle::SinkingState::Unlinked { retryable: true, .. }) {
                    self.link = Link::Wanted;
                    self.sinking = naval_battle::SinkingState::Loading;
                    return true;
                }
                false
            }
            _ => menu.is_some(),
        }
    }

    pub fn saves(hit: Hit) -> bool {
        matches!(hit, Hit::Side(_) | Hit::Panel | Hit::Fold(_) | Hit::Segment(..))
    }

    pub fn key(&mut self, key: egui::Key, shift: bool, play: bool) -> bool {
        self.keys = true;
        let page = self.laid.as_ref().and_then(|laid| laid.pane).map_or(240.0, |pane| pane.height().max(40.0));
        let line = page.min(40.0);
        match key {
            egui::Key::ArrowUp => self.scroll_by(-line),
            egui::Key::ArrowDown => self.scroll_by(line),
            egui::Key::PageUp => self.scroll_by(-page),
            egui::Key::PageDown => self.scroll_by(page),
            _ => {
                let Some(clock) = &mut self.clock else { return false };
                if play {
                    clock.toggle();
                    return true;
                }
                match key {
                    egui::Key::ArrowLeft => clock.step(if shift { -DAY } else { -1 }),
                    egui::Key::ArrowRight => clock.step(if shift { DAY } else { 1 }),
                    egui::Key::Home => clock.seek(f64::from(clock.span().first)),
                    egui::Key::End => clock.seek(f64::from(clock.span().last)),
                    _ => return false,
                }
            }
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

    fn absolute(&self, local: Rect) -> Rect {
        Rect::new(self.rect.x0 + local.x0, self.rect.y0 + local.y0, self.rect.x0 + local.x1, self.rect.y0 + local.y1)
    }

    pub fn body(&self) -> Option<Rect> {
        self.arranged.map(|arranged| self.absolute(arranged.game))
    }

    pub fn pane(&self) -> Option<Rect> {
        self.arranged.and_then(|arranged| arranged.pane).map(|pane| self.absolute(pane))
    }

    pub fn ring(&self, hit: Hit) -> bool {
        self.keys && self.focus == Some(hit)
    }

    pub fn focus_next(&mut self, back: bool) -> bool {
        self.keys = true;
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

    fn fold_springs(&mut self, motion: &Motions, reduced: bool, now: f64) {
        let fold = (!reduced).then(|| motion.get(MotionRole::Fold));
        for &section in Section::of(self.kind) {
            let target = if self.is_open(section) { 1.0 } else { 0.0 };
            let spring = self.folds.entry(section).or_insert_with(|| Spring::at(target));
            let share = spring.toward(target, fold, now);
            self.fold_shares.insert(section, share);
        }
    }

    fn pane_share(&mut self, motion: &Motions, reduced: bool, now: f64) -> f32 {
        let target = if self.collapsed { 0.0 } else { 1.0 };
        self.share.toward(target, (!reduced).then(|| motion.get(MotionRole::Layout)), now)
    }

    pub fn animating(&self) -> bool {
        self.share.moving() || self.folds.values().any(Spring::moving) || self.fading || self.opened.is_some_and(|at| at.elapsed().as_secs_f32() < OPEN_SECONDS_CAP)
    }

    pub fn hover_pane(&mut self, at: Option<[f32; 2]>) -> bool {
        let inside = |area: Rect, at: [f32; 2]| at[0] >= area.x0 && at[0] < area.x1 && at[1] >= area.y0 && at[1] < area.y1;
        let ours = |at: [f32; 2]| inside(self.rect, at) && !self.body().is_some_and(|game| inside(game, at));
        let local = at.filter(|at| ours(*at)).map(|at| [at[0] - self.rect.x0, at[1] - self.rect.y0]);
        let changed = self.pane_pointer != local;
        self.pane_pointer = local;
        changed
    }
}

const OPEN_SECONDS_CAP: f32 = 1.0;

struct Closing {
    id: DetailId,
    widget: WidgetId,
    scene: Scene,
    rect: Rect,
    since: Instant,
}

#[derive(Clone, Copy, Debug)]
struct Spring {
    value: f32,
    from: f32,
    target: f32,
    since: Option<f64>,
}

impl Spring {
    fn at(value: f32) -> Self {
        Self { value, from: value, target: value, since: None }
    }

    fn toward(&mut self, target: f32, motion: Option<scene_style::Motion>, now: f64) -> f32 {
        if (target - self.target).abs() > f32::EPSILON {
            self.from = self.value;
            self.target = target;
            self.since = Some(now);
        }
        match (motion, self.since) {
            (Some(motion), Some(since)) => {
                let t = motion.progress((now - since).max(0.0) as f32);
                self.value = self.from + (self.target - self.from) * t;
                if (self.value - self.target).abs() < 0.002 {
                    self.value = self.target;
                    self.since = None;
                }
            }
            _ => {
                self.value = self.target;
                self.since = None;
            }
        }
        self.value
    }

    fn moving(&self) -> bool {
        self.since.is_some()
    }
}

pub struct Laid {
    pub hits: Vec<(Rect, Hit)>,
    pub nodes: Vec<crate::access::Node>,
    pub pane: Option<Rect>,
    pub controls: Vec<crate::access::Control>,
    pub folds: Vec<(Section, f32)>,
    pub track: Rect,
    pub content_height: f32,
    pub max_scroll: f32,
    pub wants: Vec<(Arc<str>, scene_marks::ArtSize)>,
}

#[derive(Default)]
pub struct Battles {
    held: BTreeMap<DetailId, Held>,
    viewport: Option<Rect>,
    reduced: bool,
    closing: Vec<Closing>,
    origin: Option<Instant>,
    resizes: Vec<(DetailId, Area)>,
    freed_art: Vec<scene_marks::ArtId>,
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

pub struct Pane<'a> {
    pub id: DetailId,
    pub widget: WidgetId,
    pub clip: PixelClip,
    pub game: Option<(&'a mut surface::View, Rect, PixelClip, f32)>,
    pub map: Option<PixelClip>,
}

#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub metrics: Metrics,
    pub land: (f32, f32),
    pub naval: (f32, f32),
    pub motion: Motions,
    pub rise: f32,
}

impl Style {
    fn provisional(&self, kind: BattleKind) -> (f32, f32) {
        match kind {
            BattleKind::Land => self.land,
            BattleKind::Naval => self.naval,
        }
    }
}

pub type StyleFn = fn(&Tokens) -> Style;

static STYLE_HOOK: std::sync::OnceLock<StyleFn> = std::sync::OnceLock::new();

pub fn register_style(f: StyleFn) {
    let _ = STYLE_HOOK.set(f);
}

pub fn style(tokens: &Tokens) -> Style {
    let f = STYLE_HOOK.get().expect("battle window style was not registered; call app_details_ui::install()");
    f(tokens)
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

    pub fn take_resizes(&mut self) -> Vec<(DetailId, Area)> {
        std::mem::take(&mut self.resizes)
    }

    pub fn wanted_art(&self) -> Vec<(Arc<str>, scene_marks::ArtSize)> {
        self.held.values().filter_map(|held| held.laid.as_ref()).flat_map(|laid| laid.wants.iter().cloned()).collect()
    }

    pub fn follow(&mut self, details: &Details, renderer: &mut Renderer, saved: &BattleView) -> Vec<Wanted> {
        let open: Vec<&Window> = details.windows().iter().filter(|window| kind(&window.endpoint).is_some()).collect();
        let gone: Vec<DetailId> = self.held.keys().filter(|id| !open.iter().any(|window| window.id == **id)).copied().collect();
        for id in gone {
            if let Some(held) = self.held.remove(&id) {
                self.freed_art.extend(held.backdrop.into_iter().flat_map(|backdrop| backdrop.tiles.into_iter().map(|(_, art)| art)));
                match held.widget {
                    Some(widget) if !self.reduced => self.closing.push(Closing { id, widget, scene: held.scene, rect: held.rect, since: Instant::now() }),
                    Some(widget) => {
                        let _ = renderer.remove_widget(widget);
                    }
                    None => {}
                }
            }
        }
        let mut wanted = Vec::new();
        for window in open {
            let Some(kind) = kind(&window.endpoint) else { continue };
            let sinking = is_sinking(&window.endpoint);
            let held = self.held.entry(window.id).or_insert_with(|| Held::new_window(kind, sinking, window.subject.clone(), saved));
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
                            wanted.push(WantedCourse { id: window.id, kind: BattleKind::Naval, subject: key.encode(), as_of: window.hour });
                        }
                    } else {
                        held.naval_detail = naval_battle::DetailState::Loading;
                        wanted.push(WantedCourse { id: window.id, kind: BattleKind::Naval, subject: window.subject.clone(), as_of: window.hour });
                    }
                }
                _ => {}
            }
        }
        wanted
    }

    pub fn follow_rows(&mut self) -> Vec<WantedRows> {
        let mut wanted = Vec::new();
        for (&id, held) in &mut self.held {
            if !held.wants_rows() {
                continue;
            }
            let Some(selection) = held.selection() else { continue };
            let (Some(combat), Some(hours)) = (selection.combat, selection.playback_span) else { continue };
            wanted.push(WantedRows { id, kind: held.kind, combat, branch: selection.scope.branch, hours, province: selection.province });
            held.rows = RowsState::Loading;
        }
        wanted
    }

    pub fn land_course_loaded(&mut self, id: DetailId, result: Result<Option<game_model::land_battle::LandBattleCourse>, String>) {
        if let Some(held) = self.held.get_mut(&id) {
            held.land_course_loaded(result);
        }
    }

    pub fn follow_backdrops(&mut self) -> Vec<WantedBackdrop> {
        let mut wanted = Vec::new();
        for (&id, held) in &mut self.held {
            if held.kind != BattleKind::Naval {
                continue;
            }
            let (Some(arranged), Some(selection), Some(clock), Some(hour)) = (held.arranged, held.selection(), held.clock.as_ref(), held.shown_hour()) else { continue };
            let Some(province) = selection.province else { continue };
            let branch = selection.scope.branch;
            let size = [arranged.game.width(), arranged.game.height()].map(|side| side.round().max(1.0) as u32);
            let key = BackdropKey { size, jumps: clock.jumps(), province };
            if held.backdrop.as_ref().is_some_and(|backdrop| backdrop.key == key) || held.backdrop_asked == Some(key) {
                continue;
            }
            held.backdrop_asked = Some(key);
            wanted.push(WantedBackdrop { id, key, hour, branch });
        }
        wanted
    }

    pub fn backdrop_waits(&mut self, id: DetailId) {
        if let Some(held) = self.held.get_mut(&id) {
            held.backdrop_asked = None;
        }
    }

    pub fn backdrop_drawn(&mut self, id: DetailId, backdrop: Backdrop) -> Vec<scene_marks::ArtId> {
        match self.held.get_mut(&id) {
            Some(held) if held.backdrop_asked == Some(backdrop.key) => {
                let old = held.backdrop.replace(backdrop);
                old.map(|old| old.tiles.into_iter().map(|(_, art)| art).collect()).unwrap_or_default()
            }
            _ => backdrop.tiles.into_iter().map(|(_, art)| art).collect(),
        }
    }

    pub fn take_freed_art(&mut self) -> Vec<scene_marks::ArtId> {
        std::mem::take(&mut self.freed_art)
    }

    pub fn naval_detail_loaded(&mut self, id: DetailId, result: Result<Option<game_model::naval_battle::NavalBattleDetail>, String>) {
        if let Some(held) = self.held.get_mut(&id) {
            held.naval_detail_loaded(result);
        }
    }

    pub fn rows_loaded(&mut self, id: DetailId, result: Result<Arc<BattleRows>, String>) {
        if let Some(held) = self.held.get_mut(&id) {
            held.rows_loaded(result);
        }
    }

    pub fn advance(&mut self, seconds: f64) -> bool {
        let mut moving = false;
        for held in self.held.values_mut() {
            if let Some(clock) = &mut held.clock {
                clock.advance(seconds);
                moving |= clock.playing();
            }
            if held.fading {
                held.scene.advance(seconds as f32);
            }
            moving |= held.animating();
        }
        moving || !self.closing.is_empty()
    }

    pub fn animating(&self) -> bool {
        !self.closing.is_empty() || self.held.values().any(Held::animating)
    }

    pub fn set_reduced(&mut self, reduced: bool) {
        self.reduced = reduced;
    }

    pub fn borrow_map(&self) -> bool {
        self.held.values().any(|held| !held.showing_unlinked_sinking())
    }

    pub fn waiting(&self) -> bool {
        self.held.values().any(|held| held.view.is_none() && held.note.as_deref() == Some(viewer::embed::BATTLE_WAITS))
    }

    pub fn lend(&self, details: &Details) -> Option<Lend> {
        let window = details.windows().iter().rev().find(|window| self.held.get(&window.id).is_some_and(|held| held.side == Side::Map && !held.collapsed))?;
        let held = self.held.get(&window.id)?;
        let selection = held.selection()?;
        let province = selection.province?;
        let clock = held.clock.as_ref()?;
        let body = held.pane()?;
        let body = self.viewport.map_or(Some(body), |view| meet(body, view))?;
        Some(Lend { id: window.id, body, sample: clock.sample(selection.scope.branch), province, combat: selection.combat.unwrap_or_default(), naval: held.kind == BattleKind::Naval })
    }

    #[expect(clippy::too_many_arguments, reason = "one pass over every battle window: its state, size, style, art and the shared renderer")]
    pub fn sync(
        &mut self,
        details: &Details,
        viewport: Rect,
        renderer: &mut Renderer,
        tokens: &Tokens,
        text: &dyn TextMeasure,
        art: &dyn ArtAtlas,
        ppp: f32,
        revision: u64,
        lent: Option<DetailId>,
        map_ready: bool,
        countries: &dyn Fn(u32) -> Option<Country>,
        country_revision: u64,
    ) -> Result<(), String> {
        self.viewport = Some(viewport);
        let style = style(tokens);
        let metrics = style.metrics;
        let now = Instant::now();
        let clock = self.origin.get_or_insert(now).elapsed().as_secs_f64();
        for window in details.windows() {
            let Some(held) = self.held.get_mut(&window.id) else { continue };
            let rect = super::host::pixels(window.rect, ppp);
            let game = held.native.map_or_else(|| style.provisional(held.kind), |[w, h]| (w * ppp, h * ppp));
            let share = held.pane_share(&style.motion, self.reduced, clock);
            held.fold_springs(&style.motion, self.reduced, clock);
            let arranged = battle_layout::arrange(held.kind, game, (viewport.width(), viewport.height()), share, &metrics);
            if let Some(wanted) = placed(held.arranged.as_ref(), &arranged, rect, viewport) {
                let area = Area::new(wanted.x0 / ppp, wanted.y0 / ppp, wanted.width() / ppp, wanted.height() / ppp);
                let off = |a: f32, b: f32| (a - b).abs() > 0.5;
                if off(area.x, window.rect.x) || off(area.y, window.rect.y) || off(area.w, window.rect.w) || off(area.h, window.rect.h) {
                    self.resizes.push((window.id, area));
                }
            }
            held.arranged = Some(arranged);
            let widget = match held.widget {
                Some(widget) => widget,
                None => {
                    let widget = renderer.add_widget(Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                    held.widget = Some(widget);
                    held.opened = (!self.reduced).then_some(now);
                    widget
                }
            };
            if held.rect != rect {
                renderer.set_placement(widget, Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                held.rect = rect;
            }
            let opening = held.opened.is_some();
            if let Some(at) = held.opened {
                let t = style.motion.get(MotionRole::OverlayIn).progress(now.saturating_duration_since(at).as_secs_f32());
                let (opacity, rise) = if t >= 1.0 { (1.0, 0.0) } else { (t, style.rise * (1.0 - t)) };
                if t >= 1.0 {
                    held.opened = None;
                }
                renderer.set_placement(widget, Placement { rect: Rect::new(rect.x0, rect.y0 + rise, rect.x1, rect.y1 + rise), layer: Layer::Detached }).map_err(|why| why.to_string())?;
                held.scene.set_opacity(opacity);
            }
            held.caught();
            let map_note = match held.selection() {
                Some(selection) if selection.province.is_none() => Some(MAP_PLACE),
                Some(_) if lent != Some(window.id) && lent.is_some() => Some(MAP_OTHER_WINDOW),
                Some(_) if !map_ready => Some(MAP_WAITS),
                _ => None,
            };
            let picture = held.view.as_ref().is_some_and(|view| view.cost().targets > 0) && held.battle_note().is_none();
            let (stamp, made) = {
                let look = Look { title: &window.title, as_of: window.hour, held, map_note, picture, countries, country_revision, art };
                let stamp = look.stamp(rect, revision);
                (stamp, (held.drawn != Some(stamp)).then(|| lay(&look, (rect.width(), rect.height()), ppp, tokens, text)))
            };
            if let Some((build, laid)) = made {
                let fades = match held.fade.take() {
                    Some(role) if !self.reduced => {
                        let seconds = style.motion.get(role).seconds();
                        Fades { enter: seconds, exit: seconds }
                    }
                    _ => Fades::NONE,
                };
                held.scene.reconcile(build, fades);
                held.fading = !held.scene.is_settled();
                renderer.apply(widget, &held.scene.patch()).map_err(|why| why.to_string())?;
                held.content_height = laid.content_height;
                held.fold_heights.extend(laid.folds.iter().copied());
                held.scroll_smooth.current = held.scroll;
                held.scroll_smooth.clamp(laid.max_scroll);
                held.scroll = held.scroll_smooth.current;
                held.laid = Some(laid);
                held.drawn = Some(stamp);
            } else if held.fading || opening {
                held.fading = !held.scene.is_settled();
                renderer.apply(widget, &held.scene.patch()).map_err(|why| why.to_string())?;
            }
        }
        let out = style.motion.get(MotionRole::OverlayOut);
        let mut kept = Vec::new();
        for mut closing in std::mem::take(&mut self.closing) {
            let t = out.progress(now.saturating_duration_since(closing.since).as_secs_f32());
            if t >= 1.0 {
                let _ = renderer.remove_widget(closing.widget);
                continue;
            }
            closing.scene.set_opacity(1.0 - t);
            renderer.apply(closing.widget, &closing.scene.patch()).map_err(|why| why.to_string())?;
            kept.push(closing);
        }
        self.closing = kept;
        Ok(())
    }

    pub fn scrolling(&self) -> bool {
        self.held.values().any(|held| held.scroll_smooth.moving())
    }

    pub fn tick_scroll(&mut self, dt: f32, reduced: bool, eps: f32) -> bool {
        let mut moving = false;
        for held in self.held.values_mut() {
            let max = held.max_scroll();
            held.scroll_smooth.current = held.scroll;
            if held.scroll_smooth.tick(dt, max, reduced, eps) {
                held.scroll = held.scroll_smooth.current;
            }
            moving |= held.scroll_smooth.moving();
        }
        moving
    }

    pub fn scrollbar(&self, id: DetailId, styles: &scene_style::FamilyStyles) -> Option<widget_core::list::Rail> {
        let held = self.held.get(&id).filter(|held| held.overflow.is_none())?;
        let laid = held.laid.as_ref()?;
        widget_core::list::Rail::inset_down(laid.pane?.translate(held.rect.x0, held.rect.y0), held.scroll, laid.content_height, styles)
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
            let seen = |rect: Option<Rect>| rect.and_then(|rect| viewport.map_or(Some(rect), |view| meet(rect, view)));
            let map = (held.side == Side::Map && lent == Some(id)).then(|| seen(held.pane())).flatten().and_then(|pane| clip_of(pane, size));
            let shown = seen(held.body());
            let showing = held.note_free();
            let scale = held.arranged.map_or(1.0, |arranged| arranged.scale);
            let game = match (held.body(), shown) {
                (Some(origin), Some(shown)) if showing => clip_of(shown, size).and_then(|clip| held.view.as_mut().map(|view| (view, origin, clip, scale))),
                _ => None,
            };
            out.push(Pane { id, widget, clip, game, map });
        }
        for closing in &self.closing {
            if let Some(clip) = viewport.map_or(Some(closing.rect), |view| meet(closing.rect, view)).and_then(|rect| clip_of(rect, size)) {
                out.push(Pane { id: closing.id, widget: closing.widget, clip, game: None, map: None });
            }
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
                Some(crate::access::Window { id: window.id, stamp: window.stamp, title: window.title.clone(), rect, nodes, controls: laid.controls.clone() })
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
        self.closing.clear();
        for held in self.held.values_mut() {
            held.widget = None;
            held.laid = None;
            held.drawn = None;
            held.view = None;
            held.scene = Scene::new();
        }
    }

    pub fn drop_all(&mut self, renderer: &mut Renderer) {
        for closing in std::mem::take(&mut self.closing) {
            let _ = renderer.remove_widget(closing.widget);
        }
        for (_, held) in std::mem::take(&mut self.held) {
            if let Some(widget) = held.widget {
                let _ = renderer.remove_widget(widget);
            }
        }
    }
}

fn placed(before: Option<&Arranged>, after: &Arranged, rect: Rect, viewport: Rect) -> Option<Rect> {
    let (w, h) = after.size;
    if after.form == Form::Narrow {
        return Some(viewport);
    }
    let centred = || {
        let x = viewport.x0 + ((viewport.width() - w) / 2.0).max(0.0);
        let y = viewport.y0 + ((viewport.height() - h) / 2.0).max(0.0);
        Rect::new(x, y, x + w, y + h)
    };
    let Some(before) = before else { return Some(centred()) };
    if before == after && (rect.width() - w).abs() < 0.5 && (rect.height() - h).abs() < 0.5 {
        return None;
    }
    if before.form == Form::Narrow {
        return Some(centred());
    }
    let battle = rect.x0 + (before.game.x0 + before.game.x1) / 2.0;
    let x = battle - (after.game.x0 + after.game.x1) / 2.0;
    let x = x.clamp(viewport.x0, (viewport.x1 - w).max(viewport.x0));
    let y = rect.y0.clamp(viewport.y0, (viewport.y1 - h).max(viewport.y0));
    Some(Rect::new(x, y, x + w, y + h))
}

impl Held {
    fn note_free(&self) -> bool {
        self.battle_note().is_none() || self.view.as_ref().is_some_and(|view| view.cost().targets > 0) && self.note.is_none()
    }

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

impl app_base::draw_pass::PreparedPass for Pass<'_> {
    fn prepare(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target_size: [u32; 2], _layout: &app_base::draw_pass::DrawLayout) -> Vec<wgpu::CommandBuffer> {
        self.view.prepare(encoder, target_size, self.origin, self.ppp)
    }

    fn render(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, target_size: [u32; 2], clip: Option<PixelClip>) {
        let clip = clip.unwrap_or(PixelClip { x: 0, y: 0, width: target_size[0], height: target_size[1] });
        self.view.render(encoder, target, [clip.x, clip.y, clip.width, clip.height]);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Country {
    pub name: String,
    pub art: Option<Arc<str>>,
}

pub struct Look<'a> {
    pub title: &'a str,
    pub as_of: i32,
    pub held: &'a Held,
    pub map_note: Option<&'a str>,
    pub picture: bool,
    pub countries: &'a dyn Fn(u32) -> Option<Country>,
    pub country_revision: u64,
    pub art: &'a dyn ArtAtlas,
}

impl Look<'_> {
    fn stamp(&self, rect: Rect, revision: u64) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let held = self.held;
        self.title.hash(&mut hasher);
        self.as_of.hash(&mut hasher);
        self.country_revision.hash(&mut hasher);
        self.art.revision().hash(&mut hasher);
        [rect.width().to_bits(), rect.height().to_bits()].hash(&mut hasher);
        revision.hash(&mut hasher);
        (held.side, held.collapsed, &held.open, &held.choice, held.overflow, &held.expanded).hash(&mut hasher);
        held.fold_shares.iter().map(|(section, share)| (*section, share.to_bits())).collect::<Vec<_>>().hash(&mut hasher);
        held.scroll.to_bits().hash(&mut hasher);
        held.pane_pointer.map(|[x, y]| (x.to_bits(), y.to_bits())).hash(&mut hasher);
        held.focus.map(key).map(|key| key.0).hash(&mut hasher);
        held.arranged.map(|arranged| [arranged.game.x0, arranged.game.y0, arranged.game.x1, arranged.game.y1, arranged.size.0, arranged.size.1].map(f32::to_bits)).hash(&mut hasher);
        self.map_note.hash(&mut hasher);
        self.picture.hash(&mut hasher);
        held.reached.hash(&mut hasher);
        held.battle_note().hash(&mut hasher);
        held.land_course.hash_into(&mut hasher);
        held.naval_detail.hash_into(&mut hasher);
        held.sinking.hash_into(&mut hasher);
        held.rows.hash_into(&mut hasher);
        held.backdrop.as_ref().map(|backdrop| (backdrop.key.size, backdrop.key.jumps, backdrop.tiles.iter().map(|(_, art)| art.0).collect::<Vec<_>>())).hash(&mut hasher);
        if let Some(clock) = &held.clock {
            [clock.hour(), clock.span().first, clock.span().last].hash(&mut hasher);
            clock.position().to_bits().hash(&mut hasher);
            clock.playing().hash(&mut hasher);
        }
        hasher.finish()
    }
}


pub type LayFn = fn(&Look<'_>, (f32, f32), f32, &Tokens, &dyn TextMeasure) -> (scene_marks::Build, Laid);

static LAY_HOOK: std::sync::OnceLock<LayFn> = std::sync::OnceLock::new();

pub fn register_lay(f: LayFn) {
    let _ = LAY_HOOK.set(f);
}

fn lay(look: &Look<'_>, size: (f32, f32), ppp: f32, tokens: &Tokens, text: &dyn TextMeasure) -> (scene_marks::Build, Laid) {
    let f = LAY_HOOK.get().expect("battle detail painter was not registered; call app_details_ui::install()");
    f(look, size, ppp, tokens, text)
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
            within_hour: false,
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
        dashboard_base::test_fixtures::fixture_recording(&path, dashboard_core::test_fixtures::CAMPAIGN, 48);
        let opened = crate::native::Native::open(&path, crate::native::campaign(&path).unwrap(), &app_state::session::Joins::new()).unwrap();
        let branch = opened.recording.branches[0].id;
        let logs = opened.native.live(branch).unwrap();
        for kind in [BattleKind::Land, BattleKind::Naval] {
            let page = read_log(&logs, links(kind), 10, Ask { offset: 0, limit: 50, filter: None, sift: Default::default() }).unwrap_or_else(|why| panic!("{kind:?}: the battle log is read through the reader: {why}"));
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
        assert_eq!(held.gaps, vec![HourSpan { first: 111, last: 115 }], "the hour the battle ended is its end, not a gap");
        held.clock.as_mut().unwrap().seek(113.0);
        assert!(in_gap(&held.gaps, 113));
        assert_eq!(held.battle_note().as_deref(), Some(crate::missing::BLANK_VALUE));
        assert!(!held.wants_view(), "no read is asked for an hour the battle was not recorded");
        assert_eq!(held.hour_text(113), format!("{} · {}", widget_data::date::format_date_time(113), widget_data::body::STATE_NOT_RECORDED));
        assert_eq!(held.hour_text(131), widget_data::date::format_date_time(131));
        held.clock.as_mut().unwrap().seek(120.0);
        assert!(held.wants_view());
        let mut unread = selection(BattleKind::Land);
        unread.end_hour = None;
        unread.playback_span = HourSpan::new(100, 135);
        held.linked(Ok(unread));
        assert_eq!(held.gaps, vec![HourSpan { first: 111, last: 115 }, HourSpan { first: 131, last: 135 }], "hours after the last reading with no recorded end stay unread");
    }

    #[test]
    fn a_battle_fought_within_the_hour_says_so_and_asks_for_no_hour_it_never_had_and_never_why() {
        let mut chosen = selection(BattleKind::Land);
        chosen.live_spans = Vec::new();
        chosen.start_hour = 131;
        chosen.end_hour = Some(131);
        chosen.playback_span = HourSpan::new(131, 131);
        chosen.initial_hour = 131;
        chosen.within_hour = true;
        let mut held = Held::new(BattleKind::Land, "land:42:131:131@131.7".into());
        held.linked(Ok(chosen.clone()));
        assert!(held.gaps.is_empty(), "the recording read the battle's only hour and the one before it");
        assert_eq!(held.hour_text(131), format!("{} · {WITHIN_HOUR}", widget_data::date::format_date_time(131)));
        assert_eq!(held.battle_note().as_deref(), Some(crate::missing::BLANK_VALUE), "the game area has no window to show and says nothing about why");
        assert!(!held.wants_view());
        chosen.within_hour = false;
        held.linked(Ok(chosen));
        assert_eq!(held.gaps, vec![HourSpan { first: 131, last: 131 }], "a result after an hour the recording did not read is not known to be short");
        assert_eq!(held.battle_note().as_deref(), Some(crate::missing::BLANK_VALUE));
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
    fn an_ended_land_battle_keeps_its_last_live_hour_in_the_game_window_with_no_ending_text() {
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
        assert_eq!(held.battle_note(), None, "the game window stays on its last live hour; the result chip says how it ended");
        assert!(held.wants_view());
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
    fn a_backdrop_wider_than_an_art_page_is_cut_into_tiles_that_cover_it_once() {
        let tiles = backdrop_tiles([2096, 1462]);
        assert_eq!(tiles.len(), 6, "three columns by two rows at twice the scale: {tiles:?}");
        let area: u64 = tiles.iter().map(|&(_, _, w, h)| u64::from(w) * u64::from(h)).sum();
        assert_eq!(area, 2096 * 1462);
        assert!(tiles.iter().all(|&(_, _, w, h)| w <= BACKDROP_TILE && h <= BACKDROP_TILE));
        assert_eq!(backdrop_tiles([1048, 731]), [(0, 0, 1024, 731), (0, 1024, 24, 731)]);
    }

    #[test]
    fn a_naval_window_asks_for_one_backdrop_per_size_and_jump_and_none_while_it_plays() {
        let mut battles = Battles::default();
        let mut held = Held::new(BattleKind::Naval, "combat:42:100@100.7".into());
        let mut chosen = selection(BattleKind::Naval);
        chosen.result = None;
        held.linked(Ok(chosen));
        let metrics = Metrics { header: 44.0, transport: 56.0, land_pane: 520.0, naval_pane: 460.0, narrow_at: 800.0, narrow_scale: 0.74, margin: 16.0 };
        held.arranged = Some(battle_layout::arrange(BattleKind::Naval, (1048.0, 731.0), (1600.0, 1000.0), 1.0, &metrics));
        battles.held.insert(DetailId(1), held);
        let first = battles.follow_backdrops();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].key.size, [1048, 731]);
        assert!(battles.follow_backdrops().is_empty(), "one still per opening while it is drawn");
        let clock = battles.get_mut(DetailId(1)).unwrap().clock.as_mut().unwrap();
        clock.play();
        clock.advance(2.0);
        assert!(battles.follow_backdrops().is_empty(), "playing never asks for another still");
        battles.get_mut(DetailId(1)).unwrap().clock.as_mut().unwrap().seek(120.0);
        assert_eq!(battles.follow_backdrops().len(), 1, "a jump asks for a new still");
    }

    #[test]
    fn keys_drive_the_battle_clock_and_nothing_else() {
        let mut held = Held::new(BattleKind::Land, "land:42:100@100.7".into());
        held.linked(Ok(selection(BattleKind::Land)));
        assert!(held.key(egui::Key::ArrowRight, true, false));
        assert_eq!(held.clock.as_ref().unwrap().hour(), 124);
        assert!(held.key(egui::Key::Home, false, false));
        assert_eq!(held.clock.as_ref().unwrap().hour(), 100);
        assert!(held.key(egui::Key::End, false, false));
        assert_eq!(held.clock.as_ref().unwrap().hour(), 131);
        assert!(!held.key(egui::Key::Space, false, false), "Space is Play Or Pause's only while bound to it");
        assert!(held.key(egui::Key::P, false, true), "the battle clock follows Play Or Pause, whatever its key");
        assert!(held.clock.as_ref().unwrap().playing());
        assert!(!held.key(egui::Key::A, false, false));
    }

    #[test]
    fn a_folded_toggle_menu_closes_on_any_other_press_and_more_opens_one_side() {
        let mut held = Held::new(BattleKind::Naval, "combat:42:100@100.7".into());
        assert!(held.press(Hit::Overflow(Section::Ships)));
        assert_eq!(held.overflow, Some(Section::Ships));
        assert!(held.press(Hit::Segment(Section::Ships, 3)), "choosing from the menu closes it even when the choice is unchanged");
        assert_eq!((held.overflow, held.chosen(Section::Ships)), (None, 3));
        held.press(Hit::Overflow(Section::Ships));
        held.press(Hit::Overflow(Section::Ships));
        assert_eq!(held.overflow, None, "pressing the folded segment again closes its menu");
        held.press(Hit::Overflow(Section::Ships));
        held.press(Hit::Fold(Section::Damage));
        assert_eq!(held.overflow, None, "any other press closes the menu");
        assert!(held.press(Hit::More(Section::Ships, 1)));
        assert!(held.expanded.contains(&(Section::Ships, 1)) && !held.expanded.contains(&(Section::Ships, 0)));
        held.press(Hit::More(Section::Ships, 1));
        assert!(held.expanded.is_empty(), "Fewer folds the side back");
    }

    #[test]
    fn a_fold_springs_open_and_shut_over_its_motion_and_snaps_under_reduced_motion() {
        let motion = Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Light), scene_style::Scale::ONE).motion;
        let mut held = Held::new(BattleKind::Land, "land:42:100@100.7".into());
        held.fold_springs(&motion, false, 0.0);
        assert_eq!(held.fold_shares.get(&Section::Equipment), Some(&0.0), "a shut section starts with no height");
        held.press(Hit::Fold(Section::Equipment));
        held.fold_springs(&motion, false, 1.0);
        held.fold_springs(&motion, false, 1.12);
        let opening = held.fold_shares[&Section::Equipment];
        assert!(opening > 0.05 && opening < 1.0, "part-way open while the fold moves: {opening}");
        assert!(held.animating());
        held.fold_springs(&motion, false, 2.0);
        assert_eq!(held.fold_shares[&Section::Equipment], 1.0);
        held.press(Hit::Fold(Section::Equipment));
        held.fold_springs(&motion, false, 3.0);
        held.fold_springs(&motion, false, 3.12);
        let shutting = held.fold_shares[&Section::Equipment];
        assert!(shutting > 0.0 && shutting < 0.95, "part-way shut while the fold moves: {shutting}");
        held.press(Hit::Fold(Section::Equipment));
        held.fold_springs(&motion, true, 3.2);
        assert_eq!(held.fold_shares[&Section::Equipment], 1.0, "Reduced Motion opens at once");
    }
}
