use std::borrow::Cow;

use widget_core::date::format_date_time;
use widget_core::fact::printed;
use widget_core::format::{FormatOptions, format_text};
use widget_core::model::RowKey;
use widget_core::model::series::{Summary, flag};
use widget_core::tooltip::{TipRow, TipValue, Tone};
use widget_core::fixed::Ratio;
use widget_core::format::format_share_ratio;
use widget_core::{Fact, Fixed, Formatted, Shown, TextValue, Value};

use crate::layout::Exactly;
use crate::model::{Answer, Form, Interpolation, Role, TimeChartModel, Trace};
use widget_core::value::Reason;

pub fn formatted(v: &Value, model: &TimeChartModel) -> Formatted {
    printed(v, &model.spec().format)
}

pub fn name_of(t: Option<&TextValue>) -> Formatted {
    let fallback = TextValue::NotRecorded(widget_core::value::Reason::new(crate::model::NO_NAME).expect("fixed reason"));
    format_text(t.unwrap_or(&fallback), &FormatOptions { figure: Some("Name"), ..FormatOptions::default() })
}

pub const UNREAD: &str = "No reading is recorded in the hours this chart shows.";
pub const HIDDEN: &str = "more";

pub fn hidden(count: usize) -> Formatted {
    let format = widget_core::Format::Number(widget_core::NumberFormat::new(0).signed().unit(HIDDEN));
    let count = Value::known(widget_core::Fixed::integer(i128::try_from(count).unwrap_or(i128::MAX)));
    Fact::new(HIDDEN, Cow::Owned(count), &format).text().clone()
}

pub struct Said<'a> {
    pub name: Formatted,
    pub at: i32,
    pub span: Option<(i32, i32)>,
    pub label: &'a str,
    pub text: Formatted,
    pub measured: Option<widget_core::Fixed>,
    tone: Tone,
    pub gap: bool,
    pub range: bool,
}


fn held_text(model: &TimeChartModel, sum: &Summary, exact: Option<(widget_core::Fixed, widget_core::Fixed)>, partly: bool) -> Option<(Formatted, bool)> {
    use crate::family::{NONE_HELD, NONE_MIXED, NONE_RECORDED, PART_ABSENT, PART_PARTIAL, PART_UNRECORDED, PARTLY_ABSENT, PARTLY_MISSING, PLOTTED};
    use widget_core::format::Look;
    if sum.flags == 0 {
        return None;
    }
    let (missing, absent) = (sum.is_missing(), sum.is_absent());
    if sum.has_value() {
        let (lo, hi, recorded) = match exact {
            Some((lo, hi)) => (lo, hi, true),
            None => (widget_core::Fixed::from_f64(f64::from(sum.drawn_min())).ok()?, widget_core::Fixed::from_f64(f64::from(sum.drawn_max())).ok()?, false),
        };
        let (lo, hi) = (formatted(&Value::known(lo), model), formatted(&Value::known(hi), model));
        let span = |a: &str, z: &str| if a == z { a.to_owned() } else { format!("{a} – {z}") };
        let (range, drawn, unabbreviated) = (span(&lo.exact, &hi.exact), span(&lo.drawn, &hi.drawn), span(&lo.unabbreviated, &hi.unabbreviated));
        let qualified: Vec<&str> = [(partly || missing, PART_UNRECORDED), (!partly && absent, PART_ABSENT), (sum.is_partial(), PART_PARTIAL), (!recorded, PLOTTED)].into_iter().filter_map(|(on, t)| on.then_some(t)).collect();
        let why = (!qualified.is_empty()).then(|| qualified.join(" "));
        let reason = why.as_deref().and_then(|w| Reason::new(w).ok());
        if let Some(r) = &reason {
            widget_core::missing::met_reason(r, None);
        }
        return Some((Formatted { look: Look::Figure, drawn, unabbreviated, exact: range.clone(), spoken: range }, lo.exact != hi.exact));
    }
    let (recorded, text) = match (partly, missing, absent) {
        (true, true, _) => (true, PARTLY_MISSING),
        (true, false, _) => (true, PARTLY_ABSENT),
        (false, true, true) => (true, NONE_MIXED),
        (false, true, false) => (true, NONE_RECORDED),
        (false, false, _) => (false, NONE_HELD),
    };
    let reason = Reason::from(text);
    Some((formatted(&if recorded { Value::NotRecorded(reason) } else { Value::NotApplicable(reason) }, model), false))
}

