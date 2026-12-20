use widget_core::Resolve;
use std::collections::HashMap;

use scene_style::BreakdownStyle;
use widget_core::model::{Cell, Paint, RowKey, Table};
use widget_core::series::{Dealt, SeriesColours};
use widget_core::value::Reason;
use widget_core::{Fixed, TextValue, Value};

use crate::breakdown::model::{BreakdownModel, DrillMeasure, Form, Kind, PATH, col};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    pub colours: usize,
    pub named: usize,
    pub opens: f32,
    pub closes: f32,
    pub small: usize,
    pub open_parts: usize,
    pub other: scene_style::Srgb8,
    pub every: bool,
    pub whole: bool,
}

impl Rules {
    pub fn of(st: &BreakdownStyle, tokens: &scene_style::Tokens) -> Self {
        Rules {
            colours: SeriesColours::room(tokens),
            named: usize::MAX,
            opens: st.opens_ratio,
            closes: st.closes_ratio,
            small: st.small_level_count as usize,
            open_parts: st.open_parts_count as usize,
            other: tokens.colour(st.other_mark).srgb,
            every: false,
            whole: false,
        }
    }

    fn top(self) -> usize {
        if self.every { usize::MAX } else { self.colours.min(self.named) }
    }
}

pub fn shades(base: Colour, rules: Rules, tokens: &scene_style::Tokens) -> Vec<scene_marks::Color> {
    let srgb = |c: scene_marks::Color| scene_style::Srgb8::new(c.r(), c.g(), c.b());
    let from = match base {
        Colour::Recorded(c) => srgb(Paint::Recorded(c).resolve(tokens)),
        Colour::Slot(s) => srgb(Paint::Series(s).resolve(tokens)),
        Colour::Other => rules.other,
        Colour::Hatch => return Vec::new(),
    };
    tokens.marks.steps_beside(from).into_iter().map(|c| scene_marks::Color::rgba(c.r, c.g, c.b, u8::MAX)).collect()
}

pub const OTHER: &str = "Other";
pub const UNACCOUNTED: &str = "Not Accounted For";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Row(RowKey),
    Other { parent: Option<RowKey>, from: u16 },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Piece {
    Row(RowKey),
    Other { parent: Option<RowKey>, from: u16 },
    Unaccounted(Option<RowKey>),
    Whole,
    Legend(RowKey),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    Recorded(scene_marks::Color),
    Slot(u8),
    Other,
    Hatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shade {
    pub base: Colour,
    pub step: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub piece: Piece,
    pub name: String,
    pub full: String,
    pub row: Option<usize>,
    pub value: Value,
    pub amount: Option<f64>,
    pub share: Option<f64>,
    pub within: Option<f64>,
    pub colour: Colour,
    pub shade: Option<Shade>,
    pub drills: bool,
    pub members: usize,
    pub own: Vec<Shown>,
    pub open: bool,
    pub listed: bool,
}

impl Shown {
    pub fn missing(&self) -> bool {
        self.amount.is_none() && !matches!(self.value, Value::Zero)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    pub parent: Option<usize>,
    pub other: Option<(Option<RowKey>, u16)>,
    pub skipped: Vec<usize>,
    pub whole: Value,
    pub base: Option<f64>,
    pub parts: Vec<Shown>,
    pub hidden: Vec<Shown>,
    pub measure: Option<DrillMeasure>,
    pub depth: usize,
    pub assigned: Vec<(RowKey, u8)>,
    pub opened: Vec<RowKey>,
}

impl Level {
    pub fn unit<'a>(&'a self, model: &'a BreakdownModel) -> Option<&'a str> {
        self.measure.as_ref().map(|m| m.unit.as_ref()).or(model.spec.0.unit.as_deref())
    }

    pub fn total<'a>(&'a self, model: &'a BreakdownModel) -> &'a Value {
        if self.depth == 0 && !self.hidden.is_empty() {
            return &self.whole;
        }
        self.measure.as_ref().map_or(&model.spec.0.whole, |m| &m.whole)
    }
}

pub struct Tree {
    pub parent: Vec<Option<usize>>,
    pub kids: Vec<Vec<usize>>,
    pub tops: Vec<usize>,
}

impl Tree {
    pub fn of(t: &Table) -> Self {
        let n = t.len();
        let pc = t.column(col::PARENT).expect("a checked breakdown column");
        let mut tree = Tree { parent: vec![None; n], kids: vec![Vec::new(); n], tops: Vec::new() };
        for i in 0..n {
            match t.cell(i, pc).key().and_then(|p| t.position(p)) {
                Some(p) => {
                    tree.parent[i] = Some(p);
                    tree.kids[p].push(i);
                }
                None => tree.tops.push(i),
            }
        }
        tree
    }

    pub fn under(&self, parent: Option<usize>) -> &[usize] {
        parent.map_or(&self.tops, |p| &self.kids[p])
    }
}

pub fn amount(v: &Value) -> Option<f64> {
    v.measured().map(Fixed::approx_f64)
}

fn positive(v: &Value) -> Option<f64> {
    amount(v).filter(|a| *a > 0.0)
}

pub fn value_of(t: &Table, i: usize) -> Value {
    t.column(col::VALUE).and_then(|c| t.cell(i, c).value().cloned()).unwrap_or_else(|| Value::NotRecorded(Reason::new("This reading holds no value for this part.").expect("a fixed reason")))
}

pub fn text_of<'a>(t: &'a Table, i: usize, column: &str) -> Option<&'a str> {
    t.column(column).and_then(|c| t.cell(i, c).text()).and_then(TextValue::text).map(|s| s.as_str()).filter(|s| !s.is_empty())
}

