use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use widget_data::model::{Cell, Codec, CodecError, Column, DeltaError, Model, Paint, Reader, Refusal, Row, RowKey, Spec, Table, TableDelta, Valid, Writer};
use widget_data::value::Reason;
use widget_data::drill::Drillable;
use widget_data::frame::Total;
use widget_data::legend_at::LegendAt;
use widget_data::{Art, Fixed, Format, TextValue, Value};

pub mod col {
    pub const SIDE: &str = "side";
    pub const NAME: &str = "name";
    pub const ART: &str = "art";
    pub const PAINT: &str = "paint";
    pub const TOTAL: &str = "total";
    pub const HELD: &str = "held";
    pub const COUNTRY: &str = "country";
    pub const FROM: &str = "from";
    pub const TO: &str = "to";
    pub const AMOUNT: &str = "amount";
    pub const PART: &str = "part:";
    pub const PART_NAME: &str = "part.name";
    pub const PART_PAINT: &str = "part.paint";
    pub const PART_ART: &str = "part.art";
    pub const WHY: &str = "why";

    pub fn part(key: &str) -> String {
        format!("{PART}{key}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    Left,
    Right,
    Centre,
}

pub const SIDES: &[Side] = &[Side::Left, Side::Right, Side::Centre];

impl Side {
    pub fn name(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Right => "right",
            Side::Centre => "centre",
        }
    }

    fn tag(self) -> i64 {
        i64::from(tag(SIDES, &self))
    }

    pub fn of(cell: &Cell) -> Option<Side> {
        let i = usize::try_from(cell.int()?).ok()?;
        SIDES.get(i).copied()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tint {
    #[default]
    Own,
    Sender,
}

const TINTS: &[Tint] = &[Tint::Own, Tint::Sender];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    Bipartite,
    Centred,
}

const FORMS: &[Form] = &[Form::Bipartite, Form::Centred];

pub const NOTHING_FLOWS: &str = "Nothing Flows";

#[derive(Clone, Debug, PartialEq)]
pub struct FlowSpec {
    pub form: Form,
    pub left: Arc<str>,
    pub right: Arc<str>,
    pub unit: Option<Arc<str>>,
    pub other: Arc<str>,
    pub others: Arc<str>,
    pub joiner: Arc<str>,
    pub none: Arc<str>,
    pub why: Option<widget_data::body::Why>,
    pub top: Option<u32>,
    pub verbs: (Arc<str>, Arc<str>),
    pub tint: Tint,
    pub hidden: Vec<Arc<str>>,
    pub legend: Option<LegendAt>,
    pub drill: Option<Drillable>,
    pub foot: Option<Total>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FlowModel {
    pub hour: i32,
    pub spec: Spec<FlowSpec>,
    pub parts: Table,
    pub nodes: Table,
    pub edges: Table,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct FlowDelta {
    pub hour: Option<i32>,
    pub spec: Option<FlowSpec>,
    pub parts: TableDelta,
    pub nodes: TableDelta,
    pub edges: TableDelta,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    Parts,
    Nodes,
    Edges,
}

impl Of {
    fn name(self) -> &'static str {
        match self {
            Of::Parts => "part",
            Of::Nodes => "node",
            Of::Edges => "edge",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    DuplicateKey(Of, RowKey),
    DuplicateColumn(Of, Arc<str>),
    MissingColumn(Of, Arc<str>),
    WrongCell { of: Of, row: RowKey, column: Arc<str> },
    NoName(Of, RowKey),
    NoSide(RowKey),
    NoAmount(RowKey),
    Negative { of: Of, row: RowKey, column: Arc<str> },
    UnknownEnd { row: RowKey, column: Arc<str> },
    WrongEnd { row: RowKey, column: Arc<str> },
    SameEnds(RowKey),
    Centres { row: Option<RowKey>, form: Form },
    UnpairedPart(Arc<str>),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::DuplicateKey(of, k) => write!(f, "two {} rows share the key {k:?}", of.name()),
            BuildError::DuplicateColumn(of, c) => write!(f, "the {} column {c:?} is declared twice", of.name()),
            BuildError::MissingColumn(of, c) => write!(f, "flows need the {} column {c:?}", of.name()),
            BuildError::WrongCell { of, row, column } => write!(f, "{} {row:?} holds a cell of the wrong kind in {column:?}", of.name()),
            BuildError::NoName(of, row) => write!(f, "{} {row:?} holds no name; a name that was not recorded is still a name", of.name()),
            BuildError::NoSide(row) => write!(f, "node {row:?} is on no side"),
            BuildError::NoAmount(row) => write!(f, "edge {row:?} holds no amount; an amount that was not recorded is still an amount"),
            BuildError::Negative { of, row, column } => write!(f, "{} {row:?} holds a negative figure in {column:?}; a flow is never below zero", of.name()),
            BuildError::UnknownEnd { row, column } => write!(f, "edge {row:?} names in {column:?} a node the flow does not hold"),
            BuildError::WrongEnd { row, column } => write!(f, "edge {row:?} names in {column:?} a node on the wrong side for this form"),
            BuildError::SameEnds(row) => write!(f, "edge {row:?} joins the same two nodes as an earlier edge"),
            BuildError::Centres { form: Form::Centred, .. } => write!(f, "a centred flow holds exactly one centre node"),
            BuildError::Centres { form: Form::Bipartite, .. } => write!(f, "a flow between senders and receivers holds no centre node"),
            BuildError::UnpairedPart(c) => write!(f, "the part {c:?} needs both its edge column and its part row"),
        }
    }
}

impl std::error::Error for BuildError {}

impl From<BuildError> for Refusal {
    fn from(e: BuildError) -> Refusal {
        let said = Refusal::new(e.to_string());
        match e {
            BuildError::DuplicateKey(_, row) | BuildError::NoName(_, row) | BuildError::NoSide(row) | BuildError::NoAmount(row) | BuildError::SameEnds(row) => said.row(row),
            BuildError::WrongCell { row, column, .. } | BuildError::Negative { row, column, .. } | BuildError::UnknownEnd { row, column } | BuildError::WrongEnd { row, column } => said.row(row).column(column),
            BuildError::DuplicateColumn(_, column) | BuildError::MissingColumn(_, column) | BuildError::UnpairedPart(column) => said.column(column),
            BuildError::Centres { row: Some(row), .. } => said.row(row).column(col::SIDE),
            BuildError::Centres { row: None, .. } => said.column(col::SIDE),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Art,
    Paint,
    Value,
    Int,
    Key,
}

fn kind_of(of: Of, key: &str) -> Kind {
    match (of, key) {
        (Of::Nodes, col::SIDE | col::HELD) => Kind::Int,
        (Of::Nodes, col::ART) | (Of::Parts, col::PART_ART) => Kind::Art,
        (Of::Nodes, col::PAINT) | (Of::Parts, col::PART_PAINT) => Kind::Paint,
        (Of::Nodes, col::TOTAL) | (Of::Edges, col::AMOUNT) => Kind::Value,
        (Of::Edges, col::FROM | col::TO) => Kind::Key,
        (Of::Edges, k) if k.starts_with(col::PART) => Kind::Value,
        _ => Kind::Text,
    }
}

fn fits(kind: Kind, cell: &Cell) -> bool {
    matches!(
        (kind, cell),
        (_, Cell::Empty) | (Kind::Text, Cell::Text(_)) | (Kind::Art, Cell::Art(_)) | (Kind::Paint, Cell::Paint(_)) | (Kind::Value, Cell::Value(_)) | (Kind::Int, Cell::Int(_)) | (Kind::Key, Cell::Key(_))
    )
}

const PART_COLUMNS: &[&str] = &[col::PART_NAME, col::PART_PAINT];
const NODE_COLUMNS: &[&str] = &[col::SIDE, col::NAME, col::ART, col::PAINT, col::TOTAL, col::HELD, col::COUNTRY];
const EDGE_COLUMNS: &[&str] = &[col::FROM, col::TO, col::AMOUNT];

fn check_columns(of: Of, columns: &[Column], required: &[&str]) -> Result<(), BuildError> {
    let mut seen = HashSet::with_capacity(columns.len());
    for c in columns {
        if !seen.insert(&*c.key) {
            return Err(BuildError::DuplicateColumn(of, c.key.clone()));
        }
    }
    match required.iter().find(|k| !seen.contains(**k)) {
        Some(k) => Err(BuildError::MissingColumn(of, Arc::from(*k))),
        None => Ok(()),
    }
}

fn negative(v: &Value) -> bool {
    v.measured().is_some_and(|x| x < Fixed::ZERO)
}

fn check_cells(of: Of, columns: &[Column], row: &Row) -> Result<(), BuildError> {
    for (c, cell) in columns.iter().zip(&row.cells) {
        if !fits(kind_of(of, &c.key), cell) {
            return Err(BuildError::WrongCell { of, row: row.key.clone(), column: c.key.clone() });
        }
        if cell.value().is_some_and(negative) {
            return Err(BuildError::Negative { of, row: row.key.clone(), column: c.key.clone() });
        }
    }
    let at = |k: &str| columns.iter().position(|c| &*c.key == k).and_then(|i| row.cells.get(i)).unwrap_or(&Cell::Empty);
    match of {
        Of::Parts if matches!(at(col::PART_NAME), Cell::Empty) => Err(BuildError::NoName(of, row.key.clone())),
        Of::Nodes if matches!(at(col::NAME), Cell::Empty) => Err(BuildError::NoName(of, row.key.clone())),
        Of::Nodes if Side::of(at(col::SIDE)).is_none() => Err(BuildError::NoSide(row.key.clone())),
        Of::Edges if matches!(at(col::AMOUNT), Cell::Empty) => Err(BuildError::NoAmount(row.key.clone())),
        Of::Edges => {
            for k in [col::FROM, col::TO] {
                if at(k).key().is_none() {
                    return Err(BuildError::UnknownEnd { row: row.key.clone(), column: Arc::from(k) });
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn ends_fit(form: Form, from: Side, to: Side) -> (bool, bool) {
    match form {
        Form::Bipartite => (from == Side::Left, to == Side::Right),
        Form::Centred => match (from, to) {
            (Side::Left, Side::Centre) | (Side::Centre, Side::Right) => (true, true),
            (Side::Centre, _) => (true, false),
            _ => (false, true),
        },
    }
}

pub fn check(m: &FlowModel) -> Result<(), BuildError> {
    check_columns(Of::Parts, m.parts.columns(), PART_COLUMNS)?;
    check_columns(Of::Nodes, m.nodes.columns(), NODE_COLUMNS)?;
    check_columns(Of::Edges, m.edges.columns(), EDGE_COLUMNS)?;
    let declared: HashSet<String> = m.parts.rows().iter().map(|r| col::part(r.key.as_str())).collect();
    for c in m.edges.columns().iter().filter(|c| c.key.starts_with(col::PART)) {
        if !declared.contains(&*c.key) {
            return Err(BuildError::UnpairedPart(c.key.clone()));
        }
    }
    if let Some(r) = m.parts.rows().iter().find(|r| m.edges.column(&col::part(r.key.as_str())).is_none()) {
        return Err(BuildError::UnpairedPart(Arc::from(col::part(r.key.as_str()))));
    }
    m.parts.rows().iter().try_for_each(|r| check_cells(Of::Parts, m.parts.columns(), r))?;
    let side = m.nodes.column(col::SIDE).expect("checked column");
    let mut sides: HashMap<&RowKey, Side> = HashMap::with_capacity(m.nodes.len());
    let mut centres = Vec::new();
    for r in m.nodes.rows() {
        check_cells(Of::Nodes, m.nodes.columns(), r)?;
        let s = Side::of(&r.cells[side]).ok_or_else(|| BuildError::NoSide(r.key.clone()))?;
        if s == Side::Centre {
            centres.push(&r.key);
        }
        sides.insert(&r.key, s);
    }
    let form = m.spec.0.form;
    match (form, centres.as_slice()) {
        (Form::Centred, [_]) | (Form::Bipartite, []) => {}
        (Form::Centred, []) => return Err(BuildError::Centres { row: None, form }),
        (_, [first, ..]) => return Err(BuildError::Centres { row: Some(if form == Form::Centred { centres[1].clone() } else { (*first).clone() }), form }),
    }
    let (from, to) = (m.edges.column(col::FROM).expect("checked column"), m.edges.column(col::TO).expect("checked column"));
    let mut pairs: HashSet<(&RowKey, &RowKey)> = HashSet::with_capacity(m.edges.len());
    for r in m.edges.rows() {
        check_cells(Of::Edges, m.edges.columns(), r)?;
        let a = r.cells[from].key().expect("checked end");
        let b = r.cells[to].key().expect("checked end");
        let end = |k: &RowKey, column: &str| sides.get(k).copied().ok_or_else(|| BuildError::UnknownEnd { row: r.key.clone(), column: Arc::from(column) });
        let (sa, sb) = (end(a, col::FROM)?, end(b, col::TO)?);
        match ends_fit(form, sa, sb) {
            (false, _) => return Err(BuildError::WrongEnd { row: r.key.clone(), column: Arc::from(col::FROM) }),
            (_, false) => return Err(BuildError::WrongEnd { row: r.key.clone(), column: Arc::from(col::TO) }),
            _ => {}
        }
        if !pairs.insert((a, b)) {
            return Err(BuildError::SameEnds(r.key.clone()));
        }
    }
    Ok(())
}

fn cheap(of: Of, t: &Table, d: &TableDelta) -> bool {
    d.reset.is_none()
        && d.removed.is_empty()
        && d.inserted.is_empty()
        && d.cells.iter().all(|(_, c, _)| {
            let key = usize::try_from(*c).ok().and_then(|c| t.columns().get(c)).map(|c| &*c.key);
            !matches!((of, key), (Of::Nodes, Some(col::SIDE)) | (Of::Edges, Some(col::FROM | col::TO)) | (_, None))
        })
}

fn admits_cells(of: Of, t: &Table, d: &TableDelta) -> Result<(), BuildError> {
    let mut changed: HashMap<&RowKey, Vec<(usize, &Cell)>> = HashMap::new();
    for (k, c, cell) in &d.cells {
        if let Ok(c) = usize::try_from(*c) {
            changed.entry(k).or_default().push((c, cell));
        }
    }
    for (k, edits) in changed {
        let Some(r) = t.row(k) else { continue };
        let mut r = r.clone();
        for (c, cell) in edits {
            if let Some(slot) = r.cells.get_mut(c) {
                *slot = cell.clone();
            }
        }
        check_cells(of, t.columns(), &r)?;
    }
    Ok(())
}

impl FlowModel {
    fn admits_delta(&self, d: &FlowDelta) -> Result<(), BuildError> {
        let structural = d.spec.as_ref().is_some_and(|s| s.form != self.spec.0.form)
            || !cheap(Of::Parts, &self.parts, &d.parts)
            || !cheap(Of::Nodes, &self.nodes, &d.nodes)
            || !cheap(Of::Edges, &self.edges, &d.edges);
        if structural {
            let mut after = self.clone();
            return match after.change(d) {
                Ok(()) => check(&after),
                Err(_) => Ok(()),
            };
        }
        admits_cells(Of::Parts, &self.parts, &d.parts)?;
        admits_cells(Of::Nodes, &self.nodes, &d.nodes)?;
        admits_cells(Of::Edges, &self.edges, &d.edges)
    }
}

impl Model for FlowModel {
    type Delta = FlowDelta;

    fn diff(&self, next: &Self) -> FlowDelta {
        FlowDelta {
            hour: (self.hour != next.hour).then_some(next.hour),
            spec: self.spec.diff(&next.spec),
            parts: self.parts.diff(&next.parts),
            nodes: self.nodes.diff(&next.nodes),
            edges: self.edges.diff(&next.edges),
        }
    }

    fn change(&mut self, d: &FlowDelta) -> Result<(), DeltaError> {
        self.parts.check(&d.parts)?;
        self.nodes.check(&d.nodes)?;
        self.edges.check(&d.edges)?;
        self.parts.change(&d.parts)?;
        self.nodes.change(&d.nodes)?;
        self.edges.change(&d.edges)?;
        if let Some(h) = d.hour {
            self.hour = h;
        }
        self.spec.change(&d.spec)
    }

    fn check(&self) -> Result<(), Refusal> {
        check(self).map_err(Refusal::from)
    }

    fn admits(&self, d: &FlowDelta) -> Result<(), Refusal> {
        self.admits_delta(d).map_err(Refusal::from)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Who {
    pub name: TextValue,
    pub art: Option<Art>,
    pub paint: Option<Paint>,
}

pub const NO_NAME: &str = "The recording holds no name for this country.";

impl Who {
    pub fn new(name: TextValue) -> Self {
        Self { name, art: None, paint: None }
    }

    pub fn named(name: &str) -> Self {
        Self::new(TextValue::from_option(Some(name), Reason::new(NO_NAME).expect("a fixed reason")))
    }

    pub fn art(self, art: Art) -> Self {
        Self { art: Some(art), ..self }
    }

    pub fn paint(self, paint: Paint) -> Self {
        Self { paint: Some(paint), ..self }
    }
}

struct PendingNode {
    key: RowKey,
    side: Side,
    who: Who,
    total: Option<Value>,
    held: bool,
    country: Option<TextValue>,
    why: Option<Arc<str>>,
}

struct PendingEdge {
    from: RowKey,
    to: RowKey,
    amount: Value,
    parts: Vec<(Arc<str>, Value)>,
}

pub struct NodeMut<'a> {
    node: &'a mut PendingNode,
}

impl NodeMut<'_> {
    pub fn total(self, total: Value) -> Self {
        self.node.total = Some(total);
        self
    }

    pub fn held(self) -> Self {
        self.node.held = true;
        self
    }

    pub fn country(self, tag: TextValue) -> Self {
        self.node.country = Some(tag);
        self
    }

    pub fn unaccounted(self, label: &str) -> Self {
        self.node.why = Some(Arc::from(label));
        self
    }
}

pub struct EdgeMut<'a> {
    edge: &'a mut PendingEdge,
}

impl EdgeMut<'_> {
    pub fn part(self, key: &str, amount: Value) -> Self {
        self.edge.parts.push((Arc::from(key), amount));
        self
    }
}

pub struct FlowBuilder {
    hour: i32,
    spec: FlowSpec,
    amount: (Arc<str>, Format),
    total_label: Arc<str>,
    parts: Vec<(RowKey, TextValue, Option<Paint>, Option<Art>)>,
    nodes: Vec<PendingNode>,
    edges: Vec<PendingEdge>,
}

pub const JOIN: char = '>';
const ESCAPE: char = '\\';

pub fn escaped(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for c in key.chars() {
        if c == ESCAPE || c == JOIN {
            out.push(ESCAPE);
        }
        out.push(c);
    }
    out
}

pub fn generated(name: &str) -> String {
    format!("{ESCAPE}{name}")
}

pub fn joined(from: &str, to: &str) -> String {
    format!("{from}{JOIN}{to}")
}

pub fn edge_key(from: &str, to: &str) -> RowKey {
    RowKey::new(joined(&escaped(from), &escaped(to)))
}

impl FlowBuilder {
    fn new(hour: i32, form: Form, label: &str, format: Format) -> Self {
        Self {
            hour,
            spec: FlowSpec {
                form,
                left: Arc::from(""),
                right: Arc::from(""),
                unit: None,
                other: Arc::from("Other"),
                others: Arc::from("Others"),
                joiner: Arc::from(" \u{2192} "),
                none: Arc::from(NOTHING_FLOWS),
                why: None,
                top: None,
                verbs: (Arc::from("Sent"), Arc::from("Received")),
                tint: Tint::Own,
                hidden: Vec::new(),
                legend: None,
                drill: None,
                foot: None,
            },
            amount: (Arc::from(label), format),
            total_label: Arc::from("Total"),
            parts: Vec::new(),
            nodes: Vec::new(),
            edges: Vec::new(),
        }
    }

    pub fn bipartite(hour: i32, label: &str, format: Format) -> Self {
        Self::new(hour, Form::Bipartite, label, format)
    }

    pub fn centred(hour: i32, label: &str, format: Format) -> Self {
        Self::new(hour, Form::Centred, label, format)
    }

    pub fn headers(&mut self, left: &str, right: &str) -> &mut Self {
        self.spec.left = Arc::from(left);
        self.spec.right = Arc::from(right);
        self
    }

    pub fn unit(&mut self, note: &str) -> &mut Self {
        self.spec.unit = Some(Arc::from(note));
        self
    }

    pub fn others(&mut self, one: &str, many: &str) -> &mut Self {
        self.spec.other = Arc::from(one);
        self.spec.others = Arc::from(many);
        self
    }

    pub fn joiner(&mut self, joiner: &str) -> &mut Self {
        self.spec.joiner = Arc::from(joiner);
        self
    }

    pub fn none_because(&mut self, label: &str, why: impl Into<widget_data::body::Why>) -> &mut Self {
        self.spec.why = Some(why.into());
        self.none(label)
    }

    pub fn none(&mut self, sentence: &str) -> &mut Self {
        self.spec.none = Arc::from(sentence);
        self
    }

    pub fn top(&mut self, n: u32) -> &mut Self {
        self.spec.top = Some(n);
        self
    }

    pub fn verbs(&mut self, out: &str, into: &str) -> &mut Self {
        self.spec.verbs = (Arc::from(out), Arc::from(into));
        self
    }

    pub fn tint(&mut self, tint: Tint) -> &mut Self {
        self.spec.tint = tint;
        self
    }

    pub fn hidden(&mut self, hidden: Vec<Arc<str>>) -> &mut Self {
        self.spec.hidden = hidden;
        self
    }

    pub fn legend(&mut self, at: LegendAt, shown: bool) -> &mut Self {
        self.spec.legend = shown.then_some(at);
        self
    }

    pub fn drill(&mut self, drill: Drillable) -> &mut Self {
        self.spec.drill = Some(drill);
        self
    }

    pub fn foot(&mut self, into: Value, out: Value, format: Format) -> &mut Self {
        self.spec.foot = Some(Total { value: into, format, unit: self.spec.unit.clone(), out: Some(out) });
        self
    }

    pub fn part_art(&mut self, key: &str, art: Art) -> &mut Self {
        if let Some(part) = self.parts.iter_mut().find(|p| p.0.as_str() == key) {
            part.3 = Some(art);
        }
        self
    }

    pub fn total_label(&mut self, label: &str) -> &mut Self {
        self.total_label = Arc::from(label);
        self
    }

    pub fn part(&mut self, key: &str, name: TextValue, paint: Option<Paint>) -> &mut Self {
        self.parts.push((RowKey::from(key), name, paint, None));
        self
    }

    pub fn node(&mut self, key: &str, side: Side, who: Who) -> NodeMut<'_> {
        self.nodes.push(PendingNode { key: RowKey::from(key), side, who, total: None, held: false, country: None, why: None });
        NodeMut { node: self.nodes.last_mut().expect("just pushed") }
    }

    pub fn edge(&mut self, from: &str, to: &str, amount: Value) -> EdgeMut<'_> {
        self.edges.push(PendingEdge { from: RowKey::from(from), to: RowKey::from(to), amount, parts: Vec::new() });
        EdgeMut { edge: self.edges.last_mut().expect("just pushed") }
    }

    pub fn build(self) -> Result<Valid<FlowModel>, Refusal> {
        let format = self.amount.1.clone();
        let mut parts = Table::new(PART_COLUMNS.iter().chain(&[col::PART_ART]).map(|k| Column::new(*k, *k)).collect());
        for (key, name, paint, art) in &self.parts {
            if parts.push(key.clone(), vec![Cell::Text(name.clone()), paint.map_or(Cell::Empty, Cell::Paint), art.clone().map_or(Cell::Empty, Cell::Art)]).is_err() {
                return Err(BuildError::DuplicateKey(Of::Parts, key.clone()).into());
            }
        }
        let node_columns: Vec<Column> = NODE_COLUMNS
            .iter()
            .chain(&[col::WHY])
            .map(|k| if *k == col::TOTAL { Column::new(*k, self.total_label.clone()).format(format.clone()) } else { Column::new(*k, *k) })
            .collect();
        let mut nodes = Table::new(node_columns);
        for n in self.nodes {
            let cells = vec![
                Cell::Int(n.side.tag()),
                Cell::Text(n.who.name),
                n.who.art.map_or(Cell::Empty, Cell::Art),
                n.who.paint.map_or(Cell::Empty, Cell::Paint),
                n.total.map_or(Cell::Empty, Cell::Value),
                if n.held { Cell::Int(1) } else { Cell::Empty },
                n.country.map_or(Cell::Empty, Cell::Text),
                n.why.and_then(|w| widget_data::Text::new(w.as_ref()).ok()).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t))),
            ];
            if nodes.push(n.key.clone(), cells).is_err() {
                return Err(BuildError::DuplicateKey(Of::Nodes, n.key).into());
            }
        }
        let mut edge_columns: Vec<Column> = vec![Column::new(col::FROM, col::FROM), Column::new(col::TO, col::TO), Column::new(col::AMOUNT, self.amount.0.clone()).format(format.clone())];
        for (key, name, paint, _) in &self.parts {
            let label = name.text().map_or_else(|| key.as_str().to_owned(), |t| t.as_str().to_owned());
            let c = Column::new(col::part(key.as_str()), label).format(format.clone());
            edge_columns.push(match paint {
                Some(p) => c.paint(*p),
                None => c,
            });
        }
        let at: HashMap<String, usize> = edge_columns.iter().enumerate().map(|(i, c)| (c.key.to_string(), i)).collect();
        let mut edges = Table::new(edge_columns);
        for e in self.edges {
            let mut cells = vec![Cell::Empty; at.len()];
            cells[0] = Cell::Key(e.from.clone());
            cells[1] = Cell::Key(e.to.clone());
            cells[at[col::AMOUNT]] = Cell::Value(e.amount);
            for (k, v) in e.parts {
                match at.get(&col::part(&k)) {
                    Some(&i) => cells[i] = Cell::Value(v),
                    None => return Err(BuildError::UnpairedPart(Arc::from(col::part(&k))).into()),
                }
            }
            let key = edge_key(e.from.as_str(), e.to.as_str());
            if edges.push(key.clone(), cells).is_err() {
                return Err(BuildError::SameEnds(key).into());
            }
        }
        Valid::new(FlowModel { hour: self.hour, spec: Spec(self.spec), parts, nodes, edges })
    }
}

fn tag<T: PartialEq>(all: &[T], v: &T) -> u8 {
    all.iter().position(|x| x == v).and_then(|i| u8::try_from(i).ok()).unwrap_or(u8::MAX)
}

fn pick<T: Copy>(all: &[T], r: &mut Reader<'_>) -> Result<T, CodecError> {
    let t = r.u8()?;
    all.get(usize::from(t)).copied().ok_or(CodecError::BadTag(t))
}

impl Codec for FlowSpec {
    fn encode(&self, w: &mut Writer) {
        w.u8(tag(FORMS, &self.form));
        for s in [&self.left, &self.right] {
            w.str(s);
        }
        w.opt(&self.unit, |w, u| w.str(u));
        for s in [&self.other, &self.others, &self.joiner, &self.none] {
            w.str(s);
        }
        w.opt(&self.why, |w, y| y.encode(w));
        w.opt(&self.top, |w, t| w.i64(i64::from(*t)));
        w.str(&self.verbs.0);
        w.str(&self.verbs.1);
        w.u8(tag(TINTS, &self.tint));
        w.list(&self.hidden, |w, h| w.str(h));
        w.opt(&self.legend, |w, l| l.encode(w));
        w.opt(&self.drill, |w, d| d.encode(w));
        w.opt(&self.foot, |w, f| f.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let form = pick(FORMS, r)?;
        let left = r.str()?;
        let right = r.str()?;
        let unit = r.opt(Reader::str)?;
        let other = r.str()?;
        let others = r.str()?;
        let joiner = r.str()?;
        let none = r.str()?;
        let why = r.opt(widget_data::body::Why::decode)?;
        let top = r.opt(|r| u32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?;
        let verbs = (r.str()?, r.str()?);
        let tint = pick(TINTS, r)?;
        let hidden = r.list(Reader::str)?;
        let legend = r.opt(LegendAt::decode)?;
        let drill = r.opt(Drillable::decode)?;
        let foot = r.opt(Total::decode)?;
        Ok(FlowSpec { form, left, right, unit, other, others, joiner, none, why, top, verbs, tint, hidden, legend, drill, foot })
    }
}

impl Codec for FlowModel {
    fn encode(&self, w: &mut Writer) {
        w.i64(i64::from(self.hour));
        self.spec.encode(w);
        self.parts.encode(w);
        self.nodes.encode(w);
        self.edges.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
        let spec = Spec::decode(r)?;
        let parts = Table::decode(r)?;
        let nodes = Table::decode(r)?;
        Ok(FlowModel { hour, spec, parts, nodes, edges: Table::decode(r)? })
    }
}

impl Codec for FlowDelta {
    fn encode(&self, w: &mut Writer) {
        w.opt(&self.hour, |w, h| w.i64(i64::from(*h)));
        w.opt(&self.spec, |w, s| s.encode(w));
        self.parts.encode(w);
        self.nodes.encode(w);
        self.edges.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?;
        let spec = r.opt(FlowSpec::decode)?;
        let parts = TableDelta::decode(r)?;
        let nodes = TableDelta::decode(r)?;
        Ok(FlowDelta { hour, spec, parts, nodes, edges: TableDelta::decode(r)? })
    }
}
