use scene_marks::motion::{Decimal, ticks};
use scene_style::TimeChartStyle;
use widget_core::{Ctx, Format, NumberFormat};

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

pub(crate) fn value_axis(data: Option<(f64, f64)>, rule: &AxisRule, format: &Format, small: bool, st: &TimeChartStyle) -> ValueAxis {
    let f = |v: Option<widget_core::Fixed>| v.map(widget_core::Fixed::approx_f64);
    let (min, max, full) = (f(rule.min), f(rule.max), f(rule.full));
    let fixed_count = if small { st.fixed_small_tick_count } else { st.fixed_tick_count };
    let free_count = if small { st.small_tick_count } else { st.wide_tick_count };
    let (lo, hi, count) = match (min, max, full, data) {
        (Some(lo), Some(hi), _, _) if hi > lo => (lo, hi, fixed_count),
        (None, None, Some(full), d) if full > 0.0 => (0.0, d.map_or(full, |d| d.1.max(full)), fixed_count),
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
    let single = data.filter(|d| d.0 == d.1 && min.is_none() && max.is_none() && full.is_none()).and_then(|d| widget_core::Fixed::from_f64(d.0).ok()).map(|v| Decimal { units: v.units(), scale: v.scale() });
    let zero = Decimal { units: 0, scale: 0 };
    let single = single.map(|v| if v.units != 0 && lo <= 0.0 && hi >= 0.0 { if v.units > 0 { vec![zero, v] } else { vec![v, zero] } } else { vec![v] });
    ValueAxis { lo, hi, ticks: single.unwrap_or_else(|| ticks(lo, hi, count, whole(format))) }
}

pub(crate) fn log_axis(data: Option<(f64, f64)>, rule: &AxisRule, format: &Format, small: bool, st: &TimeChartStyle) -> ValueAxis {
    let f = |v: Option<widget_core::Fixed>| v.map(widget_core::Fixed::approx_f64);
    let (min, max) = (f(rule.min).filter(|m| *m > 0.0), f(rule.max));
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

pub(crate) fn log_ticks(lo: f64, hi: f64, whole: bool, count: u32, steps: &[f32]) -> Vec<Decimal> {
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

pub type TimeTick = widget_core::date_axis::DateTick;

#[derive(Clone, Debug, Default)]
pub struct Measured {
    style: Option<scene_style::TypeStyle>,
    widths: Vec<(String, f32)>,
}

pub(crate) fn time_ticks(start: i32, end: i32, plot_w: f32, (sliding, chip): (bool, Option<widget_core::date_axis::Chip>), cx: &Ctx<'_>, carried: &Measured) -> (Vec<TimeTick>, Measured) {
    let font = cx.ty(cx.styles.time_chart.tick_font);
    let known = |s: &str| carried.widths.iter().find(|(text, _)| text == s).map(|&(_, w)| w).filter(|_| carried.style == Some(font));
    let widths = std::cell::RefCell::new(Vec::new());
    let measure = |s: &str| {
        if let Some(&(_, w)) = widths.borrow().iter().find(|(text, _)| text == s) {
            return w;
        }
        let w = known(s).unwrap_or_else(|| cx.text.width(s, &font));
        widths.borrow_mut().push((s.to_owned(), w));
        w
    };
    let axis = widget_core::date_axis::Axis { from: start, to: end, width: plot_w, finest: widget_core::date_axis::Unit::Day, short: false, clear: &[], chip };
    let ticks = if sliding { widget_core::date_axis::sliding_ticks(axis, &measure, &cx.styles.date_axis) } else { widget_core::date_axis::ticks(axis, &measure, &cx.styles.date_axis) };
    (ticks, Measured { style: Some(font), widths: widths.into_inner() })
}
