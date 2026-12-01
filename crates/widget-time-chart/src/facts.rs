use std::borrow::Cow;

use widget_core::date::format_date_time;
use widget_core::fact::printed;
use widget_core::format::{FormatOptions, format_text};
use widget_core::model::RowKey;
use widget_core::model::series::{History, Summary, flag};
use widget_core::tooltip::{TipRow, TipValue};
use widget_core::{Fact, Formatted, Shown, TextValue, Value};

use crate::model::{Answer, Form, Interpolation, TimeChartModel};
use widget_core::value::Reason;

pub fn formatted(v: &Value, model: &TimeChartModel) -> Formatted {
    printed(v, &model.spec().format)
}

pub fn name_of(t: Option<&TextValue>) -> Formatted {
    let fallback = TextValue::NotRecorded(widget_core::value::Reason::new(crate::model::NO_NAME).expect("fixed reason"));
    format_text(t.unwrap_or(&fallback), &FormatOptions { figure: Some("Name"), ..FormatOptions::default() })
}

pub const PICTURE: &str = "Picture";
pub const UNREAD: &str = "No reading is recorded in the hours this chart shows.";
pub const HIDDEN: &str = "more";

pub fn hidden(count: usize) -> Formatted {
    let format = widget_core::Format::Number(widget_core::NumberFormat::new(0).signed().unit(HIDDEN));
    let count = Value::known(widget_core::Fixed::integer(i128::try_from(count).unwrap_or(i128::MAX)));
    Fact::new(HIDDEN, Cow::Owned(count), &format).text().clone()
}

pub fn unshown_row(short: &str) -> TipRow {
    TipRow::new(PICTURE, TipValue::NotRecorded(unshown_said(short)))
}

pub fn unshown_said(short: &str) -> String {
    format!("{short} {}", widget_core::art::ART_UNSHOWN)
}

pub fn qualified(shown: Shown) -> bool {
    matches!(shown, Shown::Partial | Shown::AtLeast)
}

pub struct Said<'a> {
    pub name: Formatted,
    pub at: i32,
    pub span: Option<(i32, i32)>,
    pub label: &'a str,
    pub text: Formatted,
    pub measured: Option<widget_core::Fixed>,
}


fn held_text(model: &TimeChartModel, sum: &Summary, exact: Option<(widget_core::Fixed, widget_core::Fixed)>, partly: bool) -> Option<Formatted> {
    use crate::family::{NONE_HELD, NONE_MIXED, NONE_RECORDED, PART_ABSENT, PART_PARTIAL, PART_UNRECORDED, PARTLY_ABSENT, PARTLY_MISSING, PLOTTED};
    use widget_core::format::Look;
    if sum.flags == 0 {
        return None;
    }
    let (missing, absent) = (sum.is_missing(), sum.is_absent());
    if sum.has_value() {
        let printed = |f: widget_core::Fixed| formatted(&Value::known(f), model).exact;
        let (lo, hi, recorded) = match exact {
            Some((lo, hi)) => (lo, hi, true),
            None => (widget_core::Fixed::from_f64(f64::from(sum.drawn_min())).ok()?, widget_core::Fixed::from_f64(f64::from(sum.drawn_max())).ok()?, false),
        };
        let range = if lo == hi { printed(lo) } else { format!("{} – {}", printed(lo), printed(hi)) };
        let qualified: Vec<&str> = [(partly || missing, PART_UNRECORDED), (!partly && absent, PART_ABSENT), (sum.is_partial(), PART_PARTIAL), (!recorded, PLOTTED)].into_iter().filter_map(|(on, t)| on.then_some(t)).collect();
        let why = (!qualified.is_empty()).then(|| qualified.join(" "));
        let spoken = why.as_ref().map_or_else(|| range.clone(), |w| format!("{range}, {w}"));
        let look = if why.is_some() { Look::Partial } else { Look::Figure };
        return Some(Formatted { look, drawn: range.clone(), exact: range, spoken, reason: why.as_deref().and_then(|w| Reason::new(w).ok()) });
    }
    let (look, text) = match (partly, missing, absent) {
        (true, true, _) => (Look::NotRecorded, PARTLY_MISSING),
        (true, false, _) => (Look::NotRecorded, PARTLY_ABSENT),
        (false, true, true) => (Look::NotRecorded, NONE_MIXED),
        (false, true, false) => (Look::NotRecorded, NONE_RECORDED),
        (false, false, _) => (Look::NotApplicable, NONE_HELD),
    };
    Some(Formatted { look, drawn: text.to_owned(), exact: text.to_owned(), spoken: text.to_owned(), reason: Reason::new(text).ok() })
}

