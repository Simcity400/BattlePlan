use std::borrow::Cow;
use std::sync::Arc;

use widget_core::model::{Paint, Table};
use widget_core::tooltip::{TipRow, TipValue};
use widget_core::value::Reason;
use widget_core::format::{FormatOptions, format_text};
use widget_core::model::RowKey;
use widget_core::{Bound, Fact, Fixed, Format, Formatted, Look, Share, Shown, Text, TextValue, Value};

use crate::layout::{Cols, Side, cell, name_of, unrecorded};
use crate::model::{BarsModel, BarsSpec, Form};
use crate::ratio::{self, Ratio};

pub const PARTS_EXCEED: &str = "The parts add up to more than the whole, so no share of it can be drawn.";
pub const SHORTFALL: &str = "Shortfall";
pub const NEGATIVE_WHOLE: &str = "The whole is below zero, so it cannot be split into its parts.";
const SHARES: &str = "Shares";
const PARTS: &str = "Parts";
const CAPTION: &str = "Caption";
const RANK_LABEL: &str = "Rank";
pub const OTHER: &str = "Other";
pub const OTHER_PART: &str = "part:~other";
const UNSUMMED: &str = "The parts counted in Other are too large to add together.";

fn fixed(text: &'static str) -> Reason {
    Reason::new(text).expect("a fixed reason")
}

fn fact_at<'a>(t: &'a Table, i: usize, c: usize) -> Fact<'a> {
    let column = &t.columns()[c];
    let value = t.cell(i, c).value().map_or_else(|| Cow::Owned(unrecorded()), Cow::Borrowed);
    Fact::new(&column.label, value, &column.format)
}

fn held<'a>(t: &'a Table, i: usize, c: Option<usize>) -> Option<Fact<'a>> {
    let c = c?;
    t.cell(i, c).value().is_some().then(|| fact_at(t, i, c))
}

fn spoken_as(f: &Fact<'_>) -> String {
    format!("{} {}", f.label, f.text().spoken)
}

pub const RANK: &str = "rank";
pub const VALUE: &str = "value";
pub const TARGET: &str = "target";
pub const SHORTFALL_FACT: &str = "shortfall";
pub const WHOLE: &str = "whole";
pub const PART: &str = "part";
pub const SHARE: &str = "share";
pub const LEFT: &str = "left";
pub const RIGHT: &str = "right";
pub const RATIO: &str = "ratio";
pub const OURS: &str = "ours";
pub const THEIRS: &str = "theirs";
pub const INFLOW: &str = "inflow";
pub const OUTFLOW: &str = "outflow";
pub const CAPTION_FACT: &str = "caption";
pub const READOUT: &str = "readout";

pub fn fact(field: &'static str) -> widget_core::tooltip::Of {
    widget_core::tooltip::Of::field(field)
}

fn tip_row(f: &Fact<'_>) -> TipRow {
    TipRow::of(f.label, f.text())
}

pub fn status_row(label: &str, status: &TextValue) -> TipRow {
    let f = text_of(status);
    let printed = f.drawn.clone();
    TipRow::new(label, tip_text(f, printed))
}

pub fn fact_rows(t: &Table, i: usize) -> impl Iterator<Item = TipRow> + '_ {
    t.columns().iter().enumerate().filter(|(_, c)| c.key.starts_with(crate::model::col::FACT)).filter_map(move |(c, column)| match t.cell(i, c) {
        widget_core::model::Cell::Text(text) => Some(status_row(&column.label, text)),
        widget_core::model::Cell::Value(v) => Some(TipRow::of(&*column.label, &widget_core::fact::printed(v, &column.format))),
        _ => None,
    })
}

pub fn text_of(t: &TextValue) -> Formatted {
    format_text(t, &FormatOptions::default())
}

fn tip_text(f: Formatted, printed: String) -> TipValue {
    if matches!(f.look, Look::Figure | Look::Zero) && f.reason.is_none() { TipValue::Text(printed) } else { TipValue::of(&Formatted { exact: printed.clone(), unabbreviated: printed.clone(), drawn: printed, ..f }) }
}

pub fn tween_to<'a>(model: &BarsModel, next: Option<&'a BarsModel>) -> Option<&'a BarsModel> {
    next.filter(|n| n.spec.0.form == model.spec.0.form)
}

