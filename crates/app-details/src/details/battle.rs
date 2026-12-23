use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use app_state::details::{Area, DetailId, Details, Fit, Window};
use app_state::map::Borrow;
use app_state::settings::{BattleSide, BattleView};
use dataset::log_read::{Ask, Page};
use game_model::battle_link::{BattleKind, BattleSelection, HourSpan, LandBattleKey, LinkResolution, NavalBattleKey, OccurrenceId, Scope};
use scene_marks::{Fades, Key, Rect, Scene, TextMeasure};
use scene_render::{Layer, Placement, Renderer, WidgetId};
use scene_style::{MotionRole, Motions, Tokens};
use std::time::Instant;
use widget_data::art::ArtAtlas;

use super::battle_layout::{self, Arranged, Form, Metrics};
use super::battle_rows::BattleRows;
use super::leaders::contains;
use super::windows::{clip_of, points, seen, topmost};
use super::{Census, Spec, land_battle, naval_battle};
use app_kit::draw_pass::PixelClip;

pub const LAND: &str = native_land::battles_log_view::DETAIL;
pub const NAVAL: &str = native_naval::battles_log_view::DETAIL;
pub const SINKING: &str = native_naval::sinkings_log_view::DETAIL;
pub const SIZE: (f32, f32) = (1080.0, 709.0);
pub(crate) const LAND_SPEC: Spec = Spec { endpoint: LAND, size: SIZE, fit: Fit::Centred, pauses: true };
pub(crate) const NAVAL_SPEC: Spec = Spec { endpoint: NAVAL, size: SIZE, fit: Fit::Centred, pauses: true };
pub(crate) const SINKING_SPEC: Spec = Spec { endpoint: SINKING, size: SIZE, fit: Fit::Centred, pauses: true };

pub const DAY: i32 = 24;
pub(crate) const PLAY_SECONDS: f64 = 12.0;
pub const PULSE_STEPS: u8 = 24;

