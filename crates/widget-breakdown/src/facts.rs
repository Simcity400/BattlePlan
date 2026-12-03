use std::borrow::Cow;
use std::sync::Arc;

use widget_core::art::ART_UNSHOWN;
use widget_core::format::{FormatOptions, format_text};
use widget_core::model::{Cell, Table};
use widget_core::tooltip::{TipRow, TipValue};
use widget_core::value::Reason;
use widget_core::{Fact, Fixed, Format, Formatted, Share, TextValue, Value};

use crate::model::{BreakdownSpec, col};

pub const AT_LEAST: &str = "The whole is only a lower bound, so no share of it can be given.";
pub const NEGATIVE: &str = "A part is below zero, so the parts cannot be read as shares of the whole.";
pub const EXCEEDS: &str = "The parts add up to more than the whole, so no share of it can be given.";
pub const UNSPLIT: &str = "The breakdown is not recorded: the reply holds no parts.";
pub const SPLIT_NEGATIVE: &str = "A sub-part is below zero, so this part cannot be split to scale.";
pub const SPLIT_EXCEEDS: &str = "The sub-parts add up to more than this part, so it cannot be split to scale.";
pub const SPLIT_UNREAD: &str = "This part is not recorded, so its sub-parts cannot be drawn to scale.";
pub const BELOW_ZERO: &str = "This part is below zero, so no slice or tile can show it.";
pub const NO_CELL: &str = "This reading holds no value for this part.";
pub const REST: &str = "Not accounted for";
pub const NOT_DRAWN: &str = "Not drawn";
pub const UNDRAWN: &str = "Nothing here can be drawn to scale.";
pub const REST_REASON: &str = "No recorded part accounts for this much of the whole.";
const SHARE: &str = "Share";
const PICTURE: &str = "Picture";
const NAME: &str = "Name";
const COVERAGE: &str = "Coverage";

pub fn reason(text: &'static str) -> Reason {
    Reason::new(text).expect("a fixed reason")
}

pub fn unrecorded() -> Value {
    Value::NotRecorded(reason(NO_CELL))
}

pub fn name_of(t: &TextValue) -> Formatted {
    format_text(t, &FormatOptions { figure: Some(NAME), ..FormatOptions::default() })
}

#[derive(Clone, Debug, Default)]
pub struct Cols {
    pub name: usize,
    pub art: usize,
    pub paint: usize,
    pub parent: usize,
    pub tint: usize,
    pub value: usize,
    pub count: usize,
    pub note: usize,
    pub country: Option<usize>,
}

impl Cols {
    pub fn of(t: &Table) -> Self {
        let c = |k: &str| t.column(k).expect("a checked breakdown column");
        Cols { name: c(col::NAME), art: c(col::ART), paint: c(col::PAINT), parent: c(col::PARENT), tint: c(col::TINT), value: c(col::VALUE), count: c(col::COUNT), note: c(col::NOTE), country: t.column(col::COUNTRY) }
    }
}

pub fn country_of<'a>(t: &'a Table, cols: &Cols, row: usize) -> Option<&'a str> {
    cols.country
        .and_then(|c| t.cell(row, c).text())
        .and_then(TextValue::text)
        .map(|s| s.as_str())
        .filter(|s| !s.is_empty())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tree {
    pub parts: Vec<usize>,
    pub parent: Vec<Option<usize>>,
    pub kids: Vec<Vec<usize>>,
    pub depth: Vec<u8>,
}

impl Tree {
    pub fn of(t: &Table, cols: &Cols) -> Self {
        let n = t.len();
        let mut tree = Tree { parts: Vec::new(), parent: vec![None; n], kids: vec![Vec::new(); n], depth: vec![0; n] };
        for i in 0..n {
            match t.cell(i, cols.parent).key().and_then(|p| t.position(p)) {
                Some(p) => {
                    tree.parent[i] = Some(p);
                    tree.depth[i] = tree.depth[p] + 1;
                    tree.kids[p].push(i);
                }
                None => tree.parts.push(i),
            }
        }
        tree
    }
}

pub struct Item<'a> {
    pub row: usize,
    pub name: &'a TextValue,
    pub value: Fact<'a>,
    pub share: Option<Share>,
    pub within: Option<(Share, &'a TextValue)>,
    pub count: Option<Fact<'a>>,
    pub note: Option<&'a str>,
    pub below_zero: bool,
    pub split: Split,
    pub art: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Split {
    None,
    Drawn { rest: Option<Value> },
    Withheld(Reason),
}

pub struct Whole<'a> {
    pub value: Fact<'a>,
    pub withheld: Option<Reason>,
    pub unsplit: Option<Reason>,
    pub rest: Option<Value>,
    pub comparison: Option<Fact<'a>>,
}

pub fn shown_children(t: &Table, cols: &Cols, tree: &Tree, i: usize) -> Vec<usize> {
    let kids = &tree.kids[i];
    if let [only] = kids.as_slice()
        && tree.depth[i] == 0
        && tree.kids[*only].is_empty()
        && t.cell(*only, cols.name) == t.cell(i, cols.name)
        && t.cell(*only, cols.value) == t.cell(i, cols.value)
    {
        return Vec::new();
    }
    kids.clone()
}

