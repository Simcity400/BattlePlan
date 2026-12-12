use app_state::session::Branch;
use egui::{Id, Key, Response, Sense, Ui, Vec2, WidgetInfo, WidgetType};
use playback_clock::Extent;
use scene_style::{ColourRole, TypeRole};
use taffy::prelude::*;
use widget_core::date::{GameDate, HOUR_EPOCH, HOURS_PER_DAY, MONTH_LENGTHS, MONTH_NAMES, engine_hour, format_date_time, game_date, short_month};

use crate::components::{self as kit_ui, AnchorRect, CloseReason, Kind as ButtonKind, Kit, PopoverAlign, PopoverConfig, Size as ButtonSize};
use crate::icons::Icon;
use crate::menu::build::{self, Menu};
use crate::menu::{Kind, Lines, Look};

const MONTHS_PER_YEAR: i32 = MONTH_NAMES.len() as i32;
const LAST_MONTH: u8 = MONTH_NAMES.len() as u8;
const LAST_HOUR: u8 = HOURS_PER_DAY as u8;
const ENDS: &[End] = &[End::From, End::To];

pub const NO_CALENDAR_DATE: &str = "This part of the recording has no calendar date.";
pub const INVALID_DATE: &str = "Invalid Date";
pub const OUTSIDE_RECORDING: &str = "Outside Recording";
pub const IN_RECORDING_GAP: &str = "In A Recording Gap";
pub const RANGE_REVERSED: &str = "Range Ends Before It Starts";
pub const NO_DATE_HERE: &str = "No Calendar Date";
pub const DATE_EXAMPLE: &str = "Use a date like 1 Sep 1939.";
pub const TIME_EXAMPLE: &str = "Use a time like 14:00.";
pub const NO_CAMPAIGN: &str = "No campaign";
pub const HEADER_DATE: &str = "header date picker";
pub const GO_TO_DATE: &str = "Go To Date";
pub const APPLY: &str = "Apply";
pub const FIRST_DATE: &str = "First Date";
pub const LAST_DATE: &str = "Last Date";
pub const WHOLE_CAMPAIGN: &str = "Whole Campaign";
pub const LOADED_A_SAVE: &str = "Loaded A Save";
pub const FROM: &str = "From";
pub const TO: &str = "To";
pub const DATE_AND_TIME: &str = "Date And Time";
pub const PREVIOUS_MONTH: &str = "Previous Month";
pub const NEXT_MONTH: &str = "Next Month";
pub const CHOOSE_MONTH: &str = "Choose Month And Year";
pub const CALENDAR: &str = "Calendar";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarBounds {
    pub first: i32,
    pub last: i32,
    pub gaps: Vec<(i32, i32)>,
    pub loads: Vec<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayState {
    Outside,
    Recorded,
    PartialGap((i32, i32)),
    UnrecordedGap((i32, i32)),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DateError {
    NoCalendar,
    InvalidFormat(String),
    OutsideRecording { date: String, first: String, last: String },
    InGap { date: String, gap_from: String, gap_to: String },
    RangeOrder,
}

impl DateError {
    pub fn title(&self) -> &'static str {
        match self {
            DateError::NoCalendar => NO_DATE_HERE,
            DateError::InvalidFormat(_) => INVALID_DATE,
            DateError::OutsideRecording { .. } => OUTSIDE_RECORDING,
            DateError::InGap { .. } => IN_RECORDING_GAP,
            DateError::RangeOrder => RANGE_REVERSED,
        }
    }

    pub fn reason(&self) -> String {
        match self {
            DateError::NoCalendar => NO_CALENDAR_DATE.to_owned(),
            DateError::InvalidFormat(detail) => detail.clone(),
            DateError::OutsideRecording { first, last, .. } => format!("Recorded {first} – {last}."),
            DateError::InGap { gap_from, gap_to, .. } => format!("{} · {gap_from}–{gap_to}", crate::missing::RECORDING_GAP),
            DateError::RangeOrder => app_state::layout::RANGE_ORDER.to_owned(),
        }
    }

    pub fn message(&self) -> String {
        format!("{} · {}", self.title(), self.reason())
    }
}

pub fn month_index(date: GameDate) -> i32 {
    date.year * MONTHS_PER_YEAR + i32::from(date.month) - 1
}

pub fn month_at(index: i32) -> (i32, u8) {
    (index.div_euclid(MONTHS_PER_YEAR), (index.rem_euclid(MONTHS_PER_YEAR) + 1) as u8)
}

fn day_start(year: i32, month: u8, day: u8) -> Option<i32> {
    engine_hour(GameDate { year, month, day, hour: 1 })
}

impl CalendarBounds {
    pub fn from_branch(branch: &Branch) -> Self {
        Self {
            first: branch.extent.first,
            last: branch.extent.last,
            gaps: branch.gaps.iter().map(|gap| (gap.first, gap.last)).collect(),
            loads: branch.fork.into_iter().chain(branch.joins.iter().map(|join| join.at)).collect(),
        }
    }

    pub fn from_extent(extent: Extent, gaps: &[(i32, i32)]) -> Self {
        Self { first: extent.first, last: extent.last, gaps: gaps.to_vec(), loads: Vec::new() }
    }

    pub fn with_loads(self, loads: impl IntoIterator<Item = i32>) -> Self {
        Self { loads: loads.into_iter().collect(), ..self }
    }

    pub fn contains(&self, hour: i32) -> bool {
        self.first <= self.last && (self.first..=self.last).contains(&hour)
    }

    pub fn gap_at(&self, hour: i32) -> Option<(i32, i32)> {
        self.gaps.iter().copied().find(|&(a, b)| (a..=b).contains(&hour))
    }

    pub fn gaps_in_range(&self, from: i32, to: i32) -> Vec<(i32, i32)> {
        if from > to {
            return Vec::new();
        }
        self.gaps.iter().copied().filter(|&(a, b)| a <= to && b >= from).collect()
    }

    pub fn loaded_on(&self, year: i32, month: u8, day: u8) -> bool {
        day_start(year, month, day).is_some_and(|start| self.loads.iter().any(|&hour| (start..start + HOURS_PER_DAY).contains(&hour)))
    }

    pub fn loaded_in_month(&self, index: i32) -> bool {
        self.loads.iter().filter_map(|&hour| game_date(hour)).any(|date| month_index(date) == index)
    }

    pub fn first_month(&self) -> Option<i32> {
        if self.first > self.last {
            return None;
        }
        game_date(self.first.max(HOUR_EPOCH)).map(month_index)
    }

    pub fn last_month(&self) -> Option<i32> {
        if self.first > self.last {
            return None;
        }
        game_date(self.last).map(month_index)
    }

    pub fn has_calendar(&self) -> bool {
        self.first_month().is_some() && self.last_month().is_some()
    }

    pub fn month_open(&self, index: i32) -> bool {
        self.first_month().zip(self.last_month()).is_some_and(|(first, last)| (first..=last).contains(&index))
    }

    pub fn first_recorded_hour(&self) -> Option<i32> {
        let mut cursor = self.first.max(HOUR_EPOCH);
        while cursor <= self.last {
            match self.gap_at(cursor) {
                Some((_, gap_end)) => {
                    cursor = gap_end.checked_add(1)?;
                }
                None => return Some(cursor),
            }
        }
        None
    }

    pub fn last_recorded_hour(&self) -> Option<i32> {
        let mut cursor = self.last;
        let floor = self.first.max(HOUR_EPOCH);
        while cursor >= floor {
            match self.gap_at(cursor) {
                Some((gap_start, _)) => {
                    cursor = gap_start.checked_sub(1)?;
                }
                None => return Some(cursor),
            }
        }
        None
    }

    pub fn day_state(&self, year: i32, month: u8, day: u8) -> DayState {
        let Some(start) = day_start(year, month, day) else {
            return DayState::Outside;
        };
        let end = start.saturating_add(HOURS_PER_DAY - 1);
        if end < self.first || start > self.last {
            return DayState::Outside;
        }
        let lo = start.max(self.first);
        let hi = end.min(self.last);
        let mut any_recorded = false;
        let mut first_gap = None;
        for h in lo..=hi {
            if let Some(gap) = self.gap_at(h) {
                if first_gap.is_none() {
                    first_gap = Some(gap);
                }
            } else {
                any_recorded = true;
            }
        }
        match (any_recorded, first_gap) {
            (true, None) => DayState::Recorded,
            (true, Some(gap)) => DayState::PartialGap(gap),
            (false, Some(gap)) => DayState::UnrecordedGap(gap),
            (false, None) => DayState::Outside,
        }
    }

    pub fn pick_hour_on_day(&self, year: i32, month: u8, day: u8, preferred_hour: u8) -> Result<i32, DateError> {
        let Some(day_start) = day_start(year, month, day) else {
            return Err(DateError::NoCalendar);
        };
        let preferred = day_start + i32::from(preferred_hour.clamp(1, LAST_HOUR) - 1);
        if validate_hour(self, preferred).is_ok() {
            return Ok(preferred);
        }
        let lo = day_start.max(self.first);
        let hi = (day_start + HOURS_PER_DAY - 1).min(self.last);
        if lo <= hi {
            let mut best: Option<(i32, i32)> = None;
            for h in lo..=hi {
                if self.gap_at(h).is_none() {
                    let dist = (h - preferred).abs();
                    if best.is_none_or(|(d, _)| dist < d) {
                        best = Some((dist, h));
                    }
                }
            }
            if let Some((_, chosen)) = best {
                return Ok(chosen);
            }
        }
        validate_hour(self, preferred)
    }
}

pub fn validate_hour(bounds: &CalendarBounds, hour: i32) -> Result<i32, DateError> {
    if !bounds.contains(hour) {
        return Err(DateError::OutsideRecording {
            date: format_date_time(hour),
            first: format_date_time(bounds.first),
            last: format_date_time(bounds.last),
        });
    }
    if let Some((a, b)) = bounds.gap_at(hour) {
        return Err(DateError::InGap {
            date: format_date_time(hour),
            gap_from: format_date_time(a),
            gap_to: format_date_time(b),
        });
    }
    Ok(hour)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    From,
    To,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub from: i32,
    pub to: i32,
    pub end: End,
}

impl Range {
    pub fn pick(self, hour: i32) -> Result<Self, DateError> {
        match self.end {
            End::From => Ok(Range { from: hour, to: self.to.max(hour), end: End::To }),
            End::To if hour < self.from => Err(DateError::RangeOrder),
            End::To => Ok(Range { to: hour, ..self }),
        }
    }

    pub fn set(self, end: End, hour: i32) -> Result<Self, DateError> {
        Range { end, ..self }.pick(hour).map(|range| Range { end, ..range })
    }

    pub fn of(self, end: End) -> i32 {
        match end {
            End::From => self.from,
            End::To => self.to,
        }
    }
}

fn parse_month_name(token: &str) -> Option<u8> {
    let lower = token.to_ascii_lowercase();
    MONTH_NAMES.iter().enumerate().find_map(|(i, name)| {
        let month = (i + 1) as u8;
        let full = name.to_ascii_lowercase();
        let short = short_month(month).to_ascii_lowercase();
        (lower == full || lower == short).then_some(month)
    })
}

fn parse_hour_token(token: &str) -> Option<u8> {
    let trimmed = token.trim();
    let hour_part = trimmed.strip_suffix(":00").unwrap_or(trimmed);
    let value: u8 = hour_part.parse().ok()?;
    (1..=LAST_HOUR).contains(&value).then_some(value)
}

fn build_game_hour(year: i32, month: u8, day: u8, hour: u8) -> Result<i32, DateError> {
    if !(1..=LAST_MONTH).contains(&month) {
        return Err(DateError::InvalidFormat(format!("Month {month} isn’t valid; use 1 to {LAST_MONTH}.")));
    }
    let max_day = MONTH_LENGTHS[usize::from(month - 1)] as u8;
    if day < 1 || day > max_day {
        let name = MONTH_NAMES[usize::from(month - 1)];
        return Err(DateError::InvalidFormat(format!("{name} has {max_day} days.")));
    }
    if !(1..=LAST_HOUR).contains(&hour) {
        return Err(DateError::InvalidFormat(format!("Hour {hour} isn’t valid; game hours run from 01:00 to {LAST_HOUR}:00.")));
    }
    engine_hour(GameDate { year, month, day, hour }).ok_or_else(|| DateError::InvalidFormat(format!("Year {year} isn’t representable in the game calendar.")))
}

pub fn parse_date_input(input: &str, fallback_hour: u8) -> Result<i32, DateError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(DateError::InvalidFormat(DATE_EXAMPLE.to_owned()));
    }
    let fallback = fallback_hour.clamp(1, LAST_HOUR);
    let cleaned = trimmed.replace('·', " ");
    let parts: Vec<&str> = cleaned.split_whitespace().collect();

    if let Some((date_part, rest)) = parts.split_first() {
        let sep = if date_part.contains('-') {
            Some('-')
        } else if date_part.contains('.') {
            Some('.')
        } else if date_part.contains('/') {
            Some('/')
        } else {
            None
        };
        if let Some(sep) = sep {
            let nums: Vec<&str> = date_part.split(sep).collect();
            let numeric = match nums.as_slice() {
                [year_s, month_s, day_s] => Some((*year_s, *month_s, *day_s, None)),
                [year_s, month_s, day_s, hour_s] if sep == '.' => Some((*year_s, *month_s, *day_s, Some(*hour_s))),
                _ => None,
            };
            if let Some((year_s, month_s, day_s, hour_s)) = numeric {
                let year: i32 = year_s.parse().map_err(|_| DateError::InvalidFormat(DATE_EXAMPLE.to_owned()))?;
                let month: u8 = month_s.parse().map_err(|_| DateError::InvalidFormat(DATE_EXAMPLE.to_owned()))?;
                let day: u8 = day_s.parse().map_err(|_| DateError::InvalidFormat(DATE_EXAMPLE.to_owned()))?;
                let hour = if let Some(hour_s) = hour_s {
                    parse_hour_token(hour_s).ok_or_else(|| DateError::InvalidFormat(TIME_EXAMPLE.to_owned()))?
                } else if let Some(extra) = rest.first() {
                    parse_hour_token(extra).ok_or_else(|| DateError::InvalidFormat(TIME_EXAMPLE.to_owned()))?
                } else {
                    fallback
                };
                return build_game_hour(year, month, day, hour);
            }
        }
    }

    let named_parts = match parts.as_slice() {
        [first, second, third] => Some((*first, *second, *third, None)),
        [first, second, third, time] => Some((*first, *second, *third, Some(*time))),
        _ => None,
    };
    if let Some((first, second, third, time)) = named_parts {
        if let (Ok(day), Some(month), Ok(year)) = (first.parse::<u8>(), parse_month_name(second), third.parse::<i32>()) {
            let hour = if let Some(time) = time {
                parse_hour_token(time).ok_or_else(|| DateError::InvalidFormat(TIME_EXAMPLE.to_owned()))?
            } else {
                fallback
            };
            return build_game_hour(year, month, day, hour);
        }
        if let (Some(month), Ok(day), Ok(year)) = (parse_month_name(first), second.trim_end_matches(',').parse::<u8>(), third.parse::<i32>()) {
            let hour = if let Some(time) = time {
                parse_hour_token(time).ok_or_else(|| DateError::InvalidFormat(TIME_EXAMPLE.to_owned()))?
            } else {
                fallback
            };
            return build_game_hour(year, month, day, hour);
        }
    }

    Err(DateError::InvalidFormat(DATE_EXAMPLE.to_owned()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picked {
    One(i32),
    Range(i32, i32),
}

#[derive(Clone, Debug)]
struct Memory {
    anchor: Id,
    view: i32,
    years: bool,
    value: Option<i32>,
    draft: Option<i32>,
    range: Option<Range>,
    error: Option<DateError>,
    texts: [String; ENDS.len()],
    synced: [Option<i32>; ENDS.len()],
    focus: Option<u8>,
}

fn memory_key(id: Id) -> Id {
    id.with("calendar memory")
}

fn popover_id(id: Id) -> Id {
    id.with("calendar popover")
}

fn text_id(id: Id, at: usize) -> Id {
    id.with(("calendar text", at))
}

impl Memory {
    fn starting(anchor: Id, shown: Option<i32>, bounds: &CalendarBounds) -> Self {
        let initial = shown.and_then(game_date).or_else(|| bounds.first_recorded_hour().and_then(game_date)).or_else(|| game_date(bounds.first.max(HOUR_EPOCH)));
        Self { anchor, view: initial.map_or(0, month_index), years: false, value: shown, draft: None, range: None, error: None, texts: Default::default(), synced: Default::default(), focus: None }
    }

    fn shown(&self) -> Option<i32> {
        self.draft.or(self.value)
    }

    fn end_hour(&self, at: usize) -> Option<i32> {
        match self.range {
            Some(range) => Some(range.of(if at == 0 { End::From } else { End::To })),
            None if at == 0 => self.shown(),
            None => None,
        }
    }

    fn show_month_of(&mut self, hour: i32) {
        if let Some(date) = game_date(hour) {
            self.view = month_index(date);
            self.years = false;
        }
    }

    fn choose(&mut self, bounds: &CalendarBounds, hour: i32) {
        let chosen = validate_hour(bounds, hour).and_then(|valid| match self.range {
            Some(range) => range.pick(valid).map(|next| {
                self.range = Some(next);
            }),
            None => {
                self.draft = Some(valid);
                Ok(())
            }
        });
        match chosen {
            Ok(()) => {
                self.error = None;
                self.show_month_of(hour);
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn typed(&mut self, bounds: &CalendarBounds, at: usize, hour: i32) -> Result<(), DateError> {
        let valid = validate_hour(bounds, hour)?;
        match self.range {
            Some(range) => self.range = Some(range.set(ENDS[at], valid)?),
            None => self.draft = Some(valid),
        }
        self.synced[at] = Some(valid);
        self.error = None;
        self.show_month_of(valid);
        Ok(())
    }
}

pub fn is_open(ctx: &egui::Context, id: Id) -> bool {
    ctx.data(|data| data.get_temp::<Memory>(memory_key(id))).is_some()
}

pub fn close(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|data| data.remove::<Memory>(memory_key(id)));
}

pub fn open_one(ctx: &egui::Context, id: Id, anchor: Id, value: Option<i32>, bounds: &CalendarBounds) {
    let memory = Memory::starting(anchor, value, bounds);
    ctx.data_mut(|data| data.insert_temp(memory_key(id), memory));
}

pub fn open_range(ctx: &egui::Context, id: Id, anchor: Id, from: i32, to: i32, end: End, bounds: &CalendarBounds) {
    let range = Range { from, to, end };
    let memory = Memory { range: Some(range), ..Memory::starting(anchor, Some(range.of(end)), bounds) };
    ctx.data_mut(|data| data.insert_temp(memory_key(id), memory));
}

pub const PIN_CALENDAR: &str = "dossier pin calendar";
pub const PIN_TO_DATE: &str = "Pin To Date";

pub fn pin_picker(ctx: &egui::Context, kit: &Kit, key: u64, anchor: egui::Rect, value: i32, bounds: &CalendarBounds) -> Option<Option<i32>> {
    let id = Id::new((PIN_CALENDAR, key));
    let asked = id.with("asked");
    if !ctx.data(|data| data.get_temp::<bool>(asked)).unwrap_or(false) {
        open_one(ctx, id, id.with("anchor"), Some(value), bounds);
        ctx.data_mut(|data| data.insert_temp(asked, true));
    }
    let shown = show(ctx, kit, id, AnchorRect::of(anchor), bounds, Some(value), PIN_TO_DATE);
    let answer = match shown {
        None => Some(None),
        Some((Some(Picked::One(hour)), ..)) => Some(Some(hour)),
        Some(_) if !is_open(ctx, id) => Some(None),
        Some(_) => None,
    };
    if answer.is_some() {
        close(ctx, id);
        ctx.data_mut(|data| data.remove::<bool>(asked));
    }
    answer
}

pub fn chip_picker(ui: &mut Ui, kit: &Kit, trigger: &Response, value: Option<i32>, bounds: Option<&CalendarBounds>) -> Option<i32> {
    let ctx = ui.ctx().clone();
    let id = Id::new(HEADER_DATE);
    let Some(bounds) = bounds.filter(|bounds| bounds.has_calendar()) else {
        close(&ctx, id);
        return None;
    };
    if trigger.clicked() {
        if is_open(&ctx, id) {
            close(&ctx, id);
        } else {
            open_one(&ctx, id, trigger.id, value, bounds);
        }
    }
    let (picked, ..) = show(&ctx, kit, id, AnchorRect::of(trigger.rect), bounds, value, GO_TO_DATE)?;
    match picked {
        Some(Picked::One(hour)) => Some(hour),
        _ => None,
    }
}

pub fn trigger(m: &mut Menu<'_>, id: Id, label: &str, text: &str, width: Option<f32>, open: bool) -> Response {
    let (c, field) = (m.kit.c, m.kit.field());
    let style = Style {
        size: Size { width: auto(), height: length(field.height) },
        min_size: Size { width: length(width.unwrap_or(0.0)), height: auto() },
        padding: build::pad(field.pad_x, 0.0),
        flex_grow: if width.is_some() { 0.0 } else { 1.0 },
        flex_shrink: if width.is_some() { 0.0 } else { 1.0 },
        ..build::row(m.kit.menu.gap)
    };
    let response = m.field_face(id, open, style, |m| {
        m.label(text, c.field_font, c.overlay_ink, false);
        m.icon(Icon::Calendar, c.picker_icon_size, c.overlay_quiet_ink, false);
    });
    let spoken = format!("{label}: {text}");
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, true, spoken.as_str());
        info.selected = open.then_some(true);
        info
    });
    response
}

pub fn calendar_in(m: &mut Menu<'_>, id: Id, bounds: &CalendarBounds, playhead: Option<i32>, commit: &str) -> Option<Picked> {
    let ctx = m.ctx();
    let anchor = ctx.data(|data| data.get_temp::<Memory>(memory_key(id))).map(|memory| memory.anchor)?;
    let rect = m.prev_rect(anchor).unwrap_or_else(|| egui::Rect::from_min_size(m.ui.min_rect().min, Vec2::ZERO));
    let kit = m.kit.clone();
    let (picked, inside, escaped) = show(&ctx, &kit, id, AnchorRect::of(rect), bounds, playhead, commit)?;
    if inside {
        m.scope.keep_open();
    }
    if escaped {
        m.scope.consume_escape();
    }
    picked
}

fn show(ctx: &egui::Context, kit: &Kit, id: Id, anchor: AnchorRect, bounds: &CalendarBounds, playhead: Option<i32>, commit: &str) -> Option<(Option<Picked>, bool, bool)> {
    let key = memory_key(id);
    let mut memory = ctx.data(|data| data.get_temp::<Memory>(key))?;
    let c = kit.c;
    let config = PopoverConfig::new(popover_id(id), anchor, CALENDAR).align(PopoverAlign::Start).width(c.calendar_width).padding(Vec2::splat(c.calendar_pad)).opener(Some(memory.anchor));
    let out = crate::menu::popover(ctx, kit, config, |m| {
        let picked = body(m, id, bounds, playhead, &mut memory, commit);
        if picked.is_some() {
            m.scope.close();
        }
        picked
    });
    let inside = ctx.input(|input| input.pointer.interact_pos().is_some_and(|at| out.rect.contains(at)));
    let escaped = out.close_reason == Some(CloseReason::Escape);
    if out.closed {
        close(ctx, id);
    } else {
        ctx.data_mut(|data| data.insert_temp(key, memory));
    }
    Some((out.inner, inside, escaped))
}

fn body(m: &mut Menu<'_>, id: Id, bounds: &CalendarBounds, playhead: Option<i32>, memory: &mut Memory, commit: &str) -> Option<Picked> {
    let c = m.kit.c;
    let (first, last) = (bounds.first_month().unwrap_or(0), bounds.last_month().unwrap_or(0));
    memory.view = memory.view.clamp(first, last);
    sync_texts(&m.ctx(), id, memory);
    let mut picked = None;
    m.boxed(build::column(c.calendar_section_gap), |m| {
        if memory.range.is_some() {
            range_fields(m, id, bounds, memory);
        }
        title(m, id, memory, first, last);
        if memory.years {
            years(m, id, bounds, memory, first, last);
        } else if let Some((hour, enter)) = days(m, id, bounds, playhead, memory) {
            memory.choose(bounds, hour);
            if enter && memory.range.is_none() && memory.error.is_none() {
                picked = memory.draft.map(Picked::One);
            }
        }
        if !memory.years && bounds.loaded_in_month(memory.view) {
            m.boxed(Style { padding: build::pad(c.calendar_nav_gap, 0.0), ..build::row(c.calendar_nav_gap) }, |m| {
                dot(m, c.warning_mark);
                m.text(LOADED_A_SAVE, TypeRole::Label, c.overlay_quiet_ink);
            });
        }
        if memory.range.is_none()
            && let Some(hour) = time_field(m, id, bounds, memory)
        {
            picked = Some(Picked::One(hour));
        }
        if let Some(error) = &memory.error {
            let reason = error.reason();
            m.status(id.with("date refused"), &kit_ui::Status::failed(error.title()).reason(&reason));
        }
        if let Some(done) = footer(m, id, bounds, memory, commit) {
            picked = Some(done);
        }
    });
    picked
}

fn sync_texts(ctx: &egui::Context, id: Id, memory: &mut Memory) {
    for at in 0..ENDS.len() {
        let hour = memory.end_hour(at);
        if memory.synced[at] != hour && !ctx.memory(|held| held.has_focus(text_id(id, at))) {
            memory.texts[at] = hour.map(format_date_time).unwrap_or_default();
            memory.synced[at] = hour;
        }
    }
}

fn read_text(m: &mut Menu<'_>, id: Id, bounds: &CalendarBounds, memory: &mut Memory, at: usize, name: &str) -> (Response, bool) {
    let before = memory.texts[at].clone();
    let response = m.field(text_id(id, at), &mut memory.texts[at], name, "", None);
    let entered = response.lost_focus() && m.ctx().input(|input| input.key_pressed(Key::Enter));
    let fallback = memory.end_hour(at).and_then(game_date).map_or(1, |date| date.hour);
    if memory.texts[at] != before
        && let Ok(hour) = parse_date_input(&memory.texts[at], fallback)
    {
        let _ = memory.typed(bounds, at, hour);
    }
    if entered || (response.lost_focus() && memory.synced[at] != memory.end_hour(at)) {
        match parse_date_input(&memory.texts[at], fallback).and_then(|hour| memory.typed(bounds, at, hour)) {
            Ok(()) => return (response, entered),
            Err(error) => memory.error = Some(error),
        }
    }
    (response, false)
}

fn time_field(m: &mut Menu<'_>, id: Id, bounds: &CalendarBounds, memory: &mut Memory) -> Option<i32> {
    let (_, entered) = read_text(m, id, bounds, memory, 0, DATE_AND_TIME);
    entered.then_some(memory.draft).flatten()
}

fn range_fields(m: &mut Menu<'_>, id: Id, bounds: &CalendarBounds, memory: &mut Memory) {
    let c = m.kit.c;
    m.boxed(build::row(c.calendar_nav_gap), |m| {
        for (at, end, name) in [(0, End::From, FROM), (1, End::To, TO)] {
            m.boxed(build::grow(build::column(c.menu_item_gap)), |m| {
                m.text(name, TypeRole::Label, c.overlay_quiet_ink);
                let (response, _) = read_text(m, id, bounds, memory, at, name);
                let active = memory.range.is_some_and(|range| range.end == end);
                m.light(text_id(id, at).with("field"), active);
                if (response.gained_focus() || response.clicked())
                    && let Some(range) = memory.range.as_mut()
                {
                    range.end = end;
                    memory.view = game_date(range.of(end)).map_or(memory.view, month_index);
                }
            });
        }
    });
}

fn arrow(m: &mut Menu<'_>, id: Id, icon: Icon, label: &str, enabled: bool) -> bool {
    let c = m.kit.c;
    let size = chrome_controls::metrics::IconButton { hit: c.calendar_nav_height, glyph: c.calendar_nav_icon_size };
    m.icon_button_sized(id, icon, label, size, false, crate::components::Availability::held_if(!enabled, "")).clicked()
}

fn title(m: &mut Menu<'_>, id: Id, memory: &mut Memory, first: i32, last: i32) {
    let c = m.kit.c;
    let step = if memory.years { MONTHS_PER_YEAR } else { 1 };
    m.boxed(build::row(c.calendar_nav_gap), |m| {
        if arrow(m, id.with("previous"), Icon::ChevronLeft, PREVIOUS_MONTH, memory.view > first) {
            memory.view = (memory.view - step).max(first);
        }
        let (year, month) = month_at(memory.view);
        let text = format!("{} {year}", MONTH_NAMES[usize::from(month - 1)]);
        let style = Style { size: Size { width: auto(), height: length(c.calendar_nav_height) }, justify_content: JustifyContent::CENTER, ..build::grow(build::row(c.menu_item_gap)) };
        let open = memory.years;
        let response = m.title_toggle(id.with("title"), &format!("{CHOOSE_MONTH}: {text}"), &text, open, style);
        if response.clicked() {
            memory.years = !memory.years;
        }
        if arrow(m, id.with("next"), Icon::ChevronRight, NEXT_MONTH, memory.view < last) {
            memory.view = (memory.view + step).min(last);
        }
    });
}

fn cell_style(height: f32) -> Style {
    Style {
        size: Size { width: auto(), height: length(height) },
        align_items: AlignItems::CENTER,
        justify_content: JustifyContent::CENTER,
        ..build::grow(build::row(0.0))
    }
}

fn spacer(m: &mut Menu<'_>, height: f32) {
    m.add(cell_style(height), Kind::Box);
}

fn cell_text(m: &mut Menu<'_>, text: &str, ink: ColourRole, dim: bool) {
    m.add(Style { flex_shrink: 0.0, ..Default::default() }, Kind::Text { text: text.to_owned(), role: TypeRole::Label, ink, lines: Lines::One, dim });
}

fn dot(m: &mut Menu<'_>, ink: ColourRole) {
    let size = m.kit.c.calendar_dot_size;
    m.add(build::fixed(size, size), Kind::Fill { role: ink, radius: f32::midpoint(size, 0.0), opacity: 1.0 });
}

fn grid<T: Copy>(m: &mut Menu<'_>, gap: f32, height: f32, items: &[T], columns: usize, mut each: impl FnMut(&mut Menu<'_>, T)) {
    m.boxed(build::column(gap), |m| {
        for row in items.chunks(columns) {
            m.boxed(build::row(gap), |m| {
                for &item in row {
                    each(m, item);
                }
                for _ in row.len()..columns {
                    spacer(m, height);
                }
            });
        }
    });
}

