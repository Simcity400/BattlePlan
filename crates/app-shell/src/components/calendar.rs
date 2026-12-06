use app_state::app::AppEvent;
use app_state::playback::PlaybackEvent;
use app_state::session::Branch;
use egui::{Color32, CornerRadius, Id, Key, Order, Response, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType};
use playback_clock::{Extent, Sample};
use scene_style::TypeRole;
use widget_core::date::{
    GameDate, HOUR_EPOCH, HOURS_PER_DAY, MONTH_LENGTHS, MONTH_NAMES, engine_hour,
    first_hour_of_month, format_date, format_date_time, format_time, game_date, short_month,
};

use crate::chrome::Act;
use crate::components::{self as kit_ui, AnchorRect, CloseReason, Kind, Kit, MenuItem, PopoverAlign, PopoverConfig, PopoverScope, Size};
use crate::icons::{self, Icon};

const MONTHS_PER_YEAR: i32 = MONTH_NAMES.len() as i32;
const LAST_MONTH: u8 = MONTH_NAMES.len() as u8;
const LAST_HOUR: u8 = HOURS_PER_DAY as u8;

pub const NO_CALENDAR_DATE: &str = "This part of the recording has no calendar date.";
pub const NO_CAMPAIGN: &str = "No campaign";
pub const HEADER_DATE: &str = "header date picker";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarBounds {
    pub first: i32,
    pub last: i32,
    pub gaps: Vec<(i32, i32)>,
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
    pub fn message(&self) -> String {
        match self {
            DateError::NoCalendar => NO_CALENDAR_DATE.to_owned(),
            DateError::InvalidFormat(detail) => detail.clone(),
            DateError::OutsideRecording { date, first, last } => format!("{date} is outside this recording ({first} – {last})."),
            DateError::InGap { date, gap_from, gap_to } => format!("{date} · {} · {gap_from}–{gap_to}", crate::missing::RECORDING_GAP),
            DateError::RangeOrder => app_state::layout::RANGE_ORDER.to_owned(),
        }
    }
}

pub fn month_index(date: GameDate) -> i32 {
    date.year * MONTHS_PER_YEAR + i32::from(date.month) - 1
}

pub fn month_at(index: i32) -> (i32, u8) {
    (index.div_euclid(MONTHS_PER_YEAR), (index.rem_euclid(MONTHS_PER_YEAR) + 1) as u8)
}

impl CalendarBounds {
    pub fn from_branch(branch: &Branch) -> Self {
        Self {
            first: branch.extent.first,
            last: branch.extent.last,
            gaps: branch.gaps.iter().map(|gap| (gap.first, gap.last)).collect(),
        }
    }

    pub fn from_extent(extent: Extent, gaps: &[(i32, i32)]) -> Self {
        Self { first: extent.first, last: extent.last, gaps: gaps.to_vec() }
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
        let Some(start) = engine_hour(GameDate { year, month, day, hour: 1 }) else {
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
        let Some(day_start) = engine_hour(GameDate { year, month, day, hour: 1 }) else {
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
        return Err(DateError::InvalidFormat(format!("{day} {name} {year} isn’t a valid game date ({name} has {max_day} days).")));
    }
    if !(1..=LAST_HOUR).contains(&hour) {
        return Err(DateError::InvalidFormat(format!("Hour {hour} isn’t valid; game hours run from 01:00 to {LAST_HOUR}:00.")));
    }
    engine_hour(GameDate { year, month, day, hour }).ok_or_else(|| DateError::InvalidFormat(format!("Year {year} isn’t representable in the game calendar.")))
}

pub fn parse_date_input(input: &str, fallback_hour: u8) -> Result<i32, DateError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(DateError::InvalidFormat("Enter a date like 1 Sep 1939 or 1939-09-01.".to_owned()));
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
                let year: i32 = year_s.parse().map_err(|_| DateError::InvalidFormat(format!("Couldn’t read year in “{trimmed}”.")))?;
                let month: u8 = month_s.parse().map_err(|_| DateError::InvalidFormat(format!("Couldn’t read month in “{trimmed}”.")))?;
                let day: u8 = day_s.parse().map_err(|_| DateError::InvalidFormat(format!("Couldn’t read day in “{trimmed}”.")))?;
                let hour = if let Some(hour_s) = hour_s {
                    parse_hour_token(hour_s).ok_or_else(|| DateError::InvalidFormat(format!("Couldn’t read hour in “{trimmed}”.")))?
                } else if let Some(extra) = rest.first() {
                    parse_hour_token(extra).ok_or_else(|| DateError::InvalidFormat(format!("Couldn’t read time “{extra}”.")))?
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
                parse_hour_token(time).ok_or_else(|| DateError::InvalidFormat(format!("Couldn’t read time “{time}”.")))?
            } else {
                fallback
            };
            return build_game_hour(year, month, day, hour);
        }
        if let (Some(month), Ok(day), Ok(year)) = (parse_month_name(first), second.trim_end_matches(',').parse::<u8>(), third.parse::<i32>()) {
            let hour = if let Some(time) = time {
                parse_hour_token(time).ok_or_else(|| DateError::InvalidFormat(format!("Couldn’t read time “{time}”.")))?
            } else {
                fallback
            };
            return build_game_hour(year, month, day, hour);
        }
    }

    Err(DateError::InvalidFormat(format!("Couldn’t read “{trimmed}”. Use a date like 1 Sep 1939 or 1939-09-01.")))
}

#[derive(Clone, Debug)]
struct PickerMemory {
    open: bool,
    view_month: i32,
    focused_day: u8,
    year_input: String,
    error: Option<String>,
    draft: Option<i32>,
    armed: bool,
    month_menu_open: bool,
    hour_menu_open: bool,
    focus_day_next: bool,
}

impl PickerMemory {
    fn reset_to(value: Option<i32>, bounds: &CalendarBounds) -> Self {
        let initial = value
            .and_then(game_date)
            .or_else(|| bounds.first_recorded_hour().and_then(game_date))
            .or_else(|| game_date(bounds.first.max(HOUR_EPOCH)));
        let view_month = initial.map_or(0, month_index);
        let year = initial.map_or(0, |d| d.year);
        let day = initial.map_or(1, |d| d.day);
        Self {
            open: true,
            view_month,
            focused_day: day,
            year_input: year.to_string(),
            error: None,
            draft: value,
            armed: false,
            month_menu_open: false,
            hour_menu_open: false,
            focus_day_next: true,
        }
    }
}

