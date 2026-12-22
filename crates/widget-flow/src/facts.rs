use std::borrow::Cow;
use std::sync::Arc;

pub const FACT_FIGURE: &str = "figure";
pub const FACT_AMOUNT: &str = "amount";

use widget_core::format::{FormatOptions, format_text};
use widget_core::model::{Cell, Paint, Row, RowKey, Table};
use widget_core::paint::{Pattern, Swatch};
use widget_core::series::{Dealt, SeriesColours};
use widget_core::tooltip::{TipRow, TipValue};
use widget_core::value::Reason;
use widget_core::{Art, Fact, Fixed, Format, Formatted, Look, Shown, TextValue, Value};

use crate::model::{FlowModel, Side, col};

pub(crate) const FLOWS: &str = "Flows";
pub const UNACCOUNTED: &str = "Not Accounted For";
pub(crate) const PARTNERS: &str = "Partners";
pub const PAIRS: &str = "Pairs";
pub(crate) const FLOWS_EXCEED: &str = "The flows recorded for this node add up to more than its recorded total, so what is unaccounted cannot be drawn.";
pub(crate) const FLOWS_ABOVE_PART: &str = "The flows recorded for this node add up to more than the part of its total that was recorded, so what is unaccounted is not known.";
pub const PARTS_EXCEED: &str = "The parts recorded for this flow add up to more than its amount, so the split is not drawn.";
pub(crate) const PARTS_ABOVE_PART: &str = "The parts recorded for this flow add up to more than the part of its amount that was recorded, so the split is not drawn.";
pub const TOO_LARGE: &str = "These flows add up to more than can be held.";

fn fixed(text: &'static str) -> Reason {
    Reason::new(text).expect("a fixed reason")
}

pub fn text_of(t: &TextValue, figure: &str) -> Formatted {
    format_text(t, &FormatOptions { figure: Some(figure), ..FormatOptions::default() })
}

pub fn name_of(t: &TextValue) -> Formatted {
    text_of(t, "Name")
}

pub fn glides(now: &Value, then: &Value) -> bool {
    now.measured().is_some() && then.measured().is_some()
}

pub fn shown_of(v: &Value) -> Shown {
    match v {
        Value::Known(_) | Value::Zero | Value::Partial { .. } => Shown::Exact,
        Value::NotRecorded(_) | Value::Pending(_) => Shown::Missing,
        Value::NotApplicable(_) => Shown::Withheld,
    }
}

fn sum<'v>(values: impl IntoIterator<Item = &'v Value>) -> Value {
    Value::sum(values).unwrap_or_else(|_| Value::NotApplicable(fixed(TOO_LARGE)))
}

#[derive(Clone, Debug, Default)]
pub struct Cols {
    pub side: usize,
    pub name: usize,
    pub art: usize,
    pub paint: usize,
    pub total: usize,
    pub held: usize,
    pub country: usize,
    pub from: usize,
    pub to: usize,
    pub amount: usize,
    pub parts: Vec<(usize, usize)>,
    pub part_name: usize,
    pub part_paint: usize,
    pub part_art: Option<usize>,
    pub why: Option<usize>,
    pub series: Dealt<RowKey>,
}

impl Cols {
    pub fn of(m: &FlowModel) -> Self {
        let n = |k: &str| m.nodes.column(k).expect("a checked column");
        let e = |k: &str| m.edges.column(k).expect("a checked column");
        let parts = m.parts.rows().iter().enumerate().filter_map(|(i, r)| Some((m.edges.column(&col::part(r.key.as_str()))?, i))).collect();
        Cols {
            side: n(col::SIDE),
            name: n(col::NAME),
            art: n(col::ART),
            paint: n(col::PAINT),
            total: n(col::TOTAL),
            held: n(col::HELD),
            country: n(col::COUNTRY),
            from: e(col::FROM),
            to: e(col::TO),
            amount: e(col::AMOUNT),
            parts,
            part_name: m.parts.column(col::PART_NAME).expect("a checked column"),
            part_paint: m.parts.column(col::PART_PAINT).expect("a checked column"),
            part_art: m.parts.column(col::PART_ART),
            why: m.nodes.column(col::WHY),
            series: Dealt::default(),
        }
    }

    pub fn dealt(mut self, m: &FlowModel, tokens: &scene_style::Tokens) -> Self {
        let paint = self.part_paint;
        self.series = SeriesColours::new(tokens).deal(self.parts.iter().map(|&(_, p)| &m.parts.rows()[p]).filter_map(|r| r.cells[paint].paint().map(|p| (r.key.clone(), p))));
        self
    }