fn choice_cell(m: &mut Menu<'_>, id: Id, text: &str, selected: bool, enabled: bool) -> bool {
    let c = m.kit.c;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (response, ()) = m.hit(id, Look::Cell { selected, ring: false, band: false, gap: false }, sense, cell_style(c.calendar_day_height), |m, _| {
        cell_text(m, text, if selected { c.primary_ink } else { c.overlay_ink }, !enabled);
    });
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, enabled, text);
        info.selected = Some(selected);
        info
    });
    enabled && response.clicked()
}

fn years(m: &mut Menu<'_>, id: Id, bounds: &CalendarBounds, memory: &mut Memory, first: i32, last: i32) {
    let c = m.kit.c;
    let grid_columns = c.calendar_grid_columns_count as usize;
    let (year, month) = month_at(memory.view);
    let all: Vec<i32> = (month_at(first).0..=month_at(last).0).collect();
    grid(m, c.calendar_day_gap, c.calendar_day_height, &all, grid_columns, |m, shown| {
        if choice_cell(m, id.with(("year", shown)), &shown.to_string(), shown == year, true) {
            memory.view = (shown * MONTHS_PER_YEAR + i32::from(month) - 1).clamp(first, last);
        }
    });
    m.rule();
    let months: Vec<u8> = (1..=LAST_MONTH).collect();
    grid(m, c.calendar_day_gap, c.calendar_day_height, &months, grid_columns, |m, shown| {
        let index = year * MONTHS_PER_YEAR + i32::from(shown) - 1;
        if choice_cell(m, id.with(("month", shown)), short_month(shown), shown == month, bounds.month_open(index)) {
            memory.view = index;
            memory.years = false;
        }
    });
}