pub struct DatePickerConfig<'a> {
    pub id: Id,
    pub label: &'a str,
    pub hide_label: bool,
    pub value: Option<i32>,
    pub other_value: Option<i32>,
    pub bounds: Option<&'a CalendarBounds>,
    pub commit_label: &'a str,
    pub require_armed: bool,
    pub muted_icon: bool,
    pub width: f32,
    pub align: PopoverAlign,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DatePickerOutcome {
    pub changed: Option<i32>,
    pub committed: Option<i32>,
    pub open: bool,
    pub consumed_escape: bool,
    pub pointer_inside_popup: bool,
}

pub fn header_date_picker(ui: &mut Ui, kit: &Kit, sample: Option<Sample>, extent: Option<Extent>, gaps: &[(i32, i32)], acts: &mut Vec<Act>) {
    let bounds = extent.map(|ext| CalendarBounds::from_extent(ext, gaps));
    let id = Id::new(HEADER_DATE);
    let config = DatePickerConfig {
        id,
        label: "Date",
        hide_label: true,
        value: sample.map(|s| s.hour()),
        other_value: None,
        bounds: bounds.as_ref(),
        commit_label: "Go To Date",
        require_armed: true,
        muted_icon: true,
        width: kit.c.header_date_width,
        align: PopoverAlign::Start,
    };
    let out = date_time_picker(ui, kit, config, None);
    if let Some(hour) = out.committed {
        acts.push(Act::app(AppEvent::Playback(PlaybackEvent::Seek(hour))));
    }
}

pub fn date_time_picker(ui: &mut Ui, kit: &Kit, config: DatePickerConfig<'_>, parent: Option<&mut PopoverScope>) -> DatePickerOutcome {
    picker_with(ui, kit, config, parent, |ui, kit, config, value, available, open, draft, invalid| date_time_trigger(ui, kit, config, value, available, open, draft, invalid))
}

pub fn chip_picker(ui: &mut Ui, kit: &Kit, trigger: &Response, value: Option<i32>, bounds: Option<&CalendarBounds>) -> Option<i32> {
    let config = DatePickerConfig {
        id: Id::new(HEADER_DATE),
        label: "Date",
        hide_label: true,
        value,
        other_value: None,
        bounds,
        commit_label: "Go To Date",
        require_armed: true,
        muted_icon: true,
        width: trigger.rect.width(),
        align: PopoverAlign::Start,
    };
    picker_with(ui, kit, config, None, |_, _, _, _, _, _, _, _| trigger.clone()).committed
}

fn picker_with(ui: &mut Ui, kit: &Kit, config: DatePickerConfig<'_>, parent: Option<&mut PopoverScope>, trigger: impl FnOnce(&mut Ui, &Kit, &DatePickerConfig<'_>, Option<i32>, bool, bool, bool, bool) -> Response) -> DatePickerOutcome {
    let c = &kit.c;
    let mem_key = config.id.with("calendar memory");
    let mut mem = ui.ctx().data(|data| data.get_temp::<PickerMemory>(mem_key));
    let is_open = mem.as_ref().is_some_and(|m| m.open);
    let available = config.bounds.is_some_and(CalendarBounds::has_calendar);
    let shown_value = if is_open && config.require_armed {
        mem.as_ref().and_then(|m| m.draft).or(config.value)
    } else {
        config.value
    };
    let has_draft = is_open && config.require_armed && mem.as_ref().is_some_and(|m| m.armed);
    let invalid = mem.as_ref().is_some_and(|m| m.error.is_some());

    if !config.hide_label {
        ui.label(kit.text(config.label, TypeRole::Label, c.overlay_quiet_ink));
        ui.add_space(c.popover_compact_pad);
    }

    let trigger = trigger(ui, kit, &config, shown_value, available, is_open, has_draft, invalid);
    if !available && is_open {
        mem = None;
        ui.ctx().data_mut(|data| data.remove::<PickerMemory>(mem_key));
    }

    if available && trigger.clicked() {
        if is_open {
            mem = None;
            ui.ctx().data_mut(|data| data.remove::<PickerMemory>(mem_key));
        } else if let Some(bounds) = config.bounds {
            mem = Some(PickerMemory::reset_to(config.value, bounds));
        }
    }

    let mut outcome = DatePickerOutcome::default();
    if let (Some(bounds), Some(state)) = (config.bounds.filter(|_| available), mem.as_mut().filter(|m| m.open)) {
        if !config.require_armed {
            state.draft = config.value;
        }
        let pop_id = config.id.with("calendar popover");
        let aria = format!("{} date and time", config.label);
        let pop_cfg = PopoverConfig::new(pop_id, AnchorRect::of(trigger.rect), &aria)
            .align(config.align)
            .width(c.calendar_width)
            .padding(Vec2::splat(c.calendar_pad))
            .opener(Some(trigger.id))
            .order(Order::Foreground);

        let mut picked_now = None;
        let mut committed_now = None;
        let mut child_popup_hit = false;

        let pop = kit_ui::popover(ui.ctx(), kit, pop_cfg, |ui, cal_scope, kit| {
            let (first_month, last_month) = (bounds.first_month().unwrap_or(0), bounds.last_month().unwrap_or(0));
            state.view_month = state.view_month.clamp(first_month, last_month);

            let (view_year, view_month_num) = month_at(state.view_month);
            let nav_out = calendar_nav(ui, kit, config.id, bounds, state, first_month, last_month, cal_scope);
            child_popup_hit |= nav_out.sub_popup_hit;
            if let Some(hour) = nav_out.parsed_hour {
                apply_choice(state, bounds, hour, &mut picked_now);
                if nav_out.commit_parsed && config.require_armed {
                    committed_now = Some(hour);
                    cal_scope.close();
                }
            }

            if let Some(err) = &state.error {
                ui.add_space(c.popover_gap);
                ui.add(egui::Label::new(kit.text(err, TypeRole::Label, c.negative_ink)).wrap());
            }

            ui.add_space(c.calendar_section_gap);
            let active_val = state.draft.or(config.value);
            let grid_out = calendar_grid(ui, kit, config.id, bounds, state, view_year, view_month_num, active_val, config.other_value, config.require_armed, cal_scope);
            if let Some(hour) = grid_out.chosen {
                apply_choice(state, bounds, hour, &mut picked_now);
                if grid_out.commit {
                    committed_now = Some(hour);
                    cal_scope.close();
                }
            }

            ui.add_space(c.calendar_section_gap);
            let time_out = calendar_time_row(ui, kit, config.id, bounds, state, active_val, cal_scope);
            child_popup_hit |= time_out.sub_popup_hit;
            if let Some(hour) = time_out.chosen {
                apply_choice(state, bounds, hour, &mut picked_now);
            }

            ui.add_space(c.calendar_section_gap);
            let footer_out = calendar_footer(ui, kit, bounds, state, config.commit_label, config.require_armed);
            if let Some(hour) = footer_out.shortcut {
                apply_choice(state, bounds, hour, &mut picked_now);
            }
            if footer_out.done {
                if config.require_armed {
                    if let Some(hour) = state.draft {
                        committed_now = Some(hour);
                    }
                }
                cal_scope.close();
            }
        });

        let pointer_in = child_popup_hit
            || ui.ctx().input(|input| input.pointer.interact_pos().is_some_and(|p| pop.rect.contains(p) || trigger.rect.contains(p)));
        outcome.pointer_inside_popup = pointer_in;
        outcome.changed = picked_now;
        outcome.committed = committed_now;

        if pop.closed {
            if pop.close_reason == Some(CloseReason::Escape) {
                outcome.consumed_escape = true;
            }
            state.open = false;
            ui.ctx().data_mut(|data| data.remove::<PickerMemory>(mem_key));
        } else {
            outcome.open = true;
            ui.ctx().data_mut(|data| data.insert_temp(mem_key, state.clone()));
        }
    }

    if let Some(parent_scope) = parent {
        if outcome.pointer_inside_popup {
            parent_scope.keep_open();
        }
        if outcome.consumed_escape {
            parent_scope.consume_escape();
        }
    }

    outcome
}