pub fn said_at<'a>(model: &'a TimeChartModel, key: &RowKey, hour: i32) -> Option<Said<'a>> {
    let spec = model.spec();
    let value = |value: &Value| printed(value, &spec.format);
    let mut tone = Tone::Default;
    let (at, span, text, measured, range) = match model.answer(key, hour)? {
        Answer::At { hour, value: v } => {
            if spec.balance {
                tone = Tone::balance(&v);
            }
            (hour, None, value(&v), v.measured(), false)
        }
        Answer::Listed { hour, value: v } => (hour, None, value(&v), None, false),
        Answer::Absent { onset: (a, z), reason } if a == z => (a, None, value(&Value::NotApplicable(reason)), None, false),
        Answer::Absent { onset: (a, z), reason } => {
            let why = Reason::new(format!("{} {} {}.", reason.as_str(), crate::family::LEFT_WITHIN, widget_core::date::format_date_range(a, z))).unwrap_or(reason);
            (a, None, value(&Value::NotApplicable(why)), None, false)
        }
        Answer::Dark { first, last, kind, reason } if kind.is_gap() => {
            widget_core::missing::met_reason(&reason, Some(first));
            let words = format!("{} \u{b7} {}", kind.label(), widget_core::date::format_hour_span(first, last));
            let text = Formatted { look: widget_core::format::Look::NotRecorded, drawn: widget_core::missing::BLANK_VALUE.to_owned(), unabbreviated: widget_core::missing::BLANK_VALUE.to_owned(), exact: words.clone(), spoken: words };
            return Some(Said { name: name_of(model.name(key)), at: first, span: None, label: &spec.measure, text, measured: None, tone, gap: true, range: false });
        }
        Answer::Dark { first, reason, .. } => (first, None, value(&Value::NotRecorded(reason)), None, false),
        Answer::Held { first, last, sum, exact, partly } => {
            let (text, range) = held_text(model, &sum, exact, partly)?;
            (first, Some((first, last)), text, None, range)
        }
    };
    Some(Said { name: name_of(model.name(key)), at, span, label: &spec.measure, text, measured, tone, gap: false, range })
}

pub(crate) fn said_hovered<'a>(model: &'a TimeChartModel, exact: Option<&'a Exactly>, key: &RowKey, hour: i32) -> Option<Said<'a>> {
    match Exactly::at(exact, hour).map(|e| &e.read) {
        Some(Ok(read)) if read.has_line(key) => said_at(read, key, hour),
        Some(Err(why)) if model.has_line(key) => {
            let text = formatted(&Value::NotRecorded(why.clone()), model);
            Some(Said { name: name_of(model.name(key)), at: hour, span: None, label: &model.spec().measure, text, measured: None, tone: Tone::Default, gap: false, range: false })
        }
        _ => said_at(model, key, hour),
    }
}

pub(crate) fn said_last<'a>(model: &'a TimeChartModel, key: &RowKey) -> Option<Said<'a>> {
    said_at(model, key, model.hour())
}

pub fn last_before_ending(model: &TimeChartModel, key: &RowKey) -> Option<((i32, i32), Formatted)> {
    let mut at = model.hour();
    let mut ended = (at, at);
    loop {
        let onset = match model.answer(key, at)? {
            Answer::Absent { onset, .. } => onset,
            Answer::Dark { first, .. } => (first, first),
            Answer::Held { first, sum, .. } if !sum.has_value() => (first, first),
            Answer::Held { sum, exact, .. } => {
                let ended_at = exact.and_then(|(lo, hi)| [lo, hi].into_iter().find(|figure| figure.plotted() == sum.last));
                let text = match ended_at {
                    Some(figure) => formatted(&Value::known(figure), model),
                    None => said_at(model, key, at)?.text,
                };
                return Some((ended, text));
            }
            Answer::At { value, .. } | Answer::Listed { value, .. } => return Some((ended, formatted(&value, model))),
        };
        let before = |hour: i32| hour.saturating_sub(1).max(model.first());
        ended = (before(onset.0), before(onset.1));
        at = Some(ended.0).filter(|&earlier| earlier < at)?;
    }
}

