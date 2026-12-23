use scene_style::DateAxisStyle;

use crate::date::{DAYS_PER_YEAR, GameDate, HOUR_EPOCH, HOURS_PER_DAY, MONTH_NAMES, day_tick, first_hour_of_month, format_time, game_date, month_tick, short_year, year_tick};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Unit {
    Hour,
    Day,
    Month,
    Year,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Step {
    pub unit: Unit,
    pub every: i32,
}

const DECADE: u8 = 10;

fn months_per_year() -> i32 {
    i32::try_from(MONTH_NAMES.len()).unwrap_or(i32::MAX)
}

fn year_hours() -> f64 {
    f64::from(DAYS_PER_YEAR * HOURS_PER_DAY)
}

impl Step {
    pub const fn new(unit: Unit, every: i32) -> Self {
        Self { unit, every }
    }

    pub fn hours(self) -> f64 {
        let every = f64::from(self.every);
        match self.unit {
            Unit::Year => year_hours() * every,
            Unit::Month => year_hours() / f64::from(months_per_year()) * every,
            Unit::Day => f64::from(HOURS_PER_DAY) * every,
            Unit::Hour => every,
        }
    }

    pub(crate) fn nests_in(self, coarser: Step) -> bool {
        let per = |unit: Unit| match unit {
            Unit::Year => None,
            Unit::Month => Some(months_per_year()),
            Unit::Day => None,
            Unit::Hour => Some(HOURS_PER_DAY),
        };
        match (self.unit, coarser.unit) {
            (a, b) if a == b => self.every < coarser.every && coarser.every % self.every == 0,
            (Unit::Month, Unit::Year) | (Unit::Hour, Unit::Day) => per(self.unit).is_some_and(|n| n % self.every == 0),
            (Unit::Day, Unit::Month) => self.every == 1,
            _ => false,
        }
    }

    pub fn parent(self, ladder: &[Step]) -> Option<Step> {
        let up = match self.unit {
            Unit::Hour => Unit::Day,
            Unit::Day => Unit::Month,
            Unit::Month | Unit::Year => Unit::Year,
        };
        let decade = i32::from(DECADE);
        ladder.iter().rev().copied().find(|&s| s.unit == up && self.nests_in(s) && (self.unit != Unit::Year || s.every >= (self.every + self.every).max(decade)))
    }
}

pub fn ladder(st: &DateAxisStyle) -> Vec<Step> {
    let of = |unit: Unit, list: &[f32]| list.iter().map(move |s| Step::new(unit, (s.round() as i32).max(1))).collect::<Vec<_>>();
    let mut out = Vec::new();
    for (unit, list) in [(Unit::Year, &st.year_step_ratios[..]), (Unit::Month, &st.month_step_ratios[..]), (Unit::Day, &st.day_step_ratios[..]), (Unit::Hour, &st.hour_step_ratios[..])] {
        let mut steps = of(unit, list);
        steps.sort_by_key(|s| std::cmp::Reverse(s.every));
        out.extend(steps);
    }
    out
}

pub fn label_step(per_hour: f64, finest: Unit, widest: impl Fn(Step) -> f32, ladder: &[Step], gap: f32) -> Step {
    let coarsest = ladder.first().copied().unwrap_or(Step::new(Unit::Year, 1));
    ladder.iter().rev().copied().filter(|s| s.unit >= finest).find(|&s| s.hours() * per_hour >= f64::from(widest(s) + gap)).unwrap_or(coarsest)
}

pub fn mark_step(label: Step, per_hour: f64, ladder: &[Step], spacing: f32) -> Option<Step> {
    let at = ladder.iter().position(|&s| s == label)?;
    ladder.get(at + 1).copied().filter(|s| s.nests_in(label) && s.hours() * per_hour >= f64::from(spacing))
}

pub fn boundaries(step: Step, from: f64, to: f64) -> Vec<f64> {
    let mut out = Vec::new();
    let every = step.every.max(1);
    if step.unit == Unit::Day && every > 1 {
        let Some(start) = game_date(from.floor() as i32) else { return out };
        let per = months_per_year();
        let mut total = start.year * per + i32::from(start.month) - 1;
        let month_start = |total: i32| u8::try_from(total.rem_euclid(per) + 1).ok().and_then(|m| first_hour_of_month(total.div_euclid(per), m));
        let stride = every * HOURS_PER_DAY;
        while let (Some(first), Some(next)) = (month_start(total), month_start(total + 1)) {
            if f64::from(first) > to {
                break;
            }
            let mut h = first;
            while h == first || next - h >= stride {
                if f64::from(h) >= from && f64::from(h) <= to {
                    out.push(f64::from(h));
                }
                h += stride;
            }
            total += 1;
        }
        return out;
    }
    if matches!(step.unit, Unit::Hour | Unit::Day) {
        let span = if step.unit == Unit::Day { every * HOURS_PER_DAY } else { every };
        let epoch = f64::from(HOUR_EPOCH);
        let mut h = ((from - epoch) / f64::from(span)).ceil() * f64::from(span) + epoch;
        while h <= to {
            out.push(h);
            h += f64::from(span);
        }
        return out;
    }
    let Some(start) = game_date(from.floor() as i32) else { return out };
    let per = months_per_year();
    let mut total = if step.unit == Unit::Year { start.year.div_euclid(every) * every * per } else { (start.year * per + i32::from(start.month) - 1).div_euclid(every) * every };
    let by = if step.unit == Unit::Year { every * per } else { every };
    while let Some(h) = u8::try_from(total.rem_euclid(per) + 1).ok().and_then(|m| first_hour_of_month(total.div_euclid(per), m)).map(f64::from) {
        if h > to {
            break;
        }
        if h >= from {
            out.push(h);
        }
        total += by;
    }
    out
}

pub(crate) fn year_start(hour: i32) -> bool {
    game_date(hour).is_some_and(|d| d.month == 1 && d.day == 1 && d.hour == 1)
}

pub fn label(step: Step, date: GameDate, with_year: bool, short: bool) -> String {
    let year = |y: i32| if short { short_year(y) } else { year_tick(y) };
    match step.unit {
        Unit::Year => year(date.year),
        Unit::Month if date.month == 1 => year(date.year),
        Unit::Month => month_tick(date.month, with_year.then_some(date.year)).unwrap_or_else(|| year(date.year)),
        Unit::Day if date.month == 1 && date.day == 1 => year(date.year),
        Unit::Day => day_tick(date, with_year),
        Unit::Hour => format_time(date.hour),
    }
}

fn names(step: Step, date: GameDate, with_year: bool) -> (Unit, bool) {
    match step.unit {
        Unit::Year => (Unit::Year, true),
        Unit::Month if date.month == 1 => (Unit::Year, true),
        Unit::Month => (Unit::Month, with_year),
        Unit::Day if date.month == 1 && date.day == 1 => (Unit::Year, true),
        Unit::Day => (Unit::Day, with_year),
        Unit::Hour => (Unit::Hour, false),
    }
}

pub fn widest(step: Step, short: bool, measure: impl Fn(&str) -> f32) -> f32 {
    let sample = GameDate { year: 1940, month: 9, day: 28, hour: 19 };
    let new_year = GameDate { month: 1, day: 1, hour: 1, ..sample };
    measure(&label(step, sample, false, short)).max(measure(&label(step, new_year, false, short)))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DateTick {
    pub hour: i32,
    pub label: Option<String>,
    pub major: bool,
    pub names: Option<Unit>,
    pub year: Option<i32>,
}

#[derive(Clone, Copy, Debug)]
pub struct Axis<'a> {
    pub from: i32,
    pub to: i32,
    pub width: f32,
    pub finest: Unit,
    pub short: bool,
    pub clear: &'a [(f32, f32)],
    pub chip: Option<Chip>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chip {
    pub span: (f32, f32),
    pub hour: i32,
}

pub fn hidden_by(chip: i32, tick: &DateTick) -> bool {
    tick.year.is_some() && !replaced(chip, tick)
}

fn replaced(chip: i32, tick: &DateTick) -> bool {
    let (Some(c), Some(d), Some(unit)) = (game_date(chip), game_date(tick.hour), tick.names) else { return false };
    match unit {
        Unit::Year => d.year == c.year,
        Unit::Month => d.year == c.year && d.month == c.month,
        Unit::Day | Unit::Hour => (d.year, d.month, d.day) == (c.year, c.month, c.day),
    }
}

fn named_years(ticks: &[DateTick]) -> usize {
    let mut years: Vec<i32> = ticks.iter().filter_map(|t| t.year).collect();
    years.sort();
    years.dedup();
    years.len()
}

fn spanned_years(axis: Axis<'_>) -> usize {
    match (game_date(axis.from), game_date(axis.to)) {
        (Some(a), Some(b)) => usize::try_from(b.year - a.year + 1).unwrap_or(1),
        _ => 1,
    }
}

pub(crate) fn label_step_for(axis: Axis<'_>, measure: &impl Fn(&str) -> f32, st: &DateAxisStyle) -> Step {
    let per_hour = f64::from(axis.width) / f64::from((axis.to - axis.from).max(1));
    label_step(per_hour, axis.finest, |s| widest(s, axis.short, measure), &ladder(st), st.tick_gap)
}

pub fn ticks_at(axis: Axis<'_>, step: Step, measure: &impl Fn(&str) -> f32, st: &DateAxisStyle) -> Vec<DateTick> {
    placed(axis, step, measure, st, false)
}

pub fn sliding_ticks_at(axis: Axis<'_>, step: Step, measure: &impl Fn(&str) -> f32, st: &DateAxisStyle) -> Vec<DateTick> {
    placed(axis, step, measure, st, true)
}

pub fn sliding_ticks(axis: Axis<'_>, measure: &impl Fn(&str) -> f32, st: &DateAxisStyle) -> Vec<DateTick> {
    sliding_ticks_at(axis, label_step_for(axis, measure, st), measure, st)
}

fn placed(axis: Axis<'_>, step: Step, measure: &impl Fn(&str) -> f32, st: &DateAxisStyle, sliding: bool) -> Vec<DateTick> {
    if axis.width <= 0.0 || axis.to <= axis.from {
        return Vec::new();
    }
    let per_hour = f64::from(axis.width) / f64::from(axis.to - axis.from);
    let all = ladder(st);
    let (from, to) = (f64::from(axis.from), f64::from(axis.to));
    let edge = from - 1.0 / per_hour;
    let mut labelled = boundaries(step, edge, to);
    let opening = game_date(from.ceil() as i32).and_then(|d| first_hour_of_month(d.year, 1)).map(f64::from).filter(|&h| h >= edge && h <= to);
    if let Some(h) = opening.filter(|h| step.unit == Unit::Year && !labelled.contains(h)) {
        labelled.insert(0, h);
    }
    let marks = mark_step(step, per_hour, &all, st.min_mark_spacing).map_or_else(Vec::new, |m| boundaries(m, from, to));
    let mut hours: Vec<i32> = labelled.iter().chain(&marks).map(|h| h.round() as i32).collect();
    hours.sort_unstable();
    hours.dedup();
    let labelled: Vec<i32> = labelled.iter().map(|h| h.round() as i32).collect();
    let x_of = |hour: i32| ((f64::from(hour) - from) * per_hour).max(0.0) as f32;
    let mut right = f32::NEG_INFINITY;
    let mut shown_year = None;
    hours
        .into_iter()
        .map(|hour| {
            let major = year_start(hour);
            let text = labelled.contains(&hour).then(|| game_date(hour)).flatten().and_then(|d| {
                let x = x_of(hour);
                let fits = |text: &String, limit: f32| {
                    let end = x + measure(text);
                    x >= right + st.tick_gap && end <= limit && !axis.clear.iter().any(|&(a, b)| end > a && x < b)
                };
                let next = labelled.iter().find(|&&h| h > hour).map_or(axis.width, |&h| (x_of(h) - st.tick_gap).min(axis.width));
                let dated = (!sliding && shown_year != Some(d.year)).then(|| (label(step, d, true, axis.short), true)).filter(|(text, _)| fits(text, next));
                let (text, with_year) = dated.or_else(|| Some((label(step, d, false, axis.short), false)).filter(|(text, _)| fits(text, axis.width)))?;
                right = x + measure(&text);
                shown_year = Some(d.year);
                Some((text, names(step, d, with_year), d.year))
            });
            let (unit, year) = (text.as_ref().map(|(_, (unit, _), _)| *unit), text.as_ref().and_then(|&(_, (_, named), year)| named.then_some(year)));
            DateTick { hour, label: text.map(|(text, ..)| text), major, names: unit, year }
        })
        .collect()
}

pub fn ticks(axis: Axis<'_>, measure: &impl Fn(&str) -> f32, st: &DateAxisStyle) -> Vec<DateTick> {
    let first = label_step_for(axis, measure, st);
    let Some(chip) = axis.chip else { return ticks_at(axis, first, measure, st) };
    let all = ladder(st);
    let finest = |short: bool| all.iter().position(|&s| s == label_step_for(Axis { short, ..axis }, measure, st)).unwrap_or(0);
    let wanted = spanned_years(axis).min(2);
    let shorts: &[bool] = if axis.short { &[true] } else { &[false, true] };
    let tried: Vec<(Axis<'_>, Step, bool, usize)> = shorts
        .iter()
        .flat_map(|&short| all[..=finest(short)].iter().rev().map(move |&step| (short, step)))
        .map(|(short, step)| {
            let shown = Axis { short, ..axis };
            let open = ticks_at(Axis { clear: &[], ..shown }, step, measure, st);
            let under = ticks_at(Axis { clear: std::slice::from_ref(&chip.span), ..shown }, step, measure, st);
            let hides = open.iter().filter(|t| t.year.is_some()).any(|t| under.iter().any(|u| u.hour == t.hour && u.label.is_none()) && !replaced(chip.hour, t));
            (shown, step, hides, named_years(&under))
        })
        .collect();
    let best = tried.iter().find(|&&(_, _, hides, years)| !hides && years >= wanted).or_else(|| tried.iter().find(|&&(_, _, _, years)| years >= wanted)).or_else(|| tried.iter().find(|&&(_, _, hides, _)| !hides));
    best.map_or_else(|| ticks_at(axis, first, measure, st), |&(shown, step, ..)| ticks_at(shown, step, measure, st))
}