fn apply_choice(state: &mut PickerMemory, bounds: &CalendarBounds, hour: i32, picked_now: &mut Option<i32>) {
    match validate_hour(bounds, hour) {
        Ok(valid) => {
            state.draft = Some(valid);
            state.armed = true;
            state.error = None;
            if let Some(date) = game_date(valid) {
                state.view_month = month_index(date);
                state.focused_day = date.day;
                state.year_input = date.year.to_string();
            }
            *picked_now = Some(valid);
        }
        Err(err) => {
            state.error = Some(err.message());
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "trigger paints the date field in both header and time-menu contexts")]
fn date_time_trigger(ui: &mut Ui, kit: &Kit, config: &DatePickerConfig<'_>, value: Option<i32>, available: bool, open: bool, has_draft: bool, invalid: bool) -> Response {
    let c = &kit.c;
    let width = config.width.max(c.calendar_trigger_min_width);
    let height = c.field_height;
    let sense = if available { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), sense);
    let date_opt = value.and_then(game_date);
    let date_label = match (date_opt, value) {
        (Some(date), _) => format_date(date),
        (None, Some(hour)) => format_date_time(hour),
        (None, None) => NO_CAMPAIGN.to_owned(),
    };
    let time_label = date_opt.map(|d| format_time(d.hour));
    let accessible = match &time_label {
        Some(time) => format!("{}: {date_label} {time}", config.label),
        None => format!("{}: {date_label}", config.label),
    };
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, available, accessible.as_str());
        info.selected = open.then_some(true);
        info
    });

    let radius = kit.radius(c.chip_radius);
    let fill = if !available && value.is_some() {
        kit.faded(c.button_band, c.disabled_opacity)
    } else if !available {
        kit.ink(c.button_band)
    } else if response.is_pointer_button_down_on() {
        kit.ink(c.button_press_band)
    } else if response.hovered() || open {
        kit.ink(c.button_hover_band)
    } else {
        kit.ink(c.button_band)
    };
    let border = if invalid {
        kit.ink(c.guide_line)
    } else if has_draft || response.has_focus() {
        kit.ink(c.guide_line)
    } else {
        kit.ink(c.control_line)
    };
    ui.painter().rect_filled(rect, radius, fill);
    ui.painter().rect_stroke(rect, radius, Stroke::new(c.control_stroke, border), StrokeKind::Inside);
    if available && response.has_focus() {
        ui.painter().rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }

    let alpha = if available { 1.0 } else { c.disabled_opacity };
    let text_alpha = if available || value.is_none() { 1.0 } else { c.disabled_opacity };
    let show_icon = width >= c.calendar_trigger_icon_compact_min_width && (width >= c.calendar_trigger_icon_min_width || !config.muted_icon);
    let show_chevron = width >= c.calendar_trigger_chevron_min_width;
    let compact = !show_chevron;
    let pad_l = if compact { c.calendar_trigger_compact_pad_left } else if show_icon { c.calendar_trigger_icon_pad_left } else { c.calendar_trigger_pad_x };
    let pad_r = if show_chevron { c.calendar_trigger_pad_x } else { c.calendar_trigger_compact_pad_right };

    let mut x = rect.left() + pad_l;
    if show_icon {
        let icon_sz = if compact { c.popover_small_icon_size } else { c.calendar_icon_size };
        let icon_gap = if compact { c.calendar_trigger_compact_icon_gap } else { c.calendar_trigger_icon_gap };
        let icon_ink = if config.muted_icon { kit.ink(c.quiet_ink) } else { kit.ink(c.primary_band) }.gamma_multiply(alpha);
        let icon_rect = egui::Rect::from_center_size(egui::pos2(x + f32::midpoint(icon_sz, 0.0), rect.center().y), Vec2::splat(icon_sz));
        icons::paint(ui.painter(), icon_rect, Icon::Calendar, icon_ink);
        x = icon_rect.right() + icon_gap;
    }

    let mut right = rect.right() - pad_r;
    if show_chevron {
        let chev_ink = kit.ink(c.quiet_ink).gamma_multiply(alpha);
        let chev = c.chevron_icon_size;
        let chev_rect = egui::Rect::from_center_size(egui::pos2(right - f32::midpoint(chev, 0.0), rect.center().y), Vec2::splat(chev));
        icons::paint(ui.painter(), chev_rect, Icon::ChevronDown, chev_ink);
        right = chev_rect.left() - c.calendar_trigger_gap;
    }

    let text_ink = kit.ink(c.button_ink).gamma_multiply(text_alpha);
    let hour_ink = kit.ink(c.quiet_ink).gamma_multiply(alpha);
    let date_role = if compact { TypeRole::LabelStrong } else { TypeRole::DataStrong };
    if config.id == Id::new(HEADER_DATE) && !(open && config.require_armed) {
        let gap = if compact { c.popover_compact_pad } else { c.calendar_trigger_gap };
        let piece = crate::kept::DatePiece {
            node: response.id,
            label: config.label.to_owned(),
            rect,
            x,
            right,
            gap,
            min_slot: c.calendar_trigger_date_min_slot,
            min_width: c.calendar_trigger_date_min_width,
            date: crate::style::text_format(&kit.tokens, date_role, text_ink),
            text_ink,
            hour_font: kit.font(TypeRole::Label),
            hour_ink,
        };
        crate::kept::piece(ui, crate::kept::Piece::Date(piece), crate::kept::Now { hour: value, position: None });
    } else if let Some(hour_str) = time_label {
        let hour_galley = ui.painter().layout_no_wrap(hour_str, kit.font(TypeRole::Label), hour_ink);
        let gap = if compact { c.popover_compact_pad } else { c.calendar_trigger_gap };
        let hour_x = (right - hour_galley.size().x).max(x + c.calendar_trigger_date_min_slot);
        let date_max = (hour_x - x - gap).max(c.calendar_trigger_date_min_width);
        let mut job = egui::text::LayoutJob::single_section(date_label, crate::style::text_format(&kit.tokens, date_role, text_ink));
        job.wrap.max_width = date_max;
        job.wrap.max_rows = 1;
        job.wrap.overflow_character = Some('…');
        let date_galley = ui.painter().layout_job(job);
        ui.painter().galley(egui::pos2(x, rect.center().y - f32::midpoint(date_galley.size().y, 0.0)), date_galley, text_ink);
        ui.painter().galley(egui::pos2(hour_x, rect.center().y - f32::midpoint(hour_galley.size().y, 0.0)), hour_galley, hour_ink);
    } else {
        let date_max = (right - x).max(c.calendar_trigger_date_min_width);
        let mut job = egui::text::LayoutJob::single_section(date_label, crate::style::text_format(&kit.tokens, date_role, text_ink));
        job.wrap.max_width = date_max;
        job.wrap.max_rows = 1;
        job.wrap.overflow_character = Some('…');
        let date_galley = ui.painter().layout_job(job);
        ui.painter().galley(egui::pos2(x, rect.center().y - f32::midpoint(date_galley.size().y, 0.0)), date_galley, text_ink);
    }

    if !available && value.is_some() {
        kit_ui::on_hover_tooltip(response, kit, NO_CALENDAR_DATE, false)
    } else {
        response
    }
}

