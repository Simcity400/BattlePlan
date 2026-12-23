use std::collections::HashMap;
use std::sync::Arc;

use dataset::State;
use dataset::categories::{self, Category, Factory};
use dataset::rows::reason;
use game_model::production_detail::{DesignRow, PURPOSE_CONVERTED, PURPOSE_NEW, PURPOSE_REFIT, ProducedCount, ProducedUnknown, ProductionCoverage, RocketRow, decode_design_rows, decode_rocket_row};
use widget_data::model::Cell;
use widget_data::{Art, Fixed, Text, TextValue, Value};

use crate::detail::produced::{FLAGS, MISSED_AT_LOAD, PAYLOAD, REWORKS, TYPE_KEY, TYPE_NAME, decode_coverages};
use crate::tree::{SCALE, Sum};

pub mod country;

pub const MISSED: &str = "A load missed hours, so every total is at least its amount.";
pub(crate) const NO_PURPOSE: &str = "The recording does not say whether this production line made new equipment or converted it.";
const NO_TYPE: &str = "The recording holds no equipment type for this design.";
const NO_NAME: &str = "The recording holds no name for this design.";
const COUNTRY_RECORDED: i128 = 1;
const WORLD_ROCKETS: i128 = 2;

pub const CATEGORY: &str = "c:";
pub const TYPE: &str = "t:";
pub const TOKEN: &str = "token:";
pub const PURPOSE: &str = "p:";
pub const DESIGN: &str = "d:";
const ROCKET: &str = "r:";
pub const OTHER: &str = "o:";
pub const NEW: &str = "new";
pub(crate) const CONVERSIONS: &str = "conversions";
pub const REFITS: &str = "refits";


#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Purpose {
    New,
    Conversions,
}