pub fn tweens(now: &Facts<'_>, next: &Facts<'_>) -> bool {
    now.splits() && next.splits()
}

pub struct Part<'a> {
    pub key: Arc<str>,
    pub paint: Option<Paint>,
    pub count: Fact<'a>,
    pub share: Option<Share>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum About {
    Row,
    Part(Arc<str>),
    Side(Side),
}

pub enum Shape<'a> {
    Race { value: Fact<'a>, target: Option<Fact<'a>>, shortfall: Option<Fact<'a>>, parts: Vec<Part<'a>> },
    Shares { whole: Fact<'a>, parts: Vec<Part<'a>> },
    Sides { left: Fact<'a>, right: Fact<'a>, ratio: Option<(Ratio, u8)> },
    Split { ours: Option<Fact<'a>>, theirs: Option<(Option<&'a TextValue>, Fact<'a>)>, opponent: Option<&'a RowKey> },
    Net { value: Fact<'a>, inflow: Option<Fact<'a>>, outflow: Option<Fact<'a>>, caption: Option<&'a TextValue> },
}

#[derive(Clone, Copy, Default)]
pub struct Said<'a> {
    pub primary: Option<&'a TextValue>,
    pub note: Option<&'a TextValue>,
    pub shortfall: Option<&'a TextValue>,
}

impl Said<'_> {
    fn items(&self) -> impl Iterator<Item = &TextValue> {
        [self.primary, self.note, self.shortfall].into_iter().flatten()
    }

    pub fn joined(&self) -> Option<String> {
        let parts: Vec<String> = self.items().map(|t| text_of(t).spoken).collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    }

    pub fn printed(&self) -> Option<String> {
        let parts: Vec<String> = self.items().map(|t| text_of(t).drawn).collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    }

    pub fn shown(&self) -> Shown {
        self.items().map(|t| Shown::of(text_of(t).look)).max().unwrap_or(Shown::Exact)
    }

    fn tip(&self) -> Option<TipValue> {
        let printed = self.printed()?;
        let worst = self.items().map(text_of).max_by_key(|f| (Shown::of(f.look), f.reason.is_some()))?;
        Some(tip_text(worst, printed))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Rank {
    At(i64),
    Tied(i64),
}

pub struct Facts<'a> {
    pub unsplit: Option<Reason>,
    pub name: Option<&'a TextValue>,
    pub rank: Option<Rank>,
    pub art: Option<Arc<str>>,
    pub opp_art: Option<Arc<str>>,
    pub shape: Shape<'a>,
    pub withheld: Option<Reason>,
    pub readout: Said<'a>,
}

fn text_at<'a>(t: &'a Table, i: usize, c: Option<usize>) -> Option<&'a TextValue> {
    cell(t, i, c).text()
}

fn parts_of<'a>(t: &'a Table, cols: &Cols, i: usize) -> Vec<Part<'a>> {
    let mut parts: Vec<Part<'a>> = cols.parts.iter().map(|&c| Part { key: t.columns()[c].key.clone(), paint: cols.part_paint(t, c), count: fact_at(t, i, c), share: None }).collect();
    if let Some(&first) = cols.other.first() {
        let values: Vec<Value> = cols.other.iter().map(|&c| t.cell(i, c).value().cloned().unwrap_or_else(unrecorded)).collect();
        let sum = Value::sum(values.iter()).unwrap_or_else(|_| Value::NotRecorded(fixed(UNSUMMED)));
        parts.push(Part { key: Arc::from(OTHER_PART), paint: cols.other_paint, count: Fact::new(OTHER, Cow::Owned(sum), &t.columns()[first].format), share: None });
    }
    parts
}