fn value_of<'a>(t: &'a Table, i: usize, c: usize, label: &'a str, format: &'a Format) -> Fact<'a> {
    Fact::new(label, cell_value(t, i, c), format)
}

fn measured_sum<'a>(values: impl Iterator<Item = &'a Value>) -> Option<(Fixed, bool)> {
    let mut sum = Fixed::ZERO;
    let mut negative = false;
    for v in values {
        if let Some(m) = v.measured() {
            negative |= m.is_negative();
            sum = sum.checked_add(m).ok()?;
        }
    }
    Some((sum, negative))
}

fn rest_of(whole: &Value, parts: &[&Value]) -> Option<Value> {
    let sum = Value::sum(parts.iter().copied()).ok()?;
    let rest = whole.difference(&sum).ok()?;
    rest.measured().filter(|r| *r > Fixed::ZERO).map(|_| rest)
}

pub fn split_of(t: &Table, cols: &Cols, part: &Value, kids: &[usize]) -> Split {
    if kids.is_empty() {
        return Split::None;
    }
    let held: Vec<Cow<'_, Value>> = kids.iter().map(|&k| cell_value(t, k, cols.value)).collect();
    let values: Vec<&Value> = held.iter().map(|v| &**v).collect();
    let Some(p) = part.measured() else { return Split::Withheld(reason(SPLIT_UNREAD)) };
    match measured_sum(values.iter().copied()) {
        None => Split::Withheld(reason(SPLIT_EXCEEDS)),
        Some((_, true)) => Split::Withheld(reason(SPLIT_NEGATIVE)),
        Some((sum, false)) if sum > p => Split::Withheld(reason(SPLIT_EXCEEDS)),
        Some(_) => Split::Drawn { rest: rest_of(part, &values) },
    }
}

pub fn whole<'a>(t: &'a Table, cols: &Cols, tree: &Tree, spec: &'a BreakdownSpec) -> Whole<'a> {
    let value = Fact::new(&spec.label, Cow::Borrowed(&spec.whole), &spec.format);
    let comparison = spec.comparison.as_ref().map(|c| Fact::new(&c.label, Cow::Borrowed(&c.value), &spec.format));
    if tree.parts.is_empty() {
        let why = spec.unsplit.as_ref().and_then(|w| Reason::new(w.clone()).ok()).unwrap_or_else(|| reason(UNSPLIT));
        return Whole { value, withheld: None, unsplit: Some(why), rest: None, comparison };
    }
    let held: Vec<Cow<'_, Value>> = tree.parts.iter().map(|&i| cell_value(t, i, cols.value)).collect();
    let parts: Vec<&Value> = held.iter().map(|v| &**v).collect();
    let sums = measured_sum(parts.iter().copied());
    let at_least = matches!(spec.whole, Value::Partial { bound: widget_core::Bound::AtLeast, .. });
    let withheld = match (sums, spec.whole.measured()) {
        (_, None) => None,
        (Some((_, true)), _) => Some(reason(NEGATIVE)),
        (None, Some(_)) => Some(reason(EXCEEDS)),
        (Some((sum, false)), Some(w)) if sum > w => Some(reason(EXCEEDS)),
        _ if at_least => Some(reason(AT_LEAST)),
        _ => None,
    };
    let rest = if withheld.is_none() || at_least { rest_of(&spec.whole, &parts) } else { None };
    Whole { value, withheld, unsplit: None, rest, comparison }
}

pub fn cell_value(t: &Table, i: usize, c: usize) -> Cow<'_, Value> {
    t.cell(i, c).value().map_or_else(|| Cow::Owned(unrecorded()), Cow::Borrowed)
}

pub fn item<'a>(t: &'a Table, cols: &Cols, tree: &Tree, spec: &'a BreakdownSpec, whole: &Whole<'_>, i: usize) -> Item<'a> {
    static NO_NAME: std::sync::LazyLock<TextValue> = std::sync::LazyLock::new(|| TextValue::NotRecorded(reason(crate::model::NO_NAME)));
    let name = t.cell(i, cols.name).text().unwrap_or(&NO_NAME);
    let value = value_of(t, i, cols.value, &spec.label, &spec.format);
    let share = match (&whole.withheld, &whole.unsplit) {
        (None, None) => Some(Share::of(&value.value(), &spec.whole)),
        _ => None,
    };
    let within = tree.parent[i].and_then(|p| {
        let pv = t.cell(p, cols.value).value()?;
        let ok = matches!(split_of(t, cols, pv, &tree.kids[p]), Split::Drawn { .. });
        ok.then(|| (Share::of(&value.value(), pv), t.cell(p, cols.name).text().unwrap_or(&NO_NAME)))
    });
    let count = t.cell(i, cols.count).value().map(|_| value_of(t, i, cols.count, spec.count_label.as_deref().unwrap_or(col::COUNT), &spec.format));
    let note = t.cell(i, cols.note).text().and_then(TextValue::text).map(|x| x.as_str());
    let below_zero = value.value().measured().is_some_and(Fixed::is_negative);
    let kids = shown_children(t, cols, tree, i);
    let split = split_of(t, cols, &value.value(), &kids);
    Item { row: i, name, value, share, within, count, note, below_zero, split, art: None }
}