pub fn name_of(t: &Table, i: usize) -> Option<&TextValue> {
    t.column(col::NAME).and_then(|c| t.cell(i, c).text())
}

pub fn kind_of(t: &Table, i: usize) -> Kind {
    match t.column(col::KIND).map(|c| t.cell(i, c)) {
        Some(Cell::Int(1)) => Kind::Rest,
        _ => Kind::Part,
    }
}

fn paint_of(t: &Table, i: usize) -> Option<Paint> {
    t.column(col::PAINT).and_then(|c| t.cell(i, c).paint())
}

pub fn is_country(t: &Table, i: usize) -> bool {
    text_of(t, i, col::COUNTRY).is_some()
}

pub fn has_detail(m: &BreakdownModel, i: usize) -> bool {
    m.spec.0.detail(Some(&m.rows.rows()[i].key)).is_some()
}

fn changes_measure(m: &BreakdownModel, i: usize) -> bool {
    m.spec.0.drill_measure.as_ref().is_some_and(|measure| measure.parent == m.rows.rows()[i].key)
}

pub fn drills(m: &BreakdownModel, tree: &Tree, i: usize) -> bool {
    let end = chain_end(m, tree, i);
    !tree.kids[end].is_empty() || has_detail(m, end)
}

pub fn sole(m: &BreakdownModel, tree: &Tree, i: usize) -> Option<usize> {
    if changes_measure(m, i) {
        return None;
    }
    let t = &m.rows;
    match tree.kids[i].as_slice() {
        &[k] if kind_of(t, i) == Kind::Part && kind_of(t, k) == Kind::Part && value_of(t, k) == value_of(t, i) => Some(k),
        _ => None,
    }
}

pub fn lone(m: &BreakdownModel, tree: &Tree, i: usize) -> Option<usize> {
    sole(m, tree, i).filter(|_| !has_detail(m, i))
}

pub fn chain_end(m: &BreakdownModel, tree: &Tree, mut i: usize) -> usize {
    while let Some(k) = lone(m, tree, i) {
        i = k;
    }
    i
}