fn exceeds(parts: &[Part<'_>], whole: &Value) -> bool {
    let Some(whole) = whole.measured() else { return false };
    let mut sum = Fixed::ZERO;
    for p in parts {
        if let Some(m) = p.count.value().measured() {
            match sum.checked_add(m) {
                Ok(s) => sum = s,
                Err(_) => return true,
            }
        }
    }
    sum > whole
}

pub fn tied(t: &Table, cols: &Cols, i: usize) -> bool {
    let rank_at = |j: Option<usize>| j.filter(|&j| j < t.len()).and_then(|j| cell(t, j, cols.rank).int());
    rank_at(Some(i)).is_some_and(|n| rank_at(i.checked_sub(1)) == Some(n) || rank_at(Some(i + 1)) == Some(n))
}

pub fn ranked(t: &Table, cols: &Cols, i: usize) -> Option<String> {
    let n = cell(t, i, cols.rank).int()?;
    Some(if tied(t, cols, i) { format!("={n}") } else { n.to_string() })
}

pub fn compose<'a>(t: &'a Table, cols: &Cols, spec: &BarsSpec, i: usize) -> Facts<'a> {
    let form = spec.form;
    let required = |c: Option<usize>, fallback: &'a Format| c.map_or_else(|| Fact::new("", Cow::Owned(unrecorded()), fallback), |c| fact_at(t, i, c));
    static INTEGER: Format = Format::Integer;
    let mut withheld = None;
    let shape = match form {
        Form::Race => {
            let value = required(cols.value, &INTEGER).worded(text_at(t, i, cols.readout).and_then(TextValue::text).map(Text::as_str));
            let target = held(t, i, cols.target);
            let shortfall = target.as_ref().and_then(|n| {
                let gap = n.value().difference(value.value()).ok()?;
                gap.measured().is_some_and(|g| g > Fixed::ZERO).then(|| Fact::new(SHORTFALL, Cow::Owned(gap), value.format()))
            });
            let parts = parts_of(t, cols, i);
            if exceeds(&parts, value.value()) {
                withheld = Some(fixed(PARTS_EXCEED));
            }
            Shape::Race { value, target, shortfall, parts }
        }
        Form::Shares | Form::Stacked => {
            let whole = required(cols.whole, &INTEGER);
            let mut parts = parts_of(t, cols, i);
            let negative = whole.value().measured().is_some_and(Fixed::is_negative);
            match (spec.unsplit.is_some(), negative, exceeds(&parts, whole.value())) {
                (true, ..) => {}
                (false, true, _) => withheld = Some(fixed(NEGATIVE_WHOLE)),
                (false, false, true) => withheld = Some(fixed(PARTS_EXCEED)),
                (false, false, false) => {
                    for p in &mut parts {
                        p.share = Some(Share::of(p.count.value(), whole.value()));
                    }
                }
            }
            Shape::Shares { whole, parts }
        }
        Form::Paired | Form::StackedPair => {
            let (left, right) = (required(cols.left, &INTEGER), required(cols.right, &INTEGER));
            let ratio = spec.ratio.filter(|_| form == Form::Paired).map(|(_, decimals)| (Ratio::of(left.value(), right.value()), decimals));
            Shape::Sides { left, right, ratio }
        }
        Form::Split => {
            let ours = held(t, i, cols.value);
            let theirs = held(t, i, cols.opp_value).map(|f| (cell(t, i, cols.opp_name).text(), f));
            Shape::Split { ours, theirs, opponent: cell(t, i, cols.opp).key() }
        }
        Form::Net => Shape::Net { value: required(cols.value, &INTEGER), inflow: held(t, i, cols.inflow), outflow: held(t, i, cols.outflow), caption: text_at(t, i, cols.caption) },
    };
    let readout = Said { primary: text_at(t, i, cols.readout), note: text_at(t, i, cols.note), shortfall: text_at(t, i, cols.shortfall) };
    let rank = cell(t, i, cols.rank).int().map(|n| if tied(t, cols, i) { Rank::Tied(n) } else { Rank::At(n) });
    let unsplit = spec.unsplit.as_ref().filter(|_| matches!(form, Form::Shares | Form::Stacked | Form::Race)).and_then(|w| Reason::new(w.clone()).ok());
    Facts { unsplit, name: cell(t, i, cols.name).text(), rank, art: None, opp_art: None, shape, withheld, readout }
}

fn part_said(p: &Part<'_>) -> String {
    let counted = spoken_as(&p.count);
    match p.share.as_ref().filter(|s| s.value().measured().is_some() && p.count.value().measured().is_some()) {
        Some(s) => format!("{counted} ({})", s.text().spoken),
        None => counted,
    }
}

