use std::cmp::Ordering;
use std::collections::BTreeMap;
use widget_data::hash::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use widget_data::model::RowKey;
use widget_data::value::{Direction, compare_tie, natural_cmp, ranks_zero};
use widget_data::Value;
use widget_data::Text;

use super::facts;
use super::model::{INFO, Kind, Order, SortKey, Store, TableCell, TableModel, TableSpec};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineKind {
    Row,
    Group(u16),
    Gap(u16, u16),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LineId {
    Row(RowKey),
    Group { pane: u16, group: Option<Arc<str>> },
    Gap { pane: u16, first: i32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub kind: LineKind,
    pub id: LineId,
    pub row: u32,
    pub level: u32,
    pub rank: u32,
    pub pane: u16,
    pub members: u32,
    pub key: RowKey,
    pub name: Option<Text>,
}

impl Line {
    pub fn is_row(&self) -> bool {
        self.kind == LineKind::Row
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Ordered {
    pub sort: Option<(u16, Direction)>,
    pub lines: Vec<Line>,
    pub at: Vec<u32>,
    pub panes: Vec<Range<u32>>,
    pub specials: Vec<u32>,
    pub flat: bool,
    pub keys: Vec<Compact>,
    pub ties: Arc<[u32]>,
    pub revealing: bool,
    pub unplaced: Vec<u16>,
    pub unranked: Option<Arc<str>>,
}

pub const HIDDEN: u32 = u32::MAX;

impl Ordered {
    pub fn line_of(&self, row: usize) -> Option<usize> {
        self.at.get(row).filter(|&&l| l != HIDDEN).map(|&l| l as usize)
    }

    pub fn position(&self, id: &LineId) -> Option<usize> {
        self.lines.iter().position(|l| {
                        &l.id == id
        })
    }
}

pub fn same_store(a: &Store, b: &Store) -> bool {
    matches!((a, b), (Store::Keyed(_), Store::Keyed(_)) | (Store::Tail(_), Store::Tail(_)))
}

pub fn sortable(spec: &TableSpec, column: usize) -> bool {
    match spec.order {
        Order::Product => false,
        Order::Stored => spec.looks.get(column).is_some_and(|l| l.sortable && l.missing.is_none()),
        Order::Sorted | Order::ProductTies => spec.looks.get(column).is_some_and(|l| l.sortable && l.kind.sortable() && l.missing.is_none()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub max: Option<f64>,
    pub complete: bool,
}

pub fn shown_rows(store: &Store, hour: i32) -> Option<Vec<bool>> {
    (0..store.len()).any(|i| store.info(i).reveal.is_some()).then(|| revealed(store, hour))
}

pub fn scales(model: &TableModel, columns: &[usize], shown: Option<&[bool]>) -> Vec<Scale> {
    let signed: Vec<bool> = columns.iter().map(|&c| matches!(model.look(c).kind, Kind::TwoWay | Kind::Shaded)).collect();
    let mut out: Vec<(Option<(u128, u8)>, bool)> = vec![(None, true); columns.len()];
    for i in 0..model.rows.len() {
        if shown.is_some_and(|s| !s[i]) {
            continue;
        }
        let cells = model.rows.cells(i);
        if cells.get(INFO).and_then(TableCell::info).is_some_and(|info| info.total) {
            continue;
        }
        for ((&c, &signed), (best, complete)) in columns.iter().zip(&signed).zip(&mut out) {
            let Some(f) = cells.get(c).and_then(TableCell::figure) else { continue };
            if f.bar.is_some() {
                *complete = false;
                continue;
            }
            *complete &= f.value.exact().is_some() || matches!(f.value, widget_data::Value::NotApplicable(_));
            let Some(v) = f.value.measured() else { continue };
            if !signed && v.is_negative() {
                continue;
            }
            let m = (v.units().unsigned_abs(), v.scale());
            if best.is_none_or(|b| larger(m, b)) {
                *best = Some(m);
            }
        }
    }
    out.into_iter().map(|(best, complete)| Scale { max: best.map(approx).filter(|m| *m > 0.0), complete }).collect()
}

fn approx((m, scale): (u128, u8)) -> f64 {
    m as f64 * widget_data::Fixed::new(1, scale).map_or(0.0, widget_data::Fixed::approx_f64)
}

fn larger(a: (u128, u8), b: (u128, u8)) -> bool {
    if a.1 == b.1 { a.0 > b.0 } else { approx(a) > approx(b) }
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

fn exact(a: widget_data::Fixed, b: widget_data::Fixed) -> Ordering {
    if a.scale() == b.scale() { a.units().cmp(&b.units()) } else { a.cmp(&b) }
}

fn value_cmp(x: &widget_data::Value, y: &widget_data::Value, direction: Direction) -> Ordering {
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

pub fn name_of(store: &Store, row: usize) -> &str {
    store.info(row).name.text().map_or("", Text::as_str)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Compact {
    Num(u8, i128, bool),
    Missing(bool),
    Slow,
}

impl Compact {
    fn of(key: SortKey<'_>) -> Compact {
        let unread = facts::unread(key);
        match key {
            SortKey::Value(v) => v.measured().map_or(Compact::Missing(unread), |f| Compact::Num(f.scale(), f.units(), unread)),
            SortKey::Text(t) if t.text().is_some() => Compact::Slow,
            SortKey::Rate(r) if r.measured().is_some() => Compact::Slow,
            _ => Compact::Missing(unread),
        }
    }
}

fn key_at(store: &Store, row: usize, column: usize) -> SortKey<'_> {
    facts::sort_key(store.cell(row, column))
}

fn fixed(scale: u8, units: i128) -> widget_data::Fixed {
    widget_data::Fixed::new(units, scale).unwrap_or(widget_data::Fixed::ZERO)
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
        let keys = match sort.filter(|_| order.local()) {
            Some((c, _)) => (0..store.len()).map(|i| Compact::of(key_at(store, i, c))).collect(),
            None => Vec::new(),
        };
        Sorter { store, sort, order, tail: matches!(store, Store::Tail(_)), keys, ties }
    }

    pub fn refresh(&mut self, row: usize) {
        if let (Some((c, _)), Some(k)) = (self.sort, self.keys.get_mut(row)) {
            *k = Compact::of(key_at(self.store, row, c));
        }
    }

    fn product(&self, a: usize, b: usize) -> Ordering {
        if self.tail { b.cmp(&a) } else { a.cmp(&b) }
    }

    fn keyed(&self, a: usize, b: usize, c: usize, d: Direction) -> Ordering {
        let (ka, kb) = (self.keys.get(a).copied().unwrap_or(Compact::Slow), self.keys.get(b).copied().unwrap_or(Compact::Slow));
        let directed = |o: Ordering| if d == Direction::Descending { o.reverse() } else { o };
        match (ka, kb) {
            (Compact::Num(sa, ua, _), Compact::Num(sb, ub, _)) => directed(if sa == sb { ua.cmp(&ub) } else { fixed(sa, ua).cmp(&fixed(sb, ub)) }),
            (Compact::Missing(_), Compact::Missing(_)) => Ordering::Equal,
            (Compact::Missing(_), _) => Ordering::Greater,
            (_, Compact::Missing(_)) => Ordering::Less,
            _ => sort_cmp(key_at(self.store, a, c), key_at(self.store, b, c), d),
        }
    }

    pub fn cmp(&self, a: usize, b: usize) -> Ordering {
        if a == b {
            return Ordering::Equal;
        }
        let Some((c, d)) = self.sort.filter(|_| self.order.local()) else { return self.product(a, b) };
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
            (Some(Compact::Num(sa, ua, _)), Some(Compact::Num(sb, ub, _))) => if sa == sb { ua == ub } else { fixed(*sa, *ua) == fixed(*sb, *ub) || fixed(*sa, *ua).cmp(&fixed(*sb, *ub)) == Ordering::Equal },
            (Some(Compact::Missing(_)), _) | (_, Some(Compact::Missing(_))) => false,
            _ => self.sort.is_some_and(|(c, _)| same_sort(key_at(self.store, a, c), key_at(self.store, b, c))),
        }
    }
}

fn tie_order(store: &Store, order: Order) -> Arc<[u32]> {
    if !matches!(order, Order::Sorted) {
        return Arc::default();
    }
    let mut rows: Vec<usize> = (0..store.len()).collect();
    rows.sort_by(|&a, &b| compare_tie(name_of(store, a), store.key(a), name_of(store, b), store.key(b)));
    let mut at = vec![0u32; rows.len()];
    for (i, r) in rows.into_iter().enumerate() {
        at[r] = i as u32;
    }
    at.into()
}

pub fn wanted(model: &TableModel, state: &Option<(Arc<str>, Direction)>) -> Option<(u16, Direction)> {
    state.as_ref().and_then(|(k, d)| model.column(k).and_then(|c| u16::try_from(c).ok()).map(|c| (c, *d)))
}

pub fn key_column(spec: &TableSpec, column: usize) -> usize {
    spec.looks.get(column).and_then(|l| l.sort_by).map_or(column, usize::from)
}

pub fn effective_sort(spec: &TableSpec, state: Option<(u16, Direction)>) -> Option<(u16, Direction)> {
    let wanted = if spec.order == Order::Stored { spec.sort } else { state.or(spec.sort) };
    wanted.filter(|(c, _)| sortable(spec, usize::from(*c)))
}

pub fn is_open(store: &Store, row: usize, choices: &BTreeMap<RowKey, bool>) -> bool {
    let info = store.info(row);
    info.branch && choices.get(store.key(row)).copied().unwrap_or(info.open)
}

pub fn fresh(model: &TableModel, sort: Option<(u16, Direction)>, open: &BTreeMap<RowKey, bool>) -> Ordered {
    build(model, effective_sort(model.spec(), sort), open, tie_order(&model.rows, model.spec().order))
}

pub fn kept(model: &TableModel, sort: Option<(u16, Direction)>, open: &BTreeMap<RowKey, bool>, before: &TableModel, before_open: &BTreeMap<RowKey, bool>, mut o: Ordered) -> Ordered {
    let sort = effective_sort(model.spec(), sort);
    let (now, was) = (&model.rows, &before.rows);
    if o.sort != sort || open != before_open || model.spec != before.spec || !same_store(now, was) || now.columns() != was.columns() || now.len() != was.len() {
        let named_alike = model.spec().order == before.spec().order && now.len() == was.len() && (0..now.len()).all(|i| now.key(i) == was.key(i) && name_of(now, i) == name_of(was, i));
        return build(model, sort, open, if named_alike { std::mem::take(&mut o.ties) } else { tie_order(now, model.spec().order) });
    }
    if std::ptr::eq(model, before) {
        return o;
    }
    let column = sort.map(|(c, _)| key_column(model.spec(), usize::from(c)));
    let mut touched = Vec::new();
    for i in 0..now.len() {
        let (a, b) = (now.cells(i), was.cells(i));
        let named_alike = now.key(i) == was.key(i) && name_of(now, i) == name_of(was, i);
        if !named_alike || !now.info(i).sits_like(was.info(i)) {
            return build(model, sort, open, tie_order(now, model.spec().order));
        }
        if let Some(c) = column {
            let cell = a.get(c).unwrap_or(&TableCell::Blank);
            let k = Compact::of(facts::sort_key(cell));
            if o.keys.get(i) != Some(&k) || (k == Compact::Slow && a.get(c) != b.get(c)) {
                touched.push(i);
            }
        }
    }
    if model.hour != before.hour && (o.revealing || !model.spec().gaps.is_empty()) {
        let ties = std::mem::take(&mut o.ties);
        return build(model, sort, open, ties);
    }
    if sort.is_some() {
        if !touched.is_empty() {
            if !o.flat {
                let ties = std::mem::take(&mut o.ties);
                return build(model, sort, open, ties);
            }
            replace(&mut o, model, &touched);
        }
    }
    o
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Retained {
    pub pick: Option<Vec<u32>>,
    pub ghost: Option<usize>,
    pub nothing: Option<widget_data::body::Empty>,
    pub ranked: u32,
}

pub fn retained(model: &TableModel, o: &Ordered, range: Range<usize>, top: Option<u32>) -> Retained {
    let Some(n) = top else { return Retained::default() };
    let spec = model.spec();
    let lines = &o.lines[range.clone()];
    let followed = spec.followed.as_ref().and_then(|k| model.rows.position(k)).and_then(|r| o.line_of(r)).filter(|l| range.contains(l)).map(|mut root| {
        while root > range.start && o.lines[root].level > 1 {
            root -= 1;
        }
        root
    });
    let measure = o
        .sort
        .filter(|(c, _)| !model.look(usize::from(*c)).kind.numeric())
        .and(effective_sort(spec, None))
        .filter(|own| o.sort != Some(*own))
        .map(|(c, d)| Sorter::new(&model.rows, Some((key_column(spec, usize::from(c)), d)), spec.order, Arc::clone(&o.ties)));
    let (keys, direction) = match &measure {
        Some(sorter) => (&sorter.keys, sorter.sort.map(|(_, d)| d)),
        None => (&o.keys, o.sort.map(|(_, d)| d)),
    };
    let column = match &measure {
        Some(sorter) => sorter.sort.map(|(c, _)| c),
        None => o.sort.map(|(c, _)| key_column(spec, usize::from(c))),
    }
    .filter(|_| !keys.is_empty());
    let ranked = |l: &Line| match column.map(|c| facts::sort_key(model.rows.cell(l.row as usize, c))) {
        Some(SortKey::Value(v)) => Some(v),
        _ => None,
    };
    let zero_is_none = direction.is_some_and(|d| !ranks_zero(d, lines.iter().filter(|l| l.is_row()).filter_map(ranked)));
    let mut roots: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.is_row() && l.level <= 1).map(|(k, _)| k).collect();
    if let Some(sorter) = &measure {
        roots.sort_by(|&a, &b| sorter.cmp(lines[a].row as usize, lines[b].row as usize));
    }
    let mut root_kept = vec![false; lines.len()];
    let (mut counted, mut ghost) = (0u32, None);
    let total_of = |l: &Line| model.rows.info(l.row as usize).total;
    let nothing_at = |l: &Line| zero_is_none && !total_of(l) && ranked(l).is_some_and(Value::is_nothing);
    let mut nothing = None;
    if zero_is_none {
        let mut contenders: Vec<&Line> = roots.iter().map(|&k| &lines[k]).filter(|l| !total_of(l)).collect();
        let none = |l: &&Line| ranked(l).map_or(widget_data::value::Place::Holds, |v| widget_data::value::Place::of([v]));
        nothing = widget_data::value::keep_places(&mut contenders, widget_data::body::NOTHING_RANKED, |_| false, none);
    }
    let pinned = |at: usize| nothing.is_none() && followed == Some(at);
    for k in roots {
        let (l, at) = (&lines[k], range.start + k);
        let total = total_of(l);
        let none = !pinned(at) && nothing_at(l);
        root_kept[k] = !none && (total || counted < n || pinned(at));
        if !total && !none {
            if !root_kept[k] && ghost.is_none() {
                ghost = Some(at);
            }
            counted += 1;
        }
    }
    let mut keep = vec![false; lines.len()];
    let (mut kept, mut dropped) = (true, false);
    for (k, l) in lines.iter().enumerate() {
        if !l.is_row() {
            continue;
        }
        if l.level <= 1 {
            kept = root_kept[k];
        }
        keep[k] = kept;
        dropped |= !kept;
    }
    if !dropped {
        return Retained { nothing, ranked: counted, ..Retained::default() };
    }
    let mut after = false;
    for (k, l) in lines.iter().enumerate().rev() {
        match l.kind {
            LineKind::Row => after |= keep[k],
            LineKind::Group(_) => {
                keep[k] = after;
                after = false;
            }
            LineKind::Gap(..) => keep[k] = after,
        }
    }
    let pick = keep.iter().enumerate().filter(|(_, k)| **k).map(|(i, _)| (range.start + i) as u32).collect();
    Retained { pick: Some(pick), ghost, nothing, ranked: counted }
}

fn line_for(store: &Store, row: usize, level: u32, pane: u16) -> Line {
    let info = store.info(row);
    Line { kind: LineKind::Row, id: LineId::Row(store.key(row).clone()), row: row as u32, level, rank: 0, pane, members: 0, key: store.key(row).clone(), name: info.name.text().cloned() }
}

fn build(model: &TableModel, sort: Option<(u16, Direction)>, toggled: &BTreeMap<RowKey, bool>, ties: Arc<[u32]>) -> Ordered {
    let spec = model.spec();
    let store = &model.rows;
    let n = store.len();
    let sorter = Sorter::new(store, sort.map(|(c, d)| (key_column(spec, usize::from(c)), d)), spec.order, ties);
    let visible = shown_rows(store, model.hour);
    let revealing = visible.is_some();
    let shown = |i: usize| visible.as_ref().is_none_or(|v| v[i]);

    let mut roots: Vec<usize> = Vec::with_capacity(n);
    let mut totals: Vec<usize> = Vec::new();
    let mut children: HashMap<usize, Vec<usize>> = HashMap::default();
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
    let mut seen: HashSet<usize> = HashSet::default();
    let mut flat = spec.groups.is_empty() && spec.panes.is_empty() && totals.is_empty() && children.is_empty() && spec.gaps.is_empty() && sort.is_some();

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
                    let label = |g: &super::model::Group| g.label.text().map_or(String::new(), |t| t.as_str().to_owned());
                    gx.order.cmp(&gy.order).then_with(|| natural_cmp(&label(gx), &label(gy))).then_with(|| gx.key.cmp(&gy.key))
                }
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
            });
            for g in order {
                let gi = g.map_or(u16::MAX, |x| u16::try_from(x).unwrap_or(u16::MAX));
                let id = LineId::Group { pane: p16, group: g.map(|x| spec.groups[x].key.clone()) };
                let name = g.and_then(|x| spec.groups[x].label.text().cloned());
                let members = u32::try_from(mine.iter().filter(|&&r| group_of(r) == g).count()).unwrap_or(u32::MAX);
                lines.push(Line { kind: LineKind::Group(gi), id, row: HIDDEN, level: 0, rank: 0, pane: p16, members, key: RowKey::new(""), name });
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

    let unplaced = if spec.gaps.is_empty() { Vec::new() } else { place_gaps(model, &mut lines, &mut panes) };

    let mut o = Ordered { sort, lines, at: vec![HIDDEN; n], panes, specials: Vec::new(), flat, keys: Vec::new(), ties: Arc::default(), revealing, unplaced, unranked: None };
    o.reindex(0..o.lines.len());
    rank(&mut o, &sorter);
    o.keys = sorter.keys;
    o.ties = sorter.ties;
    o
}

#[expect(clippy::too_many_arguments, reason = "a recursive emit carries the shared accumulators")]
fn emit(store: &Store, row: usize, level: u32, pane: u16, children: &HashMap<usize, Vec<usize>>, toggled: &BTreeMap<RowKey, bool>, lines: &mut Vec<Line>, seen: &mut HashSet<usize>) {
    if !seen.insert(row) {
        return;
    }
    lines.push(line_for(store, row, level, pane));
    if is_open(store, row, toggled)
        && let Some(kids) = children.get(&row)
    {
        for k in folded(store, kids, toggled) {
            emit(store, k, level.saturating_add(1), pane, children, toggled, lines, seen);
        }
    }
}

pub fn showing_all(store: &Store, more: usize, toggled: &BTreeMap<RowKey, bool>) -> bool {
    toggled.get(store.key(more)).copied().unwrap_or(false)
}

fn folded(store: &Store, kids: &[usize], toggled: &BTreeMap<RowKey, bool>) -> Vec<usize> {
    let fold = |k: usize| store.info(k).fold;
    let Some((more, shown)) = kids.iter().find_map(|&k| match fold(k) {
        Some(super::model::Fold::More(shown)) => Some((k, usize::from(shown))),
        _ => None,
    }) else {
        return kids.iter().copied().filter(|&k| fold(k) != Some(super::model::Fold::Fewer)).collect();
    };
    let plain = kids.iter().copied().filter(|&k| fold(k).is_none());
    if showing_all(store, more, toggled) {
        plain.chain(kids.iter().copied().filter(|&k| fold(k) == Some(super::model::Fold::Fewer))).collect()
    } else {
        plain.take(shown).chain([more]).collect()
    }
}

fn chronology(model: &TableModel, lines: &[Line]) -> Option<Direction> {
    let (mut up, mut down) = (false, false);
    let mut last = None;
    for l in lines {
        if !l.is_row() {
            if matches!(l.kind, LineKind::Group(_)) {
                return None;
            }
            continue;
        }
        let info = model.rows.info(l.row as usize);
        if l.level != 1 || info.total || info.live {
            continue;
        }
        let Some(h) = info.hour else { continue };
        if let Some(p) = last {
            up |= h > p;
            down |= h < p;
        }
        last = Some(h);
    }
    match (up, down) {
        (true, true) => None,
        (true, false) => Some(Direction::Ascending),
        _ => Some(Direction::Descending),
    }
}

fn place_gaps(model: &TableModel, lines: &mut Vec<Line>, panes: &mut [Range<u32>]) -> Vec<u16> {
    let spec = model.spec();
    let gaps: Vec<(u16, i32, i32)> = spec.gaps.iter().enumerate().filter(|(_, g)| g.first <= model.hour).map(|(i, g)| (u16::try_from(i).unwrap_or(u16::MAX), g.first, g.last.min(model.hour))).collect();
    if gaps.is_empty() {
        return Vec::new();
    }
    let range = |r: &Range<u32>| r.start as usize..r.end as usize;
    let dated = spec.log.is_some() || lines.iter().any(|l| l.is_row() && model.rows.info(l.row as usize).hour.is_some());
    let directions = if dated { panes.iter().map(|r| chronology(model, &lines[range(r)])).collect::<Option<Vec<_>>>() } else { None };
    let Some(directions) = directions else {
        return gaps.into_iter().map(|g| g.0).collect();
    };
    let all = std::mem::take(lines);
    let mut out = Vec::with_capacity(all.len() + gaps.len() * panes.len());
    let mut rows = all.into_iter();
    for (pane, (r, direction)) in panes.iter_mut().zip(directions).enumerate() {
        let start = out.len() as u32;
        let p16 = u16::try_from(pane).unwrap_or(u16::MAX);
        let mut mine = gaps.clone();
        let newest = direction == Direction::Descending;
        if newest {
            mine.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.cmp(&a.1)));
        } else {
            mine.sort_by(|a, b| a.1.cmp(&b.1).then(a.2.cmp(&b.2)));
        }
        let blind = |i: u16| spec.gaps[usize::from(i)].kind.is_marker();
        let place = |out: &mut Vec<Line>, (i, first, _): (u16, i32, i32)| {
            if let Some(Line { kind: LineKind::Gap(from, through), .. }) = out.last_mut().filter(|l| usize::try_from(l.pane).ok() == Some(pane))
                && blind(*from)
                && blind(i)
            {
                *through = i;
                return;
            }
            out.push(Line { kind: LineKind::Gap(i, i), id: LineId::Gap { pane: p16, first }, row: HIDDEN, level: 0, rank: 0, pane: p16, members: 0, key: RowKey::new(""), name: None });
        };
        let mut g = mine.into_iter().peekable();
        for line in rows.by_ref().take(r.len()) {
            if line.is_row()
                && line.level == 1
                && let info = model.rows.info(line.row as usize)
                && !info.live
                && !info.total
                && let Some(h) = info.hour
            {
                while let Some(&next) = g.peek().filter(|x| if newest { x.2 >= h } else { x.1 <= h }) {
                    place(&mut out, next);
                    g.next();
                }
            }
            out.push(line);
        }
        for next in g {
            place(&mut out, next);
        }
        *r = start..out.len() as u32;
    }
    *lines = out;
    Vec::new()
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
        Some((c, _)) => match key_at(sorter.store, row, c) {
            SortKey::Value(v) => v.measured().is_some(),
            SortKey::Text(t) => t.text().is_some(),
            SortKey::Rate(r) => r.measured().is_some(),
            SortKey::None => false,
        },
        None => true,
    }
}

fn contenders(o: &Ordered, sorter: &Sorter<'_>) -> usize {
    let Some((c, _)) = sorter.sort.filter(|_| sorter.order.local()) else { return 0 };
    o.lines.iter().filter(|l| l.is_row() && l.level == 1 && !sorter.store.info(l.row as usize).total && facts::unread(key_at(sorter.store, l.row as usize, c))).count()
}

fn withhold(o: &mut Ordered, sorter: &Sorter<'_>) {
    let n = contenders(o, sorter);
    o.unranked = (n > 0).then(|| Arc::from(facts::incomplete(n)));
    if n > 0 {
        for line in &mut o.lines {
            line.rank = 0;
        }
    }
}

fn rank(o: &mut Ordered, sorter: &Sorter<'_>) {
    rank_all(o, sorter);
    withhold(o, sorter);
}

fn rank_all(o: &mut Ordered, sorter: &Sorter<'_>) {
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

fn replace(o: &mut Ordered, model: &TableModel, rows: &[usize]) {
    let spec = model.spec();
    let ties = std::mem::take(&mut o.ties);
    let mut sorter = Sorter { store: &model.rows, sort: o.sort.map(|(c, d)| (key_column(spec, usize::from(c)), d)), order: spec.order, tail: matches!(model.rows, Store::Tail(_)), keys: std::mem::take(&mut o.keys), ties };
    let mut rows: Vec<usize> = rows.to_vec();
    rows.sort_unstable();
    rows.dedup();
    for &r in &rows {
        sorter.refresh(r);
    }
    if rows.len() * rows.len() > o.lines.len() {
        merge(o, &sorter, &rows);
        o.keys = sorter.keys;
        o.ties = sorter.ties;
        return;
    }
    let mut gone: Vec<(usize, Line)> = rows.iter().filter_map(|&r| o.line_of(r).map(|l| (l, o.lines[l].clone()))).collect();
    if gone.is_empty() {
        o.keys = sorter.keys;
        o.ties = sorter.ties;
        return;
    }
    gone.sort_by(|a, b| b.0.cmp(&a.0));
    let mut lo = gone.last().map_or(0, |g| g.0);
    let removed = gone[0].0;
    for (at, _) in &gone {
        o.lines.remove(*at);
    }
    let mut placed: Vec<usize> = Vec::with_capacity(gone.len());
    for (_, line) in gone {
        let r = line.row as usize;
        let at = o.lines.partition_point(|l| sorter.cmp(l.row as usize, r) == Ordering::Less);
        o.lines.insert(at, line);
        for p in &mut placed {
            if *p >= at {
                *p += 1;
            }
        }
        placed.push(at);
        lo = lo.min(at);
    }
    let hi = (placed.iter().copied().fold(removed, usize::max) + 1).min(o.lines.len());
    for i in lo..hi {
        let l = &o.lines[i];
        o.at[l.row as usize] = i as u32;
    }
    if o.unranked.is_some() {
        rank(o, &sorter);
    } else {
        rank_range(o, &sorter, lo, hi);
        withhold(o, &sorter);
    }
    o.keys = sorter.keys;
        o.ties = sorter.ties;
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