fn skips_into(m: &BreakdownModel, tree: &Tree, parent: Option<usize>) -> Option<usize> {
    match tree.under(parent) {
        &[only] if changes_measure(m, only) => None,
        &[only] if kind_of(&m.rows, only) == Kind::Part && (!tree.kids[only].is_empty() || parent.is_some_and(|p| lone(m, tree, p) == Some(only))) => Some(only),
        _ => None,
    }
}

pub fn chain(m: &BreakdownModel, tree: &Tree, i: usize, current: Option<usize>) -> Option<Vec<Step>> {
    let mut rows = vec![i];
    let mut x = i;
    while tree.parent[x] != current {
        x = tree.parent[x]?;
        rows.push(x);
    }
    let absorbed = |r: usize| tree.parent[r].is_some_and(|p| skips_into(m, tree, Some(p)) == Some(r));
    Some(rows.into_iter().rev().filter(|&r| !absorbed(r)).map(|r| Step::Row(m.rows.rows()[r].key.clone())).collect())
}

pub fn ranked(t: &Table, rows: &[usize]) -> Vec<usize> {
    let mut out = rows.to_vec();
    let rest = |i: usize| kind_of(t, i) == Kind::Rest;
    let size = |i: usize| amount(&value_of(t, i));
    out.sort_by(|&a, &b| rest(a).cmp(&rest(b)).then_with(|| match (size(a), size(b)) {
        (Some(x), Some(y)) => y.total_cmp(&x),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }));
    out
}

pub struct Split {
    pub shown: Vec<usize>,
    pub other: Vec<usize>,
    pub rest: Vec<usize>,
}

pub fn members(t: &Table, rows: &[usize], from: usize) -> Vec<usize> {
    let plain: Vec<usize> = ranked(t, rows).into_iter().filter(|&i| kind_of(t, i) == Kind::Part).collect();
    plain.get(from..).map(<[usize]>::to_vec).unwrap_or_default()
}

pub fn split(t: &Table, rows: &[usize], keep: usize) -> Split {
    let (mut shown, rest): (Vec<usize>, Vec<usize>) = ranked(t, rows).into_iter().partition(|&i| kind_of(t, i) == Kind::Part);
    let other = if shown.len() <= keep.saturating_add(1) { Vec::new() } else { shown.split_off(keep) };
    Split { shown, other, rest }
}

pub fn spread(named: usize, steps: usize) -> Vec<u8> {
    let pick = |i: usize| match named {
        _ if steps == 0 => None,
        0 | 1 => Some(i),
        _ if named >= steps => Some(i % steps),
        _ => Some(((i * (steps - 1)) as f64 / (named - 1) as f64).round() as usize),
    };
    (0..named).map_while(|i| pick(i).and_then(|s| u8::try_from(s).ok())).collect()
}

pub fn named_past_other(t: &Table, rows: &[usize], keep: usize) -> usize {
    let sizes: Vec<Option<f64>> = ranked(t, rows).into_iter().filter(|&i| kind_of(t, i) == Kind::Part).map(|i| positive(&value_of(t, i))).collect();
    let mut tail: f64 = sizes.iter().skip(keep).flatten().sum();
    let mut smallest = sizes.iter().take(keep).rev().find_map(|s| *s);
    let mut named = keep;
    while named + 1 < sizes.len() && smallest.is_some_and(|s| tail > s) {
        if let Some(size) = sizes[named] {
            tail -= size;
            smallest = Some(size);
        }
        named += 1;
    }
    named
}

pub fn sum(values: &[Value]) -> Value {
    Value::sum(values.iter()).unwrap_or_else(|_| Value::NotRecorded(Reason::new("The parts could not be added.").expect("a fixed reason")))
}

fn exact(v: &Value) -> bool {
    matches!(v, Value::Known(_) | Value::Zero)
}

pub struct Memory<'a> {
    pub colours: &'a [(RowKey, u8)],
    pub opened: &'a [RowKey],
}

pub struct Room<'a> {
    pub sub_rows: usize,
    pub small: bool,
    pub rules: Rules,
    pub tokens: &'a scene_style::Tokens,
}