struct NavOutcome {
    parsed_hour: Option<i32>,
    commit_parsed: bool,
    sub_popup_hit: bool,
}

#[expect(clippy::too_many_arguments, reason = "calendar nav renders month/year controls and handles month paging")]
fn calendar_nav(ui: &mut Ui, kit: &Kit, base_id: Id, bounds: &CalendarBounds, state: &mut PickerMemory, first_month: i32, last_month: i32, cal_scope: &mut PopoverScope) -> NavOutcome {
    let c = &kit.c;
    let mut out = NavOutcome { parsed_hour: None, commit_parsed: false, sub_popup_hit: false };
    let (view_year, view_month_num) = month_at(state.view_month);
    let avail = ui.available_width();
    let nav_h = c.calendar_nav_height;
    let nav_gap = c.calendar_nav_gap;
    let month_w = (avail - nav_h - nav_h - c.calendar_year_width - nav_gap - nav_gap - nav_gap).max(c.calendar_month_min_width);
    let year_id = base_id.with("calendar year");

    let mut month_rect = egui::Rect::NOTHING;
    let mut month_trigger_id = Id::NULL;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = nav_gap;
        let mut paged_prev = false;
        let can_prev = state.view_month > first_month;
        let prev = calendar_arrow_button(ui, kit, Icon::ChevronLeft, "Previous Month", can_prev);
        if can_prev && prev.clicked() {
            state.view_month -= 1;
            let (y, _) = month_at(state.view_month);
            state.year_input = y.to_string();
            state.error = None;
            paged_prev = true;
        }

        let month_name = MONTH_NAMES[usize::from(view_month_num - 1)];
        let month_resp = calendar_select_button(ui, kit, month_name, "Month", Vec2::new(month_w, nav_h), state.month_menu_open, true);
        month_rect = month_resp.rect;
        month_trigger_id = month_resp.id;
        if month_resp.clicked() {
            state.month_menu_open = !state.month_menu_open;
            state.hour_menu_open = false;
        }

        let year_resp = ui
            .scope(|ui| {
                ui.spacing_mut().interact_size.y = nav_h;
                ui.add(
                    egui::TextEdit::singleline(&mut state.year_input)
                        .id(year_id)
                        .font(kit.font(TypeRole::Label))
                        .margin(Kit::margin(c.calendar_trigger_pad_x, 0.0))
                        .vertical_align(egui::Align::Center)
                        .min_size(Vec2::new(c.calendar_year_width, nav_h))
                        .desired_width(c.calendar_year_width),
                )
            })
            .inner;
        year_resp.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, "Year"));
        let enter_pressed = year_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let blurred_with_edit = year_resp.lost_focus() && !paged_prev && state.year_input.trim() != view_year.to_string();
        if enter_pressed || blurred_with_edit {
            let trimmed = state.year_input.trim().to_owned();
            if trimmed.contains(['-', '.', '/', ' ']) {
                let fallback_hour = state.draft.and_then(game_date).map_or(1, |d| d.hour);
                match parse_date_input(&trimmed, fallback_hour).and_then(|h| validate_hour(bounds, h)) {
                    Ok(valid) => {
                        out.parsed_hour = Some(valid);
                        out.commit_parsed = enter_pressed;
                    }
                    Err(err) => {
                        state.error = Some(err.message());
                    }
                }
            } else {
                let (min_year, _) = month_at(first_month);
                let (max_year, _) = month_at(last_month);
                match trimmed.parse::<i32>() {
                    Ok(year) if (min_year..=max_year).contains(&year) => {
                        state.error = None;
                        state.view_month = (year * MONTHS_PER_YEAR + i32::from(view_month_num) - 1).clamp(first_month, last_month);
                        let (snapped_year, _) = month_at(state.view_month);
                        state.year_input = snapped_year.to_string();
                        if enter_pressed {
                            state.focus_day_next = true;
                        }
                    }
                    _ => {
                        let hint = if min_year == max_year {
                            format!("Use {min_year}.")
                        } else {
                            format!("Use a year from {min_year} to {max_year}.")
                        };
                        state.error = Some(hint);
                    }
                }
            }
        }

        let can_next = state.view_month < last_month;
        let next = calendar_arrow_button(ui, kit, Icon::ChevronRight, "Next Month", can_next);
        if can_next && next.clicked() {
            state.view_month += 1;
            let (y, _) = month_at(state.view_month);
            state.year_input = y.to_string();
            state.error = None;
        }
    });

    if state.month_menu_open {
        let sub_id = base_id.with("calendar month menu");
        let sub_cfg = PopoverConfig::new(sub_id, AnchorRect::of(month_rect), "Choose Month")
            .align(PopoverAlign::Start)
            .width(c.calendar_month_menu_width)
            .max_height(c.calendar_month_menu_max_height)
            .padding(Vec2::splat(c.popover_compact_pad))
            .opener(Some(month_trigger_id))
            .order(Order::Foreground);
        let sub = kit_ui::popover(ui.ctx(), kit, sub_cfg, |ui, sub_scope, kit| {
            egui::ScrollArea::vertical().id_salt(sub_id).max_height(c.calendar_month_menu_scroll_height).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for (i, name) in MONTH_NAMES.iter().enumerate() {
                    let target = view_year * MONTHS_PER_YEAR + i as i32;
                    let disabled = target < first_month || target > last_month;
                    let checked = (i + 1) as u8 == view_month_num;
                    let row = kit_ui::menu_row(ui, kit, &MenuItem::new(name).checked(checked).disabled(disabled).reserve_icon_slot(false));
                    if !disabled && row.clicked() {
                        state.view_month = target;
                        state.year_input = view_year.to_string();
                        state.error = None;
                        sub_scope.close();
                    }
                }
            });
        });
        if ui.ctx().input(|i| i.pointer.interact_pos().is_some_and(|p| sub.rect.contains(p))) {
            cal_scope.keep_open();
            out.sub_popup_hit = true;
        }
        if sub.closed {
            if sub.close_reason == Some(CloseReason::Escape) {
                cal_scope.consume_escape();
            }
            state.month_menu_open = false;
        }
    }

    out
}

