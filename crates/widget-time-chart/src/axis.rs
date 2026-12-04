use game_base::calendar::{GameDate, HOUR_EPOCH, HOURS_PER_DAY, MONTH_NAMES, engine_hour, game_date};
use scene_marks::motion::{Decimal, nice_step, ticks};
use scene_style::TimeChartStyle;
use widget_core::date::{day_tick, month_tick, year_tick};
use widget_core::{Format, NumberFormat};

use crate::model::AxisRule;

#[derive(Clone, Debug, PartialEq)]
pub struct ValueAxis {
    pub lo: f64,
    pub hi: f64,
    pub ticks: Vec<Decimal>,
}

pub fn whole(format: &Format) -> bool {
    matches!(format, Format::Integer) || matches!(format, Format::Number(NumberFormat { decimals: 0, .. }))
}

pub fn value_axis(data: Option<(f64, f64)>, rule: &AxisRule, format: &Format, small: bool, st: &TimeChartStyle) -> ValueAxis {
    let f = |v: Option<widget_core::Fixed>| v.map(widget_core::Fixed::approx_f64);
    let (min, max, full) = (f(rule.min), f(rule.max), f(rule.full));
    let (min, max) = held(min, max, data);
    let fixed_count = if small { st.fixed_small_tick_count } else { st.fixed_tick_count };
    let free_count = if small { st.small_tick_count } else { st.wide_tick_count };
    let (lo, hi, count) = match (min, max, full, data) {
        (Some(lo), Some(hi), _, _) if hi > lo => (lo, hi, fixed_count),
        (None, None, Some(full), d) if full > 0.0 => {
            let step = full / f64::from(st.full_axis_step_count.max(1));
            let top = d.map_or(0.0, |d| d.1);
            let hi = if top > full { (top / step).ceil() * step } else { full };
            (0.0, hi, fixed_count)
        }
        (_, _, _, Some((dlo, dhi))) => {
            let auto_lo = min.unwrap_or(dlo.min(0.0));
            let span = (dhi - auto_lo.min(0.0)).abs();
            let pad = if span > 0.0 { span * f64::from(st.pad_top_ratio) } else { 1.0 };
            let auto_hi = max.unwrap_or(dhi.max(0.0) + pad);
            let below = if auto_lo < 0.0 { (auto_lo.abs() * f64::from(st.pad_below_ratio)).max(1.0) } else { 0.0 };
            let lo = min.unwrap_or(auto_lo - below);
            (lo, if auto_hi > lo { auto_hi } else { lo + 1.0 }, free_count)
        }
        _ => {
            let lo = min.unwrap_or(0.0);
            let hi = max.unwrap_or(1.0);
            (lo, if hi > lo { hi } else { lo + 1.0 }, free_count)
        }
    };
    ValueAxis { lo, hi, ticks: ticks(lo, hi, count, whole(format)) }
}

fn held(min: Option<f64>, max: Option<f64>, data: Option<(f64, f64)>) -> (Option<f64>, Option<f64>) {
    match data {
        Some((lo, hi)) => (min.map(|m| m.min(lo)), max.map(|m| m.max(hi))),
        None => (min, max),
    }
}

pub fn log_axis(data: Option<(f64, f64)>, rule: &AxisRule, format: &Format, small: bool, st: &TimeChartStyle) -> ValueAxis {
    let f = |v: Option<widget_core::Fixed>| v.map(widget_core::Fixed::approx_f64);
    let (min, max) = held(f(rule.min).filter(|m| *m > 0.0), f(rule.max), data);
    let decade = decade();
    let (dlo, dhi) = data.filter(|d| d.0 > 0.0).unwrap_or((1.0, decade));
    let lo = min.filter(|m| *m > 0.0).unwrap_or(dlo);
    let hi = max.filter(|m| *m > lo).unwrap_or_else(|| (dhi * (1.0 + f64::from(st.pad_top_ratio))).max(lo * decade));
    let count = if small { st.small_tick_count } else { st.wide_tick_count };
    ValueAxis { lo: lo.log10(), hi: hi.log10(), ticks: log_ticks(lo, hi, whole(format), count, &st.log_step_ratios) }
}

fn decade() -> f64 {
    std::f64::consts::LN_10.exp()
}

fn power(m: i128, k: i32) -> Option<Decimal> {
    if k >= 0 {
        Some(Decimal { units: m.checked_mul((decade().round() as i128).checked_pow(k.unsigned_abs())?)?, scale: 0 })
    } else {
        Some(Decimal { units: m, scale: u8::try_from(k.unsigned_abs()).ok()? })
    }
}