struct Held {
    series: Dealt<RowKey>,
    dealt: Vec<(RowKey, u8)>,
}

pub struct Resolved {
    pub parent: Option<usize>,
    pub other: Option<(Option<RowKey>, u16)>,
    pub depth: usize,
}

pub fn resolve(m: &BreakdownModel, tree: &Tree, path: &[Step]) -> Resolved {
    let t = &m.rows;
    let mut parent = None;
    let mut other: Option<(Option<RowKey>, u16)> = None;
    let mut depth = 0;
    for step in path {
        let here = if other.is_some() { parent } else { skip(m, tree, parent, Some(step)).0 };
        match step {
            Step::Row(k) => {
                let Some(i) = t.position(k) else { break };
                let level: Vec<usize> = match &other {
                    Some((_, from)) => members(t, tree.under(here), usize::from(*from)),
                    None => tree.under(here).to_vec(),
                };
                if !level.contains(&i) || !drills(m, tree, i) {
                    break;
                }
                parent = Some(i);
                other = None;
            }
            Step::Other { parent: p, from } => {
                let at = p.as_ref().and_then(|k| t.position(k));
                let deeper = other.as_ref().is_none_or(|(_, was)| *from > *was);
                if at != here || !deeper || usize::from(*from) >= tree.under(here).len() {
                    break;
                }
                parent = here;
                other = Some((p.clone(), *from));
            }
        }
        depth += 1;
    }
    Resolved { parent, other, depth }
}

fn skip(m: &BreakdownModel, tree: &Tree, mut parent: Option<usize>, next: Option<&Step>) -> (Option<usize>, Vec<usize>) {
    let mut skipped = Vec::new();
    while let Some(only) = skips_into(m, tree, parent) {
        if matches!(next, Some(Step::Row(key)) if *key == m.rows.rows()[only].key) {
            break;
        }
        skipped.push(only);
        parent = Some(only);
    }
    (parent, skipped)
}

fn base_of(whole: &Value, parts: &[Value]) -> Option<f64> {
    let w = whole.measured().filter(|w| *w > Fixed::ZERO)?;
    let mut total = Fixed::ZERO;
    for a in parts.iter().filter_map(Value::measured) {
        if a < Fixed::ZERO {
            return None;
        }
        total = total.checked_add(a).ok()?;
    }
    (total <= w).then(|| w.approx_f64())
}

fn dealt(t: &Table, i: usize) -> bool {
    !matches!(paint_of(t, i), Some(Paint::Recorded(_) | Paint::Series(_)))
}

fn colour_of(t: &Table, i: usize, held: &Held) -> Colour {
    match paint_of(t, i) {
        Some(Paint::Recorded(c)) => Colour::Recorded(c),
        Some(Paint::Series(_)) => held.series.get(&t.rows()[i].key).flatten().map_or(Colour::Other, Colour::Slot),
        _ => held.dealt.iter().find(|(k, _)| *k == t.rows()[i].key).map_or(Colour::Other, |(_, s)| Colour::Slot(*s)),
    }
}

fn reserve(t: &Table, rows: &[usize], book: &mut SeriesColours<'_>, held: &mut Held) {
    let wanted: Vec<(RowKey, Paint)> = rows
        .iter()
        .filter_map(|&i| match paint_of(t, i) {
            Some(p @ (Paint::Series(_) | Paint::Recorded(_))) if held.series.get(&t.rows()[i].key).is_none() => Some((t.rows()[i].key.clone(), p)),
            _ => None,
        })
        .collect();
    held.series.extend(book.deal(wanted));
}

fn remembered(t: &Table, rows: &[usize], memory: &Memory<'_>, book: &mut SeriesColours<'_>, held: &mut Held) {
    for &i in rows.iter().filter(|&&i| dealt(t, i)) {
        let key = &t.rows()[i].key;
        if let Some((_, slot)) = memory.colours.iter().find(|(k, _)| k == key)
            && let Some(slot) = book.hold(*slot)
        {
            held.dealt.push((key.clone(), slot));
        }
    }
}