fn part_rows(p: &Part<'_>, rows: &mut Vec<(About, TipRow)>) {
    let dress = |row: TipRow| (About::Part(p.key.clone()), row);
    let count = p.count.text();
    match &p.share {
        Some(s) if matches!(count.look, Look::Figure | Look::Zero) && matches!(s.text().look, Look::Figure | Look::Zero) => {
            let share = s.text();
            let percent = p.count.format().is_percent();
            let figure = if percent { share.unabbreviated.clone() } else { count.unabbreviated.clone() };
            let value = match count.reason.as_ref().or(share.reason.as_ref()) {
                Some(reason) => TipValue::Partial { figure, reason: reason.clone(), bound: Bound::Partial },
                None => TipValue::Figure(figure),
            };
            let row = TipRow::new(p.count.label, value);
            let row = if percent { row.about(fact(SHARE).part(p.key.clone())) } else { row.about(fact(PART).part(p.key.clone())).aside(fact(SHARE).part(p.key.clone()), share.unabbreviated.clone()) };
            rows.push(dress(row));
        }
        Some(s) => {
            rows.push(dress(tip_row(&p.count).about(fact(PART).part(p.key.clone()))));
            rows.push(dress(TipRow::of(format!("{} share", p.count.label), s.text()).about(fact(SHARE).part(p.key.clone()))));
        }
        None => rows.push(dress(tip_row(&p.count).about(fact(PART).part(p.key.clone())))),
    }
}

fn row_of(f: &Fact<'_>, field: &'static str) -> (About, TipRow) {
    (About::Row, tip_row(f).about(fact(field)))
}

