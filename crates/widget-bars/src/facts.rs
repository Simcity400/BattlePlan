use std::borrow::Cow;
use std::sync::Arc;

use widget_core::format::NOT_APPLICABLE_LABEL;
use widget_core::model::{Paint, Table};
use widget_core::tooltip::{EXACT_VALUE, TipRow, TipValue, Tone};
use widget_core::value::Reason;
use widget_core::{Fact, Fixed, Format, Look, Share, TextValue, Value};

use crate::layout::{BarTarget, Cols, Side, cell, name_of, unrecorded};
use crate::model::Form;

pub const PARTS_EXCEED: &str = "The parts add up to more than the whole, so no share of it can be drawn.";
pub const SHORTFALL: &str = "Shortfall";
const SHARES: &str = "Shares";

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

fn tip_row(f: &Fact<'_>) -> TipRow {
    TipRow::new(f.label, TipValue::of(f.text()))
}

pub struct Part<'a> {
    pub key: &'a Arc<str>,
    pub paint: Option<Paint>,
    pub count: Fact<'a>,
    pub share: Option<Share>,
}

pub enum Shape<'a> {
    Race { value: Fact<'a>, target: Option<Fact<'a>>, shortfall: Option<Fact<'a>>, parts: Vec<Part<'a>> },
    Shares { whole: Fact<'a>, parts: Vec<Part<'a>> },
    Sides { left: Fact<'a>, right: Fact<'a> },
    Split { ours: Option<Fact<'a>>, theirs: Option<(Option<&'a TextValue>, Fact<'a>)> },
    Net { value: Fact<'a>, inflow: Option<Fact<'a>>, outflow: Option<Fact<'a>>, caption: Option<&'a str> },
}

#[derive(Clone, Copy, Default)]
pub struct Said<'a> {
    pub primary: Option<&'a str>,
    pub note: Option<&'a str>,
    pub shortfall: Option<&'a str>,
}

impl Said<'_> {
    pub fn joined(&self) -> Option<String> {
        let parts: Vec<&str> = [self.primary, self.note, self.shortfall].into_iter().flatten().collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    }
}

pub struct Facts<'a> {
    pub name: Option<&'a TextValue>,
    pub shape: Shape<'a>,
    pub withheld: Option<Reason>,
    pub readout: Said<'a>,
}

fn text_at<'a>(t: &'a Table, i: usize, c: Option<usize>) -> Option<&'a str> {
    cell(t, i, c).text().and_then(TextValue::text).map(|x| x.as_str())
}

fn parts_of<'a>(t: &'a Table, cols: &Cols, i: usize) -> Vec<Part<'a>> {
    cols.parts.iter().map(|&c| Part { key: &t.columns()[c].key, paint: t.columns()[c].paint, count: fact_at(t, i, c), share: None }).collect()
}

fn exceeds(parts: &[Part<'_>], whole: &Value) -> bool {
    let Some(whole) = whole.measured() else { return false };
    let mut sum = Fixed::ZERO;
    for p in parts {
        if let Some(m) = p.count.value.measured() {
            match sum.checked_add(m) {
                Ok(s) => sum = s,
                Err(_) => return true,
            }
        }
    }
    sum > whole
}

pub fn compose<'a>(t: &'a Table, cols: &Cols, form: Form, i: usize) -> Facts<'a> {
    let required = |c: Option<usize>, fallback: &'a Format| c.map_or_else(|| Fact::new("", Cow::Owned(unrecorded()), fallback), |c| fact_at(t, i, c));
    static INTEGER: Format = Format::Integer;
    let mut withheld = None;
    let shape = match form {
        Form::Race => {
            let value = required(cols.value, &INTEGER);
            let target = held(t, i, cols.target);
            let shortfall = target.as_ref().and_then(|n| {
                let gap = n.value.difference(&value.value).ok()?;
                gap.measured().is_some_and(|g| g > Fixed::ZERO).then(|| Fact::new(SHORTFALL, Cow::Owned(gap), value.format()))
            });
            let parts = parts_of(t, cols, i);
            if exceeds(&parts, &value.value) {
                withheld = Some(fixed(PARTS_EXCEED));
            }
            Shape::Race { value, target, shortfall, parts }
        }
        Form::Shares | Form::Stacked => {
            let whole = required(cols.whole, &INTEGER);
            let mut parts = parts_of(t, cols, i);
            if exceeds(&parts, &whole.value) {
                withheld = Some(fixed(PARTS_EXCEED));
            } else {
                for p in &mut parts {
                    p.share = Some(Share::of(&p.count.value, &whole.value));
                }
            }
            Shape::Shares { whole, parts }
        }
        Form::Paired | Form::StackedPair => Shape::Sides { left: required(cols.left, &INTEGER), right: required(cols.right, &INTEGER) },
        Form::Split => {
            let ours = held(t, i, cols.value);
            let theirs = held(t, i, cols.opp_value).map(|f| (cell(t, i, cols.opp_name).text(), f));
            Shape::Split { ours, theirs }
        }
        Form::Net => Shape::Net { value: required(cols.value, &INTEGER), inflow: held(t, i, cols.inflow), outflow: held(t, i, cols.outflow), caption: text_at(t, i, cols.caption) },
    };
    let readout = Said { primary: text_at(t, i, cols.readout), note: text_at(t, i, cols.note), shortfall: text_at(t, i, cols.shortfall) };
    Facts { name: cell(t, i, cols.name).text(), shape, withheld, readout }
}