fn fresh(t: &Table, rows: &[usize], book: &mut SeriesColours<'_>, held: &mut Held) {
    let ranked: Vec<(RowKey, u8)> = rows.iter().filter(|&&i| dealt(t, i)).map(|&i| t.rows()[i].key.clone()).filter(|key| !held.dealt.iter().any(|(k, _)| k == key)).map(|key| {
        let slot = widget_core::series::slot_named(key.as_str());
        (key, slot)
    }).collect();
    held.dealt.extend(book.deal_ranked(ranked));
}

fn row_shown(m: &BreakdownModel, tree: &Tree, i: usize, base: Option<f64>, colour: Colour) -> Shown {
    let value = value_of(&m.rows, i);
    let a = amount(&value);
    let name = plain_name(&m.rows, i);
    Shown {
        piece: Piece::Row(m.rows.rows()[i].key.clone()),
        full: name.clone(),
        name,
        row: Some(i),
        share: share(a, base),
        within: None,
        amount: positive(&value),
        value,
        colour,
        shade: None,
        drills: drills(m, tree, i),
        members: 0,
        own: Vec::new(),
        open: false,
        listed: false,
    }
}

fn share(a: Option<f64>, base: Option<f64>) -> Option<f64> {
    match (a, base) {
        (Some(a), Some(b)) if b > 0.0 && a >= 0.0 => Some((a / b).min(1.0)),
        _ => None,
    }
}

fn other_shown(t: &Table, members: &[usize], base: Option<f64>, parent: Option<RowKey>, from: usize) -> Shown {
    let values: Vec<Value> = members.iter().map(|&i| value_of(t, i)).collect();
    let value = sum(&values);
    let a = amount(&value);
    Shown {
        piece: Piece::Other { parent, from: u16::try_from(from).unwrap_or(u16::MAX) },
        name: format!("{OTHER} ({})", members.len()),
        full: format!("{OTHER} ({})", members.len()),
        row: None,
        share: share(a, base),
        within: None,
        amount: positive(&value),
        value,
        colour: Colour::Other,
        shade: None,
        drills: true,
        members: members.len(),
        own: Vec::new(),
        open: false,
        listed: false,
    }
}

fn unaccounted(whole: &Value, parts: &[Value], base: Option<f64>, parent: Option<RowKey>) -> Option<Shown> {
    if !exact(whole) || parts.iter().any(|p| amount(p).is_none()) {
        return None;
    }
    let total = sum(parts);
    let rest = whole.difference(&total).ok()?;
    let a = positive(&rest)?;
    Some(Shown {
        piece: Piece::Unaccounted(parent),
        name: UNACCOUNTED.to_owned(),
        full: UNACCOUNTED.to_owned(),
        row: None,
        share: share(Some(a), base),
        within: None,
        amount: Some(a),
        value: rest,
        colour: Colour::Hatch,
        shade: None,
        drills: false,
        members: 0,
        own: Vec::new(),
        open: false,
        listed: false,
    })
}

fn own_parts(m: &BreakdownModel, tree: &Tree, of: &Shown, level_base: Option<f64>, cut: &Split, steps: usize) -> Vec<Shown> {
    let t = &m.rows;
    let Some(i) = of.row else { return Vec::new() };
    if tree.kids[i].is_empty() {
        return Vec::new();
    }
    let parent = amount(&of.value).filter(|v| *v > 0.0);
    let base = level_base.or(parent);
    let mut out = Vec::with_capacity(cut.shown.len() + usize::from(!cut.other.is_empty()) + cut.rest.len());
    let picks = spread(cut.shown.len() + usize::from(!cut.other.is_empty()), steps);
    let shade = |s: &mut Shown, n: usize| match picks.get(n) {
        Some(&step) => s.shade = Some(Shade { base: of.colour, step }),
        None => s.colour = Colour::Other,
    };
    for (n, &k) in cut.shown.iter().enumerate() {
        let mut s = row_shown(m, tree, k, base, of.colour);
        s.within = share(amount(&s.value), parent);
        shade(&mut s, n);
        out.push(s);
    }
    if !cut.other.is_empty() {
        let mut o = other_shown(t, &cut.other, base, Some(t.rows()[i].key.clone()), cut.shown.len());
        o.within = share(amount(&o.value), parent);
        shade(&mut o, cut.shown.len());
        out.push(o);
    }
    for &k in &cut.rest {
        let mut s = row_shown(m, tree, k, base, Colour::Other);
        s.within = share(amount(&s.value), parent);
        s.shade = None;
        out.push(s);
    }
    out
}