fn calendar_arrow_button(ui: &mut Ui, kit: &Kit, icon: Icon, label: &str, enabled: bool) -> Response {
    let c = &kit.c;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(c.calendar_nav_height), if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    let radius = kit.radius(c.chip_radius);
    if enabled && (response.hovered() || response.has_focus()) {
        let fill = if response.is_pointer_button_down_on() { kit.ink(c.button_press_band) } else { kit.ink(c.row_hover_band) };
        ui.painter().rect_filled(rect, radius, fill);
    }
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }
    let alpha = if enabled { 1.0 } else { c.disabled_opacity };
    let ink = kit.ink(c.overlay_ink).gamma_multiply(alpha);
    let icon_rect = egui::Rect::from_center_size(rect.center(), Vec2::splat(c.calendar_nav_icon_size));
    icons::paint(ui.painter(), icon_rect, icon, ink);
    response
}

fn calendar_select_button(ui: &mut Ui, kit: &Kit, value: &str, label: &str, size: Vec2, open: bool, enabled: bool) -> Response {
    let c = &kit.c;
    let (rect, response) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let accessible = format!("{label}: {value}");
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, enabled, accessible.as_str());
        info.selected = open.then_some(true);
        info
    });
    let radius = kit.radius(c.chip_radius);
    let fill = if !enabled {
        kit.faded(c.button_band, c.disabled_opacity)
    } else if response.is_pointer_button_down_on() {
        kit.ink(c.button_press_band)
    } else if response.hovered() || open {
        kit.ink(c.button_hover_band)
    } else {
        kit.ink(c.button_band)
    };
    ui.painter().rect_filled(rect, radius, fill);
    ui.painter().rect_stroke(rect, radius, Stroke::new(c.control_stroke, kit.ink(c.control_line)), StrokeKind::Inside);
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }
    let alpha = if enabled { 1.0 } else { c.disabled_opacity };
    let ink = kit.ink(c.button_ink).gamma_multiply(alpha);
    let chev_ink = kit.ink(c.quiet_ink).gamma_multiply(alpha);
    let chev = c.chevron_icon_size;
    let chev_rect = egui::Rect::from_center_size(egui::pos2(rect.right() - chev, rect.center().y), Vec2::splat(chev));
    icons::paint(ui.painter(), chev_rect, Icon::ChevronDown, chev_ink);
    let text_galley = ui.painter().layout_no_wrap(value.to_owned(), kit.font(TypeRole::Label), ink);
    ui.painter().galley(egui::pos2(rect.left() + c.calendar_trigger_pad_x, rect.center().y - f32::midpoint(text_galley.size().y, 0.0)), text_galley, ink);
    response
}

struct GridOutcome {
    chosen: Option<i32>,
    commit: bool,
}