    pub fn part_paint(&self, part: &Row) -> Option<Paint> {
        part.cells[self.part_paint].paint().and_then(|p| self.series.paint(&part.key, p))
    }
}

#[derive(Clone, Debug, Default)]
struct Runs {
    start: Vec<usize>,
    edges: Vec<usize>,
}

impl Runs {
    fn of(n: usize, ends: &[Option<usize>]) -> Self {
        let mut start = vec![0usize; n + 1];
        for &e in ends.iter().flatten() {
            start[e + 1] += 1;
        }
        for i in 0..n {
            start[i + 1] += start[i];
        }
        let mut fill = start.clone();
        let mut edges = vec![0usize; start[n]];
        for (k, e) in ends.iter().enumerate() {
            if let Some(e) = e {
                edges[fill[*e]] = k;
                fill[*e] += 1;
            }
        }
        Runs { start, edges }
    }

    fn of_node(&self, i: usize) -> &[usize] {
        match (self.start.get(i), self.start.get(i + 1)) {
            (Some(&a), Some(&b)) => &self.edges[a..b],
            _ => &[],
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Index {
    out: Runs,
    into: Runs,
}

impl Index {
    pub fn of(m: &FlowModel, cols: &Cols) -> Self {
        let end = |c: usize| m.edges.rows().iter().map(|r| r.cells[c].key().and_then(|k| m.nodes.position(k))).collect::<Vec<_>>();
        let n = m.nodes.len();
        Index { out: Runs::of(n, &end(cols.from)), into: Runs::of(n, &end(cols.to)) }
    }

    pub fn out_of(&self, node: usize) -> &[usize] {
        self.out.of_node(node)
    }

    pub(crate) fn into_of(&self, node: usize) -> &[usize] {
        self.into.of_node(node)
    }
}

pub fn side_of(t: &Table, cols: &Cols, i: usize) -> Side {
    Side::of(t.cell(i, cols.side)).unwrap_or(Side::Left)
}

pub fn amount_of<'a>(m: &'a FlowModel, cols: &Cols, e: usize) -> &'a Value {
    static NONE: Value = Value::Zero;
    m.edges.cell(e, cols.amount).value().unwrap_or(&NONE)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Unaccounted {
    None,
    Some(Value),
    Withheld(Reason),
}

pub struct NodeFacts<'a> {
    pub key: &'a RowKey,
    pub side: Side,
    pub name: &'a TextValue,
    pub art: Option<&'a Art>,
    pub paint: Option<Paint>,
    pub country: Option<&'a TextValue>,
    pub held: bool,
    pub total: Option<Fact<'a>>,
    pub flows: Fact<'a>,
    pub outward: Option<Fact<'a>>,
    pub unaccounted: Unaccounted,
    pub unshown: Vec<Arc<str>>,
    pub why: Option<&'a TextValue>,
    pub partners: usize,
}

impl<'a> NodeFacts<'a> {
    pub fn figure(&self) -> &Fact<'a> {
        self.total.as_ref().unwrap_or(&self.flows)
    }
}

fn unaccounted(total: &Value, flows: &Value) -> Unaccounted {
    if total.measured().is_none() {
        return Unaccounted::None;
    }
    match total.difference(flows) {
        Ok(Value::Zero) => Unaccounted::None,
        Ok(d) if d.measured() == Some(Fixed::ZERO) => Unaccounted::None,
        Ok(d) if d.measured().is_some_and(|x| x < Fixed::ZERO) => Unaccounted::Withheld(fixed(if total.exact().is_some() { FLOWS_EXCEED } else { FLOWS_ABOVE_PART })),
        Ok(d) => Unaccounted::Some(d),
        Err(_) => Unaccounted::Withheld(fixed(TOO_LARGE)),
    }
}