pub fn level(m: &BreakdownModel, tree: &Tree, path: &[Step], memory: &Memory<'_>, room: &Room<'_>) -> Level {
    let t = &m.rows;
    let resolved = resolve(m, tree, path);
    let (parent, skipped) = if resolved.other.is_some() { (resolved.parent, Vec::new()) } else { skip(m, tree, resolved.parent, None) };
    let measure = m.spec.0.drill_measure.as_ref().filter(|measure| parent.is_some_and(|p| {
        let key = &t.rows()[p].key;
        *key == measure.parent || key.as_str().strip_prefix(measure.parent.as_str()).is_some_and(|rest| rest.starts_with(PATH))
    }));
    let whole = match (resolved.other.as_ref(), parent) {
        (None, None) => m.spec.0.whole.clone(),
        (None, Some(p)) => measure.filter(|sub| sub.parent == t.rows()[p].key).map_or_else(|| value_of(t, p), |sub| sub.whole.clone()),
        (Some(_), _) => Value::Zero,
    };
    let from = resolved.other.as_ref().map_or(0, |(_, f)| usize::from(*f));
    let rows: Vec<usize> = match &resolved.other {
        Some(_) => members(t, tree.under(parent), from),
        None => tree.under(parent).to_vec(),
    };
    let values: Vec<Value> = rows.iter().map(|&i| value_of(t, i)).collect();
    let whole = if resolved.other.is_some() { sum(&values) } else { whole };
    let base = base_of(&whole, &values);
    let rules = room.rules;
    let cut = split(t, &rows, rules.top());
    let parent_key = parent.map(|p| t.rows()[p].key.clone());
    // A project or production-line table describes its parent directly.
    // There are no child amounts to reconcile at that leaf.
    let detail_only = rows.is_empty() && parent.is_some_and(|i| has_detail(m, i));
    let missing = if resolved.other.is_none() && !detail_only { unaccounted(&whole, &values, base, parent_key.clone()) } else { None };
    let level_parts = cut.shown.len() + usize::from(!cut.other.is_empty()) + cut.rest.len() + usize::from(missing.is_some());

    let mut book = SeriesColours::new(room.tokens);
    let mut held = Held { series: Dealt::default(), dealt: Vec::new() };
    let palette = if rules.every { cut.shown.clone() } else { split(t, &rows, rules.colours).shown };
    reserve(t, &palette, &mut book, &mut held);
    remembered(t, &palette, memory, &mut book, &mut held);
    fresh(t, &palette, &mut book, &mut held);
    let steps_of = |colour: Colour| shades(colour, rules, room.tokens).len();
    let colour_at = |i: usize| if kind_of(t, i) == Kind::Rest { Colour::Other } else { colour_of(t, i, &held) };
    let dominant = cut.shown.iter().chain(&cut.rest).copied().find(|&i| {
        if changes_measure(m, i) {
            return false;
        }
        let s = share(amount(&value_of(t, i)), base);
        let was = memory.opened.contains(&t.rows()[i].key);
        tree.kids[i].len() >= rules.open_parts && sole(m, tree, i).is_none() && s.is_some_and(|s| s as f32 >= rules.opens || (was && s as f32 >= rules.closes)) && steps_of(colour_at(i)) >= rules.open_parts
    });
    let open_cut = dominant.map(|d| {
        let kids = &tree.kids[d];
        split(t, kids, if rules.whole { kids.len() } else { named_past_other(t, kids, room.sub_rows.saturating_sub(level_parts).max(rules.open_parts)) })
    });

    let mut parts: Vec<Shown> = Vec::with_capacity(level_parts);
    for &i in &cut.shown {
        parts.push(row_shown(m, tree, i, base, colour_of(t, i, &held)));
    }
    let uncoloured: Vec<usize> = parts.iter().enumerate().filter(|(_, p)| p.colour == Colour::Other).map(|(n, _)| n).collect();
    for (n, step) in uncoloured.iter().zip(spread(uncoloured.len(), steps_of(Colour::Other))) {
        parts[*n].shade = Some(Shade { base: Colour::Other, step });
    }
    if !cut.other.is_empty() {
        parts.push(other_shown(t, &cut.other, base, parent_key, from + cut.shown.len()));
    }
    for &i in &cut.rest {
        parts.push(row_shown(m, tree, i, base, Colour::Other));
    }
    parts.extend(missing);
    let mut opened = Vec::new();
    for p in &mut parts {
        let Some(i) = p.row else { continue };
        // Child IC cannot subdivide a factory-day sector. It has its own
        // denominator and becomes visible when the user opens the parent.
        if changes_measure(m, i) {
            continue;
        }
        let snapshot = p.clone();
        match &open_cut {
            Some(c) if dominant == Some(i) => {
                p.own = own_parts(m, tree, &snapshot, base, c, steps_of(snapshot.colour));
                p.open = true;
                p.listed = true;
                opened.push(t.rows()[i].key.clone());
            }
            _ => {
                let end = chain_end(m, tree, i);
                let kids: &[usize] = if sole(m, tree, end).is_some() { &[] } else { &tree.kids[end] };
                let steps = if kids.is_empty() { 0 } else { steps_of(snapshot.colour) };
                let keep = if rules.whole { kids.len() } else { named_past_other(t, kids, steps) };
                p.own = own_parts(m, tree, &Shown { row: Some(end), ..snapshot }, base, &split(t, kids, keep), steps);
                p.listed = room.small && level_parts <= rules.small && !p.own.is_empty();
            }
        }
    }
    let assigned = held.dealt.clone();
    distinguish(t, &mut parts);
    for p in &mut parts {
        distinguish(t, &mut p.own);
        let Some(mut at) = p.row else { continue };
        let mut said = vec![plain_name(t, at)];
        while let Some(k) = sole(m, tree, at) {
            at = k;
            let Some(kid) = name_of(t, k).filter(|n| n.text().is_some()).map(|n| crate::breakdown::facts::name_of(n).drawn) else { continue };
            if !said.contains(&kid) {
                p.full = format!("{} \u{b7} {kid}", p.full);
                said.push(kid);
            }
        }
    }
    let mut level = Level { parent, other: resolved.other, skipped, whole, base, parts, hidden: Vec::new(), measure: measure.cloned(), depth: resolved.depth, assigned, opened };
    if m.spec.0.form == Form::Ring && !m.spec.0.hidden.is_empty() {
        filter_ring(&mut level, m);
    }
    level
}