fn days(m: &mut Menu<'_>, id: Id, bounds: &CalendarBounds, playhead: Option<i32>, memory: &mut Memory) -> Option<(i32, bool)> {
    let c = m.kit.c;
    let ctx = m.ctx();
    let (year, month) = month_at(memory.view);
    let count = MONTH_LENGTHS[usize::from(month - 1)] as u8;
    let date_of = |hour: Option<i32>| hour.and_then(game_date).filter(|date| date.year == year && date.month == month).map(|date| date.day);
    let span = memory.range.map(|range| (range.from, range.to));
    let ends: Vec<u8> = match memory.range {
        Some(range) => [date_of(Some(range.from)), date_of(Some(range.to))].into_iter().flatten().collect(),
        None => date_of(memory.shown()).into_iter().collect(),
    };
    let ring = date_of(playhead);
    let active = match memory.range {
        Some(range) => Some(range.of(range.end)),
        None => memory.shown(),
    };
    let preferred = active.and_then(game_date).map_or(1, |date| date.hour);
    let all: Vec<u8> = (1..=count).collect();
    let mut picked = None;
    let mut focused = None;
    let mut home = None;
    let columns = c.calendar_columns_count as usize;
    grid(m, c.calendar_day_gap, c.calendar_day_height, &all, columns, |m, day| {
        let state = bounds.day_state(year, month, day);
        let enabled = matches!(state, DayState::Recorded | DayState::PartialGap(_));
        let selected = ends.contains(&day);
        let start = day_start(year, month, day).unwrap_or(HOUR_EPOCH);
        let band = !selected && span.is_some_and(|(from, to)| start + HOURS_PER_DAY - 1 >= from && start <= to);
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let loaded = bounds.loaded_on(year, month, day);
        let cell = id.with(("day", year, month, day));
        let gap = matches!(state, DayState::PartialGap(_) | DayState::UnrecordedGap(_));
        let (response, ()) = m.hit(cell, Look::Cell { selected, ring: ring == Some(day), band, gap }, sense, cell_style(c.calendar_day_height), |m, _| {
            m.boxed(Style { align_items: AlignItems::CENTER, padding: taffy::Rect { left: length(0.0), right: length(0.0), top: length(c.calendar_dot_inset + f32::midpoint(c.calendar_dot_size, 0.0)), bottom: length(0.0) }, ..build::column(c.calendar_dot_inset - f32::midpoint(c.calendar_dot_size, 0.0)) }, |m| {
                cell_text(m, &day.to_string(), if selected { c.primary_ink } else { c.overlay_ink }, !enabled);
                if loaded {
                    dot(m, if selected { c.primary_ink } else { c.warning_mark });
                } else {
                    m.add(build::fixed(c.calendar_dot_size, c.calendar_dot_size), Kind::Box);
                }
            });
        });
        let spoken = format!("{day} {} {year}{}", MONTH_NAMES[usize::from(month - 1)], if loaded { format!(" · {LOADED_A_SAVE}") } else { String::new() });
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(WidgetType::Button, enabled, spoken.as_str());
            info.selected = Some(selected);
            info
        });
        if enabled && memory.focus == Some(day) {
            response.request_focus();
            memory.focus = None;
        }
        if enabled && (selected || ends.is_empty() && ring == Some(day)) {
            m.scope.autofocus(&response);
            home = home.or(Some(day));
        }
        if response.has_focus() {
            focused = Some(day);
        }
        if enabled && response.clicked() {
            let enter = ctx.input(|input| input.key_pressed(Key::Enter));
            match bounds.pick_hour_on_day(year, month, day, preferred) {
                Ok(hour) => picked = Some((hour, enter)),
                Err(error) => memory.error = Some(error),
            }
        }
        let response = match state {
            DayState::UnrecordedGap((a, b)) | DayState::PartialGap((a, b)) => kit_ui::on_hover_tooltip(response, &m.kit, &format!("{} · {}–{}", crate::missing::RECORDING_GAP, format_date_time(a), format_date_time(b)), true),
            _ => response,
        };
        drop(response);
    });
    let typing = ctx.memory(|held| held.focused()).is_some_and(|at| egui::text_edit::TextEditState::load(&ctx, at).is_some());
    if let Some(day) = focused.or(home.filter(|_| !typing)) {
        step_focus(&ctx, bounds, memory, year, month, day, columns as i32);
    }
    picked
}