pub fn said_at<'a>(model: &'a TimeChartModel, key: &RowKey, hour: i32) -> Option<Said<'a>> {
    let spec = model.spec();
    let value = |value: &Value| printed(value, &spec.format);
    let (at, span, text, measured) = match model.answer(key, hour)? {
        Answer::At { hour, value: v } => (hour, None, value(&v), v.measured()),
        Answer::Listed { hour, value: v } => (hour, None, value(&v), None),
        Answer::Absent { since, reason } => (since, None, value(&Value::NotApplicable(reason)), None),
        Answer::Dark { first, kind, reason } => (first, None, value(&Value::NotRecorded(Reason::new(format!("{}. {}", kind.words(), reason.as_str())).unwrap_or(reason))), None),
        Answer::Held { first, last, sum, exact, partly } => (first, Some((first, last)), held_text(model, &sum, exact, partly)?, None),
    };
    Some(Said { name: name_of(model.name(key)), at, span, label: &spec.measure, text, measured })
}

pub fn said_last<'a>(model: &'a TimeChartModel, key: &RowKey) -> Option<Said<'a>> {
    said_at(model, key, model.hour())
}

impl Said<'_> {
    pub fn shown(&self) -> Shown {
        Shown::of(self.text.look)
    }

    pub fn tip(&self) -> TipValue {
        TipValue::of(&self.text)
    }

    pub fn row(&self) -> TipRow {
        TipRow::new(self.name.drawn.clone(), self.tip()).at(self.at)
    }

    pub fn spoken(&self) -> String {
        let when = self.span.map_or_else(|| format_date_time(self.at), |(a, z)| widget_core::date::format_date_range(a, z));
        format!("{}, {when}: {}", self.name.spoken, self.text.spoken)
    }

    pub fn node(&self) -> (String, String) {
        (self.text.drawn.clone(), self.text.spoken.clone())
    }
}