impl Purpose {
    pub fn id(self, factory: Factory) -> &'static str {
        match (self, factory) {
            (Purpose::New, _) => NEW,
            (Purpose::Conversions, Factory::Military) => CONVERSIONS,
            (Purpose::Conversions, Factory::Dockyards) => REFITS,
        }
    }

    pub fn name(self, factory: Factory) -> &'static str {
        match (self, factory) {
            (Purpose::New, Factory::Military) => "New Production",
            (Purpose::New, Factory::Dockyards) => "New Ships",
            (Purpose::Conversions, Factory::Military) => "Conversions",
            (Purpose::Conversions, Factory::Dockyards) => "Refits",
        }
    }

    fn of_id(id: &str) -> Option<Purpose> {
        match id {
            NEW => Some(Purpose::New),
            CONVERSIONS | REFITS => Some(Purpose::Conversions),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Country {
    pub key: Arc<str>,
    pub slot: u64,
    pub name: TextValue,
    unrecorded: Option<&'static str>,
    rockets_unrecorded: Option<&'static str>,
    uncategorised: bool,
    missed: Option<widget_data::Reason>,
    coverage: Option<ProductionCoverage>,
    rocket_coverage: [Option<ProductionCoverage>; 2],
}

#[derive(Clone, Debug)]
pub struct Kind {
    pub category: Category,
    pub key: Arc<str>,
    pub name: TextValue,
    pub reworks: bool,
}

#[derive(Clone, Debug)]
pub struct Design {
    pub variant: u64,
    pub name: TextValue,
    pub art: Option<Art>,
    pub country: usize,
    pub kind: usize,
}

#[derive(Clone, Debug)]
struct Leaf {
    design: usize,
    purpose: Purpose,
    ic: Value,
    units: Value,
}

#[derive(Clone, Debug)]
pub struct Produced {
    pub countries: Vec<Country>,
    pub kinds: Vec<Kind>,
    pub designs: Vec<Design>,
    leaves: Vec<Leaf>,
    pub uncategorised: bool,
    pub category_names: HashMap<Category, (TextValue, Option<Art>)>,
}

fn text(cell: &Cell) -> Option<&str> {
    cell.text().and_then(TextValue::text).map(Text::as_str)
}

fn text_value(cell: &Cell, why: &str) -> TextValue {
    match cell {
        Cell::Text(t) => t.clone(),
        _ => TextValue::NotRecorded(reason(why)),
    }
}

fn ic(raw: i64) -> Value {
    Fixed::new(i128::from(raw), SCALE).map_or_else(|_| Value::NotRecorded(reason(ProducedUnknown::OutOfRange.reason_text())), Value::known)
}

fn units(n: i64) -> Value {
    Value::known(Fixed::integer(i128::from(n)))
}

fn absent(why: ProducedUnknown) -> Value {
    Value::NotRecorded(reason(why.reason_text()))
}

impl Produced {
    pub fn read_cached(state: &Arc<State>, hour: i32) -> Result<Arc<Produced>, String> {
        use std::sync::{Mutex, OnceLock, Weak};
        type Entry = (Weak<State>, i32, Arc<Produced>);
        static CACHE: OnceLock<Mutex<Vec<Entry>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
        let key = Arc::downgrade(state);
        {
            let mut guard = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.retain(|(w, _, _)| w.strong_count() > 0);
            if let Some((_, _, hit)) = guard.iter().find(|(w, h, _)| *h == hour && w.ptr_eq(&key)) {
                return Ok(Arc::clone(hit));
            }
        }
        let built = Arc::new(Self::read(state, hour)?);
        let mut guard = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.retain(|(w, _, _)| w.strong_count() > 0);
        if let Some((_, _, hit)) = guard.iter().find(|(w, h, _)| *h == hour && w.ptr_eq(&key)) {
            return Ok(Arc::clone(hit));
        }
        if guard.len() >= 2 {
            guard.remove(0);
        }
        guard.push((key, hour, Arc::clone(&built)));
        Ok(built)
    }

    pub fn read(state: &State, hour: i32) -> Result<Produced, String> {
        if let Some(why) = state.missing.as_deref() {
            return Err(why.to_owned());
        }
        let t = &state.table;
        let column = |key: &str| t.column(key).ok_or_else(|| format!("{} lacks its {key} column", crate::detail::produced::PRODUCED_MODELS.name));
        let (name, type_name, type_key, flags, payload) = (column(dataset::NAME.key)?, column(TYPE_NAME.key)?, column(TYPE_KEY.key)?, column(FLAGS.key)?, column(PAYLOAD.key)?);
        let (category, category_art, category_key) = (column(categories::CATEGORY.key)?, column(categories::CATEGORY_ART.key)?, column(categories::CATEGORY_KEY.key)?);
        let reworks = t.column(REWORKS.key);
        let design_art = t.column(dataset::ART.key);
        let mut out = Produced { countries: Vec::new(), kinds: Vec::new(), designs: Vec::new(), leaves: Vec::new(), uncategorised: false, category_names: HashMap::new() };
        let mut country_at: HashMap<&str, usize> = HashMap::new();
        let mut kind_at: HashMap<(Category, Arc<str>), usize> = HashMap::new();
        for (row, r) in t.rows().iter().enumerate() {
            let Some(holder) = r.key.as_str().strip_prefix("C/") else { continue };
            let bits = t.cell(row, flags).value().and_then(Value::measured).map_or(0, Fixed::units);
            let slot = holder.rsplit_once('#').and_then(|(_, s)| s.parse().ok()).unwrap_or(0);
            let unrecorded = (bits & COUNTRY_RECORDED == 0).then_some(ProducedUnknown::NotRecorded.reason_text());
            let rockets_unrecorded = (bits & WORLD_ROCKETS == 0).then_some(ProducedUnknown::RocketTableUnavailable.reason_text());
            let (coverage, rocket_coverage) = text(t.cell(row, payload)).and_then(|p| decode_coverages(p).ok()).unwrap_or_default();
            country_at.insert(holder, out.countries.len());
            out.countries.push(Country {
                key: Arc::from(holder),
                slot,
                name: text_value(t.cell(row, name), NO_NAME),
                unrecorded,
                rockets_unrecorded,
                uncategorised: false,
                missed: (bits & i128::from(MISSED_AT_LOAD) != 0).then(|| t.cell(row, flags).value().and_then(Value::reason).cloned().unwrap_or_else(|| reason(MISSED))),
                coverage,
                rocket_coverage,
            });
        }
        let mut design_at: HashMap<(usize, u64), usize> = HashMap::new();
        for (row, r) in t.rows().iter().enumerate() {
            let Some(rest) = r.key.as_str().strip_prefix("M/") else { continue };
            let Some((holder, model)) = rest.rsplit_once('/') else { continue };
            let (rocket, variant) = match (model.strip_prefix(DESIGN), model.strip_prefix(ROCKET)) {
                (Some(v), _) => (false, v),
                (_, Some(v)) => (true, v),
                _ => continue,
            };
            let Ok(variant) = variant.parse::<u64>() else { continue };
            let Some(&country) = country_at.get(holder) else { continue };
            let Some(cat) = text(t.cell(row, category_key)).and_then(|key| Category::of_token(key).ok()) else {
                out.uncategorised = true;
                out.countries[country].uncategorised = true;
                continue;
            };
            out.category_names.entry(cat).or_insert_with(|| {
                let art = match t.cell(row, category_art) {
                    Cell::Art(a) => Some(a.clone()),
                    _ => None,
                };
                (text_value(t.cell(row, category), NO_NAME), art)
            });
            let key: Arc<str> = Arc::from(text(t.cell(row, type_key)).unwrap_or(""));
            let can = reworks.and_then(|c| t.cell(row, c).value()).and_then(Value::measured).map(|v| !v.is_zero());
            let kind = *kind_at.entry((cat, Arc::clone(&key))).or_insert_with(|| {
                out.kinds.push(Kind { category: cat, key, name: text_value(t.cell(row, type_name), NO_TYPE), reworks: false });
                out.kinds.len() - 1
            });
            out.kinds[kind].reworks |= can != Some(false);
            let design = *design_at.entry((country, variant)).or_insert_with(|| {
                let art = design_art.and_then(|c| match t.cell(row, c) {
                    Cell::Art(a) => Some(a.clone()),
                    _ => None,
                });
                out.designs.push(Design { variant, name: text_value(t.cell(row, name), NO_NAME), art, country, kind });
                out.designs.len() - 1
            });
            let c = &out.countries[country];
            let encoded = text(t.cell(row, payload));
            if rocket {
                if let Some(encoded) = encoded {
                    out.leaves.push(rocket_leaf(c, design, decode_rocket_row(encoded)?, hour));
                }
                continue;
            }
            for line in encoded.map_or(Ok(Vec::new()), decode_design_rows)? {
                out.leaves.push(leaf(c, design, &line, hour));
            }
        }
        Ok(out)
    }

    pub fn category_name(&self, category: Category) -> TextValue {
        self.category_names.get(&category).map_or_else(|| TextValue::NotRecorded(reason(NO_NAME)), |(name, _)| name.clone())
    }

    pub fn category_art(&self, category: Category) -> Option<Art> {
        self.category_names.get(&category).and_then(|(_, art)| art.clone())
    }
}

fn leaf(country: &Country, design: usize, line: &DesignRow, hour: i32) -> Leaf {
    let purpose = match line.purpose {
        PURPOSE_NEW => Some(Purpose::New),
        PURPOSE_CONVERTED | PURPOSE_REFIT => Some(Purpose::Conversions),
        _ => None,
    };
    let unknown = |count: ProducedCount| country.coverage.and_then(|c| c.unknown(count, hour));
    let ic = match (country.unrecorded, purpose, unknown(ProducedCount::Ic), line.spent) {
        (Some(why), ..) => Value::NotRecorded(reason(why)),
        (_, None, ..) => Value::NotRecorded(reason(NO_PURPOSE)),
        (_, _, Some(why), _) => absent(why),
        (_, _, None, Some(spent)) => ic(spent),
        (_, _, None, None) => absent(ProducedUnknown::from_total_reason(line.spent_reason)),
    };
    let made = match (country.unrecorded, purpose, unknown(ProducedCount::Units)) {
        (Some(why), ..) => Value::NotRecorded(reason(why)),
        (_, None, _) => Value::NotRecorded(reason(NO_PURPOSE)),
        (_, _, Some(why)) => absent(why),
        _ if line.inexact_rows > 0 => absent(ProducedUnknown::UnitsInexact),
        _ => units(line.units),
    };
    Leaf { design, purpose: purpose.unwrap_or(Purpose::New), ic, units: made }
}

fn rocket_leaf(country: &Country, design: usize, row: RocketRow, hour: i32) -> Leaf {
    let unknown = |count: ProducedCount| country.rocket_coverage.iter().flatten().find_map(|c| c.unknown(count, hour));
    let ic = match (country.rockets_unrecorded, unknown(ProducedCount::Ic)) {
        (Some(why), _) => Value::NotRecorded(reason(why)),
        (_, Some(why)) => absent(why),
        (None, None) => ic(row.spent),
    };
    let made = match (country.rockets_unrecorded, unknown(ProducedCount::Units)) {
        (Some(why), _) => Value::NotRecorded(reason(why)),
        (_, Some(why)) => absent(why),
        _ if !row.units_exact => absent(ProducedUnknown::RocketInputInexact),
        _ => units(row.units),
    };
    Leaf { design, purpose: Purpose::New, ic, units: made }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Node {
    Top,
    Category(Category),
    Kind(usize),
    Purpose(usize, Purpose),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub id: Arc<str>,
    pub name: String,
    pub title: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counting {
    pub factory: Factory,
    pub conversions: bool,
    pub units: bool,
}

pub struct Scope<'p> {
    pub produced: &'p Produced,
    pub counting: Counting,
    pub countries: Option<Vec<usize>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub id: Arc<str>,
    pub steps: Vec<Arc<str>>,
    pub name: TextValue,
    pub art: Option<Art>,
    pub title: Option<String>,
    pub group: Option<Arc<str>>,
    pub owner: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Figures {
    pub total: Value,
    pub units: Value,
    pub new: Value,
    pub conversions: Value,
    pub parts: Vec<Value>,
    pub main_design: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    pub node: Node,
    pub parts: Vec<Part>,
    pub rows: Vec<(usize, Figures)>,
    pub opened: Option<usize>,
    pub opened_id: Option<Arc<str>>,
}

fn qualified(v: Value, missed: Option<&widget_data::Reason>) -> Value {
    match (v, missed) {
        (Value::Known(x), Some(why)) => Value::partial(x.get(), why.clone(), widget_data::Bound::AtLeast),
        (Value::Zero, Some(why)) => Value::partial(Fixed::ZERO, why.clone(), widget_data::Bound::AtLeast),
        (v, _) => v,
    }
}

fn sum_of(values: impl IntoIterator<Item = Value>) -> Value {
    let mut sum = Sum::default();
    for v in values {
        sum.add(&v);
    }
    sum.value()
}

pub type Resolved = Vec<(Node, Vec<Arc<str>>)>;

impl Produced {
    pub(crate) fn factory_of(&self, node: &Node) -> Option<Factory> {
        match node {
            Node::Top => None,
            Node::Category(c) => Some(c.factory()),
            Node::Kind(k) | Node::Purpose(k, _) => Some(self.kinds[*k].category.factory()),
        }
    }

    fn holds(&self, node: &Node, factory: Factory, leaf: &Leaf) -> bool {
        let kind = self.designs[leaf.design].kind;
        let category = self.kinds[kind].category;
        match node {
            Node::Top => category.factory() == factory,
            Node::Category(c) => category == *c,
            Node::Kind(k) => kind == *k,
            Node::Purpose(k, p) => kind == *k && leaf.purpose == *p,
        }
    }

    pub fn resolve(&self, factory: Factory, path: &[Arc<str>], types: &dyn Fn(&str) -> Option<(Arc<str>, Option<Category>)>) -> Result<Resolved, (usize, Resolved)> {
        let mut nodes: Resolved = vec![(Node::Top, Vec::new())];
        for (at, id) in path.iter().enumerate() {
            let here = nodes.last().map_or(Node::Top, |(n, _)| n.clone());
            let found = if let Some(key) = id.strip_prefix(CATEGORY) {
                Category::of_token(key).ok().filter(|c| !c.lumps_types() && matches!(here, Node::Top) && self.kinds.iter().any(|k| k.category == *c)).map(Node::Category)
            } else if let Some(key) = id.strip_prefix(TYPE) {
                self.kind_in(&here, key)
            } else if let Some(token) = id.strip_prefix(TOKEN) {
                types(token).and_then(|(key, category)| {
                    let kind = self.kinds.iter().position(|k| *k.key == *key && category.is_none_or(|c| c == k.category))?;
                    if matches!(here, Node::Top) && !self.kinds[kind].category.lumps_types() {
                        nodes.push((Node::Category(self.kinds[kind].category), Vec::new()));
                    }
                    Some(Node::Kind(kind))
                })
            } else if let Some(p) = id.strip_prefix(PURPOSE).and_then(Purpose::of_id) {
                match here {
                    Node::Kind(k) => Some(Node::Purpose(k, p)),
                    _ => None,
                }
            } else if id.starts_with(OTHER) && matches!(here, Node::Category(_)) {
                if let Some((_, ids)) = nodes.last_mut() {
                    ids.push(Arc::clone(id));
                }
                continue;
            } else {
                None
            };
            match found {
                Some(node) => nodes.push((node, vec![Arc::clone(id)])),
                None => return Err((at, nodes)),
            }
        }
        let _ = factory;
        Ok(nodes)
    }

    fn kind_in(&self, here: &Node, key: &str) -> Option<Node> {
        let fits = |k: &Kind| {
            *k.key == *key
                && match here {
                    Node::Category(c) => k.category == *c,
                    Node::Top => true,
                    _ => false,
                }
        };
        self.kinds.iter().position(fits).map(Node::Kind)
    }

    pub fn name_of(&self, node: &Node, factory: Factory) -> TextValue {
        match node {
            Node::Top => TextValue::Known(Text::new(factory.label()).expect("fixed label")),
            Node::Category(c) => self.category_name(*c),
            Node::Kind(k) => self.kinds[*k].name.clone(),
            Node::Purpose(k, p) => TextValue::Known(Text::new(p.name(self.kinds[*k].category.factory())).expect("fixed label")),
        }
    }
}

pub fn shown(text: &TextValue) -> String {
    text.text().map_or_else(|| "Not Recorded".to_owned(), |t| t.as_str().to_owned())
}

pub fn title_of(produced: &Produced, nodes: &[Node], widget: &str) -> String {
    let Some(last) = nodes.last() else { return widget.to_owned() };
    let factory = produced.factory_of(last).unwrap_or(Factory::Military);
    match last {
        Node::Top => widget.to_owned(),
        Node::Purpose(k, p) => format!("{} {}", shown(&produced.kinds[*k].name), p.name(factory)),
        node => format!("{} Produced", shown(&produced.name_of(node, factory))),
    }
}

pub(crate) fn step_id(produced: &Produced, node: &Node) -> Arc<str> {
    match node {
        Node::Top => Arc::from(""),
        Node::Category(c) => Arc::from(format!("{CATEGORY}{}", c.token())),
        Node::Kind(k) => Arc::from(format!("{TYPE}{}", produced.kinds[*k].key)),
        Node::Purpose(k, p) => Arc::from(format!("{PURPOSE}{}", p.id(produced.kinds[*k].category.factory()))),
    }
}

pub(crate) const GROWS: f64 = 2.0 / 3.0;
pub(crate) const CLOSES: f64 = 0.62;

impl Scope<'_> {
    fn counted(&self, leaf: &Leaf) -> bool {
        self.counting.conversions || leaf.purpose == Purpose::New
    }

    pub fn reworks(&self, node: &Node) -> bool {
        let p = self.produced;
        let converted = p.leaves.iter().any(|leaf| {
            leaf.purpose == Purpose::Conversions
                && p.holds(node, self.counting.factory, leaf)
                && self.in_scope(p.designs[leaf.design].country)
                && [&leaf.ic, &leaf.units].iter().any(|value| value.measured().is_some_and(|n| !n.is_zero()))
        });
        converted || p.designs.iter().any(|d| p.kinds[d.kind].reworks && self.in_scope(d.country) && self.covers(node, d.kind))
    }

    fn covers(&self, node: &Node, kind: usize) -> bool {
        let p = self.produced;
        match node {
            Node::Top => p.kinds[kind].category.factory() == self.counting.factory,
            Node::Category(c) => p.kinds[kind].category == *c,
            Node::Kind(k) | Node::Purpose(k, _) => *k == kind,
        }
    }

    pub fn whole(&self, node: &Node) -> Value {
        let p = self.produced;
        let leaves = p.leaves.iter().filter(|l| self.counted(l) && p.holds(node, self.counting.factory, l) && self.in_scope(p.designs[l.design].country));
        let missed = p.leaves.iter().filter(|l| p.holds(node, self.counting.factory, l)).find_map(|l| p.countries[p.designs[l.design].country].missed.as_ref());
        qualified(sum_of(leaves.filter(|l| !self.counting.units || l.purpose == Purpose::New).map(|l| if self.counting.units { l.units.clone() } else { l.ic.clone() })), missed)
    }

    fn in_scope(&self, country: usize) -> bool {
        self.countries.as_ref().is_none_or(|c| c.contains(&country))
    }

    fn children(&self, node: &Node) -> Vec<(Node, i128)> {
        let p = self.produced;
        let factory = self.counting.factory;
        let mut sizes: HashMap<Node, i128> = HashMap::new();
        let mut order: Vec<Node> = Vec::new();
        for leaf in p.leaves.iter().filter(|l| self.counted(l) && p.holds(node, factory, l)) {
            let d = &p.designs[leaf.design];
            let child = match node {
                Node::Top if p.kinds[d.kind].category.lumps_types() => Node::Kind(d.kind),
                Node::Top => Node::Category(p.kinds[d.kind].category),
                Node::Category(_) => Node::Kind(d.kind),
                Node::Kind(k) => Node::Purpose(*k, leaf.purpose),
                Node::Purpose(..) => continue,
            };
            let size = if self.in_scope(d.country) { leaf.ic.measured().map_or(0, Fixed::units) } else { 0 };
            if !sizes.contains_key(&child) {
                order.push(child.clone());
            }
            *sizes.entry(child).or_default() += size;
        }
        let mut children: Vec<(Node, i128)> = order.into_iter().map(|n| (n.clone(), sizes[&n])).collect();
        if let Node::Kind(k) = node && self.counting.conversions {
            let conversions = Node::Purpose(*k, Purpose::Conversions);
            if !self.reworks(node) {
                children.retain(|(child, _)| *child != conversions);
            } else if !sizes.contains_key(&conversions) {
                children.push((conversions, 0));
            }
        }
        match node {
            Node::Top => children.sort_by_key(|(n, size)| match n {
                Node::Category(c) => (*c, std::cmp::Reverse(0), None),
                _ => (Category::OtherShips, std::cmp::Reverse(*size), kind_index(n)),
            }),
            Node::Kind(_) => children.sort_by_key(|(n, _)| match n {
                Node::Purpose(_, p) => *p,
                _ => Purpose::Conversions,
            }),
            _ => children.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| kind_index(&a.0).cmp(&kind_index(&b.0)))),
        }
        children.retain(|(n, size)| *size > 0 || !matches!(n, Node::Kind(_)));
        children
    }

    pub fn level(&self, nodes: &[Node], kept: &widget_data::drill::Kept) -> Level {
        let p = self.produced;
        let node = nodes.last().cloned().unwrap_or(Node::Top);
        let factory = p.factory_of(&node).unwrap_or(self.counting.factory);
        let rows = self.countries_with(&node);
        if let Node::Purpose(..) = node {
            return self.designs_level(node, factory, rows);
        }
        let children = self.children(&node);
        let whole: i128 = children.iter().map(|(_, s)| *s).sum();
        let sizes: HashMap<Node, i128> = children.iter().cloned().collect();
        let top: Vec<Node> = children.into_iter().map(|(n, _)| n).collect();
        let size = |n: &Node| sizes.get(n).copied().unwrap_or(0);
        let opened = top.iter().position(|n| {
            let share = if whole > 0 { (size(n) as f64) / (whole as f64) } else { 0.0 };
            let id = || path_id(p, &[nodes, std::slice::from_ref(n)].concat());
            let grown = share >= GROWS || share >= CLOSES && kept.was_open(&id());
            let opens = match n {
                Node::Purpose(..) => false,
                Node::Kind(_) => !matches!(node, Node::Top),
                _ => true,
            };
            whole > 0 && grown && opens && self.children(n).len() >= 2
        });
        let mut parts = Vec::new();
        let mut cells: Vec<Node> = Vec::new();
        for (at, n) in top.iter().enumerate() {
            if Some(at) == opened {
                let group = shown(&p.name_of(n, factory));
                for (inner, _) in self.children(n) {
                    parts.push(self.part(nodes, Some(n), &inner, factory, Some(Arc::from(group.as_str()))));
                    cells.push(inner);
                }
            } else {
                parts.push(self.part(nodes, None, n, factory, None));
                cells.push(n.clone());
            }
        }
        let rows = self.tally(&node, &cells, &rows);
        let opened_id = opened.map(|at| path_id(p, &[nodes, std::slice::from_ref(&top[at])].concat()));
        Level { node, parts, rows, opened, opened_id }
    }

    fn part(&self, nodes: &[Node], through: Option<&Node>, n: &Node, factory: Factory, group: Option<Arc<str>>) -> Part {
        let p = self.produced;
        let mut path: Vec<Node> = nodes.to_vec();
        path.extend(through.cloned());
        path.push(n.clone());
        let steps = path.iter().skip(nodes.len()).map(|n| step_id(p, n)).collect();
        let art = match n {
            Node::Category(c) => p.category_art(*c),
            _ => None,
        };
        Part {
            id: path_id(p, &path),
            steps,
            name: p.name_of(n, factory),
            art,
            title: Some(title_of(p, &path, "")),
            group,
            owner: None,
        }
    }

    fn countries_with(&self, node: &Node) -> Vec<usize> {
        let p = self.produced;
        let mut seen = vec![false; p.countries.len()];
        for leaf in p.leaves.iter().filter(|l| self.counted(l) && p.holds(node, self.counting.factory, l)) {
            seen[p.designs[leaf.design].country] = true;
        }
        seen.iter().enumerate().filter(|(_, s)| **s).map(|(c, _)| c).collect()
    }

    fn tally(&self, node: &Node, cells: &[Node], rows: &[usize]) -> Vec<(usize, Figures)> {
        let p = self.produced;
        let factory = self.counting.factory;
        let mut at = vec![usize::MAX; p.countries.len()];
        for (i, &c) in rows.iter().enumerate() {
            if c < at.len() {
                at[c] = i;
            }
        }
        let kind_cell: Vec<[Option<usize>; 2]> = (0..p.kinds.len())
            .map(|k| {
                let cat = p.kinds[k].category;
                let find = |purpose: Purpose| {
                    cells.iter().position(|n| match n {
                        Node::Top => cat.factory() == factory,
                        Node::Category(c) => cat == *c,
                        Node::Kind(nk) => *nk == k,
                        Node::Purpose(nk, np) => *nk == k && *np == purpose,
                    })
                };
                [find(Purpose::New), find(Purpose::Conversions)]
            })
            .collect();
        #[derive(Default)]
        struct Acc {
            total: Sum,
            new: Sum,
            conversions: Sum,
            units: Sum,
            parts: Vec<Sum>,
            designs: HashMap<usize, i128>,
        }
        let mut acc: Vec<Acc> = rows.iter().map(|_| Acc { parts: vec![Sum::default(); cells.len()], ..Acc::default() }).collect();
        for l in p.leaves.iter().filter(|l| self.counted(l) && p.holds(node, factory, l)) {
            let design = &p.designs[l.design];
            let i = at[design.country];
            if i == usize::MAX {
                continue;
            }
            let a = &mut acc[i];
            a.total.add(&l.ic);
            let p_idx = match l.purpose {
                Purpose::New => {
                    a.new.add(&l.ic);
                    a.units.add(&l.units);
                    0
                }
                Purpose::Conversions => {
                    a.conversions.add(&l.ic);
                    1
                }
            };
            if let Some(cell) = kind_cell[design.kind][p_idx] {
                a.parts[cell].add(if self.counting.units { &l.units } else { &l.ic });
            }
            *a.designs.entry(l.design).or_default() += l.ic.measured().map_or(0, Fixed::units);
        }
        rows.iter()
            .zip(acc)
            .map(|(&country, a)| {
                let missed = p.countries[country].missed.as_ref();
                let qualify = |v: Value| qualified(v, missed);
                let main_design = a.designs.into_iter().max_by(|x, y| x.1.cmp(&y.1).then(y.0.cmp(&x.0))).map(|(d, _)| d);
                let figures = Figures {
                    total: qualify(a.total.value()),
                    units: qualify(a.units.value()),
                    new: qualify(a.new.value()),
                    conversions: qualify(a.conversions.value()),
                    parts: a.parts.iter().map(|s| qualify(s.value())).collect(),
                    main_design,
                };
                (country, figures)
            })
            .collect()
    }

    fn designs_level(&self, node: Node, factory: Factory, rows: Vec<usize>) -> Level {
        let p = self.produced;
        let mut parts = Vec::new();
        let mut out = Vec::new();
        for country in rows {
            let leaves: Vec<&Leaf> = p.leaves.iter().filter(|l| p.designs[l.design].country == country && self.counted(l) && p.holds(&node, factory, l)).collect();
            let mut designs: Vec<(usize, i128)> = Vec::new();
            for l in &leaves {
                let size = if self.counting.units { l.units.measured() } else { l.ic.measured() }.map_or(0, Fixed::units);
                match designs.iter_mut().find(|(d, _)| *d == l.design) {
                    Some((_, s)) => *s += size,
                    None => designs.push((l.design, size)),
                }
            }
            designs.sort_by(|a, b| b.1.cmp(&a.1).then(p.designs[a.0].variant.cmp(&p.designs[b.0].variant)));
            let value = |pick: &dyn Fn(&Leaf) -> bool| sum_of(leaves.iter().filter(|l| pick(l)).map(|l| if self.counting.units { l.units.clone() } else { l.ic.clone() }));
            let mut cells = vec![Value::Zero; parts.len()];
            for &(d, _) in &designs {
                parts.push(Part {
                    id: Arc::from(format!("{DESIGN}{}", p.designs[d].variant)),
                    steps: Vec::new(),
                    name: p.designs[d].name.clone(),
                    art: p.designs[d].art.clone(),
                    title: None,
                    group: None,
                    owner: Some(country),
                });
                cells.push(value(&|l| l.design == d));
            }
            let mut figures = self.tally(&node, &[], &[country]).pop().map_or_else(|| Figures { total: Value::Zero, units: Value::Zero, new: Value::Zero, conversions: Value::Zero, parts: Vec::new(), main_design: None }, |(_, f)| f);
            figures.parts = cells;
            out.push((country, figures));
        }
        let width = parts.len();
        for (_, f) in &mut out {
            f.parts.resize(width, Value::Zero);
        }
        Level { node, parts, rows: out, opened: None, opened_id: None }
    }
}

fn kind_index(node: &Node) -> Option<usize> {
    match node {
        Node::Kind(k) => Some(*k),
        _ => None,
    }
}

pub(crate) fn path_id(produced: &Produced, path: &[Node]) -> Arc<str> {
    let ids: Vec<Arc<str>> = path.iter().skip(1).map(|n| step_id(produced, n)).collect();
    Arc::from(ids.join("/"))
}