#[expect(clippy::too_many_arguments, reason = "calendar grid lays out the 7-column game month and handles day keyboard navigation")]
fn calendar_grid(
    ui: &mut Ui,
    kit: &Kit,
    base_id: Id,
    bounds: &CalendarBounds,
    state: &mut PickerMemory,
    year: i32,
    month: u8,
    selected_hour: Option<i32>,
    other_value: Option<i32>,
    commit_on_enter: bool,
    cal_scope: &mut PopoverScope,
) -> GridOutcome {
    let c = &kit.c;
    let mut out = GridOutcome { chosen: None, commit: false };
    let days_in_month = MONTH_LENGTHS[usize::from(month - 1)] as u8;
    let selected_date = selected_hour.and_then(game_date);
    let preferred_hour = selected_date.map_or(1, |d| d.hour);
    let range_span = selected_hour.zip(other_value).map(|(a, b)| (a.min(b), a.max(b)));
    let avail = ui.available_width();
    let cols = c.calendar_columns_count as u8;
    let cols_f = c.calendar_columns_count as f32;
    let cell_w = ((avail - c.calendar_day_gap * (cols_f - 1.0)) / cols_f).floor().max(c.calendar_day_min_width);
    let radius = kit.radius(c.chip_radius);
    let month_start = first_hour_of_month(year, month).unwrap_or(HOUR_EPOCH);

    let year_id = base_id.with("calendar year");
    let year_focused = ui.memory(|m| m.has_focus(year_id));
    let mut any_day_focused = false;
    let mut focused_day_now = state.focused_day.clamp(1, days_in_month);

    let rows = days_in_month.div_ceil(cols);
    ui.spacing_mut().item_spacing.y = c.calendar_day_gap;
    for row in 0..rows {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = c.calendar_day_gap;
            for col in 0..cols {
                let day = row * cols + col + 1;
                if day > days_in_month {
                    ui.allocate_exact_size(Vec2::new(cell_w, c.calendar_day_height), Sense::hover());
                    continue;
                }
                let day_state = bounds.day_state(year, month, day);
                let enabled = matches!(day_state, DayState::Recorded | DayState::PartialGap(_));
                let day_start = month_start + i32::from(day - 1) * HOURS_PER_DAY;
                let day_end = day_start + HOURS_PER_DAY - 1;
                let is_selected = selected_date.is_some_and(|d| d.year == year && d.month == month && d.day == day);
                let in_range = range_span.is_some_and(|(lo, hi)| day_start <= hi && day_end >= lo);

                let sense = if enabled { Sense::click() } else { Sense::hover() };
                let (rect, response) = ui.allocate_exact_size(Vec2::new(cell_w, c.calendar_day_height), sense);
                let day_aria = format!("{day} {} {year}", MONTH_NAMES[usize::from(month - 1)]);
                response.widget_info(|| {
                    let mut info = WidgetInfo::labeled(WidgetType::Button, enabled, day_aria.as_str());
                    info.selected = is_selected.then_some(true);
                    info
                });

                if enabled && state.focus_day_next && day == focused_day_now {
                    cal_scope.autofocus(&response);
                    if !cal_scope.just_opened {
                        response.request_focus();
                    }
                    state.focus_day_next = false;
                }
                if response.has_focus() {
                    any_day_focused = true;
                    focused_day_now = day;
                    state.focused_day = day;
                }

                let fill = if is_selected {
                    kit.ink(c.primary_band)
                } else if !enabled {
                    Color32::TRANSPARENT
                } else if response.hovered() || response.has_focus() {
                    kit.ink(c.row_hover_band)
                } else if in_range {
                    kit.ink(c.range_band)
                } else {
                    Color32::TRANSPARENT
                };
                if fill != Color32::TRANSPARENT {
                    ui.painter().rect_filled(rect, radius, fill);
                }
                if enabled && response.has_focus() {
                    ui.painter().rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
                }
                if matches!(day_state, DayState::PartialGap(_) | DayState::UnrecordedGap(_)) && !is_selected {
                    let bar = egui::Rect::from_min_max(
                        egui::pos2(rect.left() + c.calendar_gap_bar_inset_x, rect.bottom() - c.calendar_gap_bar_offset_y),
                        egui::pos2(rect.right() - c.calendar_gap_bar_inset_x, rect.bottom() - 1.0),
                    );
                    ui.painter().rect_filled(bar, CornerRadius::same(1), kit.ink(c.notice_band));
                }

                let (font_role, ink) = if is_selected {
                    (TypeRole::LabelStrong, kit.ink(c.primary_ink))
                } else if !enabled {
                    (TypeRole::Label, kit.ink(c.overlay_ink).gamma_multiply(c.calendar_disabled_day_opacity))
                } else if in_range {
                    (TypeRole::Label, kit.ink(c.tab_selected_ink))
                } else {
                    (TypeRole::Label, kit.ink(c.overlay_ink))
                };
                let galley = ui.painter().layout_no_wrap(day.to_string(), kit.font(font_role), ink);
                ui.painter().galley(egui::Align2::CENTER_CENTER.anchor_size(rect.center(), galley.size()).min, galley, ink);

                if enabled && response.clicked() {
                    match bounds.pick_hour_on_day(year, month, day, preferred_hour) {
                        Ok(hour) => out.chosen = Some(hour),
                        Err(err) => state.error = Some(err.message()),
                    }
                }

                match day_state {
                    DayState::UnrecordedGap((a, b)) | DayState::PartialGap((a, b)) => {
                        kit_ui::on_hover_tooltip(response, kit, &format!("{} · {}–{}", crate::missing::RECORDING_GAP, format_date_time(a), format_date_time(b)), true);
                    }
                    _ => {}
                }
            }
        });
    }

    if !year_focused && !state.month_menu_open && !state.hour_menu_open && (any_day_focused || !cal_scope.just_opened) {
        let first_month = bounds.first_month().unwrap_or(0);
        let last_month = bounds.last_month().unwrap_or(0);
        let nav = ui.ctx().input(|input| {
            let paged = |wanted: Key| {
                input.events.iter().find_map(|event| match event {
                    egui::Event::Key { key, pressed: true, modifiers, .. } if *key == wanted => Some(modifiers.shift || input.modifiers.shift),
                    _ => None,
                })
            };
            if let Some(shift) = paged(Key::PageUp) {
                Some(DayKey::Page(if shift { -MONTHS_PER_YEAR } else { -1 }))
            } else if let Some(shift) = paged(Key::PageDown) {
                Some(DayKey::Page(if shift { MONTHS_PER_YEAR } else { 1 }))
            } else if any_day_focused && input.key_pressed(Key::ArrowLeft) {
                Some(DayKey::Step(-1))
            } else if any_day_focused && input.key_pressed(Key::ArrowRight) {
                Some(DayKey::Step(1))
            } else if any_day_focused && input.key_pressed(Key::ArrowUp) {
                Some(DayKey::Step(-i32::from(cols)))
            } else if any_day_focused && input.key_pressed(Key::ArrowDown) {
                Some(DayKey::Step(i32::from(cols)))
            } else if any_day_focused && input.key_pressed(Key::Home) {
                Some(DayKey::Step(-i32::from((focused_day_now - 1) % cols)))
            } else if any_day_focused && input.key_pressed(Key::End) {
                let to_end = i32::from((cols - 1 - (focused_day_now - 1) % cols).min(days_in_month - focused_day_now));
                Some(DayKey::Step(to_end))
            } else if any_day_focused && input.key_pressed(Key::Enter) {
                Some(DayKey::Enter)
            } else {
                None
            }
        });
        match nav {
            Some(DayKey::Page(delta)) => {
                state.view_month = (state.view_month + delta).clamp(first_month, last_month);
                let (next_y, next_m) = month_at(state.view_month);
                state.year_input = next_y.to_string();
                state.focused_day = state.focused_day.min(MONTH_LENGTHS[usize::from(next_m - 1)] as u8);
                state.focus_day_next = true;
            }
            Some(DayKey::Step(days)) => {
                let candidate = (month_start + (i32::from(focused_day_now) - 1 + days) * HOURS_PER_DAY).clamp(bounds.first.max(HOUR_EPOCH), bounds.last);
                if let Some(next) = game_date(candidate) {
                    state.view_month = month_index(next).clamp(first_month, last_month);
                    state.year_input = next.year.to_string();
                    state.focused_day = next.day;
                    state.focus_day_next = true;
                }
            }
            Some(DayKey::Enter) => match bounds.pick_hour_on_day(year, month, focused_day_now, preferred_hour) {
                Ok(hour) => {
                    out.chosen = Some(hour);
                    out.commit = commit_on_enter;
                }
                Err(err) => state.error = Some(err.message()),
            },
            None => {}
        }
    }

    out
}

enum DayKey {
    Step(i32),
    Page(i32),
    Enter,
}

