use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use widget_core::date::format_hour_span;
use widget_core::model::{Cell, RowKey};
use widget_core::tooltip::{TipRow, TipValue};
use widget_core::value::Reason;
use widget_core::{Fact, Formatted, Look, Shown, TextValue, Value};

use widget_core::model::Log;

use crate::lanes::model::{Gap, LanesModel, Run, Score, Spanned, Tile, col};
use crate::legend::Legend;
use crate::matrix::facts::name_of;
use crate::scale::Category;
use crate::span::{Seen, Span};

pub const UNCOVERED: &str = "Not recorded at this hour";
pub use crate::legend::IDLE;
pub const NOW: &str = "Now";
pub const OTHERS: &str = "Others";
const WHEN: &str = "When";

pub fn unread() -> Value {
    Value::NotRecorded(Reason::new(UNCOVERED).expect("a fixed reason"))
}

pub struct Part<'a> {
    pub category: Option<&'a Category>,
    pub label: &'a str,
    pub share: Fact<'a>,
}

impl Part<'_> {
    fn visible(&self, hidden: &[Arc<str>]) -> bool {
        self.category.is_none_or(|c| !widget_core::legend_toggle::is_hidden(hidden, &c.key))
    }
}

pub enum Said<'a> {
    Figure(Fact<'a>),
    Category(Option<&'a Category>, &'a str),
    Parts(Vec<Part<'a>>, Value),
}

pub struct TileFacts<'a> {
    pub said: Said<'a>,
}

static SHARE: widget_core::Format = widget_core::Format::Share;

pub fn tile<'a>(m: &'a LanesModel, t: &'a Tile) -> TileFacts<'a> {
    let spec = &m.spec.0;
    let find = |k: &str| spec.categories.iter().find(|c| &*c.key == k);
    let said = match t {
        Tile::Level(v) => Said::Figure(Fact::new("", Cow::Borrowed(v), &spec.scale.format)),
        Tile::Category(k) => Said::Category(find(k), k),
        Tile::Parts(parts) => {
            let list = parts.iter().map(|(k, v)| {
                let category = find(k);
                Part { category, label: category.map_or(&**k, |c| &*c.label), share: Fact::new("", Cow::Borrowed(v), &SHARE) }
            }).collect();
            let sum = Value::sum(parts.iter().map(|(_, v)| v)).unwrap_or_else(|_| unread());
            Said::Parts(list, sum)
        }
    };
    TileFacts { said }
}