fn step_focus(ctx: &egui::Context, bounds: &CalendarBounds, memory: &mut Memory, year: i32, month: u8, day: u8, columns: i32) {
    let step = ctx.input(|input| {
        let pressed = |key| input.key_pressed(key);
        if pressed(Key::ArrowLeft) {
            Some(-1)
        } else if pressed(Key::ArrowRight) {
            Some(1)
        } else if pressed(Key::ArrowUp) {
            Some(-columns)
        } else if pressed(Key::ArrowDown) {
            Some(columns)
        } else {
            None
        }
    });
    let page = ctx.input(|input| {
        let years = if input.modifiers.shift { MONTHS_PER_YEAR } else { 1 };
        if input.key_pressed(Key::PageUp) {
            Some(-years)
        } else if input.key_pressed(Key::PageDown) {
            Some(years)
        } else {
            None
        }
    });
    let (first, last) = (bounds.first_month().unwrap_or(0), bounds.last_month().unwrap_or(0));
    if let Some(days) = step
        && let Some(start) = day_start(year, month, day)
        && let Some(next) = game_date((start + days * HOURS_PER_DAY).clamp(bounds.first.max(HOUR_EPOCH), bounds.last))
    {
        memory.view = month_index(next).clamp(first, last);
        memory.focus = Some(next.day);
    } else if let Some(months) = page {
        memory.view = (memory.view + months).clamp(first, last);
        let (_, shown) = month_at(memory.view);
        memory.focus = Some(day.min(MONTH_LENGTHS[usize::from(shown - 1)] as u8));
    }
}