impl Said<'_> {
    pub fn shown(&self) -> Shown {
        Shown::of(self.text.look)
    }

    pub fn row(&self) -> TipRow {
        let row = if self.gap { TipRow::new(self.name.drawn.clone(), TipValue::Text(self.text.spoken.clone())) } else { TipRow::of(self.name.drawn.clone(), &self.text) };
        row.at(self.at).tone(self.tone)
    }

    pub fn spoken(&self) -> String {
        let when = self.span.map_or_else(|| format_date_time(self.at), |(a, z)| widget_core::date::format_date_range(a, z));
        format!("{}, {when}: {}", self.name.spoken, self.text.spoken)
    }

    pub fn node(&self) -> (String, String) {
        (self.text.drawn.clone(), self.text.spoken.clone())
    }
}

pub(crate) fn end_piece(h: Trace<'_>, shift: u32, b: u64, head: f32, last: bool) -> Option<Piece> {
    let sum = h.bucket(shift, b);
    if sum.is_empty() {
        return None;
    }
    if shift == 0 || !uneven(&sum, false) {
        return Some(Piece { x: centre(b, shift, head), lo: b << shift, hi: (b + 1) << shift, sum });
    }
    let all = pieces_of(h, shift, b, head);
    if last { all.last().copied() } else { all.first().copied() }
}

pub fn edge(h: Trace<'_>, shift: u32, b: u64, at: f32, head: f32, step: bool) -> Option<f32> {
    let a = end_piece(h, shift, b, head, true)?;
    let z = end_piece(h, shift, b + 1, head, false)?;
    let joined = a.sum.has_value() && !a.sum.breaks_after() && z.sum.has_value() && !z.sum.breaks_before();
    (joined && a.x < at && at <= z.x).then(|| if step { a.sum.last } else { a.sum.last + (z.sum.first - a.sum.last) * (at - a.x) / (z.x - a.x) })
}

fn measured(model: &TimeChartModel, window: (f32, f32), shift: u32) -> Option<((f32, f32), (u64, u64), u64)> {
    let head = model.covered().checked_sub(1)?;
    let (w0, w1) = (window.0.max(0.0), window.1.min(head as f32).max(window.0.max(0.0)));
    Some(((w0, w1), ((w0.floor() as u64).min(head) >> shift, (w1.floor() as u64).min(head) >> shift), head))
}

pub(crate) fn hold_hours(model: &TimeChartModel, window: (f32, f32), shift: u32) -> (u64, u64) {
    measured(model, window, shift).map_or((0, 0), |(_, (b0, b1), head)| (b0 << shift, if b1 < head >> shift { b1 << shift } else { u64::MAX }))
}

pub(crate) fn known_over(model: &TimeChartModel, (a, z): (u64, u64)) -> bool {
    model.known(model.hour_of(a), model.hour_of(z.saturating_sub(1).max(a)).min(model.hour()))
}

pub(crate) fn lit_gaps(model: &TimeChartModel) -> Vec<(u64, u64)> {
    let covered = model.covered();
    model
        .dark_spans()
        .into_iter()
        .filter_map(|g| {
            let a = model.offset(g.first).unwrap_or(0).min(covered);
            let z = g.last.map_or(covered, |e| model.offset(e).map_or(covered, |o| o.saturating_add(1))).min(covered);
            (a < z).then_some((a, z))
        })
        .collect()
}

