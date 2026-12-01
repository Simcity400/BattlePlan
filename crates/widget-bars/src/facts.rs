use std::borrow::Cow;
use std::sync::Arc;

use widget_core::model::Table;
use widget_core::tooltip::{EXACT_VALUE, TipRow, TipValue};
use widget_core::value::Reason;
use widget_core::art::ART_UNSHOWN;
use widget_core::format::{FormatOptions, format_text};
use widget_core::model::RowKey;
use widget_core::{Fact, Fixed, Format, Formatted, Look, Share, Shown, TextValue, Value};

use crate::layout::{Cols, Side, cell, name_of, unrecorded};
use crate::model::{BarsModel, BarsSpec, Form};

pub const PARTS_EXCEED: &str = "The parts add up to more than the whole, so no share of it can be drawn.";
pub const SHORTFALL: &str = "Shortfall";
pub const NEGATIVE_WHOLE: &str = "The whole is below zero, so it cannot be split into its parts.";
const SHARES: &str = "Shares";
const PARTS: &str = "Parts";
const CAPTION: &str = "Caption";
const PICTURE: &str = "Picture";
const RANK: &str = "Rank";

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

pub fn text_of(t: &TextValue) -> Formatted {
    format_text(t, &FormatOptions::default())
}

fn tip_text(f: Formatted, printed: String) -> TipValue {
    if matches!(f.look, Look::Figure | Look::Zero) { TipValue::Text(printed) } else { TipValue::of(&Formatted { exact: printed.clone(), drawn: printed, ..f }) }
}

pub fn tween_to<'a>(model: &BarsModel, next: Option<&'a BarsModel>) -> Option<&'a BarsModel> {
    next.filter(|n| n.spec.0.form == model.spec.0.form)
}

pub fn tweens(now: &Facts<'_>, next: &Facts<'_>) -> bool {
    now.splits() && next.splits()
}

pub struct Part<'a> {
    pub key: &'a Arc<str>,
    pub column: usize,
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
    Sides { left: Fact<'a>, right: Fact<'a> },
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
        let worst = self.items().map(text_of).max_by_key(|f| Shown::of(f.look))?;
        Some(tip_text(worst, printed))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Rank {
    At(i64),
    Withheld(Arc<str>),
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
    cols.parts.iter().map(|&c| Part { key: &t.columns()[c].key, column: c, count: fact_at(t, i, c), share: None }).collect()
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

pub fn compose<'a>(t: &'a Table, cols: &Cols, spec: &BarsSpec, i: usize) -> Facts<'a> {
    let form = spec.form;
    let required = |c: Option<usize>, fallback: &'a Format| c.map_or_else(|| Fact::new("", Cow::Owned(unrecorded()), fallback), |c| fact_at(t, i, c));
    static INTEGER: Format = Format::Integer;
    let mut withheld = None;
    let shape = match form {
        Form::Race => {
            let value = required(cols.value, &INTEGER);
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
        Form::Paired | Form::StackedPair => Shape::Sides { left: required(cols.left, &INTEGER), right: required(cols.right, &INTEGER) },
        Form::Split => {
            let ours = held(t, i, cols.value);
            let theirs = held(t, i, cols.opp_value).map(|f| (cell(t, i, cols.opp_name).text(), f));
            Shape::Split { ours, theirs, opponent: cell(t, i, cols.opp).key() }
        }
        Form::Net => Shape::Net { value: required(cols.value, &INTEGER), inflow: held(t, i, cols.inflow), outflow: held(t, i, cols.outflow), caption: text_at(t, i, cols.caption) },
    };
    let readout = Said { primary: text_at(t, i, cols.readout), note: text_at(t, i, cols.note), shortfall: text_at(t, i, cols.shortfall) };
    let rank = match (cell(t, i, cols.rank).int(), &spec.unranked) {
        (Some(n), _) => Some(Rank::At(n)),
        (None, Some(why)) if spec.ranks => Some(Rank::Withheld(why.clone())),
        _ => None,
    };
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
            rows.push(dress(TipRow::new(p.count.label, TipValue::Figure(format!("{} ({})", widget_core::tooltip::figure(count), widget_core::tooltip::figure(s.text()))))));
        }
        Some(s) => {
            rows.push(dress(tip_row(&p.count)));
            rows.push(dress(TipRow::new(format!("{} share", p.count.label), TipValue::of(s.text()))));
        }
        None => rows.push(dress(tip_row(&p.count))),
    }
}