pub fn log_ticks(lo: f64, hi: f64, whole: bool, count: u32, steps: &[f32]) -> Vec<Decimal> {
    if !(hi > lo && lo > 0.0) || !hi.is_finite() {
        return Vec::new();
    }
    let (first, last) = (lo.log10().floor() as i32, hi.log10().ceil() as i32);
    let at = |mantissas: &[i128], every: i32| -> Vec<Decimal> {
        (first..=last)
            .filter(|k| k.rem_euclid(every) == 0)
            .filter(|k| !whole || *k >= 0)
            .flat_map(|k| mantissas.iter().filter_map(move |m| power(*m, k)))
            .filter(|d| (lo..=hi).contains(&d.to_f64()))
            .collect()
    };
    let all: Vec<i128> = steps.iter().map(|s| s.round() as i128).filter(|m| *m > 0).collect();
    let count = usize::try_from(count.max(1)).unwrap_or(usize::MAX);
    let mut every = 1;
    let mut mantissas: &[i128] = &all;
    loop {
        let ticks = at(mantissas, every);
        if ticks.len() <= count || (mantissas.len() <= 1 && ticks.len() <= 1) {
            return ticks;
        }
        if mantissas.len() > 1 {
            mantissas = &all[..1];
        } else {
            every += 1;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeTick {
    pub hour: i32,
    pub label: Option<String>,
    pub major: bool,
}

fn day_of(hour: i32, per_day: i32) -> i32 {
    (hour - HOUR_EPOCH).div_euclid(per_day)
}

fn in_view(boundary: Option<i32>, start: i32, end: i32) -> Option<i32> {
    let b = boundary?;
    if b > end {
        return None;
    }
    if b >= start {
        return Some(b);
    }
    (day_of(b, HOURS_PER_DAY) == day_of(start, HOURS_PER_DAY)).then_some(start)
}

fn first_of_month(year: i32, month: u8) -> Option<i32> {
    engine_hour(GameDate { year, month, day: 1, hour: 1 })
}

fn step_from(list: &[f32], fits: impl Fn(i32) -> bool) -> Option<i32> {
    list.iter().map(|s| s.round() as i32).find(|&s| s > 0 && fits(s))
}

fn day_ticks(start: i32, end: i32, plot_w: f32, steps: &[f32], st: &TimeChartStyle) -> Vec<TimeTick> {
    let first = day_of(start, HOURS_PER_DAY);
    let last = day_of(end, HOURS_PER_DAY);
    let days = (f64::from(end - start) / f64::from(HOURS_PER_DAY)).max(1.0);
    let fit = ((plot_w / st.day_label_spacing).floor() as i32).max(1 + 1);
    let fallback = steps.last().map_or(1, |s| s.round() as i32).max(nice_step(days, fit.unsigned_abs(), true).map_or(days, Decimal::to_f64).ceil() as i32);
    let label_step = step_from(steps, |s| (days / f64::from(s)).ceil() <= f64::from(fit)).unwrap_or(fallback);
    let mark_step = step_from(steps, |s| s <= label_step && label_step % s == 0 && plot_w / (days / f64::from(s)).ceil() as f32 >= st.min_mark_spacing).unwrap_or(label_step);
    let mut out = Vec::new();
    let mut shown: Option<i32> = None;
    let mut day = first.div_euclid(mark_step) * mark_step;
    if day < first {
        day += mark_step;
    }
    while day <= last {
        if let Some(hour) = in_view(Some(HOUR_EPOCH + day * HOURS_PER_DAY), start, end) {
            let date = game_date(hour);
            let new_year = date.is_some_and(|d| d.month == 1 && d.day == 1);
            let label = (day % label_step == 0).then(|| match date {
                Some(d) if new_year => year_tick(d.year),
                Some(d) => {
                    let with_year = shown != Some(d.year);
                    shown = Some(d.year);
                    day_tick(d, with_year)
                }
                None => widget_core::date::format_day(hour),
            });
            if new_year {
                shown = date.map(|d| d.year);
            }
            out.push(TimeTick { hour, label, major: new_year || date.is_some_and(|d| d.day == 1) });
        }
        day += mark_step;
    }
    out
}

pub fn time_ticks(start: i32, end: i32, plot_w: f32, st: &TimeChartStyle) -> Vec<TimeTick> {
    if plot_w <= 0.0 || end <= start {
        return Vec::new();
    }
    let (Some(a), Some(z)) = (game_date(start), game_date(end)) else {
        return day_ticks(start, end, plot_w, &st.day_step_ratios, st);
    };
    let span_days = (end - start) / HOURS_PER_DAY;
    if span_days <= i32::try_from(st.day_axis_count).unwrap_or(i32::MAX) {
        return day_ticks(start, end, plot_w, &st.day_step_ratios, st);
    }
    let mut out = Vec::new();
    if span_days < i32::try_from(st.month_axis_count).unwrap_or(i32::MAX) {
        let quarter = u8::try_from(st.quarter_count.max(1)).unwrap_or(1);
        let months = u8::try_from(MONTH_NAMES.len()).unwrap_or(u8::MAX);
        let mut shown: Option<i32> = None;
        let (mut year, mut month) = (a.year, a.month);
        while (year, month) <= (z.year, z.month) {
            if let Some(hour) = in_view(first_of_month(year, month), start, end) {
                let major = month == 1;
                let label = if major {
                    Some(year_tick(year))
                } else if (month - 1) % quarter == 0 {
                    month_tick(month, (shown != Some(year)).then_some(year))
                } else {
                    None
                };
                if label.is_some() {
                    shown = Some(year);
                }
                out.push(TimeTick { hour, label, major });
            }
            month += 1;
            if month > months {
                month = 1;
                year += 1;
            }
        }
        if shown.is_none()
            && let Some(t) = out.first_mut()
            && let Some(d) = game_date(t.hour)
        {
            t.label = month_tick(d.month, Some(d.year));
        }
        return out;
    }
    let years = z.year - a.year + 1;
    let fit = ((plot_w / st.year_label_spacing).floor() as i32).max(1 + 1);
    let steps = &st.year_step_ratios;
    let mark = step_from(steps, |s| plot_w / (years as f32 / s as f32).ceil() >= st.min_mark_spacing).unwrap_or_else(|| steps.last().map_or(1, |s| s.round() as i32));
    let label = step_from(steps, |s| s % mark == 0 && (years as f32 / s as f32).ceil() as i32 <= fit).unwrap_or(mark);
    let mut year = a.year.div_euclid(mark) * mark;
    if year < a.year {
        year += mark;
    }
    while year <= z.year {
        if let Some(hour) = in_view(first_of_month(year, 1), start, end) {
            out.push(TimeTick { hour, label: (year % label == 0).then(|| year_tick(year)), major: true });
        }
        year += mark;
    }
    out
}