impl TileFacts<'_> {
    pub fn whole(&self) -> bool {
        match &self.said {
            Said::Parts(parts, sum) => sum.exact().is_some_and(|s| s == widget_core::Fixed::integer(1)) && parts.iter().all(|p| matches!(p.share.text().look, Look::Figure | Look::Zero)),
            Said::Figure(_) | Said::Category(..) => true,
        }
    }

    pub fn printed(&self, hidden: &[Arc<str>]) -> (String, Shown) {
        let missing = || (widget_core::missing::NOT_RECORDED.to_owned(), Shown::Missing);
        let label = match &self.said {
            Said::Figure(f) => {
                let shown = Shown::of(f.text().look);
                return if shown == Shown::Missing { missing() } else { (f.text().drawn.clone(), shown) };
            }
            Said::Category(Some(c), _) => c.printed(),
            Said::Category(None, label) => *label,
            Said::Parts(..) => {
                let Some((p, _)) = self.lead(hidden) else { return missing() };
                p.category.map_or(p.label, |c| c.printed())
            }
        };
        (label.to_owned(), Shown::Exact)
    }

    pub fn hidden(&self, hidden: &[Arc<str>]) -> bool {
        match &self.said {
            Said::Category(Some(c), _) => widget_core::legend_toggle::is_hidden(hidden, &c.key),
            Said::Parts(parts, _) => !parts.is_empty() && !parts.iter().any(|p| p.visible(hidden)),
            _ => false,
        }
    }

    pub fn lead(&self, hidden: &[Arc<str>]) -> Option<(&Part<'_>, f32)> {
        let Said::Parts(parts, _) = &self.said else { return None };
        let mut shares = parts.iter().filter(|p| p.visible(hidden)).filter_map(|p| p.share.value().measured().map(|v| (p, v)));
        let (mut top, mut first) = shares.next()?;
        let mut second = widget_core::Fixed::ZERO;
        for (part, share) in shares {
            if share > first {
                second = first;
                (top, first) = (part, share);
            } else {
                second = second.max(share);
            }
        }
        let first = first.approx_f64();
        Some((top, ((first - second.approx_f64()) / first.max(f64::MIN_POSITIVE)).clamp(0.0, 1.0) as f32))
    }

    pub fn spoken(&self) -> String {
        match &self.said {
            Said::Figure(f) => f.text().spoken.clone(),
            Said::Category(_, label) => category_label(self, label),
            Said::Parts(parts, _) => parts.iter().map(|p| format!("{} {}", p.label, p.share.text().spoken)).collect::<Vec<_>>().join(", "),
        }
    }

    pub fn reading(&self, label: &str, legend: &Legend, hidden: &[Arc<str>], unit: Option<&str>) -> TipRow {
        match &self.said {
            Said::Figure(f) => TipRow::of(label, &exact_where_cut(f.text())).unit(unit),
            Said::Category(category, key) => {
                let mut row = TipRow::new(label, TipValue::Text(category.map_or(*key, |c| &c.label).to_owned()));
                row.swatch = legend.category_swatch(key);
                row
            }
            Said::Parts(parts, _) => {
                let Some((part, _)) = self.lead(hidden) else {
                    let missing = parts.iter().find(|p| p.visible(hidden));
                    return TipRow::new(label, missing.map_or_else(|| TipValue::NotRecorded(UNCOVERED.into()), |p| TipValue::of(p.share.text())));
                };
                let named = |figure: String| format!("{} {figure}", part.label);
                let value = match TipValue::of(part.share.text()) {
                    TipValue::Figure(figure) => TipValue::Text(named(figure)),
                    TipValue::Partial { figure, reason, bound } => TipValue::Partial { figure: named(figure), reason, bound },
                    other => other,
                };
                let mut row = TipRow::new(label, value);
                row.swatch = part.category.and_then(|c| legend.category_swatch(&c.key));
                row
            }
        }
    }

    pub fn tips(&self, label: &str, legend: &Legend, unit: Option<&str>) -> Vec<TipRow> {
        let Said::Parts(parts, _) = &self.said else { return vec![self.reading(label, legend, &[], unit)] };
        parts.iter().map(|p| {
            let mut row = TipRow::of(p.label, p.share.text());
            row.swatch = p.category.and_then(|c| legend.category_swatch(&c.key));
            row
        }).collect()
    }
}

fn category_label(t: &TileFacts<'_>, fallback: &str) -> String {
    match &t.said {
        Said::Category(Some(c), _) => c.label.to_string(),
        _ => fallback.to_owned(),
    }
}

pub fn when(first: i32, last: i32) -> TipRow {
    TipRow::new(WHEN, TipValue::Text(format_hour_span(first, last)))
}

pub fn lane_name(m: &LanesModel, i: usize) -> Formatted {
    m.lanes.column(col::NAME).and_then(|c| m.lanes.get(i, c)).and_then(Cell::text).map_or_else(|| name_of(&TextValue::NotRecorded(Reason::new(crate::lanes::model::NO_NAME).expect("a fixed reason"))), name_of)
}

pub fn lane_art(m: &LanesModel, i: usize) -> Option<&widget_core::Art> {
    m.lanes.column(col::ART).and_then(|c| m.lanes.get(i, c)).and_then(Cell::art)
}