fn exact_row(f: &Fact<'_>, rows: &mut Vec<(About, TipRow)>) {
    let t = f.text();
    if matches!(t.look, Look::Figure | Look::Zero) && t.exact != t.drawn {
        rows.push((About::Row, TipRow::new(EXACT_VALUE, TipValue::Figure(t.exact.clone()))));
    }
}

fn row_of(f: &Fact<'_>) -> (About, TipRow) {
    (About::Row, tip_row(f))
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
            Shape::Sides { left, right } => said.extend([spoken_as(&left), spoken_as(&right)]),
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
        if let Some(r) = self.withheld.as_ref().or(self.unsplit.as_ref()) {
            said.push(r.as_str().to_owned());
        }
        said.extend(self.readout.joined());
        said.extend(self.art.iter().chain(&self.opp_art).map(|a| format!("{a} {ART_UNSHOWN}")));
        said.join(", ")
    }

    pub fn tip_rows(&self, opponent: bool, readout_label: &str) -> Vec<(About, TipRow)> {
        let mut rows = Vec::new();
        match &self.shape {
            Shape::Race { value, target, shortfall, parts } => {
                exact_row(value, &mut rows);
                rows.push(row_of(value));
                rows.extend(target.iter().chain(shortfall).map(row_of));
                for p in parts {
                    part_rows(p, &mut rows);
                }
            }
            Shape::Shares { whole, parts } => {
                rows.push(row_of(whole));
                for p in parts {
                    part_rows(p, &mut rows);
                }
            }
            Shape::Sides { left, right } => {
                rows.extend([(About::Side(Side::Left), tip_row(left)), (About::Side(Side::Right), tip_row(right))]);
            }
            Shape::Split { ours, theirs, .. } => match (opponent, theirs) {
                (true, Some((_, f))) => rows.push(row_of(f)),
                _ => {
                    if let Some(f) = ours {
                        exact_row(f, &mut rows);
                        rows.push(row_of(f));
                    }
                }
            },
            Shape::Net { value, inflow, outflow, caption } => {
                exact_row(value, &mut rows);
                rows.push(row_of(value));
                if let Some(c) = caption {
                    let f = text_of(c);
                    let printed = f.drawn.clone();
                    rows.push((About::Row, TipRow::new(CAPTION, tip_text(f, printed))));
                }
                rows.extend(inflow.iter().chain(outflow).map(row_of));
            }
        }
        if let Some(r) = &self.withheld {
            rows.push((About::Row, TipRow::new(SHARES, TipValue::NotApplicable(r.as_str().to_owned()))));
        }
        if let Some(r) = &self.unsplit {
            let label = if matches!(self.shape, Shape::Race { .. }) { PARTS } else { SHARES };
            rows.push((About::Row, TipRow::new(label, TipValue::NotRecorded(r.as_str().to_owned()))));
        }
        if let Some(v) = self.readout.tip() {
            rows.push((About::Row, TipRow::new(readout_label, v)));
        }
        match &self.rank {
            Some(Rank::At(n)) => rows.insert(0, (About::Row, TipRow::new(RANK, TipValue::Figure(n.to_string())))),
            Some(Rank::Withheld(why)) => rows.insert(0, (About::Row, TipRow::new(RANK, TipValue::NotApplicable(why.to_string())))),
            None => {}
        }
        if let Some(a) = if opponent { &self.opp_art } else { &self.art } {
            rows.push((About::Row, TipRow::new(PICTURE, TipValue::NotRecorded(format!("{a} {ART_UNSHOWN}")))));
        }
        rows
    }
}