fn link(m: &mut Menu<'_>, id: Id, label: &str) -> bool {
    m.link(id, label).clicked()
}

fn footer(m: &mut Menu<'_>, id: Id, bounds: &CalendarBounds, memory: &mut Memory, commit: &str) -> Option<Picked> {
    let c = m.kit.c;
    let mut picked = None;
    let lines = Style { flex_wrap: FlexWrap::Wrap, gap: Size { width: length(c.menu_item_gap), height: length(c.menu_item_gap) }, ..build::row(c.menu_item_gap) };
    m.boxed(lines, |m| {
        match memory.range {
            Some(range) => {
                if let (Some(first), Some(last)) = (bounds.first_recorded_hour(), bounds.last_recorded_hour())
                    && link(m, id.with("whole"), WHOLE_CAMPAIGN)
                {
                    memory.range = Some(Range { from: first, to: last, end: range.end });
                    memory.error = None;
                }
            }
            None => {
                if let Some(first) = bounds.first_recorded_hour()
                    && link(m, id.with("first"), FIRST_DATE)
                {
                    memory.choose(bounds, first);
                }
                if let Some(last) = bounds.last_recorded_hour()
                    && link(m, id.with("last"), LAST_DATE)
                {
                    memory.choose(bounds, last);
                }
            }
        }
        let ready = memory.error.is_none() && (memory.range.is_some() || memory.draft.is_some());
        let end = Style { flex_grow: 1.0, justify_content: JustifyContent::FLEX_END, ..build::row(0.0) };
        if m.boxed(end, |m| m.button_as(id.with("commit"), ButtonKind::Primary, ButtonSize::Small, None, commit, ready)).clicked() && ready {
            picked = match memory.range {
                Some(range) if range.from <= range.to => Some(Picked::Range(range.from, range.to)),
                Some(_) => {
                    memory.error = Some(DateError::RangeOrder);
                    None
                }
                None => memory.draft.map(Picked::One),
            };
        }
    });
    picked
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};

    fn h(year: i32, month: u8, day: u8, hour: u8) -> i32 {
        engine_hour(GameDate { year, month, day, hour }).expect("valid game date")
    }

    fn bounds_with_gap() -> CalendarBounds {
        CalendarBounds { first: h(1939, 1, 1, 1), last: h(1939, 3, 31, 24), gaps: vec![(h(1939, 2, 10, 1), h(1939, 2, 15, 24))], loads: Vec::new() }
    }

    fn spain() -> CalendarBounds {
        CalendarBounds { first: h(1936, 1, 1, 12), last: h(1943, 5, 25, 19), gaps: Vec::new(), loads: vec![h(1939, 4, 14, 9)] }
    }

    struct Mono;

    impl scene_marks::TextMeasure for Mono {
        fn shape(&self, text: &str, style: &scene_style::TypeStyle, max_width: Option<f32>) -> scene_marks::ShapedText {
            let width = text.chars().count() as f32 * style.size * 0.5;
            scene_marks::ShapedText { glyphs: Vec::new(), width: max_width.map_or(width, |most| width.min(most)), ascent: style.size * 0.8, descent: style.size * 0.2, truncated: false, pills: Vec::new() }
        }
    }

    fn shown_calendar(bounds: &CalendarBounds, open: impl Fn(&egui::Context)) -> Vec<crate::menu::layout::Placed> {
        let scale = Scale::new(1.0).expect("a unit scale");
        let kit = Kit::new(&Tokens::resolve(Theme::built_in(Mode::Light), scale), &FamilyStyles::at(scale), true);
        let ctx = egui::Context::default();
        crate::menu::measure_with(&ctx, Arc::new(Mono));
        let id = Id::new("test calendar");
        open(&ctx);
        let mut sheets = Vec::new();
        for time in [0.0, 1.0] {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))), time: Some(time), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let _ = show(ui.ctx(), &kit, id, AnchorRect::of(egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(120.0, 24.0))), bounds, Some(h(1939, 4, 15, 1)), GO_TO_DATE);
            });
            out.textures_delta.clear();
            sheets = crate::menu::sheets(&ctx);
        }
        sheets.first().expect("the calendar is drawn as one sheet").laid.items.clone()
    }

    fn texts(items: &[crate::menu::layout::Placed]) -> Vec<String> {
        items.iter().filter_map(|placed| match &placed.kind {
            Kind::Text { text, .. } => Some(text.clone()),
            _ => None,
        }).collect()
    }

    fn dots(items: &[crate::menu::layout::Placed], role: ColourRole) -> usize {
        items.iter().filter(|placed| matches!(placed.kind, Kind::Fill { role: shown, .. } if shown == role)).count()
    }

    #[test]
    fn parses_keyboard_dates_and_rejects_invalid_game_calendar_days() {
        assert_eq!(parse_date_input("1939-09-14", 13), Ok(h(1939, 9, 14, 13)));
        assert_eq!(parse_date_input("1939-09-14 08:00", 1), Ok(h(1939, 9, 14, 8)));
        assert_eq!(parse_date_input("14 Sep 1939", 13), Ok(h(1939, 9, 14, 13)));
        assert_eq!(parse_date_input("14 September 1939 · 13:00", 1), Ok(h(1939, 9, 14, 13)));
        assert_eq!(parse_date_input("15 Apr 1939 · 01:00", 9), Ok(h(1939, 4, 15, 1)));
        assert_eq!(parse_date_input("1939.09.14.13", 1), Ok(h(1939, 9, 14, 13)));
        let feb29 = parse_date_input("29 Feb 1939", 1).unwrap_err();
        assert_eq!((feb29.title(), feb29.reason().as_str()), (INVALID_DATE, "February has 28 days."), "the allowed range, never the typed value");
        let pasted = "Spain declared war on 1 Sep 1939 at noon, said the radio";
        let refused = parse_date_input(pasted, 1).unwrap_err();
        assert_eq!((refused.title(), refused.reason().as_str()), (INVALID_DATE, DATE_EXAMPLE), "an unreadable paste gets one accepted example");
        assert!(!refused.message().contains("radio"), "the pasted text is not repeated: {}", refused.message());
        assert_eq!(parse_date_input("1 Jan 1936 · 12:00garbage", 1).unwrap_err().reason(), TIME_EXAMPLE);
    }

    #[test]
    fn dates_outside_recording_and_inside_gaps_are_refused_by_name_never_clamped() {
        let bounds = bounds_with_gap();
        let before = validate_hour(&bounds, h(1938, 12, 31, 24)).unwrap_err();
        assert!(matches!(before, DateError::OutsideRecording { .. }));
        assert_eq!(before.title(), OUTSIDE_RECORDING);
        assert!(before.reason().starts_with("Recorded "), "{}", before.reason());

        let after = validate_hour(&bounds, h(1939, 4, 1, 1)).unwrap_err();
        assert!(matches!(after, DateError::OutsideRecording { .. }));

        let in_gap = validate_hour(&bounds, h(1939, 2, 12, 12)).unwrap_err();
        assert!(matches!(in_gap, DateError::InGap { .. }));
        assert_eq!((in_gap.title(), in_gap.reason()), (IN_RECORDING_GAP, format!("{} · 10 Feb 1939 · 01:00–16 Feb 1939 · 00:00", crate::missing::RECORDING_GAP)));

        assert_eq!(bounds.day_state(1939, 2, 12), DayState::UnrecordedGap((h(1939, 2, 10, 1), h(1939, 2, 15, 24))));
        assert_eq!(bounds.day_state(1939, 2, 9), DayState::Recorded);
        assert_eq!(bounds.day_state(1938, 12, 31), DayState::Outside);
        assert_eq!(bounds.gaps_in_range(h(1939, 1, 15, 1), h(1939, 3, 1, 1)), vec![(h(1939, 2, 10, 1), h(1939, 2, 15, 24))]);
    }

    #[test]
    fn calendar_bounds_open_only_the_recordings_months_and_mark_the_days_a_save_was_loaded() {
        let bounds = spain();
        let first = bounds.first_month().expect("a calendar");
        let last = bounds.last_month().expect("a calendar");
        assert_eq!(month_at(first), (1936, 1));
        assert_eq!(month_at(last), (1943, 5));
        assert!(!bounds.month_open(first - 1) && bounds.month_open(first) && bounds.month_open(last) && !bounds.month_open(last + 1));
        assert_eq!(bounds.day_state(1943, 5, 25), DayState::Recorded);
        assert_eq!(bounds.day_state(1943, 5, 26), DayState::Outside);
        assert!(bounds.loaded_on(1939, 4, 14));
        assert!(!bounds.loaded_on(1939, 4, 13) && !bounds.loaded_on(1939, 4, 15));
        assert!(bounds.loaded_in_month(h_month(1939, 4)) && !bounds.loaded_in_month(h_month(1939, 5)));
    }

    fn h_month(year: i32, month: u8) -> i32 {
        year * MONTHS_PER_YEAR + i32::from(month) - 1
    }

    #[test]
    fn a_branch_marks_its_fork_and_every_join_as_a_load() {
        let branch = Branch {
            id: 2,
            player_slot: None,
            extent: Extent { first: h(1936, 1, 1, 12), last: h(1943, 5, 25, 19) },
            gaps: Vec::new(),
            fork: Some(h(1939, 4, 14, 9)),
            joins: vec![app_state::session::Join { segment: "b".into(), at: h(1940, 6, 1, 1), evidence: app_state::session::Evidence::Confirmed, parent: "a".into(), choices: Vec::new() }],
            main: true,
        };
        let bounds = CalendarBounds::from_branch(&branch);
        assert_eq!(bounds.loads, vec![h(1939, 4, 14, 9), h(1940, 6, 1, 1)]);
        assert!(bounds.loaded_on(1939, 4, 14) && bounds.loaded_on(1940, 6, 1));
    }

    #[test]
    fn a_range_keeps_its_ends_in_order() {
        let range = Range { from: h(1941, 1, 1, 1), to: h(1941, 6, 15, 1), end: End::From };
        let moved = range.pick(h(1941, 2, 1, 1)).expect("a From inside the range");
        assert_eq!((moved.from, moved.to, moved.end), (h(1941, 2, 1, 1), h(1941, 6, 15, 1), End::To), "picking From hands over to To");
        let later = range.pick(h(1941, 8, 1, 1)).expect("a From past To carries To along");
        assert_eq!((later.from, later.to), (h(1941, 8, 1, 1), h(1941, 8, 1, 1)));
        let to = Range { end: End::To, ..range };
        assert_eq!(to.pick(h(1940, 12, 1, 1)), Err(DateError::RangeOrder), "a To before From is refused, never swapped");
        assert_eq!(to.pick(h(1941, 3, 1, 1)).map(|next| next.to), Ok(h(1941, 3, 1, 1)));
        assert_eq!(range.set(End::To, h(1940, 1, 1, 1)), Err(DateError::RangeOrder));
        assert_eq!(DateError::RangeOrder.reason(), app_state::layout::RANGE_ORDER);
    }

    #[test]
    fn april_1939_shows_the_load_dot_and_its_key_and_may_shows_neither() {
        let bounds = spain();
        let id = Id::new("test calendar");
        let april = shown_calendar(&bounds, |ctx| open_one(ctx, id, Id::new("anchor"), Some(h(1939, 4, 15, 1)), &bounds));
        let scale = Scale::new(1.0).expect("a unit scale");
        let warning = Kit::new(&Tokens::resolve(Theme::built_in(Mode::Light), scale), &FamilyStyles::at(scale), true).c.warning_mark;
        assert!(texts(&april).contains(&"April 1939".to_owned()), "{:?}", texts(&april));
        assert!(texts(&april).contains(&LOADED_A_SAVE.to_owned()), "the key shows in a month with a load");
        assert_eq!(dots(&april, warning), 2, "one dot on 14 April and one in the key");
        let may = shown_calendar(&bounds, |ctx| open_one(ctx, id, Id::new("anchor"), Some(h(1939, 5, 15, 1)), &bounds));
        assert!(!texts(&may).contains(&LOADED_A_SAVE.to_owned()), "no key in a month without a load");
        assert_eq!(dots(&may, warning), 0);
        assert!(!texts(&may).iter().any(|text| ["Mon", "Tue", "Sun"].contains(&text.as_str())), "the game has no weekdays");
    }

    fn key(key: Key) -> Vec<egui::Event> {
        [true, false].map(|pressed| egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: egui::Modifiers::NONE }).into()
    }

    #[test]
    fn a_calendar_opened_by_pointer_takes_arrow_keys_into_its_days_and_enter_commits_the_focused_day() {
        let bounds = spain();
        let scale = Scale::new(1.0).expect("a unit scale");
        let kit = Kit::new(&Tokens::resolve(Theme::built_in(Mode::Light), scale), &FamilyStyles::at(scale), true);
        let ctx = egui::Context::default();
        crate::menu::measure_with(&ctx, Arc::new(Mono));
        let id = Id::new("test calendar");
        let shown = h(1939, 4, 17, 17);
        crate::components::note_input(&ctx, &[egui::Event::PointerButton { pos: egui::pos2(60.0, 50.0), button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        open_one(&ctx, id, Id::new("anchor"), Some(shown), &bounds);
        let mut picked = Vec::new();
        for (at, events) in [Vec::new(), key(Key::ArrowRight), Vec::new(), key(Key::Enter), Vec::new()].into_iter().enumerate() {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))), time: Some(at as f64), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                if let Some((one, ..)) = show(ui.ctx(), &kit, id, AnchorRect::of(egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(120.0, 24.0))), &bounds, Some(shown), GO_TO_DATE) {
                    picked.extend(one);
                }
            });
            out.textures_delta.clear();
            if at == 2 {
                assert_eq!(ctx.memory(|memory| memory.focused()), Some(id.with(("day", 1939, 4u8, 18u8))), "the first arrow steps from the shown day into the grid");
            }
        }
        assert_eq!(picked, vec![Picked::One(h(1939, 4, 18, 17))], "Enter commits the focused day at the shown hour");
        assert!(!is_open(&ctx, id), "and closes the calendar");
    }

    #[test]
    fn days_outside_the_recording_cannot_be_picked() {
        let bounds = spain();
        let id = Id::new("test calendar");
        let items = shown_calendar(&bounds, |ctx| open_one(ctx, id, Id::new("anchor"), Some(h(1943, 5, 20, 1)), &bounds));
        let day = |day: u8| items.iter().find_map(|placed| match placed.kind {
            Kind::Hit { id: hit, live, .. } if hit == id.with(("day", 1943, 5u8, day)) => Some(live),
            _ => None,
        });
        assert!(!day(25).expect("25 May is shown").dim, "the last recorded day can be picked");
        assert!(day(26).expect("26 May is shown").dim, "a day past the recording is faded and can't be picked");
    }
}