pub const LAND_TITLE: &str = "Land Battle";
pub const NAVAL_TITLE: &str = "Naval Battle";
pub const SINKING_TITLE: &str = "Ship Sunk";
pub const NOT_A_BATTLE: &str = "That row names no battle the window can open.";
pub(crate) const MAP_OTHER_WINDOW: &str = "Showing In Another Battle Window";
pub const MAP_WAITS: &str = "Campaign Map Loading";
pub(crate) const MAP_PLACE: &str = crate::missing::BLANK_VALUE;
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
pub(crate) const WITHIN_HOUR: &str = "Fought Within The Hour";
pub(crate) const NOT_A_LOG: &str = "The battle links were not read as a log";
pub(crate) const LAND_COURSE_MISSING: &str = "The recording has no course rows for this battle at this date.";
pub(crate) const NAVAL_DETAIL_MISSING: &str = "The recording has no detail rows for this naval battle at this date.";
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

    pub fn choices(self) -> &'static [&'static str] {
        match self {
            Section::Course => &["Casualties", "PerDay", "Men", "Divisions", "Progress"],
            Section::Forces | Section::Fleet => &["Organisation", "Strength"],
            Section::Ships => &["Engaged", "Sunk"],
            Section::Damage => &["ToAttacker", "ToDefender"],
            Section::Equipment | Section::Reinforcements | Section::Tactics | Section::Sources | Section::Sunk | Section::Damaged | Section::Weather => &[],
        }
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

const SEEN_FROM: f32 = 0.5;

const FOCUS_ORDER: [Hit; 7] = [Hit::Side(Side::Details), Hit::Side(Side::Map), Hit::Panel, Hit::Close, Hit::Play, Hit::Scrub, Hit::Retry];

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

pub(crate) fn is_sinking(endpoint: &str) -> bool {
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

pub(crate) const NO_ANSWER: &str = "The recording gave no answer for this battle's log";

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

pub(crate) fn play_rate(span: HourSpan) -> f64 {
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
pub(crate) const BACKDROP_TILE: u32 = 1024;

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
    settled: bool,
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
    pub view: Option<Box<dyn Picture>>,
    pub presented: Option<(i32, u64)>,
    pub note: Option<String>,
    pub pulse: u8,
    pub notes: Vec<String>,
    pub pane_pointer: Option<[f32; 2]>,
    pub native: Option<[f32; 2]>,
    sized_for: Option<[f32; 2]>,
    pub tooltip_waits: bool,
    resizing: bool,
    pub reached: bool,
    pub failed: bool,
    pub focus: Option<Hit>,
    pub keys: bool,
    pub scrubbing: bool,
    pub pointer: Option<Pointer>,
    pub arranged: Option<Arranged>,
    pub backdrop: Option<Backdrop>,
    backdrop_asked: Option<BackdropKey>,
    backdrop_failed: Option<BackdropKey>,
    widget: Option<WidgetId>,
    scene: Scene,
    rect: Rect,
    laid: Option<Laid>,
    drawn: Option<u64>,
}

impl Held {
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
            settled: false,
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
            pulse: 0,
            notes: Vec::new(),
            pane_pointer: None,
            native: None,
            sized_for: None,
            tooltip_waits: false,
            resizing: false,
            reached: false,
            failed: false,
            focus: None,
            keys: false,
            scrubbing: false,
            pointer: None,
            arranged: None,
            backdrop: None,
            backdrop_asked: None,
            backdrop_failed: None,
            widget: None,
            scene: Scene::new(),
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            laid: None,
            drawn: None,
        }
    }

    pub fn saved(&self, base: &BattleView, hit: Hit) -> Option<BattleView> {
        let mut next = base.clone();
        match hit {
            Hit::Side(_) if self.kind == BattleKind::Land => next.land = self.side.saved(),
            Hit::Side(_) => next.naval = self.side.saved(),
            Hit::Panel => next.collapsed = self.collapsed,
            Hit::Fold(section) => {
                next.folds.insert(section.saved_key(self.kind), self.is_open(section));
            }
            Hit::Segment(section, _) => {
                next.choices.insert(section.saved_key(self.kind), self.chosen(section));
            }
            _ => return None,
        }
        Some(next)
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

    pub fn game_busy(&self) -> bool {
        self.battle_note().is_some_and(|note| note == crate::missing::BUSY || note == MAP_WAITS)
    }

    fn details_busy(&self) -> bool {
        let details = match self.kind {
            BattleKind::Land => matches!(self.land_course, land_battle::CourseState::Wanted | land_battle::CourseState::Loading),
            BattleKind::Naval => matches!(self.naval_detail, naval_battle::DetailState::Wanted | naval_battle::DetailState::Loading),
        };
        details || matches!(self.rows, RowsState::Wanted | RowsState::Loading)
    }

    fn pulses_in(&self, window: &Window) -> bool {
        self.drawn_in(window) && (self.game_busy() || self.details_busy())
    }

    pub fn pulse_phase(&self) -> f32 {
        f32::from(self.pulse) / f32::from(PULSE_STEPS)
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

    pub(crate) fn wants_rows(&self) -> bool {
        self.rows == RowsState::Wanted && self.selection().is_some_and(|selection| selection.combat.is_some() && selection.playback_span.is_some())
    }

    pub fn press(&mut self, hit: Hit) -> bool {
        let menu = self.overflow.take();
        self.fade = match hit {
            Hit::Side(_) => Some(MotionRole::Page),
            Hit::Panel => Some(MotionRole::OverlayOut),
            Hit::Fold(_) | Hit::More(..) => Some(MotionRole::Fold),
            Hit::Segment(..) | Hit::Overflow(_) => Some(MotionRole::Control),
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
        let offered = |hit: &Hit| self.laid.as_ref().is_some_and(|laid| laid.hits.iter().any(|(_, at)| at == hit));
        let order: Vec<Hit> = FOCUS_ORDER.into_iter().filter(offered).collect();
        let at = self.focus.and_then(|focus| order.iter().position(|hit| *hit == focus));
        self.focus = match (at, back) {
            (None, false) => order.first().copied(),
            (None | Some(0), true) => None,
            (Some(at), false) => order.get(at + 1).copied(),
            (Some(at), true) => Some(order[at - 1]),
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

    pub fn opacity(&self) -> f32 {
        self.scene.opacity()
    }

    fn answered(&self) -> bool {
        match self.sinking {
            naval_battle::SinkingState::Loading => false,
            naval_battle::SinkingState::Unlinked { .. } => true,
            naval_battle::SinkingState::None | naval_battle::SinkingState::Linked { .. } => !matches!(self.link, Link::Wanted | Link::Asked),
        }
    }

    fn drawn_in(&self, window: &Window) -> bool {
        window.seen || self.settled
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
    opacity: f32,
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

pub struct Pane<'a> {
    pub id: DetailId,
    pub widget: WidgetId,
    pub clip: PixelClip,
    pub game: Option<(&'a mut (dyn Picture + 'static), Rect, PixelClip, f32)>,
    pub map: Option<PixelClip>,
}

#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub metrics: Metrics,
    pub land: (f32, f32),
    pub naval: (f32, f32),
    pub motion: Motions,
    pub rise: f32,
    pub pulse_seconds: f64,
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

    pub fn ready(&self, window: &Window) -> bool {
        self.held.get(&window.id).is_some_and(|held| held.settled && held.opacity() >= SEEN_FROM)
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

    pub fn drop_closed(&mut self, details: &Details, renderer: &mut Renderer, fades: bool) {
        let gone: Vec<DetailId> = self.held.keys().filter(|id| !details.windows().iter().any(|window| window.id == **id)).copied().collect();
        for id in gone {
            if let Some(held) = self.held.remove(&id) {
                self.freed_art.extend(held.backdrop.into_iter().flat_map(|backdrop| backdrop.tiles.into_iter().map(|(_, art)| art)));
                match held.widget {
                    Some(widget) if fades && !self.reduced => self.closing.push(Closing { id, widget, opacity: held.scene.opacity(), scene: held.scene, rect: held.rect, since: Instant::now() }),
                    Some(widget) => {
                        let _ = renderer.remove_widget(widget);
                    }
                    None => {}
                }
            }
        }
    }

    pub fn follow(&mut self, details: &Details, renderer: &mut Renderer, saved: &BattleView) -> Vec<Wanted> {
        self.drop_closed(details, renderer, true);
        let open: Vec<&Window> = details.windows().iter().filter(|window| kind(&window.endpoint).is_some()).collect();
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

    pub fn backdrop_failed(&mut self, id: DetailId, key: BackdropKey) {
        if let Some(held) = self.held.get_mut(&id).filter(|held| held.backdrop_asked == Some(key)) {
            held.backdrop_failed = Some(key);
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

    pub fn advance(&mut self, seconds: f64, clock_held: bool) -> bool {
        let mut moving = false;
        for held in self.held.values_mut() {
            if let Some(clock) = &mut held.clock {
                if !clock_held {
                    clock.advance(seconds);
                }
                moving |= clock.playing();
            }
            if held.fading {
                held.scene.advance(seconds as f32);
            }
            moving |= held.animating();
        }
        moving || !self.closing.is_empty()
    }

    pub fn playing(&self) -> bool {
        self.held.values().any(|held| held.clock.as_ref().is_some_and(Local::playing))
    }

    pub fn opening(&self) -> bool {
        let unlinked = |held: &Held| matches!(held.link, Link::Wanted | Link::Asked);
        self.animating() || self.held.values().any(|held| unlinked(held) || held.wants_view() && !held.failed && held.presented.is_none())
    }

    pub fn animating(&self) -> bool {
        !self.closing.is_empty() || self.held.values().any(Held::animating)
    }

    pub fn loading(&self, details: &Details, tokens: &Tokens) -> Option<f64> {
        let busy = !self.reduced && details.windows().iter().any(|window| self.held.get(&window.id).is_some_and(|held| held.pulses_in(window)));
        busy.then(|| {
            let step = style(tokens).pulse_seconds / f64::from(PULSE_STEPS);
            let shown = self.origin.map_or(0.0, |origin| origin.elapsed().as_secs_f64()) % step;
            step + f64::midpoint(step, 0.0) - shown
        })
    }

    pub fn set_reduced(&mut self, reduced: bool) {
        if reduced && !self.reduced {
            for held in self.held.values_mut().filter(|held| held.fading) {
                held.scene.advance(f32::MAX);
            }
        }
        self.reduced = reduced;
    }

    pub fn borrow_map(&self, details: &Details) -> Borrow {
        if self.lend(details).is_some() {
            Borrow::Show
        } else if self.held.values().any(|held| !held.showing_unlinked_sinking()) {
            Borrow::Read
        } else {
            Borrow::None
        }
    }

    pub fn unfinished(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.animating() {
            out.push("a battle window is still appearing or closing");
        }
        for held in self.held.values() {
            let mut waits = |on: bool, what: &'static str| out.extend(on.then_some(what));
            waits(matches!(held.link, Link::Wanted | Link::Asked), "a battle's link is being read");
            waits(matches!(held.sinking, naval_battle::SinkingState::Loading), "a sinking is being read");
            if held.selection().is_none() {
                continue;
            }
            match held.kind {
                BattleKind::Land => waits(matches!(held.land_course, land_battle::CourseState::Wanted | land_battle::CourseState::Loading), "a land battle's course is being read"),
                BattleKind::Naval => waits(matches!(held.naval_detail, naval_battle::DetailState::Wanted | naval_battle::DetailState::Loading), "a naval battle's details are being read"),
            }
            waits(held.wants_rows() || held.rows == RowsState::Loading, "a battle's hours are being read");
            waits(held.rows.rows().is_some_and(|rows| !rows.done), "a battle's hours are still arriving");
            waits(held.backdrop_asked.is_some_and(|asked| held.backdrop_failed != Some(asked) && held.backdrop.as_ref().is_none_or(|drawn| drawn.key != asked)), "a naval battle's sea is being drawn");
            if held.wants_view() && !held.failed {
                waits(held.presented.map(|(hour, _)| hour) != held.shown_hour(), "a battle's game window has no picture");
                waits(held.resizing || held.sized_for != held.native, "a battle's game window is still taking its size");
                waits(held.tooltip_waits, "the game's own delay before a tooltip");
            }
        }
        out
    }

    pub fn waiting(&self, note: &str) -> bool {
        self.held.values().any(|held| held.view.is_none() && held.note.as_deref() == Some(note))
    }

    pub fn lend(&self, details: &Details) -> Option<Lend> {
        details.windows().iter().rev().find_map(|window| {
            let held = self.held.get(&window.id).filter(|held| held.drawn_in(window) && held.side == Side::Map && !held.collapsed)?;
            let selection = held.selection()?;
            let province = selection.province?;
            let clock = held.clock.as_ref()?;
            let body = seen(self.viewport, held.pane()?)?;
            Some(Lend { id: window.id, body, sample: clock.sample(selection.scope.branch), province, combat: selection.combat.unwrap_or_default(), naval: held.kind == BattleKind::Naval })
        })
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
        map_away: Option<&'static str>,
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
            let share = held.pane_share(&style.motion, self.reduced, clock);
            held.fold_springs(&style.motion, self.reduced, clock);
            let room = (viewport.width(), viewport.height());
            let facts = held.showing_unlinked_sinking().then_some(held.content_height);
            let arranged = if facts.is_some() {
                battle_layout::facts(held.kind, held.content_height, room, &metrics)
            } else {
                let game = held.native.map_or_else(|| style.provisional(held.kind), |[w, h]| (w * ppp, h * ppp));
                battle_layout::arrange(held.kind, game, room, share, &metrics)
            };
            if !window.seen && !held.settled {
                held.arranged = None;
            }
            held.sized_for = held.native;
            held.resizing = false;
            if let Some(wanted) = placed(held.arranged.as_ref(), &arranged, rect, viewport) {
                let area = details.fits(Area::new(wanted.x0 / ppp, wanted.y0 / ppp, wanted.width() / ppp, wanted.height() / ppp));
                let off = |a: f32, b: f32| (a - b).abs() > 0.5;
                if off(area.x, window.rect.x) || off(area.y, window.rect.y) || off(area.w, window.rect.w) || off(area.h, window.rect.h) {
                    held.resizing = true;
                    self.resizes.push((window.id, area));
                }
            }
            held.arranged = Some(arranged);
            let widget = match held.widget {
                Some(widget) => widget,
                None => {
                    let widget = renderer.add_widget(Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                    held.widget = Some(widget);
                    held.opened = Some(now);
                    widget
                }
            };
            if held.rect != rect {
                renderer.set_placement(widget, Placement { rect, layer: Layer::Detached }).map_err(|why| why.to_string())?;
                held.rect = rect;
            }
            let opening = held.opened.is_some();
            if let Some(opened) = held.opened {
                let at = if held.settled { opened } else { now };
                held.opened = Some(at);
                let t = if self.reduced { 1.0 } else { style.motion.overlay_in.progress(now.saturating_duration_since(at).as_secs_f32()) };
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
                Some(_) if lent.is_some_and(|lent| lent != window.id) => Some(MAP_OTHER_WINDOW),
                Some(_) => map_away,
                None => None,
            };
            let picture = held.view.as_ref().is_some_and(|view| view.cost().targets > 0) && held.battle_note().is_none();
            held.pulse = if !self.reduced && held.pulses_in(window) { (clock / style.pulse_seconds * f64::from(PULSE_STEPS)) as u64 as u8 % PULSE_STEPS } else { 0 };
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
            held.settled |= (held.answered() || window.late) && !held.resizing && facts.is_none_or(|height| height == held.content_height);
        }
        let out = style.motion.get(MotionRole::OverlayOut);
        let mut kept = Vec::new();
        for mut closing in std::mem::take(&mut self.closing) {
            let t = out.progress(now.saturating_duration_since(closing.since).as_secs_f32());
            if self.reduced || t >= 1.0 {
                let _ = renderer.remove_widget(closing.widget);
                continue;
            }
            closing.scene.set_opacity(closing.opacity * (1.0 - t));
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
        let hit = |held: &Held, local| held.laid.as_ref().and_then(|laid| laid.hits.iter().rev().find(|(hit, _)| contains(*hit, local)).map(|(_, hit)| *hit)).unwrap_or(Hit::Body);
        topmost(details, px, self.viewport, &self.held, |_, held| Some(held.rect), hit)
    }

    pub fn hit_of(&self, id: DetailId, key: Key) -> Option<Hit> {
        let laid = self.held.get(&id)?.laid.as_ref()?;
        laid.nodes.iter().find(|node| node.key == key).and_then(|node| laid.hits.iter().find(|(_, hit)| self::key(*hit) == node.key).map(|(_, hit)| *hit))
    }

    pub fn panes<'a>(&'a mut self, details: &Details, size: [u32; 2], lent: Option<DetailId>) -> Vec<Pane<'a>> {
        let viewport = self.viewport;
        let order: Vec<DetailId> = details.windows().iter().filter(|window| self.held.get(&window.id).is_some_and(|held| held.drawn_in(window))).map(|window| window.id).collect();
        let mut held: BTreeMap<DetailId, &'a mut Held> = self.held.iter_mut().map(|(id, held)| (*id, held)).collect();
        let mut out = Vec::new();
        for id in order {
            let Some(held) = held.remove(&id) else { continue };
            let Some(widget) = held.widget else { continue };
            let Some(clip) = seen(viewport, held.rect).and_then(|rect| clip_of(rect, size)) else { continue };
            let map = (held.side == Side::Map && lent == Some(id)).then(|| held.pane().and_then(|pane| seen(viewport, pane))).flatten().and_then(|pane| clip_of(pane, size));
            let shown = held.body().and_then(|body| seen(viewport, body));
            let showing = held.note_free();
            let scale = held.arranged.map_or(1.0, |arranged| arranged.scale);
            let game = match (held.body(), shown) {
                (Some(origin), Some(shown)) if showing => clip_of(shown, size).and_then(|clip| held.view.as_deref_mut().map(|view| (view, origin, clip, scale))),
                _ => None,
            };
            out.push(Pane { id, widget, clip, game, map });
        }
        for closing in &self.closing {
            if let Some(clip) = seen(viewport, closing.rect).and_then(|rect| clip_of(rect, size)) {
                out.push(Pane { id: closing.id, widget: closing.widget, clip, game: None, map: None });
            }
        }
        out
    }

    pub fn access(&self, details: &Details, ppp: f32) -> Vec<crate::access::Window> {
        details
            .visible()
            .filter_map(|window| {
                let held = self.held.get(&window.id)?;
                let laid = held.laid.as_ref()?;
                let nodes = laid.nodes.iter().map(|node| crate::access::Node { key: node.key, parent: None, role: node.role, actionable: node.actionable, name: node.name.clone(), value: node.value.clone(), bounds: node.bounds }).collect();
                Some(crate::access::Window { id: window.id, stamp: window.stamp, title: window.title.clone(), rect: points(held.rect, ppp), nodes, controls: laid.controls.clone() })
            })
            .collect()
    }

    pub fn faults(&self, id: DetailId) -> Option<scene_marks::Faults> {
        self.held.get(&id).map(|held| held.scene.faults())
    }

    pub fn census(&self) -> Census {
        let mut census = Census { windows: self.held.len(), ..Census::default() };
        for held in self.held.values() {
            census.count(&held.scene);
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
        let pointer = self.pointer.get_or_insert_with(Pointer::default);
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    pub targets: usize,
    pub gpu_bytes: u64,
}

pub trait Picture: std::any::Any {
    fn cost(&self) -> Cost;
    fn prepare(&mut self, encoder: &mut wgpu::CommandEncoder, target: [u32; 2], origin: [f32; 2], scale: f32) -> Vec<wgpu::CommandBuffer>;
    fn render(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, clip: [u32; 4]);
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pointer {
    pub at: Option<[f32; 2]>,
    pub presses: Vec<(bool, [f32; 2])>,
    pub held: bool,
    pub wheel: f32,
    pub shift: bool,
    pub ctrl: bool,
}

pub struct Pass<'a> {
    pub view: &'a mut (dyn Picture + 'static),
    pub origin: [f32; 2],
    pub ppp: f32,
}

impl app_kit::draw_pass::PreparedPass for Pass<'_> {
    fn prepare(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, target_size: [u32; 2], _layout: &app_kit::draw_pass::DrawLayout) -> Vec<wgpu::CommandBuffer> {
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
        held.pulse.hash(&mut hasher);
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
