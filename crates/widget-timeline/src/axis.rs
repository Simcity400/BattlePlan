use game_base::calendar::{DAYS_PER_YEAR, HOURS_PER_DAY, MONTH_NAMES, first_hour_of_month, game_date};
use widget_core::Ctx;
use widget_core::date::{short_month, year_tick};

use crate::window::{Scale, Span, x_of};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tick {
    pub hour: i32,
    pub text: String,
    pub year: bool,
    pub labelled: bool,
}

fn months_in_year() -> i32 {
    i32::try_from(MONTH_NAMES.len()).unwrap_or(i32::MAX)
}

fn month_hours() -> f64 {
    f64::from(HOURS_PER_DAY * DAYS_PER_YEAR) / f64::from(months_in_year())
}

pub fn step_for(span: Span, scale: Scale, short: bool, cx: &Ctx<'_>) -> i32 {
    let sample = game_date(span.start).map_or(0, |d| d.year);
    let st = &cx.styles.timeline;
    let font = cx.ty(st.tick_font);
    let year = if short { widget_core::date::short_year(sample) } else { year_tick(sample) };
    let year_w = cx.text.width(&year, &font);
    let month_w = MONTH_NAMES.iter().enumerate().map(|(m, _)| cx.text.width(short_month(u8::try_from(m + 1).unwrap_or(1)), &font)).fold(0.0f32, f32::max);
    let years = f64::from(span.hours()) / (month_hours() * f64::from(months_in_year()));
    let quarter = i32::try_from(st.quarter_months_count).unwrap_or(i32::MAX);
    let floor = if years < f64::from(st.quarters_below_years_count) { quarter } else { months_in_year() };
    let steps: Vec<f32> = st.month_steps.iter().copied().filter(|&s| s as i32 >= floor).collect();
    for &s in &steps {
        let months = s as i32;
        let w = if months >= months_in_year() { year_w } else { month_w.max(year_w) };
        if scale.px_at_least(f64::from(months) * month_hours()) >= f64::from(w + st.tick_gap) {
            return months.max(1);
        }
    }
    steps.last().map_or(1, |&s| (s as i32).max(1))
}

pub fn ticks(span: Span, step: i32, plot: (f32, f32), short: bool, cx: &Ctx<'_>) -> Vec<Tick> {
    let st = &cx.styles.timeline;
    let Some(date) = game_date(span.start) else { return Vec::new() };
    let step = step.max(1);
    let per_year = months_in_year();
    let mut total = date.year * per_year + i32::from(date.month) - 1;
    let rem = total.rem_euclid(step);
    if rem != 0 {
        total += step - rem;
    }
    let font = cx.ty(st.tick_font);
    let mut out = Vec::new();
    let mut right = f32::NEG_INFINITY;
    loop {
        let year = total.div_euclid(per_year);
        let month = u8::try_from(total.rem_euclid(per_year) + 1).unwrap_or(1);
        let Some(hour) = first_hour_of_month(year, month) else { break };
        if hour >= span.end {
            break;
        }
        if hour >= span.start {
            let first = month == 1;
            let text = match (first, short) {
                (true, true) => widget_core::date::short_year(year),
                (true, false) => year_tick(year),
                (false, _) => short_month(month).to_owned(),
            };
            let x = x_of(span, plot, hour);
            let w = cx.text.width(&text, &font);
            let labelled = x >= plot.0 && x + w <= plot.1 && x >= right + st.tick_gap;
            if labelled {
                right = x + w;
            }
            out.push(Tick { hour, text, year: first, labelled });
        }
        total += step;
    }
    out
}