pub(crate) fn compose_node<'a>(m: &'a FlowModel, cols: &Cols, ix: &Index, i: usize) -> NodeFacts<'a> {
    let t = &m.nodes;
    let key = &t.rows()[i].key;
    let side = side_of(t, cols, i);
    let format = &m.edges.columns()[cols.amount].format;
    let flows_of = |edges: &[usize]| sum(edges.iter().map(|&e| amount_of(m, cols, e)));
    let (flows, outward) = match side {
        Side::Centre => (flows_of(ix.into_of(i)), Some(flows_of(ix.out_of(i)))),
        Side::Left => (flows_of(ix.out_of(i)), None),
        Side::Right => (flows_of(ix.into_of(i)), None),
    };
    let total_column = &t.columns()[cols.total];
    let total = match (side, t.cell(i, cols.total).value()) {
        (Side::Centre, _) | (_, None) => None,
        (_, Some(v)) => Some(Fact::new(&total_column.label, Cow::Borrowed(v), &total_column.format).scaled()),
    };
    let unaccounted = total.as_ref().map_or(Unaccounted::None, |f| unaccounted(f.value(), &flows));
    NodeFacts {
        key,
        side,
        name: t.cell(i, cols.name).text().expect("a checked name"),
        art: t.cell(i, cols.art).art(),
        paint: t.cell(i, cols.paint).paint(),
        country: t.cell(i, cols.country).text(),
        held: t.cell(i, cols.held).int().is_some_and(|h| h != 0),
        total,
        flows: Fact::new(FLOWS, Cow::Owned(flows), format).scaled(),
        outward: outward.map(|o| Fact::new(FLOWS, Cow::Owned(o), format).scaled()),
        unaccounted,
        unshown: Vec::new(),
        why: cols.why.and_then(|c| t.cell(i, c).text()),
        partners: ix.out_of(i).len() + ix.into_of(i).len(),
    }
}

pub struct PartFact<'a> {
    pub key: &'a RowKey,
    pub label: &'a TextValue,
    pub paint: Option<Paint>,
    pub art: Option<&'a Art>,
    pub amount: Fact<'a>,
}

pub struct EdgeFacts<'a> {
    pub key: &'a RowKey,
    pub from: &'a RowKey,
    pub to: &'a RowKey,
    pub amount: Fact<'a>,
    pub parts: Vec<PartFact<'a>>,
    pub split: Option<Reason>,
}

impl EdgeFacts<'_> {
    pub(crate) fn split_drawn(&self) -> bool {
        self.split.is_none() && self.parts.len() > 1 && self.amount.value().measured().is_some()
    }

    pub fn unattributed(&self) -> bool {
        let known = self.parts.iter().filter_map(|p| p.amount.value().measured()).try_fold(Fixed::ZERO, Fixed::checked_add);
        match (self.amount.value().measured(), known) {
            (Some(a), Ok(k)) => k < a,
            _ => false,
        }
    }
}

pub(crate) fn compose_edge<'a>(m: &'a FlowModel, cols: &Cols, e: usize) -> EdgeFacts<'a> {
    let t = &m.edges;
    let r = &t.rows()[e];
    let column = &t.columns()[cols.amount];
    let amount = Fact::new(&column.label, Cow::Borrowed(amount_of(m, cols, e)), &column.format).scaled();
    let parts: Vec<PartFact<'a>> = cols
        .parts
        .iter()
        .filter_map(|&(c, p)| {
            let v = t.cell(e, c).value()?;
            let part = &m.parts.rows()[p];
            Some(PartFact {
                key: &part.key,
                label: part.cells[cols.part_name].text().expect("a checked part name"),
                paint: cols.part_paint(part),
                art: cols.part_art.and_then(|c| part.cells.get(c)).and_then(Cell::art),
                amount: Fact::new(&t.columns()[c].label, Cow::Borrowed(v), &t.columns()[c].format).scaled(),
            })
        })
        .collect();
    let known = sum(parts.iter().map(|p| p.amount.value()));
    let split = match (known.measured(), amount.value().measured()) {
        (Some(k), Some(a)) if k > a => Some(fixed(if amount.value().exact().is_some() { PARTS_EXCEED } else { PARTS_ABOVE_PART })),
        _ => None,
    };
    EdgeFacts { key: &r.key, from: r.cells[cols.from].key().expect("a checked end"), to: r.cells[cols.to].key().expect("a checked end"), amount, parts, split }
}

pub(crate) fn others_label(m: &FlowModel, n: usize) -> String {
    let s = &m.spec.0;
    format!("{n} {}", if n == 1 { &s.other } else { &s.others })
}

pub fn tip(label: &str, f: &Formatted) -> TipRow {
    TipRow::of(label, f)
}

pub fn said(label: &str, f: &Formatted) -> String {
    format!("{label} {}", f.spoken)
}

