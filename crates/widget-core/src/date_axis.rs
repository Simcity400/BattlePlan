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

    pub fn nests_in(self, coarser: Step) -> bool {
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

pub fn year_start(hour: i32) -> bool {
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
        Unit::Hour => format_time(date.hour.saturating_sub(1)),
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

pub fn label_step_for(axis: Axis<'_>, measure: &impl Fn(&str) -> f32, st: &DateAxisStyle) -> Step {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn style() -> DateAxisStyle {
        scene_style::FamilyStyles::at(scene_style::Scale::ONE).date_axis
    }

    fn hour(year: i32, month: u8, day: u8) -> i32 {
        crate::date::engine_hour(GameDate { year, month, day, hour: 1 }).expect("a date in the calendar")
    }

    #[test]
    fn equal_spans_at_equal_widths_get_the_same_width_aware_ticks_and_labels_start_at_their_tick() {
        let st = style();
        let measure = |s: &str| s.chars().count() as f32 * 6.5;
        let axis = |width: f32| Axis { from: hour(1939, 1, 1), to: hour(1939, 7, 1), width, finest: Unit::Day, short: false, clear: &[], chip: None };
        let wide: Vec<String> = ticks(axis(520.0), &measure, &st).into_iter().filter_map(|t| t.label).collect();
        assert_eq!(wide, ["1939", "Feb", "Mar", "Apr", "May", "Jun"], "six months at 520 px label every month, the year on January");
        let narrow: Vec<String> = ticks(axis(200.0), &measure, &st).into_iter().filter_map(|t| t.label).collect();
        assert_eq!(narrow, ["1939", "Apr"], "a narrow plot steps to quarters");
        let crowded = Axis { from: hour(1936, 3, 1), to: hour(1940, 12, 1), width: 340.0, finest: Unit::Day, short: false, clear: &[], chip: None };
        let labels: Vec<String> = ticks(crowded, &measure, &st).into_iter().filter_map(|t| t.label).collect();
        assert!(["1937", "1938", "1939", "1940"].iter().all(|y| labels.iter().any(|l| l == y)), "a first label's year never crowds out the next January: {labels:?}");
        for width in [120.0, 240.0, 520.0] {
            let campaign = Axis { from: hour(1936, 1, 1) + 11, to: hour(1942, 1, 4), width, finest: Unit::Day, short: false, clear: &[], chip: None };
            let first = ticks(campaign, &measure, &st).into_iter().find(|t| t.label.is_some()).map(|t| (t.hour, t.label));
            assert_eq!(first, Some((hour(1936, 1, 1), Some("1936".to_owned()))), "at {width} px a window opening hours after a year boundary, less than a pixel, still names its first year");
        }
        let window = |from: i32| Axis { from, to: from + 30 * HOURS_PER_DAY, width: 300.0, finest: Unit::Day, short: false, clear: &[], chip: None };
        let slid = |from: i32| -> Vec<(i32, String)> { sliding_ticks(window(from), &measure, &st).into_iter().filter_map(|t| Some((t.hour, t.label?))).collect() };
        let (a, b) = (slid(hour(1941, 12, 5)), slid(hour(1941, 12, 8)));
        let shared: Vec<&(i32, String)> = a.iter().filter(|x| b.iter().any(|y| y.0 == x.0)).collect();
        assert!(!shared.is_empty() && shared.iter().all(|x| b.contains(x)), "a sliding window keeps every tick it still holds, with the same words, as it moves: {a:?} then {b:?}");
        assert!(a.iter().all(|(h, l)| !l.contains("1941") || year_start(*h)), "and names a year only at its first day, not on whichever tick slid in first: {a:?}");
        let late = Axis { from: hour(1939, 2, 10), ..axis(520.0) };
        let first = ticks_at(late, Step::new(Unit::Month, 1), &measure, &st).into_iter().find_map(|t| t.label);
        assert_eq!(first.as_deref(), Some("Mar 1939"), "the first label of a year that is not January carries the year");
        let years = Axis { from: hour(1936, 1, 1), to: hour(1940, 6, 1), width: 520.0, finest: Unit::Day, short: false, clear: &[], chip: None };
        let t = ticks(years, &measure, &st);
        assert_eq!(t.iter().filter_map(|t| t.label.clone()).collect::<Vec<_>>(), ["1936", "Jul", "1937", "Jul", "1938", "Jul", "1939", "Jul", "1940"], "half years fit at 520 px");
        assert!(t.iter().any(|t| t.label.is_none() && !t.major), "finer marks sit between the labels");
        let month = Axis { from: hour(1940, 12, 3), to: hour(1941, 1, 2), width: 195.0, finest: Unit::Day, short: false, clear: &[], chip: None };
        let days: Vec<String> = ticks(month, &measure, &st).into_iter().filter_map(|t| t.label).collect();
        assert!(days.iter().any(|d| d.contains("Dec")), "a month at 195 px keeps its day labels: {days:?}");
    }

    #[test]
    fn a_time_axis_names_two_years_at_every_width_and_its_date_chip_hides_no_year_but_its_own() {
        let st = style();
        let measure = |s: &str| s.chars().count() as f32 * 6.5;
        let (from, to) = (hour(1936, 1, 1) + 11, hour(1942, 1, 4));
        for width in (90..=640).step_by(10).map(|w| w as f32) {
            let chip = Chip { span: (width - 40.0, width + 40.0), hour: to };
            let axis = Axis { from, to, width, finest: Unit::Day, short: false, clear: &[], chip: Some(chip) };
            let per_hour = f64::from(width) / f64::from(to - from);
            let x = |hour: i32| ((f64::from(hour) - f64::from(from)) * per_hour) as f32;
            let labelled: Vec<(i32, String, Option<i32>)> = ticks(axis, &measure, &st).into_iter().filter_map(|t| Some((t.hour, t.label?, t.year))).collect();
            let under = |(hour, label, _): &(i32, String, Option<i32>)| x(*hour) < chip.span.1 && x(*hour) + measure(label) > chip.span.0;
            let shown: Vec<&(i32, String, Option<i32>)> = labelled.iter().filter(|t| !under(t)).collect();
            let years = shown.iter().filter(|(.., year)| year.is_some()).count();
            assert!(years >= 2, "at {width} px the axis names at least two years beside its chip: {shown:?}");
            if width >= 200.0 {
                for t in labelled.iter().filter(|t| under(t)) {
                    assert!(t.2.is_none_or(|y| y == 1942), "at {width} px the chip hides {:?}, a year it does not name", t.1);
                }
            }
        }
    }

    #[test]
    fn the_ladder_nests_each_step_in_its_parent() {
        let all = ladder(&style());
        assert_eq!(Step::new(Unit::Month, 3).parent(&all), Some(Step::new(Unit::Year, 1)));
        assert_eq!(Step::new(Unit::Hour, 6).parent(&all), Some(Step::new(Unit::Day, 1)));
        assert_eq!(Step::new(Unit::Day, 7).parent(&all), None, "a week does not nest in a month");
        assert_eq!(boundaries(Step::new(Unit::Month, 3), f64::from(hour(1939, 2, 1)), f64::from(hour(1940, 1, 1))).len(), 4);
    }

    #[test]
    fn day_steps_restart_on_each_first_of_the_month_and_never_crowd_the_next_one() {
        let day = |h: f64| game_date(h as i32).map(|d| (d.month, d.day)).unwrap();
        let three = boundaries(Step::new(Unit::Day, 3), f64::from(hour(1941, 12, 20)), f64::from(hour(1942, 1, 9)));
        assert_eq!(three.iter().map(|&h| day(h)).collect::<Vec<_>>(), [(12, 22), (12, 25), (12, 28), (1, 1), (1, 4), (1, 7)], "1 Jan is a tick, and 31 Dec, a day before it, is not");
        for (step, first, last) in [(2, hour(1939, 1, 1), hour(1940, 1, 1)), (3, hour(1939, 1, 1), hour(1940, 1, 1)), (5, hour(1939, 1, 1), hour(1940, 1, 1)), (7, hour(1939, 1, 1), hour(1940, 1, 1)), (14, hour(1939, 1, 1), hour(1940, 1, 1))] {
            let marks = boundaries(Step::new(Unit::Day, step), f64::from(first), f64::from(last));
            let days = |a: f64, b: f64| ((b - a) / f64::from(HOURS_PER_DAY)).round() as i32;
            assert!(marks.windows(2).all(|w| (step..2 * step).contains(&days(w[0], w[1]))), "every {step} days, never closer, and less than two steps across a month's end");
            assert!((1..=12).all(|m| marks.contains(&f64::from(hour(1939, m, 1)))), "each first of the month is a tick for {step}-day steps");
        }
    }
}
