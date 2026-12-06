use std::collections::HashMap;

use widget_core::model::{Cell, Paint, RowKey, Table};
use widget_core::value::Reason;
use widget_core::{Fixed, TextValue, Value};

use crate::model::{BreakdownModel, Kind, col};

pub const SHOWN_MAX: usize = 8;
pub const TOP: usize = 7;
pub const OPENS: f64 = 2.0 / 3.0;
pub const CLOSES: f64 = 0.62;
pub const SMALL: usize = 3;
pub const PALETTE: u8 = 7;
pub const JUMP_HOURS: u32 = 96;

pub const OTHER: &str = "Other";
pub const UNACCOUNTED: &str = "Not Accounted For";
pub const UNACCOUNTED_REASON: &str = "No recorded part accounts for this much of the whole.";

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
    Foot,
    Crumb(u16),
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
    pub depth: usize,
    pub assigned: Vec<(RowKey, u8)>,
    pub opened: Vec<RowKey>,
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

pub fn drills(m: &BreakdownModel, tree: &Tree, i: usize) -> bool {
    !tree.kids[i].is_empty() || has_detail(m, i)
}

pub fn ranked(t: &Table, rows: &[usize]) -> Vec<usize> {
    let mut out = rows.to_vec();
    let by_size = rows.len() > SHOWN_MAX || rows.iter().any(|&i| is_country(t, i));
    let rest = |i: usize| kind_of(t, i) == Kind::Rest;
    if by_size {
        let size = |i: usize| amount(&value_of(t, i));
        out.sort_by(|&a, &b| rest(a).cmp(&rest(b)).then_with(|| match (size(a), size(b)) {
            (Some(x), Some(y)) => y.total_cmp(&x),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }));
    } else {
        out.sort_by_key(|&i| rest(i));
    }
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

pub fn split(t: &Table, rows: &[usize], keep: usize, strict: bool) -> Split {
    let ordered = ranked(t, rows);
    let (plain, rest): (Vec<usize>, Vec<usize>) = ordered.into_iter().partition(|&i| kind_of(t, i) == Kind::Part);
    if plain.len() <= keep + usize::from(!strict) {
        return Split { shown: plain, other: Vec::new(), rest };
    }
    let mut shown = plain;
    let other = shown.split_off(keep);
    Split { shown, other, rest }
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

pub struct Room {
    pub sub_rows: usize,
    pub small: bool,
}

struct Palette {
    used: Vec<bool>,
}

impl Palette {
    fn new() -> Self {
        Palette { used: vec![false; usize::from(PALETTE)] }
    }

    fn take(&mut self, slot: u8) -> u8 {
        let s = slot % PALETTE;
        self.used[usize::from(s)] = true;
        s
    }

    fn free(&self, slot: u8) -> bool {
        !self.used[usize::from(slot % PALETTE)]
    }

    fn first(&mut self) -> Option<u8> {
        let at = self.used.iter().position(|u| !*u)?;
        let slot = u8::try_from(at).ok()?;
        Some(self.take(slot))
    }

    fn next(&mut self, given: usize) -> u8 {
        self.first().unwrap_or_else(|| u8::try_from(given % usize::from(PALETTE)).unwrap_or(0))
    }

    fn left(&self) -> usize {
        self.used.iter().filter(|u| !**u).count()
    }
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
        let here = if other.is_some() { parent } else { skip(m, tree, parent).0 };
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

fn skip(m: &BreakdownModel, tree: &Tree, mut parent: Option<usize>) -> (Option<usize>, Vec<usize>) {
    let t = &m.rows;
    let mut skipped = Vec::new();
    loop {
        let level = tree.under(parent);
        match level {
            [only] if kind_of(t, *only) == Kind::Part && !tree.kids[*only].is_empty() => {
                skipped.push(*only);
                parent = Some(*only);
            }
            _ => return (parent, skipped),
        }
    }
}

fn base_of(whole: &Value, parts: &[Value]) -> Option<f64> {
    let w = amount(whole)?;
    if w <= 0.0 {
        return None;
    }
    let mut total = 0.0;
    for p in parts {
        if let Some(a) = amount(p) {
            if a < 0.0 {
                return None;
            }
            total += a;
        }
    }
    (total <= w * (1.0 + 1e-9)).then_some(w)
}

fn colour_of(t: &Table, i: usize, memory: &Memory<'_>, palette: &mut Palette, assigned: &mut Vec<(RowKey, u8)>) -> Colour {
    match paint_of(t, i) {
        Some(Paint::Recorded(c)) => return Colour::Recorded(c),
        Some(Paint::Series(n)) => return Colour::Slot(n % PALETTE),
        _ => {}
    }
    let key = &t.rows()[i].key;
    if let Some((_, slot)) = memory.colours.iter().find(|(k, _)| k == key)
        && palette.free(*slot)
    {
        let s = palette.take(*slot);
        assigned.push((key.clone(), s));
        return Colour::Slot(s);
    }
    let s = palette.next(assigned.len());
    assigned.push((key.clone(), s));
    Colour::Slot(s)
}

fn reserve(t: &Table, rows: &[usize], palette: &mut Palette) {
    for &i in rows {
        if let Some(Paint::Series(n)) = paint_of(t, i) {
            palette.take(n);
        }
    }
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

fn own_parts(m: &BreakdownModel, tree: &Tree, of: &Shown, level_base: Option<f64>, limit: usize, colours: Option<&mut Palette>, memory: &Memory<'_>, assigned: &mut Vec<(RowKey, u8)>) -> Vec<Shown> {
    let t = &m.rows;
    let Some(i) = of.row else { return Vec::new() };
    let kids = &tree.kids[i];
    if kids.is_empty() {
        return Vec::new();
    }
    let parent = amount(&of.value).filter(|v| *v > 0.0);
    let base = level_base.or(parent);
    let (keep, strict) = match &colours {
        Some(p) => (limit.min(p.left()).max(1), true),
        None => (limit.max(1).min(TOP), false),
    };
    let cut = split(t, kids, keep, strict);
    let mut out = Vec::with_capacity(cut.shown.len() + 2);
    let mut palette = colours;
    for (n, &k) in cut.shown.iter().enumerate() {
        let colour = match palette.as_deref_mut() {
            Some(p) => colour_of(t, k, memory, p, assigned),
            None => of.colour,
        };
        let mut s = row_shown(m, tree, k, base, colour);
        s.within = share(amount(&s.value), parent);
        if palette.is_none() {
            s.shade = Some(Shade { base: of.colour, step: u8::try_from(n % 7).unwrap_or(0) });
        }
        out.push(s);
    }
    if !cut.other.is_empty() {
        let mut o = other_shown(t, &cut.other, base, Some(t.rows()[i].key.clone()), cut.shown.len());
        o.within = share(amount(&o.value), parent);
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

pub fn level(m: &BreakdownModel, tree: &Tree, path: &[Step], memory: &Memory<'_>, room: &Room) -> Level {
    let t = &m.rows;
    let resolved = resolve(m, tree, path);
    let (parent, skipped) = if resolved.other.is_some() { (resolved.parent, Vec::new()) } else { skip(m, tree, resolved.parent) };
    let whole = match (resolved.other.as_ref(), parent) {
        (None, None) => m.spec.0.whole.clone(),
        (None, Some(p)) => value_of(t, p),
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
    let cut = split(t, &rows, TOP, false);
    let mut palette = Palette::new();
    reserve(t, &cut.shown, &mut palette);
    let mut assigned = Vec::new();
    let mut parts: Vec<Shown> = Vec::with_capacity(cut.shown.len() + 3);
    for &i in &cut.shown {
        let colour = colour_of(t, i, memory, &mut palette, &mut assigned);
        parts.push(row_shown(m, tree, i, base, colour));
    }
    let parent_key = parent.map(|p| t.rows()[p].key.clone());
    if !cut.other.is_empty() {
        parts.push(other_shown(t, &cut.other, base, parent_key.clone(), from + cut.shown.len()));
    }
    for &i in &cut.rest {
        parts.push(row_shown(m, tree, i, base, Colour::Other));
    }
    if resolved.other.is_none()
        && let Some(u) = unaccounted(&whole, &values, base, parent_key)
    {
        parts.push(u);
    }
    let mut opened = Vec::new();
    let dominant = parts.iter().position(|p| {
        let Some(i) = p.row else { return false };
        if tree.kids[i].len() < 2 {
            return false;
        }
        let Some(s) = p.share else { return false };
        let was = memory.opened.contains(&t.rows()[i].key);
        s >= OPENS || (was && s >= CLOSES)
    });
    let level_parts = parts.len();
    for at in 0..parts.len() {
        let dominant_here = dominant == Some(at);
        if dominant_here {
            let mut free = Palette::new();
            for p in &parts {
                if let Colour::Slot(s) = p.colour {
                    free.take(s);
                }
            }
            let limit = room.sub_rows.saturating_sub(level_parts).max(2);
            let snapshot = parts[at].clone();
            let own = own_parts(m, tree, &snapshot, base, limit, Some(&mut free), memory, &mut assigned);
            parts[at].own = own;
            parts[at].open = true;
            parts[at].listed = true;
            if let Some(i) = parts[at].row {
                opened.push(t.rows()[i].key.clone());
            }
        } else {
            let snapshot = parts[at].clone();
            parts[at].own = own_parts(m, tree, &snapshot, base, TOP, None, memory, &mut Vec::new());
            parts[at].listed = room.small && level_parts <= SMALL && !parts[at].own.is_empty();
        }
    }
    distinguish(t, &mut parts);
    for p in &mut parts {
        distinguish(t, &mut p.own);
    }
    Level { parent, other: resolved.other, skipped, whole, base, parts, depth: resolved.depth, assigned, opened }
}

fn qualifiers(t: &Table, i: usize) -> Vec<String> {
    text_of(t, i, col::QUALIFY).map(|q| q.split(crate::model::PATH).map(str::to_owned).collect()).unwrap_or_default()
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

pub fn path_names(m: &BreakdownModel, tree: &Tree, path: &[Step]) -> Vec<(String, Option<usize>)> {
    crumbs(m, tree, path).into_iter().map(|(name, row, _)| (name, row)).collect()
}

pub fn crumbs(m: &BreakdownModel, tree: &Tree, path: &[Step]) -> Vec<(String, Option<usize>, usize)> {
    let t = &m.rows;
    let mut out = Vec::new();
    let mut parent = None;
    for (depth, step) in path.iter().enumerate() {
        let (here, skipped) = skip(m, tree, parent);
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
                break;
            }
        }
    }
    out
}

pub fn plain_name(t: &Table, i: usize) -> String {
    name_of(t, i).map(|n| crate::facts::name_of(n).drawn).unwrap_or_default()
}