fn filter_ring(level: &mut Level, model: &BreakdownModel) {
    let hidden = |s: &Shown| widget_core::legend_toggle::is_hidden(&model.spec.0.hidden, &super::layout::piece_key(&s.piece));
    let subtract = |total: &Value, removed: &Value| total.difference(removed).unwrap_or_else(|_| Value::NotRecorded(Reason::new(super::facts::UNSUMMED).expect("a fixed reason")));
    // Filter after grouping so that a hidden entry keeps its name and colour
    // and another category doesn't take its place in Other.
    for mut part in std::mem::take(&mut level.parts) {
        if hidden(&part) {
            level.whole = subtract(&level.whole, &part.value);
            level.hidden.push(part);
            continue;
        }
        let before = level.hidden.len();
        for child in std::mem::take(&mut part.own) {
            if hidden(&child) {
                part.value = subtract(&part.value, &child.value);
                level.whole = subtract(&level.whole, &child.value);
                level.hidden.push(child);
            } else {
                part.own.push(child);
            }
        }
        if level.hidden.len() != before {
            part.amount = positive(&part.value);
            if part.own.is_empty() && part.value.is_nothing() {
                continue;
            }
        }
        level.parts.push(part);
    }
    if level.hidden.is_empty() {
        return;
    }
    let values: Vec<_> = level.parts.iter().map(|p| p.value.clone()).collect();
    level.base = base_of(&level.whole, &values);
    for part in &mut level.parts {
        part.share = share(part.amount, level.base);
        for child in &mut part.own {
            child.within = share(child.amount, part.amount);
            child.share = share(child.amount, level.base.or(part.amount));
        }
    }
}