pub fn art_of<'a>(t: &'a Table, cols: &Cols, i: usize) -> Option<&'a widget_core::Art> {
    match t.cell(i, cols.art) {
        Cell::Art(a) => Some(a),
        _ => None,
    }
}

fn spoken_as(f: &Fact<'_>) -> String {
    format!("{} {}", f.label, f.text().spoken)
}

impl Whole<'_> {
    pub fn speech(&self, unit: Option<&str>) -> String {
        let mut said = vec![spoken_as(&self.value)];
        said.extend(unit.map(str::to_owned));
        said.extend(self.withheld.iter().chain(&self.unsplit).map(|r| r.as_str().to_owned()));
        if let Some(rest) = &self.rest {
            said.push(format!("{REST} {}", Fact::new("", Cow::Borrowed(rest), self.value.format()).text().spoken));
        }
        said.extend(self.comparison.iter().map(spoken_as));
        said.join(", ")
    }

    pub fn tip_rows(&self, note: Option<&str>) -> Vec<TipRow> {
        let mut rows = vec![TipRow::of(self.value.label, self.value.text())];
        if let Some(r) = &self.withheld {
            rows.push(TipRow::new(SHARE, TipValue::NotApplicable(r.as_str().to_owned())));
        }
        if let Some(r) = &self.unsplit {
            rows.push(TipRow::new(SHARE, TipValue::NotRecorded(r.as_str().to_owned())));
        }
        if let Some(rest) = &self.rest {
            rows.push(TipRow::of(REST, Fact::new("", Cow::Borrowed(rest), self.value.format()).text()));
        }
        if let Some(c) = &self.comparison {
            let mut row = TipRow::of(c.label, c.text());
            if let Some(n) = note {
                row = TipRow { value: match row.value {
                    TipValue::Figure(e) => TipValue::Figure(format!("{e} ({n})")),
                    other => other,
                }, ..row };
            }
            rows.push(row);
        }
        rows
    }
}

impl Item<'_> {
    pub fn speech(&self) -> String {
        let mut said = vec![self.value.text().spoken.clone()];
        match &self.share {
            Some(s) if self.value.value().measured().is_some() => said.push(format!("{} {}", SHARE.to_lowercase(), s.text().spoken)),
            _ => {}
        }
        if let Some((s, of)) = &self.within
            && self.value.value().measured().is_some()
        {
            said.push(format!("{} of {}", s.text().spoken, name_of(of).spoken));
        }
        said.extend(self.count.iter().map(spoken_as));
        if self.below_zero {
            said.push(BELOW_ZERO.to_owned());
        }
        if let Split::Withheld(r) = &self.split {
            said.push(r.as_str().to_owned());
        }
        if let Value::Partial { reason, .. } = &*self.value.value() {
            said.push(reason.as_str().to_owned());
        }
        said.extend(self.note.map(str::to_owned));
        said.extend(self.art.as_ref().map(|a| format!("{a} {ART_UNSHOWN}")));
        said.join(", ")
    }

    pub fn tip_rows(&self, withheld: Option<&Reason>) -> Vec<TipRow> {
        let mut rows = vec![TipRow::of(self.value.label, self.value.text())];
        if self.value.value().measured().is_some() {
            match (&self.share, withheld) {
                (Some(s), _) => rows.push(TipRow::of(SHARE, s.text())),
                (None, Some(r)) => rows.push(TipRow::new(SHARE, TipValue::NotApplicable(r.as_str().to_owned()))),
                (None, None) => {}
            }
            if let Some((s, of)) = &self.within {
                rows.push(TipRow::of(format!("{SHARE} of {}", name_of(of).drawn), s.text()));
            }
        }
        if let Some(c) = &self.count {
            rows.push(TipRow::of(c.label, c.text()));
        }
        if let n @ (TextValue::Partial { .. } | TextValue::NotRecorded(_) | TextValue::Pending(_) | TextValue::NotApplicable(_)) = self.name {
            rows.push(TipRow::of(NAME, &name_of(n)));
        }
        if let Value::Partial { reason, .. } = &*self.value.value() {
            rows.push(TipRow::new(COVERAGE, TipValue::Text(reason.as_str().to_owned())));
        }
        if self.below_zero {
            rows.push(TipRow::new(PICTURE, TipValue::NotApplicable(BELOW_ZERO.to_owned())));
        }
        if let Split::Withheld(r) = &self.split {
            rows.push(TipRow::new(SHARE, TipValue::NotApplicable(r.as_str().to_owned())));
        }
        if let Some(n) = self.note {
            rows.push(TipRow::new("", TipValue::Text(n.to_owned())));
        }
        if let Some(a) = &self.art {
            rows.push(TipRow::new(PICTURE, TipValue::NotRecorded(format!("{a} {ART_UNSHOWN}"))));
        }
        rows
    }
}