impl Facts<'_> {
    pub fn splits(&self) -> bool {
        if self.withheld.is_some() || self.unsplit.is_some() {
            return false;
        }
        match &self.shape {
            Shape::Shares { whole, .. } => whole.amount().is_some_and(|w| w > 0.0),
            Shape::Race { value, .. } => value.amount().is_some(),
            _ => true,
        }
    }

    pub fn part_paint(&self, key: &str) -> Option<Paint> {
        match &self.shape {
            Shape::Shares { parts, .. } | Shape::Race { parts, .. } => parts.iter().find(|p| &*p.key == key).and_then(|p| p.paint),
            _ => None,
        }
    }

    pub fn leading_part(&self) -> Option<&Arc<str>> {
        if !self.splits() {
            return None;
        }
        let parts = match &self.shape {
            Shape::Shares { parts, .. } | Shape::Race { parts, .. } => parts,
            _ => return None,
        };
        parts.iter()
            .filter_map(|p| {
                let size = match &p.share {
                    Some(share) => share.fraction()?,
                    None => p.count.amount()?,
                };
                (size > 0.0).then_some((&p.key, size))
            })
            .min_by(|a, b| b.1.total_cmp(&a.1))
            .map(|(key, _)| key)
    }

    pub fn same_opponent(&self, next: &Facts<'_>) -> bool {
        match (&self.shape, &next.shape) {
            (Shape::Split { opponent: a, .. }, Shape::Split { opponent: b, .. }) => a == b,
            _ => false,
        }
    }

    pub fn speech(&self) -> String {
        let mut said: Vec<String> = Vec::new();
        match &self.shape {
            Shape::Race { value, target, shortfall, parts } => {
                said.push(value.text().spoken.clone());
                said.extend(target.iter().chain(shortfall).map(spoken_as));
                said.extend(parts.iter().map(part_said));
            }
            Shape::Shares { whole, parts } => {
                said.push(spoken_as(&whole));
                said.extend(parts.iter().map(part_said));
            }
            Shape::Sides { left, right, ratio } => {
                said.extend([spoken_as(left), spoken_as(right)]);
                said.extend(ratio.as_ref().map(|(r, decimals)| format!("{} {}", ratio::named(left.label, right.label), r.text(*decimals))));
            }
            Shape::Split { ours, theirs, .. } => {
                said.extend(ours.iter().map(|f| f.text().spoken.clone()));
                if let Some((name, f)) = theirs {
                    said.push(format!("{}: {}", name.map(|n| name_of(n).spoken).unwrap_or_default(), f.text().spoken));
                }
            }
            Shape::Net { value, inflow, outflow, caption } => {
                said.push(value.text().spoken.clone());
                said.extend(caption.map(|c| text_of(c).spoken));
                said.extend(inflow.iter().chain(outflow).map(spoken_as));
            }
        }
        said.extend(self.readout.joined());
        said.join(", ")
    }

    pub fn tip_rows(&self, opponent: bool, readout_label: &str) -> Vec<(About, TipRow)> {
        let mut rows = Vec::new();
        match &self.shape {
            Shape::Race { value, target, shortfall, parts } => {
                rows.push(row_of(value, VALUE));
                rows.extend(target.iter().map(|f| row_of(f, TARGET)));
                rows.extend(shortfall.iter().map(|f| row_of(f, SHORTFALL_FACT)));
                for p in parts.iter().filter(|p| p.count.text().look != Look::Zero) {
                    part_rows(p, &mut rows);
                }
            }
            Shape::Shares { whole, parts } => {
                rows.push(row_of(whole, WHOLE));
                let mut held: Vec<&Part<'_>> = parts.iter().filter(|p| p.count.text().look != Look::Zero || p.share.as_ref().is_some_and(|s| s.text().reason.is_some())).collect();
                held.sort_by(|a, b| b.count.amount().unwrap_or(f64::NEG_INFINITY).total_cmp(&a.count.amount().unwrap_or(f64::NEG_INFINITY)));
                for p in held {
                    part_rows(p, &mut rows);
                }
            }
            Shape::Sides { left, right, ratio } => {
                rows.extend([(About::Side(Side::Left), tip_row(left).about(fact(LEFT))), (About::Side(Side::Right), tip_row(right).about(fact(RIGHT)))]);
                if let Some((r, decimals)) = ratio {
                    let value = match r {
                        Ratio::Of(_) => TipValue::Figure(r.text(*decimals)),
                        Ratio::Bounded(_, why) => TipValue::Partial { figure: r.text(*decimals), reason: why.clone(), bound: Bound::Partial },
                        Ratio::Undivided => TipValue::NotApplicable(fixed(ratio::UNDIVIDED)),
                        Ratio::Unknown(why) => TipValue::NotRecorded(why.clone()),
                    };
                    rows.push((About::Row, TipRow::new(ratio::named(left.label, right.label), value).about(fact(RATIO))));
                }
            }
            Shape::Split { ours, theirs, .. } => match (opponent, theirs) {
                (true, Some((_, f))) => rows.push(row_of(f, THEIRS)),
                _ => {
                    if let Some(f) = ours {
                        rows.push(row_of(f, OURS));
                    }
                }
            },
            Shape::Net { value, inflow, outflow, caption } => {
                rows.push(row_of(value, VALUE));
                if let Some(c) = caption {
                    let f = text_of(c);
                    let printed = f.drawn.clone();
                    rows.push((About::Row, TipRow::new(CAPTION, tip_text(f, printed)).about(fact(CAPTION_FACT))));
                }
                rows.extend(inflow.iter().map(|f| row_of(f, INFLOW)));
                rows.extend(outflow.iter().map(|f| row_of(f, OUTFLOW)));
            }
        }
        if let Some(r) = &self.withheld {
            rows.push((About::Row, TipRow::new(SHARES, TipValue::NotApplicable(r.clone()))));
        }
        if let Some(r) = &self.unsplit {
            let label = if matches!(self.shape, Shape::Race { .. }) { PARTS } else { SHARES };
            rows.push((About::Row, TipRow::new(label, TipValue::NotRecorded(r.clone()))));
        }
        let figures_listed = matches!(self.shape, Shape::Race { .. }) && self.readout.note.is_some();
        if let Some(v) = self.readout.tip().filter(|_| !figures_listed) {
            rows.push((About::Row, TipRow::new(readout_label, v).about(fact(READOUT))));
        }
        match &self.rank {
            Some(Rank::At(n)) => rows.insert(0, (About::Row, TipRow::new(RANK_LABEL, TipValue::Figure(n.to_string())).about(fact(RANK)))),
            Some(Rank::Tied(n)) => rows.insert(0, (About::Row, TipRow::new(RANK_LABEL, TipValue::Figure(format!("={n}"))).about(fact(RANK)))),
            None => {}
        }
        rows
    }
}