pub(crate) fn runs_hold_alike(model: &TimeChartModel, key: &RowKey, gaps: &[(u64, u64)], a: u64, b: u64) -> bool {
    let (a, z) = (a.min(b), a.max(b));
    if a == z {
        return true;
    }
    if a == 0 || z >= model.covered() {
        return false;
    }
    let Some(trace) = model.trace(key) else { return true };
    let mut runs = 0;
    trace.runs(a - 1, z + 1, |ra, rz, _| runs += usize::from(ra < rz));
    let inside = |h: u64| a <= h && h <= z;
    runs <= 1 && !gaps.iter().any(|&(ga, gz)| inside(ga) || inside(gz))
}

pub(crate) fn data_extent(model: &TimeChartModel, form: Form, window: (f32, f32), shift: u32) -> Option<(f64, f64)> {
    let covered = model.covered();
    let ((w0, w1), (b0, b1), head) = measured(model, window, shift)?;
    let headf = head as f32;
    let (lo, hi) = (b0 << shift, ((b1 + 1) << shift).min(covered));
    let lines: Vec<(&RowKey, Trace<'_>)> = model.visible_keys().filter(|k| model.role(k) != Role::Part).filter_map(|k| Some((k, model.trace(k)?))).collect();
    let ranges: Vec<Summary> = lines.iter().map(|(_, t)| t.range(lo, hi, shift)).collect();
    let valued = || ranges.iter().filter(|r| r.has_value());
    match form {
        Form::Lines => {
            let step = model.spec().interpolation == Interpolation::Step;
            let mut ext: Option<(f64, f64)> = None;
            let mut add = |a: f32, z: f32| {
                let (a, z) = (f64::from(a), f64::from(z));
                ext = Some(ext.map_or((a, z), |(x, y)| (x.min(a), y.max(z))));
            };
            for r in valued() {
                add(r.drawn_min(), r.drawn_max());
            }
            for &(_, h) in &lines {
                if b0 > 0
                    && let Some(y) = edge(h, shift, b0 - 1, w0, headf, step)
                {
                    add(y, y);
                }
                if b1 < head >> shift
                    && let Some(y) = edge(h, shift, b1, w1, headf, step)
                {
                    add(y, y);
                }
            }
            ext
        }
        Form::Stacked => {
            let step = model.spec().interpolation == Interpolation::Step;
            let mut stacked_any = false;
            let count = usize::try_from(b1 - b0 + 1).unwrap_or(0);
            let (mut ups, mut downs, mut sums) = (vec![0.0f64; count], vec![0.0f64; count], Vec::with_capacity(count));
            let mut ext: Option<(f64, f64)> = None;
            let mut add = |a: f32, z: f32| {
                let (a, z) = (f64::from(a), f64::from(z));
                ext = Some(ext.map_or((a, z), |(x, y)| (x.min(a), y.max(z))));
            };
            for (&(key, h), r) in lines.iter().zip(&ranges) {
                if model.role(key) == Role::Ceiling {
                    if r.has_value() {
                        add(r.drawn_min(), r.drawn_max());
                    }
                    if b0 > 0
                        && let Some(y) = edge(h, shift, b0 - 1, w0, headf, step)
                    {
                        add(y, y);
                    }
                    if b1 < head >> shift
                        && let Some(y) = edge(h, shift, b1, w1, headf, step)
                    {
                        add(y, y);
                    }
                } else if r.has_value() {
                    stacked_any = true;
                    sums.clear();
                    h.buckets(shift, b0, count, &mut sums);
                    for ((s, up), down) in sums.iter().zip(&mut ups).zip(&mut downs).filter(|((s, _), _)| s.has_value()) {
                        *up += f64::from(s.drawn_max().max(0.0));
                        *down += f64::from(s.drawn_min().min(0.0));
                    }
                }
            }
            let up = ups.iter().copied().fold(0.0f64, f64::max);
            let down = downs.iter().copied().fold(0.0f64, f64::min);
            if stacked_any {
                ext = Some(ext.map_or((down, up), |(x, y)| (x.min(down), y.max(up))));
            }
            ext
        }
        Form::Share => valued().next().map(|_| (0.0, 1.0)),
    }
}

pub(crate) fn positive_extent(model: &TimeChartModel, window: (f32, f32), shift: u32) -> Option<(f64, f64)> {
    let (_, (first, last), _) = measured(model, window, shift)?;
    let count = usize::try_from(last - first + 1).unwrap_or(0);
    let mut sums = Vec::with_capacity(count);
    let mut ext: Option<(f64, f64)> = None;
    for key in model.visible_keys().filter(|k| model.role(k) != Role::Part) {
        let Some(trace) = model.trace(key) else { continue };
        sums.clear();
        trace.buckets(shift, first, count, &mut sums);
        for s in sums.iter().filter(|s| s.has_value()) {
            let shown = [s.drawn_min(), s.drawn_max(), s.first, s.last].into_iter().filter(|v| *v > 0.0).map(f64::from);
            for v in shown {
                ext = Some(ext.map_or((v, v), |(a, z)| (a.min(v), z.max(v))));
            }
        }
    }
    ext
}

pub fn centre(b: u64, shift: u32, head: f32) -> f32 {
    let lo = (b << shift) as f32;
    let span = ((1u64 << shift) - 1) as f32;
    (lo + f32::midpoint(span, 0.0)).min(head)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub x: f32,
    pub lo: u64,
    pub hi: u64,
    pub sum: Summary,
}

pub struct Raw<'a> {
    history: Trace<'a>,
    lo: u64,
    hi: u64,
    hours: Option<Vec<Summary>>,
}