struct TimeRowOutcome {
    chosen: Option<i32>,
    sub_popup_hit: bool,
}

fn calendar_time_row(ui: &mut Ui, kit: &Kit, base_id: Id, bounds: &CalendarBounds, state: &mut PickerMemory, active_val: Option<i32>, cal_scope: &mut PopoverScope) -> TimeRowOutcome {
    let c = &kit.c;
    let mut out = TimeRowOutcome { chosen: None, sub_popup_hit: false };
    calendar_divider(ui, kit);
    ui.add_space(c.calendar_section_gap);

    let active_date = active_val.and_then(game_date);
    let enabled = active_date.is_some();
    let shown_hour = active_date.map_or(1, |d| d.hour);
    let mut hour_rect = egui::Rect::NOTHING;
    let mut hour_trigger_id = Id::NULL;

    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), c.calendar_nav_height), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let btn = calendar_select_button(ui, kit, &format_time(shown_hour), "Time", Vec2::new(c.calendar_time_select_width, c.calendar_nav_height), state.hour_menu_open, enabled);
        hour_rect = btn.rect;
        hour_trigger_id = btn.id;
        if enabled && btn.clicked() {
            state.hour_menu_open = !state.hour_menu_open;
            state.month_menu_open = false;
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = c.calendar_trigger_icon_gap;
            icons::draw(ui, c.calendar_icon_size, Icon::Clock, kit.ink(c.primary_band));
            ui.label(kit.text("Time", TypeRole::Label, c.overlay_quiet_ink));
        });
    });

    if state.hour_menu_open
        && let Some(date) = active_date
        && let Some(day_start) = engine_hour(GameDate { hour: 1, ..date })
    {
        let sub_id = base_id.with("calendar hour menu");
        let sub_cfg = PopoverConfig::new(sub_id, AnchorRect::of(hour_rect), "Choose Hour")
            .align(PopoverAlign::End)
            .width(c.calendar_hour_menu_width)
            .max_height(c.calendar_hour_menu_max_height)
            .padding(Vec2::splat(c.popover_compact_pad))
            .opener(Some(hour_trigger_id))
            .order(Order::Foreground);
        let sub = kit_ui::popover(ui.ctx(), kit, sub_cfg, |ui, sub_scope, kit| {
            egui::ScrollArea::vertical().id_salt(sub_id).max_height(c.calendar_hour_menu_scroll_height).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for h in 1..=LAST_HOUR {
                    let target = day_start + i32::from(h - 1);
                    let invalid = validate_hour(bounds, target).is_err();
                    let label = format_time(h);
                    let mut item = MenuItem::new(&label).checked(h == shown_hour).disabled(invalid).reserve_icon_slot(false);
                    if bounds.gap_at(target).is_some() {
                        item = item.hint("Not recorded");
                    }
                    let row = kit_ui::menu_row(ui, kit, &item);
                    if !invalid && row.clicked() {
                        out.chosen = Some(target);
                        sub_scope.close();
                    }
                }
            });
        });
        if ui.ctx().input(|i| i.pointer.interact_pos().is_some_and(|p| sub.rect.contains(p))) {
            cal_scope.keep_open();
            out.sub_popup_hit = true;
        }
        if sub.closed {
            if sub.close_reason == Some(CloseReason::Escape) {
                cal_scope.consume_escape();
            }
            state.hour_menu_open = false;
        }
    }

    out
}

struct FooterOutcome {
    shortcut: Option<i32>,
    done: bool,
}

fn calendar_footer(ui: &mut Ui, kit: &Kit, bounds: &CalendarBounds, state: &PickerMemory, commit_label: &str, require_armed: bool) -> FooterOutcome {
    let mut out = FooterOutcome { shortcut: None, done: false };
    calendar_divider(ui, kit);
    ui.add_space(kit.c.calendar_section_gap);

    let can_commit = state.error.is_none() && (!require_armed || state.armed);
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), kit.c.button_small_height), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let done_btn = ui.add_enabled_ui(can_commit, |ui| kit_ui::button(ui, kit, Kind::Primary, Size::Small, commit_label)).inner;
        if can_commit && done_btn.clicked() {
            out.done = true;
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = kit.c.calendar_footer_gap;
            if let Some(first) = bounds.first_recorded_hour()
                && calendar_shortcut_button(ui, kit, "First Date", "Select the first available date").clicked()
            {
                out.shortcut = Some(first);
            }
            if let Some(last) = bounds.last_recorded_hour()
                && calendar_shortcut_button(ui, kit, "Last Date", "Select the last available date").clicked()
            {
                out.shortcut = Some(last);
            }
        });
    });

    out
}