fn qualifiers(t: &Table, i: usize) -> Vec<String> {
    text_of(t, i, col::QUALIFY).map(|q| q.split(crate::breakdown::model::PATH).map(str::to_owned).collect()).unwrap_or_default()
}

pub fn distinguish(t: &Table, parts: &mut [Shown]) {
    let quals: Vec<Vec<String>> = parts.iter().map(|p| p.row.map(|i| qualifiers(t, i)).unwrap_or_default()).collect();
    for (p, q) in parts.iter_mut().zip(&quals) {
        if !q.is_empty() {
            p.full = std::iter::once(p.name.clone()).chain(q.iter().cloned()).collect::<Vec<_>>().join(" \u{b7} ");
        }
    }
    let most = quals.iter().map(Vec::len).max().unwrap_or(0);
    for depth in 0..most {
        let mut by: HashMap<String, Vec<usize>> = HashMap::new();
        for (at, p) in parts.iter().enumerate() {
            by.entry(p.name.clone()).or_default().push(at);
        }
        let clashes: Vec<usize> = by.into_values().filter(|v| v.len() > 1).flatten().collect();
        if clashes.is_empty() {
            return;
        }
        for at in clashes {
            if let Some(q) = quals[at].get(depth) {
                parts[at].name = format!("{} \u{b7} {q}", parts[at].name);
            }
        }
    }
}

pub fn merge(old: &[(RowKey, u8)], new: &[(RowKey, u8)]) -> Vec<(RowKey, u8)> {
    let mut map: HashMap<&RowKey, u8> = old.iter().map(|(k, s)| (k, *s)).collect();
    for (k, s) in new {
        map.insert(k, *s);
    }
    let mut out: Vec<(RowKey, u8)> = map.into_iter().map(|(k, s)| (k.clone(), s)).collect();
    out.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
    out
}

pub fn crumbs(m: &BreakdownModel, tree: &Tree, path: &[Step]) -> Vec<(String, Option<usize>, usize)> {
    let t = &m.rows;
    let mut out = Vec::new();
    let mut parent = None;
    for (depth, step) in path.iter().enumerate() {
        let (here, skipped) = skip(m, tree, parent, Some(step));
        for s in skipped {
            out.push((plain_name(t, s), Some(s), depth));
        }
        match step {
            Step::Row(k) => {
                let Some(i) = t.position(k) else { break };
                if !tree.under(here).contains(&i) {
                    break;
                }
                out.push((plain_name(t, i), Some(i), depth + 1));
                parent = Some(i);
            }
            Step::Other { .. } => {
                out.push((OTHER.to_owned(), None, depth + 1));
                return out;
            }
        }
    }
    if parent.is_some() {
        out.extend(skip(m, tree, parent, None).1.into_iter().map(|s| (plain_name(t, s), Some(s), path.len())));
    }
    out
}

pub fn plain_name(t: &Table, i: usize) -> String {
    name_of(t, i).map(|n| crate::breakdown::facts::name_of(n).drawn).unwrap_or_default()
}