impl<'a> Raw<'a> {
    pub fn new(history: Trace<'a>, lo: u64, hi: u64) -> Self {
        Raw { history, lo, hi, hours: None }
    }

    pub fn floor(&self, b: u64, shift: u32) -> u32 {
        self.history.floor(b, shift)
    }

    pub fn sum(&mut self, at: u64, n: u64) -> Summary {
        let (h, lo, hi) = (self.history, self.lo, self.hi);
        if h.floor(at, 0) > 0 {
            return h.range(at, at + n, 0);
        }
        let hours = self.hours.get_or_insert_with(|| {
            let mut v = Vec::new();
            h.buckets(0, lo, usize::try_from(hi.saturating_sub(lo)).unwrap_or_default(), &mut v);
            v
        });
        let i = usize::try_from(at.saturating_sub(lo)).unwrap_or(usize::MAX).min(hours.len());
        let j = usize::try_from((at + n).saturating_sub(lo)).unwrap_or(usize::MAX).min(hours.len());
        hours[i..j].iter().fold(Summary::EMPTY, |acc, x| acc.then(*x))
    }
}

pub fn uneven(s: &Summary, share: bool) -> bool {
    if s.has_value() {
        !s.whole() || (s.is_exact() && s.is_partial()) || (share && s.drawn_min() < 0.0 && s.drawn_max() >= 0.0)
    } else {
        s.is_missing() && s.is_absent()
    }
}

pub fn split(raw: &mut Raw<'_>, shift: u32, b: u64, sum: Summary, head: f32, out: &mut Vec<Piece>) {
    if sum.is_empty() {
        return;
    }
    if shift == 0 || !uneven(&sum, false) {
        out.push(Piece { x: centre(b, shift, head), lo: b << shift, hi: (b + 1) << shift, sum });
        return;
    }
    if shift <= raw.floor(b, shift) {
        let alone = Summary { flags: sum.flags | flag::BREAK_BEFORE | flag::BREAK_AFTER, ..sum };
        out.push(Piece { x: centre(b, shift, head), lo: b << shift, hi: (b + 1) << shift, sum: alone });
        return;
    }
    let k = shift - 1;
    let n = 1u64 << k;
    let start = b << shift;
    let (l, r) = (raw.sum(start, n), raw.sum(start + n, n));
    split(raw, k, b << 1, l, head, out);
    split(raw, k, (b << 1) + 1, r, head, out);
}

pub fn pieces_of(h: Trace<'_>, shift: u32, b: u64, head: f32) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut raw = Raw::new(h, b << shift, (b + 1) << shift);
    split(&mut raw, shift, b, h.bucket(shift, b), head, &mut out);
    out
}