pub fn is_section(m: &LanesModel, i: usize) -> bool {
    m.lanes.column(col::SECTION).and_then(|c| m.lanes.get(i, c)).is_some_and(|c| !matches!(c, Cell::Empty))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Index {
    pub lanes: HashMap<RowKey, Vec<usize>>,
    pub dropped: u64,
    pub len: usize,
    pub last: Option<RowKey>,
}

fn indexed<T: Spanned>(log: &Log<T>, previous: Option<(&Index, &Log<T>)>) -> Index {
    let held = previous
        .filter(|(p, pm)| p.dropped == log.dropped() && pm.dropped() == log.dropped() && p.len == pm.len() && p.len <= log.len() && pm.rows().zip(log.rows()).all(|(a, b)| a.key == b.key))
        .map(|(p, _)| p);
    let mut ix = held.cloned().unwrap_or_default();
    let from = held.map_or(0, |p| p.len);
    for i in from..log.len() {
        if let Some(run) = log.row_at(i).and_then(|r| r.cells.first()) {
            ix.lanes.entry(run.lane().clone()).or_default().push(i);
        }
    }
    ix.dropped = log.dropped();
    ix.len = log.len();
    ix.last = log.len().checked_sub(1).and_then(|i| log.row_at(i)).map(|r| r.key.clone());
    ix
}

impl Index {
    pub fn of(m: &LanesModel, previous: Option<(&Index, &LanesModel)>) -> Index {
        indexed(&m.runs, previous.map(|(p, pm)| (p, &pm.runs)))
    }

    pub fn of_scores(m: &LanesModel, previous: Option<(&Index, &LanesModel)>) -> Index {
        indexed(&m.scores, previous.map(|(p, pm)| (p, &pm.scores)))
    }

    pub fn scores<'a>(&'a self, m: &'a LanesModel, lane: &RowKey) -> impl Iterator<Item = &'a Score> + 'a {
        self.lanes.get(lane).into_iter().flatten().filter_map(|&i| m.scores.row_at(i).and_then(|r| r.cells.first()))
    }

    pub fn score_at<'a>(&self, m: &'a LanesModel, lane: &RowKey, hour: i32) -> Option<&'a Score> {
        let at = self.lanes.get(lane)?;
        let score = |i: usize| m.scores.row_at(i).and_then(|r| r.cells.first());
        let k = at.partition_point(|&i| score(i).is_some_and(|s| s.start <= hour));
        k.checked_sub(1).and_then(|k| score(at[k])).filter(|s| hour <= s.last(m.hour))
    }

    pub fn runs<'a>(&'a self, m: &'a LanesModel, lane: &RowKey) -> impl Iterator<Item = &'a Run> + 'a {
        self.lanes.get(lane).into_iter().flatten().filter_map(|&i| m.runs.row_at(i).and_then(|r| r.cells.first()))
    }

    fn last_from<'a>(&self, m: &'a LanesModel, lane: &RowKey, hour: i32) -> Option<&'a Run> {
        let at = self.lanes.get(lane)?;
        let run = |i: usize| m.runs.row_at(i).and_then(|r| r.cells.first());
        let k = at.partition_point(|&i| {
            #[cfg(test)]
            crate::work::add(&crate::work::VISITS, 1);
            run(i).is_some_and(|r| r.start <= hour)
        });
        k.checked_sub(1).and_then(|k| run(at[k]))
    }

    pub fn starting<'a>(&self, m: &'a LanesModel, lane: &RowKey, start: i32) -> Option<&'a Run> {
        self.last_from(m, lane, start).filter(|r| r.start == start)
    }

    pub fn covering<'a>(&self, m: &'a LanesModel, lane: &RowKey, hour: i32) -> Option<&'a Run> {
        self.last_from(m, lane, hour).filter(|r| hour <= r.last(m.hour))
    }
}

pub fn hole_starts(m: &LanesModel, ix: &Index, lane: &RowKey, at: i32) -> bool {
    if at < m.spec.0.start || at > m.hour {
        return false;
    }
    let run = |h: i32| ix.covering(m, lane, h).map(|r| r.start);
    let (covered, gap) = (run(at), gap_index(m, at));
    if covered.is_some() && gap.is_none() {
        return false;
    }
    at == m.spec.0.start || gap != gap_index(m, at - 1) || covered != run(at - 1)
}

type Hole<'a> = (i32, i32, Option<&'a Gap>);

fn split<'a>(m: &'a LanesModel, (a, b): (i32, i32), covered: bool, out: &mut Vec<Hole<'a>>) {
    let mut x = a;
    for g in m.spec.0.gaps.iter().filter(|g| g.last >= a && g.first <= b) {
        if g.first > x && !covered {
            out.push((x, g.first - 1, None));
        }
        let (ga, gb) = (g.first.max(x), g.last.min(b));
        if ga <= gb {
            out.push((ga, gb, Some(g)));
        }
        x = x.max(g.last + 1);
    }
    if x <= b && !covered {
        out.push((x, b, None));
    }
}

