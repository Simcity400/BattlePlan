use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use widget_core::model::RowKey;
use widget_core::value::{Direction, compare_tie, natural_cmp};
use widget_core::Text;

use crate::model::{INFO, Kind, Order, SortKey, Store, TableCell, TableModel, TableSpec};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineKind {
    Row,
    Group(u16),
    Gap(u16),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub kind: LineKind,
    pub row: u32,
    pub level: u8,
    pub rank: u32,
    pub pane: u16,
    pub key: RowKey,
    pub name: Option<Text>,
}

impl Line {
    pub fn is_row(&self) -> bool {
        self.kind == LineKind::Row
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OrderKey {
    pub sort: Option<(u16, Direction)>,
    pub open: u64,
    pub hour: Option<i32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ordered {
    pub key: OrderKey,
    pub lines: Vec<Line>,
    pub at: Vec<u32>,
    pub panes: Vec<Range<u32>>,
    pub specials: Vec<u32>,
    pub flat: bool,
    pub keys: Vec<Compact>,
}

pub const HIDDEN: u32 = u32::MAX;

impl Ordered {
    pub fn line_of(&self, row: usize) -> Option<usize> {
        self.at.get(row).filter(|&&l| l != HIDDEN).map(|&l| l as usize)
    }

    pub fn position(&self, key: &RowKey) -> Option<usize> {
        self.lines.iter().position(|l| &l.key == key)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Prints {
    width: usize,
    slots: Vec<Option<Arc<widget_core::Formatted>>>,
    outs: Vec<Option<(u64, Arc<crate::layout::CellOut>)>>,
}

impl Prints {
    pub fn get(&mut self, row: usize, column: usize, width: usize, make: impl FnOnce() -> widget_core::Formatted) -> Arc<widget_core::Formatted> {
        self.fit(width);
        let at = row * width + column;
        if self.slots.len() <= at {
            self.slots.resize(at + 1, None);
        }
        self.slots[at].get_or_insert_with(|| Arc::new(make())).clone()
    }

    fn fit(&mut self, width: usize) {
        if self.width != width {
            self.width = width;
            self.slots.clear();
            self.outs.clear();
        }
    }

    pub fn out(&self, row: usize, column: usize, width: usize, print: u64) -> Option<Arc<crate::layout::CellOut>> {
        if self.width != width {
            return None;
        }
        match self.outs.get(row * width + column) {
            Some(Some((p, out))) if *p == print => Some(out.clone()),
            _ => None,
        }
    }

    pub fn keep(&mut self, row: usize, column: usize, width: usize, print: u64, out: Arc<crate::layout::CellOut>) {
        self.fit(width);
        let at = row * width + column;
        if self.outs.len() <= at {
            self.outs.resize(at + 1, None);
        }
        self.outs[at] = Some((print, out));
    }

    fn clear(&mut self, row: usize, column: usize, whole_row: bool) {
        if let Some(s) = self.slots.get_mut(row * self.width + column) {
            *s = None;
        }
        let (start, count) = if whole_row { (row * self.width, self.width) } else { (row * self.width + column, 1) };
        for o in self.outs.iter_mut().skip(start).take(count) {
            *o = None;
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Memo {
    pub(crate) prints: Prints,
    reveals: Option<bool>,
    ties: Option<Arc<[u32]>>,
    ordered: Option<Arc<Ordered>>,
    touched: Vec<(u32, u16)>,
    maxima: HashMap<u16, Scale>,
    pub(crate) builds: u32,
    pub(crate) replaced: u32,
}

impl Memo {
    pub fn invalidate(&mut self) {
        self.ordered = None;
        self.touched.clear();
        self.maxima.clear();
        self.prints = Prints::default();
        self.reveals = None;
        self.ties = None;
    }

    pub fn touch(&mut self, row: usize, column: usize, whole_row: bool) {
        self.prints.clear(row, column, whole_row || column == INFO);
        if column == INFO {
            self.reveals = None;
            self.ties = None;
        }
        if let (Ok(r), Ok(c)) = (u32::try_from(row), u16::try_from(column)) {
            self.touched.push((r, c));
        }
    }

    pub fn touch_max(&mut self, column: usize) {
        if let Ok(c) = u16::try_from(column) {
            self.maxima.remove(&c);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub max: Option<f64>,
    pub complete: bool,
}

pub fn magnitude(kind: Kind, cell: &TableCell) -> Option<f64> {
    let f = cell.figure()?;
    if f.bar.is_some() {
        return None;
    }
    let v = f.value.measured()?.approx_f64();
    Some(if matches!(kind, Kind::TwoWay | Kind::Shaded) { v.abs() } else { v.max(0.0) })
}

pub fn maximum(model: &TableModel, column: usize) -> Option<f64> {
    scale(model, column).max
}

pub fn scale(model: &TableModel, column: usize) -> Scale {
    let Ok(c) = u16::try_from(column) else { return Scale { max: None, complete: false } };
    if let Some(s) = model.memo().maxima.get(&c) {
        return *s;
    }
    let kind = model.look(column).kind;
    let shown = revealed(&model.rows, model.hour);
    let (mut m, mut complete) = (0.0, true);
    for i in (0..model.rows.len()).filter(|&i| shown[i] && !model.rows.info(i).total) {
        let cell = model.rows.cell(i, column);
        if cell.figure().is_some_and(|f| f.bar.is_none() && f.value.exact().is_none()) {
            complete = false;
        }
        if let Some(v) = magnitude(kind, cell) {
            m = f64::max(m, v);
        }
    }
    let s = Scale { max: (m > 0.0).then_some(m), complete };
    model.memo().maxima.insert(c, s);
    s
}

pub fn revealed(store: &Store, hour: i32) -> Vec<bool> {
    let n = store.len();
    let mut out: Vec<Option<bool>> = vec![None; n];
    let mut chain = Vec::new();
    for start in 0..n {
        chain.clear();
        let mut at = start;
        let shown = loop {
            if let Some(v) = out[at] {
                break v;
            }
            chain.push(at);
            if store.info(at).reveal.is_some_and(|h| h > hour) {
                break false;
            }
            match store.info(at).parent.as_ref().and_then(|p| store.position(p)) {
                Some(p) if chain.len() <= n => at = p,
                _ => break true,
            }
        };
        for &c in &chain {
            out[c] = Some(shown);
        }
    }
    out.into_iter().map(|v| v.unwrap_or(true)).collect()
}

fn exact(a: widget_core::Fixed, b: widget_core::Fixed) -> Ordering {
    if a.scale() == b.scale() { a.units().cmp(&b.units()) } else { a.cmp(&b) }
}

fn value_cmp(x: &widget_core::Value, y: &widget_core::Value, direction: Direction) -> Ordering {
    match (x.measured(), y.measured()) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => match direction {
            Direction::Ascending => exact(a, b),
            Direction::Descending => exact(b, a),
        },
    }
}

fn sort_cmp(a: SortKey<'_>, b: SortKey<'_>, direction: Direction) -> Ordering {
    match (a, b) {
        (SortKey::Value(x), SortKey::Value(y)) => value_cmp(x, y, direction),
        (SortKey::Rate(x), SortKey::Rate(y)) => x.compare(y, direction),
        (SortKey::Text(x), SortKey::Text(y)) => x.compare(y, direction),
        (SortKey::None, SortKey::None) => Ordering::Equal,
        (SortKey::None, _) => Ordering::Greater,
        (_, SortKey::None) => Ordering::Less,
        (SortKey::Text(_), _) => Ordering::Greater,
        (_, SortKey::Text(_)) => Ordering::Less,
        _ => Ordering::Equal,
    }
}

pub fn same_sort(a: SortKey<'_>, b: SortKey<'_>) -> bool {
    match (a, b) {
        (SortKey::Value(x), SortKey::Value(y)) => match (x.measured(), y.measured()) {
            (Some(p), Some(q)) => exact(p, q) == Ordering::Equal,
            _ => false,
        },
        (SortKey::Rate(x), SortKey::Rate(y)) => x.measured().is_some() && x.measured() == y.measured(),
        (SortKey::Text(x), SortKey::Text(y)) => x.text().is_some() && x.text() == y.text(),
        _ => false,
    }
}

fn name_of(store: &Store, row: usize) -> &str {
    store.info(row).name.text().map_or("", Text::as_str)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Compact {
    Num(u8, i128),
    Missing,
    Slow,
}

impl Compact {
    fn of(key: SortKey<'_>) -> Compact {
        match key {
            SortKey::Value(v) => v.measured().map_or(Compact::Missing, |f| Compact::Num(f.scale(), f.units())),
            SortKey::Text(t) if t.text().is_some() => Compact::Slow,
            SortKey::Rate(r) if r.measured().is_some() => Compact::Slow,
            _ => Compact::Missing,
        }
    }
}

fn fixed(scale: u8, units: i128) -> widget_core::Fixed {
    widget_core::Fixed::new(units, scale).unwrap_or(widget_core::Fixed::ZERO)
}

pub struct Sorter<'a> {
    pub store: &'a Store,
    pub sort: Option<(usize, Direction)>,
    pub order: Order,
    pub tail: bool,
    pub keys: Vec<Compact>,
    pub ties: Arc<[u32]>,
}

impl<'a> Sorter<'a> {
    pub fn new(store: &'a Store, sort: Option<(usize, Direction)>, order: Order, ties: Arc<[u32]>) -> Self {
        let keys = match sort.filter(|_| order != Order::Product) {
            Some((c, _)) => (0..store.len()).map(|i| Compact::of(store.cell(i, c).sort_key())).collect(),
            None => Vec::new(),
        };
        Sorter { store, sort, order, tail: matches!(store, Store::Tail(_)), keys, ties }
    }

    pub fn refresh(&mut self, row: usize) {
        if let (Some((c, _)), Some(k)) = (self.sort, self.keys.get_mut(row)) {
            *k = Compact::of(self.store.cell(row, c).sort_key());
        }
    }

    fn product(&self, a: usize, b: usize) -> Ordering {
        if self.tail { b.cmp(&a) } else { a.cmp(&b) }
    }

    fn keyed(&self, a: usize, b: usize, c: usize, d: Direction) -> Ordering {
        let (ka, kb) = (self.keys.get(a).copied().unwrap_or(Compact::Slow), self.keys.get(b).copied().unwrap_or(Compact::Slow));
        let directed = |o: Ordering| if d == Direction::Descending { o.reverse() } else { o };
        match (ka, kb) {
            (Compact::Num(sa, ua), Compact::Num(sb, ub)) => directed(if sa == sb { ua.cmp(&ub) } else { fixed(sa, ua).cmp(&fixed(sb, ub)) }),
            (Compact::Missing, Compact::Missing) => Ordering::Equal,
            (Compact::Missing, _) => Ordering::Greater,
            (_, Compact::Missing) => Ordering::Less,
            _ => sort_cmp(self.store.cell(a, c).sort_key(), self.store.cell(b, c).sort_key(), d),
        }
    }

    pub fn cmp(&self, a: usize, b: usize) -> Ordering {
        if a == b {
            return Ordering::Equal;
        }
        let Some((c, d)) = self.sort.filter(|_| self.order != Order::Product) else { return self.product(a, b) };
        let s = self.keyed(a, b, c, d);
        if s != Ordering::Equal {
            return s;
        }
        match self.order {
            Order::ProductTies => self.product(a, b),
            _ => match (self.ties.get(a), self.ties.get(b)) {
                (Some(x), Some(y)) => x.cmp(y),
                _ => compare_tie(name_of(self.store, a), self.store.key(a), name_of(self.store, b), self.store.key(b)),
            },
        }
    }

    pub fn ties(&self, a: usize, b: usize) -> bool {
        match (self.keys.get(a), self.keys.get(b)) {
            (Some(Compact::Num(sa, ua)), Some(Compact::Num(sb, ub))) => if sa == sb { ua == ub } else { fixed(*sa, *ua) == fixed(*sb, *ub) || fixed(*sa, *ua).cmp(&fixed(*sb, *ub)) == Ordering::Equal },
            (Some(Compact::Missing), _) | (_, Some(Compact::Missing)) => false,
            _ => self.sort.is_some_and(|(c, _)| same_sort(self.store.cell(a, c).sort_key(), self.store.cell(b, c).sort_key())),
        }
    }
}

pub fn tie_order(store: &Store) -> Arc<[u32]> {
    let mut rows: Vec<usize> = (0..store.len()).collect();
    rows.sort_by(|&a, &b| compare_tie(name_of(store, a), store.key(a), name_of(store, b), store.key(b)));
    let mut at = vec![0u32; rows.len()];
    for (i, r) in rows.into_iter().enumerate() {
        at[r] = i as u32;
    }
    at.into()
}

pub fn effective_sort(spec: &TableSpec, state: Option<(u16, Direction)>) -> Option<(u16, Direction)> {
    if spec.order == Order::Product {
        return None;
    }
    state.or(spec.sort).filter(|(c, _)| spec.looks.get(usize::from(*c)).is_some_and(|l| l.sortable))
}

fn hash_open(open: &BTreeMap<RowKey, bool>) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    open.hash(&mut h);
    h.finish()
}

pub fn is_open(store: &Store, row: usize, choices: &BTreeMap<RowKey, bool>) -> bool {
    let info = store.info(row);
    info.branch && choices.get(store.key(row)).copied().unwrap_or(info.open)
}

pub fn ordered(model: &TableModel, sort: Option<(u16, Direction)>, toggled: &BTreeMap<RowKey, bool>) -> Arc<Ordered> {
    let spec = model.spec();
    let mut memo = model.memo();
    let has_reveal = *memo.reveals.get_or_insert_with(|| (0..model.rows.len()).any(|i| model.rows.info(i).reveal.is_some()));
    let key = OrderKey { sort: effective_sort(spec, sort), open: hash_open(toggled), hour: has_reveal.then_some(model.hour) };
    if let Some(o) = memo.ordered.clone()
        && o.key == key
    {
        if memo.touched.is_empty() {
            return o;
        }
        let touched = std::mem::take(&mut memo.touched);
        let column = key.sort.map(|(c, _)| usize::from(c));
        let relevant: Vec<usize> = touched.iter().filter(|(_, c)| Some(usize::from(*c)) == column || usize::from(*c) == INFO).map(|(r, _)| *r as usize).collect();
        if relevant.is_empty() {
            return o;
        }
        let info_touched = touched.iter().any(|(_, c)| usize::from(*c) == INFO);
        if o.flat && !info_touched {
            let mut o = o;
            let ties = memo.ties.get_or_insert_with(|| tie_order(&model.rows)).clone();
            replace(Arc::make_mut(&mut o), model, &relevant, ties);
            memo.replaced += 1;
            memo.ordered = Some(o.clone());
            return o;
        }
    }
    memo.touched.clear();
    memo.builds += 1;
    let ties = memo.ties.get_or_insert_with(|| tie_order(&model.rows)).clone();
    let o = Arc::new(build(model, key, toggled, ties));
    memo.ordered = Some(o.clone());
    o
}

fn line_for(store: &Store, row: usize, level: u8, pane: u16) -> Line {
    let info = store.info(row);
    Line { kind: LineKind::Row, row: row as u32, level, rank: 0, pane, key: store.key(row).clone(), name: info.name.text().cloned() }
}

fn build(model: &TableModel, key: OrderKey, toggled: &BTreeMap<RowKey, bool>, ties: Arc<[u32]>) -> Ordered {
    let spec = model.spec();
    let store = &model.rows;
    let n = store.len();
    let sorter = Sorter::new(store, key.sort.map(|(c, d)| (usize::from(c), d)), spec.order, ties);
    let visible = revealed(store, model.hour);
    let shown = |i: usize| visible[i];

    let mut roots: Vec<usize> = Vec::with_capacity(n);
    let mut totals: Vec<usize> = Vec::new();
    let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..n {
        if !shown(i) {
            continue;
        }
        let info = store.info(i);
        if info.total {
            totals.push(i);
            continue;
        }
        match info.parent.as_ref().and_then(|p| store.position(p)).filter(|&p| p != i) {
            Some(p) => children.entry(p).or_default().push(i),
            None => roots.push(i),
        }
    }
    if sorter.tail {
        for kids in children.values_mut() {
            kids.reverse();
        }
    }

    let pane_count = spec.panes.len().max(1);
    let pane_of = |i: usize| store.info(i).pane.map_or(0, usize::from).min(pane_count - 1);
    let mut lines: Vec<Line> = Vec::with_capacity(n + spec.groups.len() + spec.gaps.len());
    let mut panes = Vec::with_capacity(pane_count);
    let mut seen: HashSet<usize> = HashSet::new();
    let mut flat = spec.groups.is_empty() && spec.panes.is_empty() && totals.is_empty() && children.is_empty() && spec.gaps.is_empty() && key.sort.is_some();

    for pane in 0..pane_count {
        let start = lines.len() as u32;
        let p16 = u16::try_from(pane).unwrap_or(u16::MAX);
        for &t in totals.iter().filter(|&&t| pane_of(t) == pane) {
            lines.push(line_for(store, t, 1, p16));
        }
        let mut mine: Vec<usize> = roots.iter().copied().filter(|&r| pane_of(r) == pane).collect();
        mine.sort_by(|&a, &b| sorter.cmp(a, b));
        let group_of = |i: usize| store.info(i).group.map(usize::from).filter(|&g| g < spec.groups.len());
        if mine.iter().any(|&r| group_of(r).is_some()) {
            let mut order: Vec<Option<usize>> = Vec::new();
            for &r in &mine {
                let g = group_of(r);
                if !order.contains(&g) {
                    order.push(g);
                }
            }
            order.sort_by(|a, b| match (a, b) {
                (Some(x), Some(y)) => {
                    let (gx, gy) = (&spec.groups[*x], &spec.groups[*y]);
                    let label = |g: &crate::model::Group| g.label.text().map_or(String::new(), |t| t.as_str().to_owned());
                    gx.order.cmp(&gy.order).then_with(|| natural_cmp(&label(gx), &label(gy))).then_with(|| gx.key.cmp(&gy.key))
                }
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
            });
            for g in order {
                let gi = g.map_or(u16::MAX, |x| u16::try_from(x).unwrap_or(u16::MAX));
                let gkey = g.map_or_else(|| "group:".to_owned(), |x| format!("group:{}", spec.groups[x].key));
                let name = g.and_then(|x| spec.groups[x].label.text().cloned());
                lines.push(Line { kind: LineKind::Group(gi), row: HIDDEN, level: 0, rank: 0, pane: p16, key: RowKey::new(gkey), name });
                for &r in mine.iter().filter(|&&r| group_of(r) == g) {
                    emit(store, r, 1, p16, &children, toggled, &mut lines, &mut seen);
                }
            }
            flat = false;
        } else {
            for &r in &mine {
                emit(store, r, 1, p16, &children, toggled, &mut lines, &mut seen);
            }
        }
        panes.push(start..lines.len() as u32);
    }

    if !spec.gaps.is_empty() && key.sort.is_none() && spec.panes.is_empty() {
        lines = interleave_gaps(model, lines);
        panes.truncate(1);
        panes[0] = 0..lines.len() as u32;
    }

    let mut o = Ordered { key, lines, at: vec![HIDDEN; n], panes, specials: Vec::new(), flat, keys: Vec::new() };
    o.reindex(0..o.lines.len());
    rank(&mut o, &sorter);
    o.keys = sorter.keys;
    o
}

#[expect(clippy::too_many_arguments, reason = "a recursive emit carries the shared accumulators")]
fn emit(store: &Store, row: usize, level: u8, pane: u16, children: &HashMap<usize, Vec<usize>>, toggled: &BTreeMap<RowKey, bool>, lines: &mut Vec<Line>, seen: &mut HashSet<usize>) {
    if !seen.insert(row) {
        return;
    }
    lines.push(line_for(store, row, level, pane));
    if is_open(store, row, toggled)
        && let Some(kids) = children.get(&row)
    {
        for &k in kids {
            emit(store, k, level.saturating_add(1), pane, children, toggled, lines, seen);
        }
    }
}

fn interleave_gaps(model: &TableModel, rows: Vec<Line>) -> Vec<Line> {
    let spec = model.spec();
    let mut gaps: Vec<(usize, i32, i32)> = spec.gaps.iter().enumerate().filter(|(_, g)| g.first <= model.hour).map(|(i, g)| (i, g.first, g.last.min(model.hour))).collect();
    gaps.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.cmp(&a.1)));
    let gap_line = |(i, _, _): (usize, i32, i32)| Line {
        kind: LineKind::Gap(u16::try_from(i).unwrap_or(u16::MAX)),
        row: HIDDEN,
        level: 0,
        rank: 0,
        pane: 0,
        key: RowKey::new(format!("gap:{i}")),
        name: None,
    };
    let mut out = Vec::with_capacity(rows.len() + gaps.len());
    let mut g = gaps.into_iter().peekable();
    for line in rows {
        if line.is_row()
            && line.level == 1
            && let info = model.rows.info(line.row as usize)
            && !info.live
            && let Some(h) = info.hour
        {
            while let Some(&next) = g.peek().filter(|x| x.2 >= h) {
                out.push(gap_line(next));
                g.next();
            }
        }
        out.push(line);
    }
    out.extend(g.map(gap_line));
    out
}

impl Ordered {
    fn reindex(&mut self, range: Range<usize>) {
        for i in range {
            let l = &self.lines[i];
            if l.row != HIDDEN {
                self.at[l.row as usize] = i as u32;
            }
        }
        self.specials = self.lines.iter().enumerate().filter(|(_, l)| !(l.is_row() && l.level == 1)).map(|(i, _)| i as u32).collect();
    }
}

fn measured_row(sorter: &Sorter<'_>, row: usize) -> bool {
    match sorter.sort {
        Some((c, _)) => match sorter.store.cell(row, c).sort_key() {
            SortKey::Value(v) => v.measured().is_some(),
            SortKey::Text(t) => t.text().is_some(),
            SortKey::Rate(r) => r.measured().is_some(),
            SortKey::None => false,
        },
        None => true,
    }
}

fn rank(o: &mut Ordered, sorter: &Sorter<'_>) {
    let mut place = 0u32;
    let mut last: Option<(usize, u32)> = None;
    for line in &mut o.lines {
        let row = line.row as usize;
        if !line.is_row() || line.level != 1 || sorter.store.info(row).total {
            line.rank = 0;
            continue;
        }
        place += 1;
        line.rank = if !measured_row(sorter, row) {
            0
        } else {
            match last {
                Some((prev, r)) if sorter.ties(prev, row) => r,
                _ => place,
            }
        };
        last = (line.rank > 0).then_some((row, line.rank));
    }
}

fn replace(o: &mut Ordered, model: &TableModel, rows: &[usize], ties: Arc<[u32]>) {
    let spec = model.spec();
    let mut sorter = Sorter { store: &model.rows, sort: o.key.sort.map(|(c, d)| (usize::from(c), d)), order: spec.order, tail: matches!(model.rows, Store::Tail(_)), keys: std::mem::take(&mut o.keys), ties };
    let mut rows: Vec<usize> = rows.to_vec();
    rows.sort_unstable();
    rows.dedup();
    for &r in &rows {
        sorter.refresh(r);
    }
    if rows.len() * rows.len() > o.lines.len() {
        merge(o, &sorter, &rows);
        o.keys = sorter.keys;
        return;
    }
    let mut gone: Vec<(usize, Line)> = rows.iter().filter_map(|&r| o.line_of(r).map(|l| (l, o.lines[l].clone()))).collect();
    if gone.is_empty() {
        o.keys = sorter.keys;
        return;
    }
    gone.sort_by(|a, b| b.0.cmp(&a.0));
    let mut lo = gone.last().map_or(0, |g| g.0);
    let mut hi = gone[0].0;
    for (at, _) in &gone {
        o.lines.remove(*at);
    }
    for (_, line) in gone {
        let r = line.row as usize;
        let at = o.lines.partition_point(|l| sorter.cmp(l.row as usize, r) == Ordering::Less);
        o.lines.insert(at, line);
        lo = lo.min(at);
        hi = hi.max(at);
    }
    let hi = (hi + 1).min(o.lines.len());
    for i in lo..hi {
        let l = &o.lines[i];
        o.at[l.row as usize] = i as u32;
    }
    rank_range(o, &sorter, lo, hi);
    o.keys = sorter.keys;
}

fn merge(o: &mut Ordered, sorter: &Sorter<'_>, rows: &[usize]) {
    let mut moving = vec![false; o.at.len()];
    for &r in rows {
        if let Some(m) = moving.get_mut(r) {
            *m = true;
        }
    }
    let all = std::mem::take(&mut o.lines);
    let (mut movers, stay): (Vec<Line>, Vec<Line>) = all.into_iter().partition(|l| moving.get(l.row as usize).copied().unwrap_or(false));
    movers.sort_by(|a, b| sorter.cmp(a.row as usize, b.row as usize));
    let mut out = Vec::with_capacity(stay.len() + movers.len());
    let mut m = movers.into_iter().peekable();
    for line in stay {
        while let Some(next) = m.peek() {
            if sorter.cmp(next.row as usize, line.row as usize) == Ordering::Less {
                out.extend(m.next());
            } else {
                break;
            }
        }
        out.push(line);
    }
    out.extend(m);
    o.lines = out;
    for (i, l) in o.lines.iter().enumerate() {
        o.at[l.row as usize] = i as u32;
    }
    rank(o, sorter);
}

fn rank_range(o: &mut Ordered, sorter: &Sorter<'_>, lo: usize, hi: usize) {
    let mut i = lo;
    while i < o.lines.len() {
        let row = o.lines[i].row as usize;
        let new = if !measured_row(sorter, row) {
            0
        } else if i > 0 && o.lines[i - 1].rank > 0 && sorter.ties(o.lines[i - 1].row as usize, row) {
            o.lines[i - 1].rank
        } else {
            i as u32 + 1
        };
        let same = o.lines[i].rank == new;
        o.lines[i].rank = new;
        if i >= hi && same {
            break;
        }
        i += 1;
    }
}