pub fn glides(model: &TimeChartModel, next: &TimeChartModel, key: &RowKey) -> bool {
    let (at, na) = (model.hour(), next.hour());
    if na <= at || next.origin() != model.origin() {
        return false;
    }
    let here = model.answer(key, at);
    matches!(here, Some(Answer::At { .. })) && next.answer(key, at) == here && matches!(next.answer(key, na), Some(Answer::At { .. })) && next.change_hour(key, at, true).is_none_or(|c| c >= na)
}

pub(crate) fn bands_at(model: &TimeChartModel, share: bool, hour: i32, drawn: bool) -> Vec<Option<(f32, f32)>> {
    let none = vec![None; model.visible_keys().filter(|k| model.role(k) != Role::Part).count()];
    let mut values: Vec<Option<f64>> = Vec::with_capacity(none.len());
    for key in model.visible_keys().filter(|k| model.role(k) != Role::Part) {
        if model.role(key) == Role::Ceiling {
            values.push(None);
            continue;
        }
        match model.answer(key, hour) {
            Some(Answer::At { value: Value::Partial { .. }, .. }) => return none,
            Some(Answer::At { value, .. }) => values.push(value.measured().map(|m| f64::from(m.plotted()))),
            Some(Answer::Absent { .. }) | None => values.push(None),
            Some(Answer::Held { sum, .. }) if drawn => values.push(crate::model::ending(&sum).map(f64::from)),
            Some(Answer::Listed { .. } | Answer::Dark { .. } | Answer::Held { .. }) => return none,
        }
    }
    if share && values.iter().flatten().any(|v| *v < 0.0) {
        return none;
    }
    let total: f64 = if share { values.iter().flatten().sum() } else { 1.0 };
    if share && total <= 0.0 {
        return none;
    }
    let (mut up, mut down) = (0.0f64, 0.0f64);
    values
        .iter()
        .map(|v| {
            let v = (*v)? / total;
            Some(if v >= 0.0 {
                up += v;
                ((up - v) as f32, up as f32)
            } else {
                down += v;
                (down as f32, (down - v) as f32)
            })
        })
        .collect()
}

fn stacked_now<'a>(model: &TimeChartModel, keys: impl Iterator<Item = &'a RowKey>) -> Option<Vec<(RowKey, Fixed)>> {
    let mut out = Vec::new();
    for key in keys.filter(|k| !matches!(model.role(k), Role::Part | Role::Ceiling)) {
        match model.answer(key, model.hour()) {
            Some(Answer::At { value, .. }) => out.push((key.clone(), value.exact()?)),
            Some(Answer::Absent { .. }) | None => {}
            Some(Answer::Listed { .. } | Answer::Dark { .. } | Answer::Held { .. }) => return None,
        }
    }
    Some(out)
}

pub(crate) fn stack_total(model: &TimeChartModel) -> Value {
    let unread = || Value::NotRecorded(Reason::new(STACK_UNREAD).expect("fixed reason"));
    let Some(values) = stacked_now(model, model.visible_keys()) else { return unread() };
    values.iter().try_fold(Fixed::ZERO, |sum, (_, v)| sum.checked_add(*v).ok()).map_or_else(unread, Value::known)
}

pub(crate) fn share_texts<'a>(model: &TimeChartModel, keys: impl Iterator<Item = &'a RowKey>) -> Vec<(RowKey, String)> {
    let Some(values) = stacked_now(model, keys) else { return Vec::new() };
    if values.iter().any(|(_, v)| v.is_negative()) {
        return Vec::new();
    }
    let Some(total) = values.iter().try_fold(Fixed::ZERO, |sum, (_, v)| sum.checked_add(*v).ok()) else { return Vec::new() };
    values
        .into_iter()
        .filter_map(|(key, v)| {
            let ratio = Ratio::of(v, total).ok().flatten()?;
            Some((key, format_share_ratio(ratio.numerator(), ratio.denominator()).ok()?))
        })
        .collect()
}

pub(crate) const STACK_UNREAD: &str = "A layer of this stack is not recorded at this hour, so its total is not known.";