pub fn uncovered<'a>(m: &'a LanesModel, runs: &[&Run]) -> Vec<Hole<'a>> {
    let mut out = Vec::new();
    let mut from = m.spec.0.start;
    for r in runs {
        if r.start > from {
            split(m, (from, r.start - 1), false, &mut out);
        }
        let last = r.last(m.hour);
        if last >= from.max(r.start) {
            split(m, (from.max(r.start), last), true, &mut out);
        }
        from = from.max(last + 1);
    }
    if from <= m.hour {
        split(m, (from, m.hour), false, &mut out);
    }
    out
}

pub fn pieces(m: &LanesModel, run: &Run) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    let mut x = run.start;
    let last = run.last(m.hour);
    for g in m.spec.0.gaps.iter().filter(|g| g.last >= run.start && g.first <= last) {
        if g.first > x {
            out.push((x, g.first - 1));
        }
        x = x.max(g.last + 1);
    }
    if x <= last {
        out.push((x, last));
    }
    out
}

fn gap_index(m: &LanesModel, hour: i32) -> Option<usize> {
    let gaps = &m.spec.0.gaps;
    let i = gaps.partition_point(|g| {
        #[cfg(test)]
        crate::work::add(&crate::work::VISITS, 1);
        g.last < hour
    });
    gaps.get(i).filter(|g| g.first <= hour).map(|_| i)
}

pub fn gap_at(m: &LanesModel, hour: i32) -> Option<&Gap> {
    gap_index(m, hour).map(|i| &m.spec.0.gaps[i])
}

pub fn gap_said(g: &Gap, span: String) -> String {
    if g.kind.gives_reason() { format!("{span}. {}", g.reason.as_str()) } else { span }
}

pub fn idle(v: &Value) -> bool {
    matches!(v, Value::NotApplicable(_))
}

pub fn at_hour<'a>(m: &LanesModel, runs: &[&'a Run], hour: i32) -> Option<&'a Run> {
    if gap_at(m, hour).is_some() {
        return None;
    }
    runs.iter().rev().find(|r| r.start <= hour && r.last(hour) >= hour).copied()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Census {
    pub span: Span,
    pub seen: Seen,
    pub levels: bool,
    pub idle: bool,
    pub first: Option<i32>,
}

pub fn census(m: &LanesModel, index: &Index) -> Census {
    let spec = &m.spec.0;
    let mut seen = Seen::default();
    let mut values: Vec<&Value> = Vec::new();
    let mut levels = false;
    let mut first: Option<i32> = None;
    for row in m.runs.rows() {
        let Some(run) = row.cells.first() else { continue };
        let active = !matches!(&run.tile, Tile::Level(v) if idle(v));
        if active {
            first = Some(first.map_or(run.start, |f| f.min(run.start)));
        }
        match &run.tile {
            Tile::Level(v) => {
                levels |= v.measured().is_some();
                seen.note(v);
                values.push(v);
            }
            Tile::Parts(_) => {
                if !tile(m, &run.tile).whole() {
                    seen.unaccounted = true;
                }
            }
            Tile::Category(_) => {}
        }
    }
    let mut idle_seen = seen.not_applicable;
    for (i, lane) in m.lanes.rows().iter().enumerate() {
        if is_section(m, i) {
            continue;
        }
        let runs: Vec<&Run> = index.runs(m, &lane.key).collect();
        for (.., why) in uncovered(m, &runs) {
            match why {
                Some(g) if g.kind.gives_reason() => seen.read_in_part = true,
                Some(_) => seen.gap = true,
                None => idle_seen = true,
            }
        }
        if idle_seen && seen.gap && seen.read_in_part {
            break;
        }
    }
    let values: Vec<&Value> = values.into_iter().filter(|v| !idle(v)).collect();
    Census { span: Span::of(&spec.scale, values), seen, levels, idle: idle_seen, first }
}

pub(crate) fn exact_where_cut(text: &Formatted) -> std::borrow::Cow<'_, Formatted> {
    if text.unabbreviated.contains('<') && !text.exact.is_empty() {
        std::borrow::Cow::Owned(Formatted { unabbreviated: text.exact.clone(), ..text.clone() })
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}