fn calendar_shortcut_button(ui: &mut Ui, kit: &Kit, label: &str, tip: &str) -> Response {
    let c = &kit.c;
    let galley = ui.painter().layout_no_wrap(label.to_owned(), kit.font(TypeRole::Label), kit.ink(c.primary_band));
    let size = Vec2::new(galley.size().x.ceil(), c.calendar_shortcut_height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    let ink = if response.hovered() || response.has_focus() { kit.ink(c.overlay_ink) } else { kit.ink(c.primary_band) };
    let painted = ui.painter().layout_no_wrap(label.to_owned(), kit.font(TypeRole::Label), ink);
    ui.painter().galley(egui::pos2(rect.left(), rect.center().y - f32::midpoint(painted.size().y, 0.0)), painted, ink);
    if response.has_focus() {
        ui.painter().rect_stroke(rect.expand(c.calendar_shortcut_focus_expand), kit.radius(c.chip_radius), Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }
    kit_ui::on_hover_tooltip(response, kit, tip, true)
}

fn calendar_divider(ui: &mut Ui, kit: &Kit) {
    let width = ui.available_width().max(0.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, kit.c.control_stroke), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, kit.ink(kit.c.divider_line));
}

#[cfg(test)]
mod tests {
    use super::*;
    use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};

    fn h(year: i32, month: u8, day: u8, hour: u8) -> i32 {
        engine_hour(GameDate { year, month, day, hour }).expect("valid game date")
    }

    fn bounds_with_gap() -> CalendarBounds {
        CalendarBounds {
            first: h(1939, 1, 1, 1),
            last: h(1939, 3, 31, 24),
            gaps: vec![(h(1939, 2, 10, 1), h(1939, 2, 15, 24))],
        }
    }

    #[test]
    fn parses_keyboard_dates_and_rejects_invalid_game_calendar_days() {
        assert_eq!(parse_date_input("1939-09-14", 13), Ok(h(1939, 9, 14, 13)));
        assert_eq!(parse_date_input("1939-09-14 08:00", 1), Ok(h(1939, 9, 14, 8)));
        assert_eq!(parse_date_input("14 Sep 1939", 13), Ok(h(1939, 9, 14, 13)));
        assert_eq!(parse_date_input("14 September 1939 · 13:00", 1), Ok(h(1939, 9, 14, 13)));
        assert_eq!(parse_date_input("1939.09.14.13", 1), Ok(h(1939, 9, 14, 13)));
        let feb29 = parse_date_input("29 Feb 1939", 1).unwrap_err();
        assert!(feb29.message().contains("28 days"), "{}", feb29.message());
    }

    #[test]
    fn dates_outside_recording_and_inside_gaps_are_refused_by_name_never_clamped() {
        let bounds = bounds_with_gap();
        let before = validate_hour(&bounds, h(1938, 12, 31, 24)).unwrap_err();
        assert!(matches!(before, DateError::OutsideRecording { .. }));
        assert!(before.message().contains("outside this recording"), "{}", before.message());

        let after = validate_hour(&bounds, h(1939, 4, 1, 1)).unwrap_err();
        assert!(matches!(after, DateError::OutsideRecording { .. }));
        assert!(after.message().contains("outside this recording"), "{}", after.message());

        let in_gap = validate_hour(&bounds, h(1939, 2, 12, 12)).unwrap_err();
        assert!(matches!(in_gap, DateError::InGap { .. }));
        assert_eq!(in_gap.message(), format!("12 Feb 1939 · 12:00 · {} · 10 Feb 1939 · 01:00–15 Feb 1939 · 24:00", crate::missing::RECORDING_GAP));

        assert_eq!(bounds.day_state(1939, 2, 12), DayState::UnrecordedGap((h(1939, 2, 10, 1), h(1939, 2, 15, 24))));
        assert_eq!(bounds.day_state(1939, 2, 9), DayState::Recorded);
        assert_eq!(bounds.day_state(1938, 12, 31), DayState::Outside);
        assert_eq!(bounds.gaps_in_range(h(1939, 1, 15, 1), h(1939, 3, 1, 1)), vec![(h(1939, 2, 10, 1), h(1939, 2, 15, 24))]);
    }

    #[test]
    fn calendar_month_paging_stops_at_first_and_last_month_and_keyboard_entry_works() {
        let scale = Scale::new(1.0).unwrap();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let styles = FamilyStyles::at(scale);
        let kit = Kit::new(&tokens, &styles, true);
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&tokens, &styles, true));
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
            ..Default::default()
        };
        let bounds = bounds_with_gap();
        let id = Id::new("test_cal");
        let mem_key = id.with("calendar memory");
        let initial = PickerMemory::reset_to(Some(h(1939, 1, 15, 1)), &bounds);
        assert_eq!(initial.view_month, bounds.first_month().unwrap());
        ctx.data_mut(|data| data.insert_temp(mem_key, initial));

        let mut page_up = raw.clone();
        page_up.events.push(egui::Event::Key { key: Key::PageUp, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE });
        ctx.run_ui(page_up, |ui| {
            let _ = date_time_picker(
                ui,
                &kit,
                DatePickerConfig {
                    id,
                    label: "Date",
                    hide_label: true,
                    value: Some(h(1939, 1, 15, 1)),
                    other_value: None,
                    bounds: Some(&bounds),
                    commit_label: "Go To Date",
                    require_armed: true,
                    muted_icon: true,
                    width: kit.c.header_date_width,
                    align: PopoverAlign::Start,
                },
                None,
            );
        }).textures_delta.clear();
        let after_up = ctx.data(|data| data.get_temp::<PickerMemory>(mem_key)).unwrap();
        assert_eq!(after_up.view_month, bounds.first_month().unwrap(), "PageUp at first month stays at first month");

        let mut page_down = raw.clone();
        page_down.events.push(egui::Event::Key { key: Key::PageDown, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::SHIFT });
        ctx.run_ui(page_down, |ui| {
            let _ = date_time_picker(
                ui,
                &kit,
                DatePickerConfig {
                    id,
                    label: "Date",
                    hide_label: true,
                    value: Some(h(1939, 1, 15, 1)),
                    other_value: None,
                    bounds: Some(&bounds),
                    commit_label: "Go To Date",
                    require_armed: true,
                    muted_icon: true,
                    width: kit.c.header_date_width,
                    align: PopoverAlign::Start,
                },
                None,
            );
        }).textures_delta.clear();
        let after_down = ctx.data(|data| data.get_temp::<PickerMemory>(mem_key)).unwrap();
        assert_eq!(after_down.view_month, bounds.last_month().unwrap(), "Shift+PageDown clamps at last recorded month");

        let year_id = id.with("calendar year");
        ctx.data_mut(|data| {
            let mut m = data.get_temp::<PickerMemory>(mem_key).unwrap();
            m.year_input = "1945-01-01".to_owned();
            m.focus_day_next = false;
            data.insert_temp(mem_key, m);
        });
        ctx.memory_mut(|m| m.request_focus(year_id));
        let config = || DatePickerConfig {
            id,
            label: "Date",
            hide_label: true,
            value: Some(h(1939, 1, 15, 1)),
            other_value: None,
            bounds: Some(&bounds),
            commit_label: "Go To Date",
            require_armed: true,
            muted_icon: true,
            width: kit.c.header_date_width,
            align: PopoverAlign::Start,
        };
        ctx.run_ui(raw.clone(), |ui| {
            let _ = date_time_picker(ui, &kit, config(), None);
        }).textures_delta.clear();
        assert!(ctx.memory(|m| m.has_focus(year_id)), "the year field holds focus before Enter");
        let mut enter = raw;
        enter.events.push(egui::Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE });
        let mut outcome = DatePickerOutcome::default();
        ctx.run_ui(enter, |ui| {
            outcome = date_time_picker(
                ui,
                &kit,
                DatePickerConfig {
                    id,
                    label: "Date",
                    hide_label: true,
                    value: Some(h(1939, 1, 15, 1)),
                    other_value: None,
                    bounds: Some(&bounds),
                    commit_label: "Go To Date",
                    require_armed: true,
                    muted_icon: true,
                    width: kit.c.header_date_width,
                    align: PopoverAlign::Start,
                },
                None,
            );
        }).textures_delta.clear();
        assert_eq!(outcome.committed, None, "out-of-recording keyboard date is refused, never committed");
        let after_refused = ctx.data(|data| data.get_temp::<PickerMemory>(mem_key)).unwrap();
        assert!(after_refused.error.as_deref().is_some_and(|e| e.contains("outside this recording")), "{:?}", after_refused.error);
    }
}