fn part_said(p: &Part<'_>) -> String {
    let counted = spoken_as(&p.count);
    match p.share.as_ref().filter(|s| s.value.measured().is_some() && p.count.value.measured().is_some()) {
        Some(s) => format!("{counted} ({})", s.text().spoken),
        None => counted,
    }
}

fn part_rows(p: &Part<'_>, target: &BarTarget, rows: &mut Vec<TipRow>) {
    let lit = matches!(target, BarTarget::Part(_, k) if k == p.key);
    let dress = |row: TipRow| {
        let row = if let Some(paint) = p.paint { row.swatch(paint) } else { row };
        if lit { row.tone(Tone::Positive) } else { row }
    };
    let count = p.count.text();
    match &p.share {
        Some(s) if matches!(count.look, Look::Figure | Look::Zero) && matches!(s.text().look, Look::Figure | Look::Zero) => {
            rows.push(dress(TipRow::new(p.count.label, TipValue::Exact(format!("{} ({})", count.exact, s.text().exact)))));
        }
        Some(s) => {
            rows.push(dress(tip_row(&p.count)));
            rows.push(dress(TipRow::new(format!("{} share", p.count.label), TipValue::of(s.text()))));
        }
        None => rows.push(dress(tip_row(&p.count))),
    }
}

fn exact_row(f: &Fact<'_>, rows: &mut Vec<TipRow>) {
    let t = f.text();
    if matches!(t.look, Look::Figure | Look::Zero) && t.exact != t.drawn {
        rows.push(TipRow::new(EXACT_VALUE, TipValue::Exact(t.exact.clone())));
    }
}

impl Facts<'_> {
    pub fn printed(&self, readout_shown: bool) -> String {
        match &self.shape {
            Shape::Race { value, .. } => match self.readout.joined().filter(|_| readout_shown) {
                Some(r) => r,
                None => value.text().drawn.clone(),
            },
            Shape::Shares { whole, parts } => {
                if whole.text().look.is_missing() {
                    return whole.text().drawn.clone();
                }
                if self.withheld.is_some() {
                    return NOT_APPLICABLE_LABEL.to_owned();
                }
                let drawn: Vec<String> = parts
                    .iter()
                    .filter(|p| p.count.amount().is_some_and(|m| m > 0.0))
                    .filter_map(|p| p.share.as_ref().map(|s| format!("{} {}", p.count.label, s.text().drawn)))
                    .collect();
                drawn.join(", ")
            }
            Shape::Sides { left, right } => format!("{} {}, {} {}", left.label, left.text().drawn, right.label, right.text().drawn),
            Shape::Split { ours, theirs } => {
                let mut said: Vec<String> = ours.iter().map(|f| f.text().drawn.clone()).collect();
                if let Some((name, f)) = theirs {
                    said.push(format!("{}: {}", name.map(|n| name_of(n).drawn).unwrap_or_default(), f.text().drawn));
                }
                said.join(", ")
            }
            Shape::Net { value, .. } => value.text().drawn.clone(),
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
            Shape::Sides { left, right } => said.extend([spoken_as(&left), spoken_as(&right)]),
            Shape::Split { ours, theirs } => {
                said.extend(ours.iter().map(|f| f.text().spoken.clone()));
                if let Some((name, f)) = theirs {
                    said.push(format!("{}: {}", name.map(|n| name_of(n).spoken).unwrap_or_default(), f.text().spoken));
                }
            }
            Shape::Net { value, inflow, outflow, caption } => {
                said.push(value.text().spoken.clone());
                said.extend(caption.map(str::to_owned));
                said.extend(inflow.iter().chain(outflow).map(spoken_as));
            }
        }
        if let Some(r) = &self.withheld {
            said.push(r.as_str().to_owned());
        }
        said.extend(self.readout.joined());
        said.join(", ")
    }

    pub fn tip_rows(&self, target: &BarTarget, readout_label: &str) -> Vec<TipRow> {
        let mut rows = Vec::new();
        match &self.shape {
            Shape::Race { value, target: need, shortfall, parts } => {
                exact_row(value, &mut rows);
                rows.push(tip_row(&value));
                rows.extend(need.iter().chain(shortfall).map(tip_row));
                for p in parts {
                    part_rows(p, target, &mut rows);
                }
            }
            Shape::Shares { whole, parts } => {
                rows.push(tip_row(&whole));
                for p in parts {
                    part_rows(p, target, &mut rows);
                }
            }
            Shape::Sides { left, right } => {
                for (f, side) in [(left, Side::Left), (right, Side::Right)] {
                    let row = tip_row(&f);
                    rows.push(if matches!(target, BarTarget::Side(_, s) if *s == side) { row.tone(Tone::Positive) } else { row });
                }
            }
            Shape::Split { ours, theirs } => match (target, theirs) {
                (BarTarget::Opponent(_), Some((_, f))) => rows.push(tip_row(&f)),
                _ => {
                    if let Some(f) = ours {
                        exact_row(f, &mut rows);
                        rows.push(tip_row(&f));
                    }
                }
            },
            Shape::Net { value, inflow, outflow, .. } => {
                exact_row(value, &mut rows);
                rows.push(tip_row(&value));
                rows.extend(inflow.iter().chain(outflow).map(tip_row));
            }
        }
        if let Some(r) = &self.withheld {
            rows.push(TipRow::new(SHARES, TipValue::NotApplicable(r.as_str().to_owned())));
        }
        if let Some(r) = self.readout.joined() {
            rows.push(TipRow::new(readout_label, TipValue::Text(r)));
        }
        rows
    }
}
