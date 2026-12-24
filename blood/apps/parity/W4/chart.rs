use crate::drive::{Made, Next, drive};
use crate::fit::a_name;
use crate::given::{Given, arc, reason};
use crate::marks::an_art;
use crate::p::Draws;
use std::sync::Arc;
use widget_core::drill::Sibling;
use widget_core::legend_at::LegendAt;
use widget_core::model::series::{Exact, Summary, flag};
use widget_core::model::{Paint, RowKey};
use widget_core::tooltip::SampleCount;
use widget_core::value::Text;
use widget_core::{Art, Fixed, Format, TextValue, Value};
use widget_time_chart::{ChartState, Darkness, Form, RangeBand, Role, Span, Threshold, TimeChart, TimeChartBuilder, TimeChartModel, Who};

type Readings = Vec<(i32, Value)>;
#[derive(Clone)]
struct Held {
    shift: u32,
    first: i32,
    sums: Vec<Summary>,
    exact: Option<Vec<(i64, i64)>>,
    enter: Option<(i32, Value)>,
}
#[derive(Clone)]
struct Line {
    key: String,
    name: TextValue,
    paint: Paint,
    art: Option<Art>,
    role: Role,
    readings: Readings,
    window: Option<Held>,
}
#[derive(Clone)]
struct Dark {
    first: i32,
    last: Option<i32>,
    kind: Darkness,
}
#[derive(Clone)]
struct Sign {
    key: String,
    hour: i32,
    title: TextValue,
    detail: Option<TextValue>,
    art: Option<Art>,
    paint: Option<Paint>,
}
#[derive(Clone, Copy, Default)]
struct Flags {
    balance: bool,
    steps: bool,
    end_labels: bool,
    log: bool,
    legend: bool,
    area: bool,
    split: bool,
    emphasis: bool,
    ruled: bool,
    soft: bool,
}
#[derive(Clone)]
pub struct Draft {
    history: u64,
    origin: i32,
    hour: i32,
    form: Form,
    measure: String,
    format: Format,
    scale: u8,
    unit: Option<&'static str>,
    flags: Flags,
    trailing: Option<u32>,
    min: Option<Fixed>,
    max: Option<Fixed>,
    full: Option<Fixed>,
    followed: Option<String>,
    first: Option<i32>,
    partly: Vec<(i32, i32)>,
    empty: Option<&'static str>,
    bands: Vec<(Fixed, Fixed, Option<&'static str>, Option<Paint>)>,
    thresholds: Vec<(Fixed, Option<&'static str>, Option<Paint>)>,
    facts: Vec<(&'static str, Format)>,
    fact_readings: Vec<(Option<usize>, usize, Readings)>,
    sampled: bool,
    months: Option<(bool, bool, Option<(i32, i32)>)>,
    placed: LegendAt,
    hidden: Vec<String>,
    point: bool,
    headline: bool,
    lines: Vec<Line>,
    signs: Vec<Sign>,
    gaps: Vec<Dark>,
    sign_gaps: Vec<Dark>,
}
static SAMPLE: SampleCount = SampleCount { label: "Sample", singular: "Division", plural: "Divisions" };

fn fixed(units: i64, scale: u8) -> Fixed {
    Fixed::new(i128::from(units), scale).unwrap()
}
fn plain(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason("blank")), TextValue::Known)
}
fn a_text(d: &mut Draws, words: &str) -> TextValue {
    match d.below(16) {
        0 => TextValue::NotRecorded(reason("no name")),
        1 => TextValue::NotApplicable(reason("none")),
        2 => TextValue::Pending(reason("soon")),
        _ => plain(words),
    }
}
fn a_paint(d: &mut Draws) -> Paint {
    if d.one_in(2) { Paint::Series(d.below(9) as u8) } else { Paint::rgb([d.below(256) as u8, d.below(256) as u8, d.below(256) as u8]) }
}
fn a_format(d: &mut Draws) -> Format {
    match d.below(6) {
        0..=2 => Format::Integer,
        3 => Format::Decimal1,
        4 => Format::Amount,
        _ => Format::Number(widget_core::format::NumberFormat { decimals: d.below(3) as u8, fixed: d.one_in(2), signed: d.one_in(4), percent: widget_core::format::Percent::No, unit: d.one_in(3).then(|| arc("km")) }),
    }
}
fn is_dark(gaps: &[Dark], hour: i32) -> bool {
    gaps.iter().any(|g| g.first <= hour && g.last.is_none_or(|l| hour <= l))
}
fn a_value(d: &mut Draws, x: Fixed) -> Value {
    match d.below(40) {
        0 => Value::NotRecorded(reason("lost")),
        1 | 2 => Value::NotApplicable(reason("It ended.")),
        3 => Value::Pending(reason("later")),
        4 => Value::Partial { value: x, reason: reason("some"), bound: widget_core::Bound::AtLeast },
        5 => Value::Partial { value: x, reason: reason("half"), bound: widget_core::Bound::Partial },
        _ => Value::known(x),
    }
}
struct Walk {
    units: i64,
    most: i64,
    least: i64,
}
impl Walk {
    fn new(d: &mut Draws, most: i64, least: i64) -> Walk {
        Walk { units: least + d.below((most - least + 1) as u64) as i64, most, least }
    }
    fn next(&mut self, d: &mut Draws) -> i64 {
        let reach = (self.most / 12).max(1);
        match d.below(12) {
            0 => self.units = 0,
            1 => self.units = self.least + d.below((self.most - self.least + 1) as u64) as i64,
            _ => self.units += d.below((2 * reach + 1) as u64) as i64 - reach,
        }
        self.units = self.units.clamp(self.least, self.most);
        self.units
    }
}
fn readings(d: &mut Draws, (from, until): (i32, i32), count: u64, walk: &mut Walk, scale: u8, gaps: &[Dark], partly: &[(i32, i32)]) -> Readings {
    let span = (i64::from(until) - i64::from(from) + 1) as u64;
    let mut hours: Vec<i32> = (0..count).map(|_| from + d.below(span) as i32).collect();
    hours.sort_unstable();
    hours.dedup();
    let mut out = Vec::new();
    for hour in hours {
        let x = fixed(walk.next(d), scale);
        let value = a_value(d, x);
        if partly.iter().any(|&(a, z)| a <= hour && hour <= z) || value.measured().is_some() && is_dark(gaps, hour) {
            continue;
        }
        out.push((hour, value));
    }
    out
}
fn a_window(d: &mut Draws, origin: i32, covered: u64, shift: u32, steps: u64, walk: &mut Walk, scale: u8) -> Held {
    let mut sums = Vec::new();
    let mut ends = Vec::new();
    for _ in 0..steps {
        let mut sum = Summary::EMPTY;
        let mut extent: Option<(i64, i64)> = None;
        for _ in 0..3 {
            let units = walk.next(d);
            let y = fixed(units, scale).plotted();
            let brk = flag::BREAK_BEFORE | flag::BREAK_AFTER;
            let own = match d.below(20) {
                0 => Summary { flags: flag::MISSING | brk, ..Summary::EMPTY },
                1 => Summary { flags: flag::ABSENT | brk, ..Summary::EMPTY },
                2 => Summary { first: y, last: y, partial_min: y, partial_max: y, flags: flag::VALUE | flag::PARTIAL, ..Summary::EMPTY },
                _ => Summary { first: y, last: y, min: y, max: y, flags: flag::VALUE | flag::EXACT, ..Summary::EMPTY },
            };
            if own.has_value() {
                extent = Some(extent.map_or((units, units), |(a, z)| (a.min(units), z.max(units))));
            }
            sum = sum.then(own);
        }
        sums.push(sum);
        ends.push(extent.unwrap_or((0, 0)));
    }
    let end = origin + (steps << shift) as i32;
    assert!((steps << shift) <= covered);
    let enter = d.one_in(2).then(|| (end - 1, a_value(d, fixed(walk.units, scale))));
    Held { shift, first: origin, sums, exact: d.one_in(2).then_some(ends), enter }
}

pub fn a_draft(d: &mut Draws, hour: i32, history: u64) -> Draft {
    let form = [Form::Lines, Form::Lines, Form::Stacked, Form::Share][d.below(4) as usize];
    let months = (form == Form::Stacked && d.one_in(2)).then(|| (d.one_in(2), d.one_in(2), None));
    let split = form == Form::Lines && d.one_in(6);
    let hours: i32 = if months.is_some() { [2000, 9000, 30_000, 70_000][d.below(4) as usize] } else { [0, 5, 60, 700, 9000, 70_000][d.below(6) as usize] };
    let hours = hours + d.below(1 + hours as u64 / 3) as i32;
    let origin = hour - hours;
    let covered = hours as u64 + 1;
    let is_share_format = form == Form::Share && d.one_in(4);
    let format = if is_share_format { Format::Share } else { a_format(d) };
    let scale = if is_share_format { 3 } else { d.below(3) as u8 };
    let most = if is_share_format { 1000 } else { [9, 500, 60_000, 4_000_000][d.below(4) as usize] };
    let least = if form == Form::Lines && !split && d.one_in(3) || form == Form::Stacked && d.one_in(5) { -most / 2 } else { 0 };
    let mut gaps = Vec::new();
    let mut partly = Vec::new();
    let has_window = months.is_none() && !split && covered > 200 && d.one_in(8);
    if hours > 40 && !d.one_in(3) {
        let mut at = origin + d.below(hours as u64 / 2) as i32;
        for _ in 0..d.below(4) {
            let last = at + d.below(hours as u64 / 6 + 1) as i32;
            if last >= hour {
                gaps.push(Dark { first: at, last: d.one_in(2).then_some(hour), kind: Darkness::Gap });
                break;
            }
            gaps.push(Dark { first: at, last: Some(last), kind: [Darkness::Gap, Darkness::Gap, Darkness::Varies, Darkness::Blind, Darkness::Load][d.below(5) as usize] });
            at = last + 1 + d.below(hours as u64 / 4 + 1) as i32;
            if at >= hour {
                break;
            }
        }
        if d.one_in(6) {
            let a = origin + d.below(hours as u64) as i32;
            partly.push((a, (a + d.below(hours as u64 / 5 + 1) as i32).min(hour)));
        }
    }
    let shift = 2 + d.below(4) as u32;
    let steps = if has_window { 1 + d.below((covered >> shift).min(400)) } else { 0 };
    let from = origin + (steps << shift) as i32;
    let count = 1 + d.below(if d.one_in(5) { 12 } else { 6 });
    let mut lines: Vec<Line> = Vec::new();
    let paired = form == Form::Lines && !split && d.one_in(5);
    let flagged = d.one_in(3);
    let iconed = d.one_in(5);
    let ended = [" \u{b7} Army", " \u{b7} Need"];
    for i in 0..count {
        let key = format!("L{i}");
        let role = if paired && i % 2 == 1 { [Role::Comparison, Role::Ceiling][d.below(2) as usize] } else { match d.below(14) { 0 => Role::Tail, 1 if form != Form::Lines => Role::Ceiling, _ => Role::Primary } };
        let base = a_name(d);
        let mut name = a_text(d, &base);
        let mut paint = a_paint(d);
        let mut art = if flagged && !d.one_in(6) { Some(Art::new(&format!("asset:/flag-chain/1/p{}", d.below(11)), "FLG")) } else if iconed { Some(an_art(d)) } else { None };
        if role != Role::Primary && role != Role::Tail && i > 0 && !d.one_in(4) {
            paint = lines[i as usize - 1].paint;
            art = lines[i as usize - 1].art.clone();
        }
        if paired && !d.one_in(8) {
            name = plain(&format!("{base}{}", ended[usize::from(role != Role::Primary)]));
        }
        let amount = [1, 2, 6, 30, 200, 900][d.below(6) as usize];
        let mut walk = Walk::new(d, most, least);
        let window = has_window.then(|| a_window(d, origin, covered, shift, steps, &mut walk, scale));
        let begin = if d.one_in(4) && from < hour { from + d.below((hour - from) as u64) as i32 } else { from };
        let mut own = if begin > hour { Vec::new() } else { readings(d, (begin, hour), amount, &mut walk, scale, &gaps, &partly) };
        if !d.one_in(4) && begin <= hour && !own.iter().any(|r| r.0 == begin) && !is_dark(&gaps, begin) && !partly.iter().any(|&(a, z)| a <= begin && begin <= z) {
            own.insert(0, (begin, Value::known(fixed(walk.next(d), scale))));
        }
        lines.push(Line { key: key.clone(), name, paint, art, role: if split { Role::Primary } else { role }, readings: own, window });
        if split {
            for j in 0..d.below(5) {
                let mut walk = Walk::new(d, most / 2 + 1, 0);
                lines.push(Line { key: format!("{key}.{j}"), name: plain(&format!("Part {}", d.below(9))), paint: a_paint(d), art: None, role: Role::Part, readings: readings(d, (origin, hour), amount, &mut walk, scale, &gaps, &partly), window: None });
            }
        }
    }
    let mut signs = Vec::new();
    if months.is_none() && d.one_in(3) {
        let art = d.one_in(2);
        for i in 0..d.below(9) {
            let title = a_name(d);
            signs.push(Sign {
                key: format!("M{i}"),
                hour: origin + d.below(covered) as i32,
                title: a_text(d, &title),
                detail: d.one_in(3).then(|| a_text(d, "Detail")),
                art: (art && !d.one_in(4)).then(|| an_art(d)),
                paint: d.one_in(3).then(|| a_paint(d)),
            });
        }
    }
    let sign_gaps = if months.is_none() && hours > 40 && d.one_in(8) { vec![Dark { first: origin + d.below(hours as u64) as i32, last: None, kind: Darkness::Gap }] } else { Vec::new() };
    let facts: Vec<(&'static str, Format)> = if d.one_in(3) { vec![("Sample", Format::Integer), ("Other fact", a_format(d))] } else { Vec::new() };
    let mut fact_readings = Vec::new();
    if !facts.is_empty() {
        for at in std::iter::once(None).chain((0..lines.len()).map(Some)) {
            for k in 0..facts.len() {
                if d.one_in(3) {
                    continue;
                }
                let mut walk = Walk::new(d, 30, 0);
                fact_readings.push((at, k, readings(d, (origin, hour), 5, &mut walk, 0, &[], &[])));
            }
        }
    }
    let some = |d: &mut Draws, most: i64| fixed(d.below(most as u64) as i64, scale);
    let bands = if form == Form::Lines && d.one_in(8) { (0..1 + d.below(3)).map(|i| (some(d, most), some(d, most), [Some("Low"), Some("Fair"), None][i as usize % 3], d.one_in(2).then(|| a_paint(d)))).collect() } else { Vec::new() };
    let thresholds = if d.one_in(8) { (0..1 + d.below(2)).map(|_| (some(d, most), d.one_in(2).then_some("Limit"), d.one_in(2).then(|| a_paint(d)))).collect() } else { Vec::new() };
    let hidden = lines.iter().filter(|_| d.one_in(9)).map(|l| l.key.clone()).chain(d.one_in(9).then(|| "Part 1".to_owned())).collect();
    let followed = d.one_in(3).then(|| lines[d.below(lines.len() as u64) as usize].key.clone());
    Draft {
        history,
        origin,
        hour,
        form,
        measure: ["Losses (Men)", "Fuel", "Steel"][d.below(3) as usize].to_owned(),
        format,
        scale,
        unit: [None, Some("(Men)"), Some("Men")][d.below(3) as usize],
        flags: Flags { balance: d.one_in(6), steps: months.is_some() || d.one_in(3), end_labels: months.is_none() && !d.one_in(4), log: form == Form::Lines && d.one_in(5), legend: months.is_some() || d.one_in(3), area: form == Form::Lines && d.one_in(5), split, emphasis: !d.one_in(5), ruled: months.is_none() && d.one_in(3), soft: d.one_in(6) },
        trailing: (months.is_none() && d.one_in(5)).then(|| [24, 700, 9000][d.below(3) as usize]),
        min: d.one_in(12).then(|| some(d, most)),
        max: d.one_in(12).then(|| some(d, most)),
        full: if form == Form::Share { Some(Fixed::integer(1)) } else { None },
        followed,
        first: (hours > 20 && d.one_in(8)).then(|| origin + d.below(hours as u64) as i32),
        partly,
        empty: d.one_in(4).then_some("Nothing here"),
        bands,
        thresholds,
        facts,
        fact_readings,
        sampled: d.one_in(2),
        months,
        placed: [LegendAt::Top, LegendAt::Top, LegendAt::Bottom, LegendAt::Side][d.below(4) as usize],
        hidden,
        point: d.one_in(3),
        headline: d.one_in(4),
        lines,
        signs,
        gaps,
        sign_gaps,
    }
}
fn extended(d: &mut Draws, draft: &Draft, more: i32) -> Draft {
    let mut out = draft.clone();
    let from = draft.hour + 1;
    out.hour = draft.hour + more;
    if let Some(last) = out.gaps.last_mut()
        && last.last.is_none()
        && d.one_in(2)
    {
        last.last = Some(draft.hour);
    }
    let gaps = out.gaps.clone();
    let scale = out.scale;
    for line in &mut out.lines {
        if d.one_in(2) {
            continue;
        }
        let last = line.readings.iter().rev().find_map(|r| r.1.measured()).map_or(0, |x| i64::try_from(x.units()).unwrap());
        let mut walk = Walk { units: last, most: last.abs().max(9), least: last.min(0) };
        line.readings.extend(readings(d, (from, out.hour), 1, &mut walk, scale, &gaps, &[]));
    }
    out
}

pub fn build(draft: &Draft) -> TimeChartModel {
    let mut b = match draft.form {
        Form::Lines => TimeChartBuilder::lines(draft.origin, draft.hour, &draft.measure, draft.format.clone()),
        Form::Stacked => TimeChartBuilder::stacked(draft.origin, draft.hour, &draft.measure, draft.format.clone()),
        Form::Share => TimeChartBuilder::share(draft.origin, draft.hour, &draft.measure, draft.format.clone()),
    };
    if let Some((fold, yearly, quiet)) = draft.months {
        b.months(fold);
        b.by_year(yearly);
        if let Some((a, z)) = quiet {
            b.quiet_months(a, z);
        }
    }
    let f = draft.flags;
    if f.balance {
        b.balance();
    }
    if f.steps {
        b.step();
    }
    if f.area {
        b.area();
    }
    if f.ruled {
        b.ruled();
    }
    if f.soft {
        b.soft();
    }
    b.end_labels(f.end_labels).log(f.log).legend(f.legend).split(f.split).emphasis(f.emphasis);
    if let Some(hours) = draft.trailing {
        b.window(Span::Trailing { hours });
    }
    if let Some(x) = draft.unit {
        b.unit(x);
    }
    if let Some(x) = draft.min {
        b.min(x);
    }
    if let Some(x) = draft.max {
        b.max(x);
    }
    if let Some(x) = &draft.followed {
        b.follow(x);
    }
    if let Some(x) = draft.first {
        b.first(x);
    }
    for &(a, z) in &draft.partly {
        b.partly(a, z);
    }
    if let Some(x) = draft.empty {
        b.empty(x);
    }
    for (min, max, label, paint) in &draft.bands {
        b.band(RangeBand { min: *min, max: *max, label: label.map(arc), paint: *paint });
    }
    for (value, label, paint) in &draft.thresholds {
        b.threshold(Threshold { value: *value, label: label.map(arc), paint: *paint });
    }
    if draft.sampled {
        b.sample(&SAMPLE);
    }
    b.placed(draft.placed);
    b.hidden(&draft.hidden.iter().map(|x| Arc::from(x.as_str())).collect::<Vec<Arc<str>>>());
    if draft.point {
        b.point(Sibling::new("other-view", &[("a", "b")]));
    }
    for line in &draft.lines {
        let who = Who { name: line.name.clone(), paint: line.paint, art: line.art.clone(), role: line.role };
        let mut own = b.line(&line.key, who);
        if let Some(w) = &line.window {
            own = own.window(w.shift, w.first, w.sums.clone(), w.exact.clone().map(|units| Exact::new(draft.scale, units)), w.enter.clone());
        }
        let _ = own.readings(line.readings.iter().cloned());
    }
    for &(at, k, ref readings) in &draft.fact_readings {
        let (label, format) = &draft.facts[k];
        match at {
            None => b.fact(label, format.clone(), readings.iter().cloned()),
            Some(i) => b.line_fact(&draft.lines[i].key, label, format.clone(), readings.iter().cloned()),
        };
    }
    for gap in &draft.gaps {
        b.gap(gap.first, gap.last, gap.kind, "The recorder was off.");
    }
    for gap in &draft.sign_gaps {
        b.marker_gap(gap.first, gap.last, gap.kind, "The recorder was off.");
    }
    for sign in &draft.signs {
        let mut own = b.marker_value(&sign.key, sign.hour, sign.title.clone());
        if let Some(x) = &sign.detail {
            own = own.detail_value(x.clone());
        }
        if let Some(x) = &sign.art {
            own = own.art(x.clone());
        }
        if let Some(x) = sign.paint {
            let _ = own.paint(x);
        }
    }
    let mut model = (*b.build().unwrap()).clone();
    if draft.headline {
        model.spec.0.headline_fact = model.spec.0.facts.first().map(|f| f.label.clone());
    }
    model
}
pub fn facts_in_order(model: &TimeChartModel) -> Vec<String> {
    model.spec().facts.iter().map(|f| f.label.to_string()).collect()
}

fn put_readings(g: &mut Given, readings: &Readings) {
    g.all(readings.iter(), |g, (hour, value)| {
        g.int(*hour);
        g.value(value);
    });
}
fn put_dark(g: &mut Given, spans: &[Dark]) {
    g.all(spans.iter(), |g, s| {
        g.int(s.first);
        g.maybe(s.last, |g, x| g.int(x));
        g.word(&format!("{:?}", s.kind));
    });
}
pub fn put(draft: &Draft, model: &TimeChartModel, g: &mut Given) {
    g.int(draft.history);
    g.int(draft.origin);
    g.int(draft.hour);
    g.word(&format!("{:?}", draft.form));
    g.word(&draft.measure);
    g.format(&draft.format);
    g.text_of(draft.unit);
    let f = draft.flags;
    for on in [f.balance, f.steps, f.end_labels, f.log, f.legend, f.area, f.split, f.emphasis, f.ruled, f.soft] {
        g.flag(on);
    }
    g.maybe(draft.trailing, |g, x| g.int(x));
    for x in [draft.min, draft.max, draft.full] {
        g.maybe(x, Given::fixed);
    }
    g.text_of(draft.followed.as_deref());
    g.maybe(draft.first, |g, x| g.int(x));
    g.all(draft.partly.iter(), |g, x| { g.int(x.0); g.int(x.1) });
    g.text_of(draft.empty);
    g.all(draft.bands.iter(), |g, x| { g.fixed(x.0); g.fixed(x.1); g.text_of(x.2); g.maybe(x.3, Given::paint) });
    g.all(draft.thresholds.iter(), |g, x| { g.fixed(x.0); g.text_of(x.1); g.maybe(x.2, Given::paint) });
    let specs = &model.spec().facts;
    g.all(specs.iter(), |g, x| { g.word(&x.label); g.format(&x.format) });
    g.flag(draft.sampled);
    g.maybe(draft.months, |g, (fold, yearly, quiet)| { g.flag(fold); g.flag(yearly); g.maybe(quiet, |g, x| { g.int(x.0); g.int(x.1) }) });
    g.word(match draft.placed { LegendAt::Top => "top", LegendAt::Bottom => "bottom", LegendAt::Side => "side" });
    g.all(draft.hidden.iter(), |g, x| g.word(x));
    g.flag(draft.point);
    g.text_of(model.spec().headline_fact.as_deref());
    g.all(draft.lines.iter(), |g, line| {
        g.word(&line.key);
        g.name(&line.name);
        g.paint(line.paint);
        g.maybe(line.art.as_ref(), Given::art);
        g.word(&format!("{:?}", line.role));
        put_readings(g, &line.readings);
        g.maybe(line.window.as_ref(), |g, w| {
            g.int(w.shift);
            g.int(w.first);
            g.all(w.sums.iter(), |g, s| {
                for x in [s.first, s.last, s.min, s.max, s.partial_min, s.partial_max] {
                    g.float(x);
                }
                g.int(s.flags);
            });
            g.maybe(w.exact.as_ref(), |g, units| { g.int(draft.scale); g.all(units.iter(), |g, x| { g.int(x.0); g.int(x.1) }) });
            g.maybe(w.enter.as_ref(), |g, (hour, value)| { g.int(*hour); g.value(value) });
        });
    });
    g.all(draft.fact_readings.iter(), |g, (at, k, readings)| {
        g.maybe(*at, |g, x| g.len(x));
        let label = draft.facts[*k].0;
        g.len(specs.iter().position(|s| &*s.label == label).unwrap());
        put_readings(g, readings);
    });
    put_dark(g, &draft.gaps);
    put_dark(g, &draft.sign_gaps);
    g.all(draft.signs.iter(), |g, x| {
        g.word(&x.key);
        g.int(x.hour);
        g.name(&x.title);
        g.maybe(x.detail.as_ref(), Given::name);
        g.maybe(x.art.as_ref(), Given::art);
        g.maybe(x.paint, Given::paint);
    });
}

impl Made for TimeChart {
    type Draft = Draft;
    fn make(d: &mut Draws, hour: i32, number: u64) -> Draft {
        a_draft(d, hour, number)
    }
    fn go_on(d: &mut Draws, draft: &Draft, more: i32) -> Draft {
        extended(d, draft, more)
    }
    fn hour_of(draft: &Draft) -> i32 {
        draft.hour
    }
    fn build(draft: &Draft) -> TimeChartModel {
        build(draft)
    }
    fn put(draft: &Draft, model: &TimeChartModel, given: &mut Given) {
        put(draft, model, given);
    }
    fn wanted(model: &TimeChartModel, state: &ChartState) -> Option<i32> {
        state.wanted(model)
    }
    fn exact(d: &mut Draws, draft: &Draft, hour: i32, state: &ChartState, given: &mut Given) -> ChartState {
        if d.one_in(6) {
            given.flag(false);
            return state.read(hour, Err(reason("not read")));
        }
        given.flag(true);
        let mut own = draft.clone();
        own.origin = hour;
        own.hour = hour;
        own.history = 1_000_000 + d.below(1_000_000);
        own.first = None;
        own.partly.clear();
        own.gaps.clear();
        own.signs.clear();
        own.sign_gaps.clear();
        own.lines.retain(|_| !d.one_in(7));
        for line in &mut own.lines {
            let mut walk = Walk { units: 5, most: 900, least: 0 };
            line.window = None;
            line.readings = readings(d, (hour, hour), 1, &mut walk, draft.scale.max(3), &[], &[]);
        }
        own.fact_readings.retain(|f| f.0.is_none());
        for f in &mut own.fact_readings {
            f.2.retain(|r| r.0 == hour);
        }
        let model = build(&own);
        put(&own, &model, given);
        state.read(hour, Ok(model))
    }
}

pub fn charts(d: &mut Draws, given: &mut Given, out: &mut String) {
    let count = std::env::var("WIDGETS").ok().and_then(|n| n.parse().ok()).unwrap_or(260);
    crate::drive::survivors(count, d, given, out, |d, given, out| drive::<TimeChart>(d, given, out, &Next::Often));
}
#[allow(dead_code)]
fn unused(key: &RowKey) -> &str {
    key.as_str()
}
