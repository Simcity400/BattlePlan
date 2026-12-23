use widget_core::hash::HashMap;

use widget_core::model::RowKey;
use widget_core::value::Reason;
use widget_core::{Ctx, Fixed, Value};

use widget_core::value::{Direction, holds_place, ranks_zero};

use crate::facts::{Cols, Index, Unaccounted, amount_of, compose_node, summed};
use crate::model::{FlowModel, Form, Side, escaped, generated};

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum End {
    Node(RowKey),
    Others(Side),
}

impl End {
    pub fn id(&self) -> String {
        match self {
            End::Node(k) => escaped(k.as_str()),
            End::Others(s) => generated(&format!("others:{}", s.name())),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub end: End,
    pub side: Side,
    pub members: Vec<RowKey>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub from: End,
    pub to: End,
    pub edges: Vec<RowKey>,
    pub at: (usize, usize),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Plan {
    pub entries: Vec<Entry>,
    pub links: Vec<Link>,
    pub unsure: Vec<(Side, Reason)>,
    pub cut: Option<u32>,
}

impl Plan {
    pub fn position(&self, end: &End) -> Option<usize> {
        self.entries.iter().position(|e| &e.end == end)
    }
}

pub fn node_reads(m: &FlowModel, cols: &Cols, ix: &Index) -> Vec<EntryRead> {
    (0..m.nodes.len())
        .map(|i| {
            let f = compose_node(m, cols, ix, i);
            EntryRead { figure: f.figure().value().clone(), unaccounted: f.unaccounted.clone() }
        })
        .collect()
}

pub fn slots(viewport: f32, cx: &Ctx<'_>) -> usize {
    let st = &cx.styles.flow;
    let fit = ((viewport + st.node_gap) / (st.label_min + st.node_gap)).floor();
    if fit.is_finite() && fit > 1.0 { fit as usize - 1 } else { 1 }
}

fn unread_edge(m: &FlowModel, cols: &Cols, ix: &Index, i: usize, side: Side) -> Option<Reason> {
    let edges = match side {
        Side::Left => ix.out_of(i),
        Side::Right => ix.into_of(i),
        Side::Centre => return None,
    };
    edges.iter().find_map(|&e| match amount_of(m, cols, e) {
        Value::NotRecorded(r) | Value::Pending(r) => Some(r.clone()),
        _ => None,
    })
}

fn lane(m: &FlowModel, cols: &Cols, ix: &Index, reads: &[EntryRead], side: Side, limit: usize, top: Option<u32>, opened: u16) -> (Vec<Entry>, Option<Reason>, Option<usize>) {
    let t = &m.nodes;
    let mut ranked: Vec<(usize, Fixed, Option<Reason>)> = Vec::new();
    let mut held: Vec<usize> = Vec::new();
    let mut unread: Option<(&RowKey, Reason)> = None;
    let pinned = |i: usize| t.cell(i, cols.held).int().is_some_and(|h| h != 0);
    for i in (0..t.len()).filter(|&i| crate::facts::side_of(t, cols, i) == side) {
        let figure = &reads[i].figure;
        let bound = match figure {
            Value::Partial { reason, .. } => Some(reason.clone()),
            _ => None,
        };
        let missing = if bound.is_some() && figure.is_nothing() { unread_edge(m, cols, ix, i, side) } else { None };
        match (figure.measured(), missing) {
            (Some(v), None) => ranked.push((i, v, bound)),
            (_, missing) => {
                if let Some(r) = missing.or_else(|| figure.reason().cloned())
                    && unread.as_ref().is_none_or(|(k, _)| t.rows()[i].key.as_str() < k.as_str())
                {
                    unread = Some((&t.rows()[i].key, r));
                }
                held.push(i);
            }
        }
    }
    let unread = unread.map(|(_, r)| r);
    let key = |i: usize| &t.rows()[i].key;
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| key(a.0).as_str().cmp(key(b.0).as_str())));
    held.sort_by(|a, b| key(*a).as_str().cmp(key(*b).as_str()));
    let figure = |i: usize| &reads[i].figure;
    let keep_of = |ranked: &[(usize, Fixed, Option<Reason>)], reserved: usize| {
        let placed = if top.is_some() && !ranks_zero(Direction::Descending, ranked.iter().map(|r| figure(r.0))) { ranked.iter().take_while(|r| holds_place([figure(r.0)])).count() } else { ranked.len() };
        let limit = limit.saturating_sub(reserved).max(1);
        let shown = if ranked.len() > limit.saturating_add(1) { limit } else { ranked.len() };
        match (top, &unread) {
            (Some(top), None) => (top as usize).min(shown).min(placed),
            _ => shown,
        }
    };
    let kept = |ranked: &[(usize, Fixed, Option<Reason>)], held: usize| {
        let keep = keep_of(ranked, held);
        if ranked[keep..].iter().any(|(i, _, _)| pinned(*i)) { keep_of(ranked, held + ranked.iter().filter(|(i, _, _)| pinned(*i)).count()) } else { keep }
    };
    for _ in 0..opened {
        let keep = kept(&ranked, held.len());
        let folded: Vec<(usize, Fixed, Option<Reason>)> = ranked[keep..].iter().filter(|(i, _, _)| !pinned(*i)).cloned().collect();
        if folded.is_empty() {
            break;
        }
        ranked = folded;
        held.clear();
    }
    let keep = kept(&ranked, held.len());
    let unsure = (keep < ranked.len()).then(|| unread.clone().or_else(|| ranked[keep..].iter().find_map(|(_, _, b)| b.clone()))).flatten();
    let alone = |i: usize| Entry { end: End::Node(key(i).clone()), side, members: vec![key(i).clone()] };
    let (added, folded): (Vec<usize>, Vec<usize>) = ranked[keep..].iter().map(|(i, _, _)| *i).partition(|&i| pinned(i));
    let mut entries: Vec<Entry> = ranked[..keep].iter().map(|(i, _, _)| alone(*i)).chain(added.into_iter().map(alone)).collect();
    let cut = (!folded.is_empty() && opened == 0).then_some(keep);
    if !folded.is_empty() {
        entries.push(Entry { end: End::Others(side), side, members: folded.into_iter().map(|i| key(i).clone()).collect() });
    }
    entries.extend(held.into_iter().map(alone));
    (entries, unsure, cut)
}

pub fn fold(m: &FlowModel, cols: &Cols, ix: &Index, reads: &[EntryRead], limit: usize, top: Option<u32>, opened: Option<(Side, u16)>) -> Plan {
    let mut unsure = Vec::new();
    let pages = |side: Side| opened.filter(|(open, _)| *open == side).map_or(0, |(_, pages)| pages);
    let (mut entries, why, left_cut) = lane(m, cols, ix, reads, Side::Left, limit, top, pages(Side::Left));
    unsure.extend(why.map(|r| (Side::Left, r)));
    if m.spec.0.form == Form::Centred {
        entries.extend(lane(m, cols, ix, reads, Side::Centre, usize::MAX, None, 0).0);
    }
    let (right, why, right_cut) = lane(m, cols, ix, reads, Side::Right, limit, top, pages(Side::Right));
    entries.extend(right);
    unsure.extend(why.map(|r| (Side::Right, r)));
    let cut = left_cut.max(right_cut).and_then(|n| u32::try_from(n).ok());
    let links = linked(m, cols, &entries);
    Plan { entries, links, unsure, cut }
}

fn linked(m: &FlowModel, cols: &Cols, entries: &[Entry]) -> Vec<Link> {
    let mut of: HashMap<&RowKey, usize> = HashMap::default();
    for (p, e) in entries.iter().enumerate() {
        for k in &e.members {
            of.insert(k, p);
        }
    }
    let mut grouped: HashMap<(usize, usize), Vec<RowKey>> = HashMap::default();
    for r in m.edges.rows() {
        let (Some(a), Some(b)) = (r.cells[cols.from].key(), r.cells[cols.to].key()) else { continue };
        if let (Some(&pa), Some(&pb)) = (of.get(a), of.get(b)) {
            grouped.entry((pa, pb)).or_default().push(r.key.clone());
        }
    }
    let mut links: Vec<Link> = grouped.into_iter().map(|((pa, pb), edges)| Link { from: entries[pa].end.clone(), to: entries[pb].end.clone(), edges, at: (pa, pb) }).collect();
    let centre = entries.iter().position(|e| e.side == Side::Centre);
    links.sort_by(|x, y| match centre {
        Some(c) => (x.at.1 != c).cmp(&(y.at.1 != c)).then_with(|| if x.at.1 == c { x.at.0.cmp(&y.at.0) } else { x.at.1.cmp(&y.at.1) }),
        None => x.at.1.cmp(&y.at.1).then_with(|| x.at.0.cmp(&y.at.0)),
    });
    links
}

pub(crate) fn ends_of(plan: &Plan) -> Vec<End> {
    plan.entries.iter().map(|e| e.end.clone()).collect()
}

fn same_set(a: &[End], b: &[End]) -> bool {
    let sorted = |ends: &[End]| {
        let mut ends = ends.to_vec();
        ends.sort_unstable();
        ends
    };
    a.len() == b.len() && sorted(a) == sorted(b)
}

pub fn in_order(plan: Plan, order: &[End], m: &FlowModel, cols: &Cols) -> Plan {
    if plan.entries.iter().map(|e| &e.end).eq(order.iter()) || !same_set(&ends_of(&plan), order) {
        return plan;
    }
    let rank: HashMap<&End, usize> = order.iter().enumerate().map(|(i, e)| (e, i)).collect();
    let mut entries = plan.entries;
    entries.sort_by_key(|e| rank.get(&e.end).copied().unwrap_or(usize::MAX));
    Plan { links: linked(m, cols, &entries), entries, ..plan }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Order {
    pub ends: Vec<End>,
}

pub(crate) fn settled_order(was: Option<&Order>, natural: &[End], playing: bool) -> Order {
    match was.filter(|o| playing && same_set(&o.ends, natural)) {
        Some(was) => was.clone(),
        None => Order { ends: natural.to_vec() },
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EntryRead {
    pub figure: Value,

    pub unaccounted: Unaccounted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub entries: Vec<EntryRead>,
    pub links: Vec<Value>,
}

fn zero() -> EntryRead {
    EntryRead { figure: Value::Zero, unaccounted: Unaccounted::None }
}

pub fn read(plan: &Plan, m: &FlowModel, cols: &Cols, nodes: &[EntryRead]) -> Reading {
    let entries = plan
        .entries
        .iter()
        .map(|e| {
            let reads: Vec<EntryRead> = e.members.iter().filter_map(|k| m.nodes.position(k)).filter_map(|i| nodes.get(i).cloned()).collect();
            match (&e.end, reads.len()) {
                (_, 0) => zero(),
                (End::Node(_), _) => reads.into_iter().next().unwrap_or_else(zero),
                (End::Others(_), _) => {
                    let figure = summed(reads.iter().map(|r| &r.figure));
                    let withheld = reads.iter().find_map(|r| if let Unaccounted::Withheld(w) = &r.unaccounted { Some(w.clone()) } else { None });
                    let some: Vec<&Value> = reads.iter().filter_map(|r| if let Unaccounted::Some(v) = &r.unaccounted { Some(v) } else { None }).collect();
                    let unaccounted = match (withheld, some.is_empty()) {
                        (Some(w), _) => Unaccounted::Withheld(w),
                        (None, true) => Unaccounted::None,
                        (None, false) => Unaccounted::Some(summed(some)),
                    };
                    EntryRead { figure, unaccounted }
                }
            }
        })
        .collect();
    let links = plan.links.iter().map(|l| summed(l.edges.iter().filter_map(|k| m.edges.position(k)).map(|e| amount_of(m, cols, e)))).collect();
    Reading { entries, links }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct NodeGeo {
    pub slot: (f32, f32),
    pub bar: (f32, f32),
    pub solid: f32,
    pub flows: f32,
    pub known: f32,
    pub total: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct LinkGeo {
    pub a: f32,
    pub b: f32,
    pub band: f32,
    pub stub: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Geo {
    pub nodes: Vec<NodeGeo>,
    pub links: Vec<LinkGeo>,
    pub extent: f32,
    pub scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    pub min: f32,
    pub missing: f32,
    pub gap: f32,
    pub label: f32,
    pub top: f32,
    pub node_max: f32,
}

impl Sizes {
    pub fn of(cx: &Ctx<'_>, centred: bool) -> Self {
        let st = &cx.styles.flow;
        Sizes { min: st.ribbon_min, missing: st.missing_ribbon_height, gap: st.node_gap, label: st.label_min, top: if centred { st.centre_label_height } else { 0.0 }, node_max: st.node_max_height }
    }
}

fn scaled(amount: f64, scale: f64, min: f32) -> f32 {
    if amount <= 0.0 {
        return 0.0;
    }
    let px = (amount * scale) as f32;
    if px.is_finite() { px.max(min) } else { min }
}

struct Amounts {
    entries: Vec<Option<f64>>,
    links: Vec<Option<f64>>,
}

impl Amounts {
    fn of(r: &Reading) -> Self {
        let amount = |v: &Value| v.measured().map(Fixed::approx_f64);
        Amounts { entries: r.entries.iter().map(|e| amount(&e.figure)).collect(), links: r.links.iter().map(amount).collect() }
    }
}

fn extent_of(g: &LinkGeo, s: &Sizes) -> f32 {
    g.band + if g.stub { s.missing } else { 0.0 }
}

#[derive(Clone, Copy)]
struct NodeHeight {
    height: f32,
    solid: f32,
    flows: f32,
    known: f32,
    total: Option<f32>,
}

#[derive(Default)]
struct Heights {
    nodes: Vec<NodeHeight>,
    links: Vec<LinkGeo>,
    attached: Vec<(f32, f32)>,
    measured: Vec<(f32, f32)>,
}

impl Heights {
    fn at(&mut self, plan: &Plan, amounts: &Amounts, scale: f64, s: &Sizes) -> &Self {
        let Heights { nodes, links, attached, measured } = self;
        for sums in [&mut *attached, &mut *measured] {
            sums.clear();
            sums.resize(plan.entries.len(), (0.0, 0.0));
        }
        links.clear();
        links.extend(amounts.links.iter().map(|amount| match amount {
            Some(amount) => LinkGeo { band: scaled(*amount, scale, s.min), ..LinkGeo::default() },
            None => LinkGeo { stub: true, ..LinkGeo::default() },
        }));
        for (l, g) in plan.links.iter().zip(&*links) {
            let e = extent_of(g, s);
            attached[l.at.0].1 += e;
            attached[l.at.1].0 += e;
            measured[l.at.0].1 += g.band;
            measured[l.at.1].0 += g.band;
        }
        nodes.clear();
        nodes.extend(plan.entries.iter().zip(&amounts.entries).zip(attached.iter().zip(&*measured)).map(|((e, amount), (&(inward, outward), &(known_in, known_out)))| {
            let (flows, known) = match e.side {
                Side::Left => (outward, known_out),
                Side::Right => (inward, known_in),
                Side::Centre => (inward.max(outward), known_in.max(known_out)),
            };
            if e.side == Side::Centre {
                return NodeHeight { height: flows.max(s.min), solid: known, flows, known, total: None };
            }
            let total = amount.map(|amount| scaled(amount, scale, s.min));
            let height = match total {
                Some(t) => t.max(flows),
                None => flows.max(s.missing),
            };
            NodeHeight { height, solid: total.unwrap_or(0.0), flows, known, total }
        }));
        self
    }
}

fn busiest_side(plan: &Plan) -> usize {
    let on = |side: Side| plan.entries.iter().filter(|e| e.side == side).count();
    on(Side::Left).max(on(Side::Right)).max(1)
}

fn extent(plan: &Plan, h: &Heights, s: &Sizes) -> f32 {
    let mut left = 0.0f32;
    let mut right = 0.0f32;
    let mut centre = 0.0f32;
    let (mut nl, mut nr) = (0usize, 0usize);
    for (e, n) in plan.entries.iter().zip(&h.nodes) {
        let slot = n.height.max(s.label);
        match e.side {
            Side::Left => {
                left += slot;
                nl += 1;
            }
            Side::Right => {
                right += slot;
                nr += 1;
            }
            Side::Centre => centre = centre.max(n.height),
        }
    }
    let gaps = |n: usize| if n > 1 { (n - 1) as f32 * s.gap } else { 0.0 };
    (left + gaps(nl)).max(right + gaps(nr)).max(centre)
}

fn most(plan: &Plan, amounts: &Amounts) -> f64 {
    let mut left = 0.0f64;
    let mut right = 0.0f64;
    for (e, amount) in plan.entries.iter().zip(&amounts.entries) {
        let v = amount.map_or(0.0, |v| v.max(0.0));
        match e.side {
            Side::Left => left += v,
            Side::Right => right += v,
            Side::Centre => {}
        }
    }
    left.max(right)
}

fn thinned(plan: &Plan, amounts: &Amounts, heights: &mut Heights, viewport: f32, s: &Sizes) -> Sizes {
    let mut floor = |min: f32| {
        let sizes = Sizes { min, ..*s };
        extent(plan, heights.at(plan, amounts, 0.0, &sizes), &sizes)
    };
    let labels = floor(0.0);
    let target = if labels < viewport { f32::midpoint(labels, viewport) } else { labels };
    if floor(s.min) <= viewport {
        return *s;
    }
    let (mut low, mut high) = (0.0f32, s.min);
    for _ in 0..f32::MANTISSA_DIGITS {
        let middle = f32::midpoint(low, high);
        if floor(middle) <= target { low = middle } else { high = middle }
    }
    Sizes { min: low, ..*s }
}

pub fn geometry(plan: &Plan, r: &Reading, viewport: f32, s: &Sizes) -> Geo {
    let amounts = Amounts::of(r);
    let mut heights = Heights::default();
    let s = &thinned(plan, &amounts, &mut heights, viewport, s);
    let floor = extent(plan, heights.at(plan, &amounts, 0.0, s), s);
    let n = busiest_side(plan);
    let per_node = s.label + (s.node_max - s.label).max(0.0) * (1.0 - 1.0 / n as f32);
    let sparse = n as f32 * per_node + (n - 1) as f32 * s.gap;
    let available = viewport.min(sparse).max(floor);
    let most = most(plan, &amounts);
    let mut scale = 0.0f64;
    if most > 0.0 {
        let (mut low, mut high) = (0.0f64, f64::from(available.max(0.0)) / most);
        for _ in 0..u32::BITS {
            let middle = f64::midpoint(low, high);
            if extent(plan, heights.at(plan, &amounts, middle, s), s) <= available {
                low = middle;
            } else {
                high = middle;
            }
        }
        scale = low;
    }
    place(plan, heights.at(plan, &amounts, scale, s), s, scale)
}

fn place(plan: &Plan, h: &Heights, s: &Sizes, scale: f64) -> Geo {
    let mut nodes = vec![NodeGeo::default(); plan.entries.len()];
    let mut bottom = s.top;
    for side in [Side::Left, Side::Right] {
        let mut cursor = s.top;
        for (i, _) in plan.entries.iter().enumerate().filter(|(_, e)| e.side == side) {
            let NodeHeight { height, solid, flows, known, total } = h.nodes[i];
            let slot = height.max(s.label);
            nodes[i] = NodeGeo { slot: (cursor, slot), bar: (cursor + f32::midpoint(slot - height, 0.0), height), solid, flows, known, total };
            cursor += slot + s.gap;
            bottom = bottom.max(cursor - s.gap);
        }
    }
    let span = bottom - s.top;
    let mut starts: Vec<(f32, f32)> = nodes.iter().map(|n| (n.bar.0, n.bar.0)).collect();
    if let Some(c) = plan.entries.iter().position(|e| e.side == Side::Centre) {
        let NodeHeight { height, known, .. } = h.nodes[c];
        let top = s.top + f32::midpoint(span - height, 0.0).max(0.0);
        nodes[c] = NodeGeo { slot: (top - s.top, height + s.top), bar: (top, height), solid: known, flows: height, known, total: None };
        bottom = bottom.max(top + height);
        let (mut inward, mut outward) = (0.0f32, 0.0f32);
        for (l, g) in plan.links.iter().zip(&h.links) {
            let e = extent_of(g, s);
            if l.at.1 == c {
                inward += e;
            }
            if l.at.0 == c {
                outward += e;
            }
        }
        starts[c] = (top + f32::midpoint(height - inward, 0.0), top + f32::midpoint(height - outward, 0.0));
    }
    let mut links = Vec::with_capacity(plan.links.len());
    for (l, g) in plan.links.iter().zip(&h.links) {
        let e = extent_of(g, s);
        let a = starts[l.at.0].1;
        let b = starts[l.at.1].0;
        starts[l.at.0].1 += e;
        starts[l.at.1].0 += e;
        links.push(LinkGeo { a, b, ..*g });
    }
    Geo { nodes, links, extent: bottom, scale }
}