pub fn end_piece(h: &History, shift: u32, b: u64, head: f32, last: bool) -> Option<Piece> {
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

pub fn edge(h: &History, shift: u32, b: u64, at: f32, head: f32, step: bool) -> Option<f32> {
    let a = end_piece(h, shift, b, head, true)?;
    let z = end_piece(h, shift, b + 1, head, false)?;
    let joined = a.sum.has_value() && !a.sum.breaks_after() && z.sum.has_value() && !z.sum.breaks_before();
    (joined && a.x < at && at <= z.x).then(|| if step { a.sum.last } else { a.sum.last + (z.sum.first - a.sum.last) * (at - a.x) / (z.x - a.x) })
}

pub fn data_extent(model: &TimeChartModel, window: (f32, f32), shift: u32) -> Option<(f64, f64)> {
    let s = &model.series;
    let head = s.covered().checked_sub(1)?;
    let headf = head as f32;
    let (w0, w1) = (window.0.max(0.0), window.1.min(headf).max(window.0.max(0.0)));
    let b0 = (w0.floor() as u64).min(head) >> shift;
    let b1 = (w1.floor() as u64).min(head) >> shift;
    let (lo, hi) = (b0 << shift, ((b1 + 1) << shift).min(s.covered()));
    let ranges: Vec<Summary> = s.lines().iter().map(|l| l.history.range(lo, hi, shift)).collect();
    let valued = || ranges.iter().filter(|r| r.has_value());
    match model.spec().form {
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
            for line in s.lines() {
                let h = &line.history;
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
            let up: f64 = valued().map(|r| f64::from(r.drawn_max().max(0.0))).sum();
            let down: f64 = valued().map(|r| f64::from(r.drawn_min().min(0.0))).sum();
            valued().next().map(|_| (down, up))
        }
        Form::Share => valued().next().map(|_| (0.0, 1.0)),
    }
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
    history: &'a History,
    lo: u64,
    hi: u64,
    hours: Option<Vec<Summary>>,
}

impl<'a> Raw<'a> {
    pub fn new(history: &'a History, lo: u64, hi: u64) -> Self {
        Raw { history, lo, hi, hours: None }
    }

    pub fn floor(&self, b: u64, shift: u32) -> u32 {
        self.history.prefix().filter(|p| u128::from(b) << shift < u128::from(p.end())).map_or(0, |p| p.shift)
    }

    pub fn sum(&mut self, at: u64, n: u64) -> Summary {
        let (h, lo, hi) = (self.history, self.lo, self.hi);
        if h.prefix().is_some_and(|p| at < p.end()) {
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

pub fn pieces_of(h: &History, shift: u32, b: u64, head: f32) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut raw = Raw::new(h, b << shift, (b + 1) << shift);
    split(&mut raw, shift, b, h.bucket(shift, b), head, &mut out);
    out
}

pub fn glides(model: &TimeChartModel, next: &TimeChartModel, key: &RowKey) -> bool {
    let (Some(a), Some(b)) = (model.series.line(key), next.series.line(key)) else { return false };
    let (Some(at), Some(na)) = (model.series.covered().checked_sub(1), next.series.covered().checked_sub(1)) else { return false };
    let Some(here) = a.history.at(at) else { return false };
    let Some(v) = here.reading.drawn() else { return false };
    if na <= at || next.series.origin() != model.series.origin() {
        return false;
    }
    let span = b.history.range(at, na + 1, 0);
    let between = b.history.range(at + 1, na, 0);
    let partial = matches!(here.reading, widget_core::model::Reading::Value { bound: Some(_), .. });
    span.whole() && (na == at + 1 || (between.whole() && between.drawn_min() == v && between.drawn_max() == v && between.is_partial() == partial))
}

pub fn bands_at(model: &TimeChartModel) -> Vec<Option<(f32, f32)>> {
    let s = &model.series;
    let none = vec![None; s.lines().len()];
    let mut values: Vec<Option<f64>> = Vec::with_capacity(s.lines().len());
    for line in s.lines() {
        match model.answer(&line.key, model.hour()) {
            Some(Answer::At { value: Value::Partial { .. }, .. }) => return none,
            Some(Answer::At { value, .. }) => values.push(value.measured().map(|m| f64::from(m.plotted()))),
            Some(Answer::Absent { .. }) | None => values.push(None),
            Some(Answer::Listed { .. } | Answer::Dark { .. } | Answer::Held { .. }) => return none,
        }
    }
    let share = model.spec().form == Form::Share;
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

pub fn stepped(before: &TimeChartModel, now: &TimeChartModel) -> (bool, bool) {
    let (a, b) = (&before.series, &now.series);
    let same_lines = a.origin() == b.origin() && a.lines().len() == b.lines().len() && b.reasons().starts_with(a.reasons());
    let extends = same_lines && a.lines().iter().zip(b.lines()).all(|(x, y)| x.key == y.key && x.lineage == y.lineage && y.history.extends(&x.history));
    let still = extends && a.covered() == b.covered() && a.lines().iter().zip(b.lines()).all(|(x, y)| x.history.count() == y.history.count());
    (extends, still)
}