impl NodeFacts<'_> {
    pub fn named(&self) -> Formatted {
        name_of(self.name)
    }

    pub fn speech(&self, m: &FlowModel) -> String {
        let s = &m.spec.0;
        let mut words = vec![self.named().spoken];
        match &self.outward {
            Some(out) => {
                words.push(said(&s.left, self.flows.text()));
                words.push(said(&s.right, out.text()));
            }
            None => words.push(self.figure().text().spoken.clone()),
        }
        if self.total.is_some() {
            words.push(said(FLOWS, self.flows.text()));
        }
        match &self.unaccounted {
            Unaccounted::Some(v) => words.push(said(UNACCOUNTED, &widget_core::fact::printed_to_magnitude(v, self.flows.format()))),
            Unaccounted::Withheld(_) | Unaccounted::None => {}
        }
        words.retain(|w| !w.is_empty());
        words.join(", ")
    }

    pub fn tip_rows(&self, m: &FlowModel) -> Vec<TipRow> {
        let s = &m.spec.0;
        let unit = s.unit.as_deref().unwrap_or_default();
        let with = |head: &str| if unit.is_empty() { head.to_owned() } else { format!("{head} \u{b7} {unit}") };
        let mut rows = Vec::new();
        match &self.outward {
            Some(out) => {
                rows.push(tip(&with(&s.left), self.flows.text()));
                rows.push(tip(&with(&s.right), out.text()));
            }
            None => {
                let verb = if self.side == Side::Left { &s.verbs.0 } else { &s.verbs.1 };
                rows.push(tip(&with(verb), self.figure().text()).about(widget_core::tooltip::Of::field(FACT_FIGURE)));
            }
        }
        let label = self.why.and_then(TextValue::text).map_or(UNACCOUNTED, |t| t.as_str());
        match &self.unaccounted {
            Unaccounted::Some(v) => rows.push(tip(label, &widget_core::fact::printed_to_magnitude(v, self.flows.format()))),
            Unaccounted::Withheld(_) => rows.push(TipRow::new(label, TipValue::NotApplicable)),
            Unaccounted::None => {}
        }
        rows.push(TipRow::new(PARTNERS, TipValue::Text(self.partners.to_string())));
        rows
    }
}

pub fn part_pattern(key: &RowKey, striped: &[RowKey]) -> Pattern {
    if striped.contains(key) { Pattern::Striped } else { Pattern::Solid }
}

impl EdgeFacts<'_> {
    fn carried(&self) -> impl Iterator<Item = &PartFact<'_>> {
        self.parts.iter().filter(|p| !matches!(p.amount.value(), Value::Zero))
    }

    pub fn speech(&self, title: &str) -> String {
        let mut words = vec![title.to_owned(), self.amount.text().spoken.clone()];
        for p in self.carried() {
            let label = text_of(p.label, "Part");
            words.push(format!("{}: {}", label.spoken, p.amount.text().spoken));
        }
        words.join(", ")
    }

    pub fn tip_rows(&self, unit: Option<&str>, striped: &[RowKey]) -> Vec<TipRow> {
        let mut rows = vec![tip(self.amount.label, self.amount.text()).unit(unit).about(widget_core::tooltip::Of::field(FACT_AMOUNT))];
        for p in self.carried() {
            let label = text_of(p.label, "Part");
            let mut row = tip(&label.drawn, p.amount.text());
            if let Some(art) = p.art {
                row = row.art(Some(art.clone()));
            }
            if let Some(paint) = p.paint.filter(|_| p.art.is_none_or(Art::is_flag)) {
                row = row.swatch(Swatch::Paint(paint, part_pattern(p.key, striped)));
            }
            rows.push(row);
        }
        if self.split.is_some() {
            rows.push(TipRow::new("Parts", TipValue::NotApplicable));
        }
        rows
    }
}

pub(crate) fn ends_named(m: &FlowModel, cols: &Cols, e: &EdgeFacts<'_>) -> (Formatted, Formatted) {
    let name = |k: &RowKey| m.nodes.position(k).and_then(|i| m.nodes.cell(i, cols.name).text()).map(name_of);
    let fallback = |k: &RowKey| Formatted { look: Look::Figure, drawn: k.as_str().to_owned(), unabbreviated: k.as_str().to_owned(), exact: k.as_str().to_owned(), spoken: k.as_str().to_owned() };
    (name(e.from).unwrap_or_else(|| fallback(e.from)), name(e.to).unwrap_or_else(|| fallback(e.to)))
}

pub fn title(m: &FlowModel, from: &str, to: &str) -> String {
    format!("{from}{}{to}", m.spec.0.joiner)
}

pub fn summed<'v>(values: impl IntoIterator<Item = &'v Value>) -> Value {
    sum(values)
}

pub fn format_of(m: &FlowModel, cols: &Cols) -> Format {
    m.edges.columns()[cols.amount].format.clone()
}
