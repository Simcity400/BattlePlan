use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use widget_data::model::{Cell, Paint, RowKey, Table, Valid};
use widget_data::value::{Direction, Place, Reason, compare_shown, keep_places, ranks_zero};
use widget_data::{Fixed, Format, TextValue, Value};

use widget_data::legend_at::LegendAt;

use super::model::{AxisChoice, BarsBuilder, BarsModel, BuildError, Head, PartSpec, RatioTone, Readout, Who};
use super::parts;

#[derive(Clone, Debug, PartialEq)]
pub enum Parts {
    Prefix(Arc<str>),
    Columns(Vec<Arc<str>>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Measure {
    Race { value: Arc<str> },
    RaceParts { value: Arc<str>, parts: Parts },
    Shares { whole: Arc<str>, parts: Parts },
    Stacked { whole: Arc<str>, parts: Parts },
    Need { value: Arc<str>, need: Arc<str> },
    Paired { left: Arc<str>, right: Arc<str>, stacked: bool },
    Net { value: Arc<str>, inflow: Arc<str>, outflow: Arc<str> },
    Opponents { value: Arc<str>, against: Arc<str> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bind {
    pub measure: Measure,
    pub name: Arc<str>,
    pub paint: Arc<str>,
    pub art: Arc<str>,
    pub pair_art: Option<Arc<str>>,
    pub country: Arc<str>,
    pub country_colours: Option<widget_data::series::CountryColours>,
    pub label: Option<Arc<str>>,
    pub format: Option<Format>,
    pub unit: Option<Arc<str>>,
    pub axis: AxisChoice,
    pub direction: Direction,
    pub ranks: bool,
    pub top: Option<u32>,
    pub followed: Option<RowKey>,
    pub followed_who: Option<Who>,
    pub emphasis: bool,
    pub cues: bool,
    pub only: Option<Vec<RowKey>>,
    pub detail: Option<Arc<str>>,
    pub facts: Vec<Arc<str>>,
    pub info: Option<Arc<str>>,
    pub readout: Option<Arc<str>>,
    pub readout_note: Option<Arc<str>>,
    pub readout_header: Option<Arc<str>>,
    pub hatched: Vec<Arc<str>>,
    pub counts: bool,
    pub segment_labels: bool,
    pub nothing: Option<widget_data::body::Empty>,
    pub ratio: Option<(RatioTone, u8)>,
    pub name_header: Option<Arc<str>>,
    pub legend: LegendAt,
    pub hidden: Vec<Arc<str>>,
    pub own_parts: Option<Vec<(Arc<str>, widget_data::Art)>>,
    pub kept: Option<widget_data::drill::Kept>,
    pub summed: bool,
    pub part_art: Vec<(Arc<str>, widget_data::Art)>,
    pub absent: Option<&'static str>,
}

impl Bind {
    pub fn new(measure: Measure) -> Self {
        Self {
            measure,
            name: Arc::from("name"),
            paint: Arc::from("paint"),
            art: Arc::from("art"),
            pair_art: None,
            country: Arc::from("tag"),
            country_colours: None,
            label: None,
            format: None,
            unit: None,
            axis: AxisChoice::Auto,
            direction: Direction::Descending,
            ranks: false,
            top: None,
            followed: None,
            followed_who: None,
            emphasis: true,
            cues: true,
            only: None,
            detail: None,
            facts: Vec::new(),
            info: None,
            readout: None,
            readout_note: None,
            readout_header: None,
            hatched: Vec::new(),
            counts: false,
            segment_labels: true,
            nothing: None,
            ratio: None,
            name_header: None,
            legend: LegendAt::Top,
            hidden: Vec::new(),
            own_parts: None,
            kept: None,
            summed: false,
            part_art: Vec::new(),
            absent: None,
        }
    }

    pub fn race(value: &str) -> Self {
        Self::new(Measure::Race { value: Arc::from(value) })
    }

    pub fn race_with_parts(value: &str, parts: Parts) -> Self {
        Self::new(Measure::RaceParts { value: Arc::from(value), parts })
    }

    pub fn stacked(whole: &str, prefix: &str) -> Self {
        Self::new(Measure::Stacked { whole: Arc::from(whole), parts: Parts::Prefix(Arc::from(prefix)) })
    }

    pub fn shares(whole: &str, parts: Parts) -> Self {
        Self::new(Measure::Shares { whole: Arc::from(whole), parts })
    }

    pub fn need(value: &str, need: &str) -> Self {
        Self::new(Measure::Need { value: Arc::from(value), need: Arc::from(need) })
    }

    pub fn paired(left: &str, right: &str) -> Self {
        Self::new(Measure::Paired { left: Arc::from(left), right: Arc::from(right), stacked: false })
    }

    pub fn stacked_pair(top: &str, bottom: &str) -> Self {
        Self::new(Measure::Paired { left: Arc::from(top), right: Arc::from(bottom), stacked: true })
    }

    pub fn net(value: &str, inflow: &str, outflow: &str) -> Self {
        Self::new(Measure::Net { value: Arc::from(value), inflow: Arc::from(inflow), outflow: Arc::from(outflow) })
    }

    pub fn opponents(value: &str, against: &str) -> Self {
        Self::new(Measure::Opponents { value: Arc::from(value), against: Arc::from(against) })
    }
}

pub fn top_by(n: u32, measure: &str) -> String {
    format!("Top {n} By {measure}")
}

pub fn chosen_by(measure: &str) -> String {
    format!("Chosen Countries By {measure}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindError {
    Column(Arc<str>),
    Build(BuildError),
}

impl fmt::Display for BindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BindError::Column(key) => write!(f, "the dataset holds no column {key:?}"),
            BindError::Build(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for BindError {}

const NOT_A_VALUE: &str = "This figure was not recorded";
const NO_ROW: &str = "The recording holds no reading for this country at this hour.";

fn no_row(bind: &Bind) -> Value {
    Value::NotRecorded(Reason::new(bind.absent.unwrap_or(NO_ROW)).expect("fixed reason"))
}

fn absent_who(bind: &Bind, key: &RowKey) -> Who {
    match &bind.followed_who {
        Some(who) if bind.followed.as_ref() == Some(key) => who.clone(),
        _ => Who::unpainted(TextValue::from_option(Some(key.as_str()), Reason::new(NO_ROW).expect("fixed reason"))),
    }
}

#[derive(Clone, Debug)]
enum Pick {
    Row(usize),
    Missing { key: RowKey, value: Value },
}

struct Chosen {
    picks: Vec<Pick>,
    followed: Option<RowKey>,
}

fn holders(table: &Table, key: &RowKey, qualified: &mut Option<HashMap<Arc<str>, Vec<usize>>>) -> Vec<usize> {
    if let Some(at) = table.position(key) {
        return vec![at];
    }
    let index = qualified.get_or_insert_with(|| {
        let mut index: HashMap<Arc<str>, Vec<usize>> = HashMap::new();
        for (i, row) in table.rows().iter().enumerate() {
            if let Some((tag, _)) = row.key.as_str().split_once('#') {
                index.entry(Arc::from(tag)).or_default().push(i);
            }
        }
        index
    });
    index.get(key.as_str()).cloned().unwrap_or_default()
}

fn ambiguous(table: &Table, key: &RowKey, held: &[usize]) -> Value {
    let names: Vec<&str> = held.iter().map(|&i| table.rows()[i].key.as_str()).collect();
    withheld(format!("{} is held by {} countries at this hour ({}); choose one of them.", key.as_str(), held.len(), names.join(", ")))
}

fn choose(bind: &Bind, table: &Table) -> Chosen {
    if bind.nothing.is_some() {
        return Chosen { picks: Vec::new(), followed: None };
    }
    let mut seen: std::collections::HashSet<&RowKey> = std::collections::HashSet::new();
    let requested: Vec<&RowKey> = bind.only.iter().flatten().chain(bind.followed.as_ref()).filter(|key| seen.insert(*key)).collect();
    let mut qualified = None;
    let mut rows: Vec<usize> = Vec::new();
    let mut missing: Vec<Pick> = Vec::new();
    let mut followed = None;
    for key in requested {
        let held = holders(table, key, &mut qualified);
        let resolved = match held.as_slice() {
            [one] => {
                rows.push(*one);
                table.rows()[*one].key.clone()
            }
            [] => {
                missing.push(Pick::Missing { key: key.clone(), value: no_row(bind) });
                key.clone()
            }
            many => {
                missing.push(Pick::Missing { key: key.clone(), value: ambiguous(table, key, many) });
                key.clone()
            }
        };
        if bind.followed.as_ref() == Some(key) {
            followed = Some(resolved);
        }
    }
    let mut picks: Vec<Pick> = match bind.only {
        Some(_) => {
            rows.sort_unstable();
            rows.dedup();
            rows.into_iter().map(Pick::Row).collect()
        }
        None => (0..table.len()).map(Pick::Row).collect(),
    };
    picks.extend(missing);
    Chosen { picks, followed }
}

fn value_of(cell: &Cell) -> Value {
    cell.value().cloned().unwrap_or_else(|| Value::NotRecorded(Reason::new(NOT_A_VALUE).expect("fixed reason")))
}

fn who(table: &Table, row: usize, name: Option<usize>, paint: Option<usize>, art: Option<usize>) -> Who {
    let name = name.and_then(|c| table.cell(row, c).text().cloned()).unwrap_or_else(|| TextValue::NotRecorded(Reason::new(super::model::NO_NAME).expect("fixed reason")));
    let who = match paint.and_then(|c| table.cell(row, c).paint()) {
        Some(paint) => Who::new(name, paint),
        None => Who::unpainted(name),
    };
    match art.and_then(|c| table.cell(row, c).art().cloned()) {
        Some(art) => who.art(art),
        None => who,
    }
}

fn below_zero(value: &Value) -> Option<Fixed> {
    value.measured().filter(|n| n.is_negative())
}

fn withheld(why: String) -> Value {
    Value::NotApplicable(Reason::new(why).expect("a reason naming its figure"))
}

fn breakdown(table: &Table, row: usize, columns: &[usize], declared: &[PartSpec]) -> Vec<(Arc<str>, Value)> {
    let cells = &table.rows()[row].cells;
    let values: Vec<Value> = columns.iter().map(|&c| value_of(&cells[c])).collect();
    let negative = columns.iter().zip(&values).find_map(|(&c, v)| below_zero(v).map(|n| (table.columns()[c].label.clone(), n)));
    match negative {
        Some((label, n)) => declared.iter().map(|p| (p.key.clone(), withheld(format!("{label} is below zero here ({n}), so this row's breakdown is not shown.")))).collect(),
        None => declared.iter().map(|p| p.key.clone()).zip(values).collect(),
    }
}

fn declared_parts(table: &Table, columns: &[usize], hatched: &[Arc<str>]) -> Vec<PartSpec> {
    let mut slot = 0u8;
    let mut before: Option<Paint> = None;
    columns
        .iter()
        .map(|&c| {
            let col = &table.columns()[c];
            if hatched.contains(&col.key) {
                let paint = col.paint.or(before).unwrap_or(Paint::Series(slot));
                return PartSpec::new(col.key.clone(), col.label.clone(), paint).hatched();
            }
            let paint = col.paint.unwrap_or(Paint::Series(slot));
            slot = slot.saturating_add(1);
            before = Some(paint);
            PartSpec::new(col.key.clone(), col.label.clone(), paint)
        })
        .collect()
}

fn part_columns(table: &Table, parts: &Parts) -> Result<Vec<usize>, BindError> {
    match parts {
        Parts::Prefix(prefix) => Ok(table.columns().iter().enumerate().filter(|(_, c)| c.key.starts_with(&**prefix) && c.key.len() > prefix.len()).map(|(i, _)| i).collect()),
        Parts::Columns(keys) => keys.iter().map(|k| table.column(k).ok_or_else(|| BindError::Column(k.clone()))).collect(),
    }
}

fn key_of<'a>(table: &'a Table, pick: &'a Pick) -> &'a RowKey {
    match pick {
        Pick::Row(i) => &table.rows()[*i].key,
        Pick::Missing { key, .. } => key,
    }
}

fn measure_of<'a>(table: &'a Table, measure: usize, missing: &'a Value, pick: &'a Pick) -> &'a Value {
    match pick {
        Pick::Row(i) => table.cell(*i, measure).value().unwrap_or(missing),
        Pick::Missing { value, .. } => value,
    }
}

fn name_of<'a>(table: &'a Table, name: Option<usize>, pick: &'a Pick) -> &'a str {
    match pick {
        Pick::Row(i) => name.and_then(|c| table.cell(*i, c).text()).and_then(TextValue::text).map_or("", |t| t.as_str()),
        Pick::Missing { key, .. } => key.as_str(),
    }
}

fn shown<'a>(table: &'a Table, measure: usize, beside: &'a [usize], missing: &'a Value, pick: &'a Pick) -> impl Iterator<Item = &'a Value> {
    std::iter::once(measure).chain(beside.iter().copied()).map(move |column| measure_of(table, column, missing, pick))
}

fn order(bind: &Bind, table: &Table, measure: usize, beside: &[usize], name: Option<usize>, chosen: Chosen, nothing: &mut Option<widget_data::body::Empty>) -> (Vec<Pick>, Option<(RowKey, i64)>) {
    let missing = Value::NotApplicable(Reason::new(NOT_A_VALUE).expect("fixed reason"));
    let cmp = |a: &Pick, b: &Pick| {
        compare_shown((shown(table, measure, beside, &missing, a), name_of(table, name, a), key_of(table, a)), (shown(table, measure, beside, &missing, b), name_of(table, name, b), key_of(table, b)), bind.direction)
    };
    let Chosen { picks: mut order, followed } = chosen;
    if bind.top.is_some() && bind.only.is_none() && !ranks_zero(bind.direction, order.iter().map(|p| measure_of(table, measure, &missing, p))) {
        *nothing = keep_places(&mut order, widget_data::body::NOTHING_RANKED, |p| followed.as_ref() == Some(key_of(table, p)), |p| Place::of(shown(table, measure, beside, &missing, p)));
    }
    let Some(top) = bind.top.map(|t| t as usize).filter(|&t| t > 0 && t < order.len()) else {
        order.sort_by(cmp);
        return (order, None);
    };
    let followed = followed.and_then(|f| order.iter().find(|p| *key_of(table, p) == f).cloned());
    let ahead = followed.as_ref().map(|f| order.iter().filter(|p| measure_of(table, measure, &missing, p).compare(measure_of(table, measure, &missing, f), bind.direction).is_lt()).count());
    order.select_nth_unstable_by(top - 1, cmp);
    let (head, _) = order.split_at_mut(top);
    head.sort_by(cmp);
    order.truncate(top);
    let beyond = followed.zip(ahead).filter(|(f, _)| !order.iter().any(|p| key_of(table, p) == key_of(table, f)));
    let rank = beyond.as_ref().map(|(f, ahead)| (key_of(table, f).clone(), i64::try_from(*ahead).unwrap_or(i64::MAX) + 1));
    if let Some((f, _)) = beyond {
        order.push(f);
    }
    (order, rank)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Population {
    pub refused: Option<Reason>,
    pub unplaced: u32,
    pub breakdown: Option<Reason>,
}

const NO_PARTS: &str = "This breakdown was not recorded.";

pub fn project(bind: &Bind, table: &Table, hour: i32) -> Result<Valid<BarsModel>, BindError> {
    project_population(bind, table, &Population::default(), hour)
}

fn unread(table: &Table, measure: usize, picks: &[Pick]) -> usize {
    picks
        .iter()
        .filter(|p| match p {
            Pick::Row(i) => table.cell(*i, measure).value().is_none_or(|v| matches!(v, Value::NotRecorded(_) | Value::Pending(_))),
            Pick::Missing { value, .. } => matches!(value, Value::NotRecorded(_) | Value::Pending(_)),
        })
        .count()
}

struct Filtered {
    table: Table,
    named: Arc<[Arc<str>]>,
}

fn without_hidden(bind: &Bind, table: &Table) -> Result<Option<Filtered>, BindError> {
    if bind.hidden.is_empty() {
        return Ok(None);
    }
    let (whole, parts) = match &bind.measure {
        Measure::RaceParts { value, parts } => (value, parts),
        Measure::Shares { whole, parts } | Measure::Stacked { whole, parts } => (whole, parts),
        _ => return Ok(None),
    };
    let columns = part_columns(table, parts)?;
    let w = table.column(whole).ok_or_else(|| BindError::Column(whole.clone()))?;
    let named: Arc<[Arc<str>]> = if bind.own_parts.is_none() && columns.len() > parts::SHOWN + 1 {
        let (picks, _) = order(bind, table, w, &[], table.column(&bind.name), choose(bind, table), &mut None);
        let rows = picks.iter().filter_map(|pick| match pick {
            Pick::Row(i) => Some(*i),
            Pick::Missing { .. } => None,
        });
        parts::largest(table, rows, &columns).into_iter().map(|c| Arc::from(format!("{}{}", super::model::col::PART, table.columns()[c].key))).collect()
    } else {
        Arc::from([])
    };
    let hidden: Vec<usize> = columns.into_iter().filter(|&c| parts::hidden(&bind.hidden, &named, &table.columns()[c].key)).collect();
    if hidden.is_empty() {
        return Ok(None);
    }
    let mut shown = Table::new(table.columns().to_vec());
    for row in table.rows() {
        let mut cells: Vec<Cell> = row.cells.iter().cloned().collect();
        let mut left = value_of(&cells[w]);
        for &c in &hidden {
            left = left.difference(&value_of(&cells[c])).unwrap_or_else(|_| Value::NotRecorded(Reason::new(HIDDEN_OVERFLOW).expect("fixed reason")));
            cells[c] = Cell::Value(Value::Zero);
        }
        cells[w] = Cell::Value(left);
        shown.push(row.key.clone(), cells).map_err(|_| BindError::Build(BuildError::DuplicateKey(row.key.clone())))?;
    }
    Ok(Some(Filtered { table: shown, named }))
}

const HIDDEN_OVERFLOW: &str = "The figures left after hiding parts could not be summed.";

pub fn project_population(bind: &Bind, table: &Table, population: &Population, hour: i32) -> Result<Valid<BarsModel>, BindError> {
    let shown = without_hidden(bind, table)?;
    let table = shown.as_ref().map_or(table, |filtered| &filtered.table);
    let column = |key: &Arc<str>| table.column(key).ok_or_else(|| BindError::Column(key.clone()));
    let (name, paint, art) = (table.column(&bind.name), table.column(&bind.paint), table.column(&bind.art));
    let subject = |row: usize| {
        let mut subject = who(table, row, name, paint, art);
        subject.paint = widget_data::series::country_paint(bind.country_colours.as_ref(), table.rows()[row].key.as_str()).or(subject.paint);
        subject
    };
    let mut followed_rank: Option<(RowKey, i64)> = None;
    let mut nothing: Option<widget_data::body::Empty> = None;
    let chosen = choose(bind, table);
    let follow = chosen.followed.clone();
    let absent: std::collections::HashSet<RowKey> = chosen
        .picks
        .iter()
        .filter_map(|p| match p {
            Pick::Missing { key, .. } => Some(key.clone()),
            Pick::Row(_) => None,
        })
        .collect();
    let mut unranked: Option<String> = match (&population.refused, population.unplaced) {
        (Some(why), _) => Some(why.as_str().to_owned()),
        (None, 0) => None,
        (None, n) => Some(super::model::incomplete(usize::try_from(n).unwrap_or(usize::MAX), "not placed")),
    };
    let mut builder = match &bind.measure {
        Measure::Race { value } | Measure::RaceParts { value, .. } | Measure::Need { value, .. } => {
            let v = column(value)?;
            let spec = &table.columns()[v];
            let label = bind.label.clone().unwrap_or_else(|| spec.label.clone());
            let format = bind.format.clone().unwrap_or_else(|| spec.format.clone());
            let columns = match &bind.measure {
                Measure::RaceParts { parts, .. } => part_columns(table, parts)?,
                _ => Vec::new(),
            };
            let declared = declared_parts(table, &columns, &bind.hatched);
            let split = matches!(bind.measure, Measure::RaceParts { .. });
            let mut b = if split { BarsBuilder::race_with_parts(hour, &label, format, &declared) } else { BarsBuilder::race(hour, &label, format) };
            b.empty_because(&format!("No {label}"), &format!("No country has any {} at this date", label.to_lowercase()));
            if split && columns.is_empty() {
                b.unsplit(population.breakdown.as_ref().map_or(NO_PARTS, Reason::as_str));
            }
            let need = match &bind.measure {
                Measure::Need { need, .. } => Some(column(need)?),
                _ => None,
            };
            let readout = bind.readout.as_ref().map(column).transpose()?;
            let readout_note = bind.readout_note.as_ref().map(column).transpose()?;
            let missing = unread(table, v, &chosen.picks);
            if unranked.is_none() && missing > 0 {
                unranked = Some(super::model::incomplete(missing, "not recorded"));
            }
            let picked = chosen.picks.iter().filter_map(|p| match p {
                Pick::Row(i) => table.cell(*i, v).value(),
                Pick::Missing { .. } => None,
            });
            let open = super::model::lower_bounds(picked);
            if unranked.is_none() && open > 0 {
                unranked = Some(super::model::incomplete(open, super::model::LOWER_BOUND));
            }
            let of = chosen.picks.len();
            let (picks, beyond) = order(bind, table, v, need.as_slice(), name, chosen, &mut nothing);
            if let Some(top) = bind.top.filter(|&t| t > 0 && (t as usize) < of && bind.only.is_none()) {
                b.counted_of(top, u32::try_from(of).unwrap_or(u32::MAX));
            }
            followed_rank = beyond.filter(|_| bind.ranks);
            for pick in picks {
                match pick {
                    Pick::Row(i) => {
                        let row = &table.rows()[i];
                        let mut r = b.row(row.key.as_str(), subject(i), value_of(&row.cells[v]));
                        if let Some(pair) = bind.pair_art.as_ref().and_then(|k| table.column(k)).and_then(|c| table.cell(i, c).art().cloned()) {
                            r = r.pair_art(pair);
                        }
                        if let Some(need) = need {
                            r = r.target(value_of(&row.cells[need]));
                        }
                        if let Some(Cell::Text(said)) = readout.map(|at| &row.cells[at]) {
                            let note = readout_note.and_then(|at| match &row.cells[at] {
                                Cell::Text(note) => Some(note.clone()),
                                _ => None,
                            });
                            r = r.readout(Readout { primary: said.clone(), note, shortfall: None });
                        }
                        if !columns.is_empty() {
                            r.parts(breakdown(table, i, &columns, &declared));
                        }
                    }
                    Pick::Missing { key, value } => {
                        let mut r = b.row(key.as_str(), absent_who(bind, &key), value.clone());
                        if need.is_some() {
                            r = r.target(value.clone());
                        }
                        if !columns.is_empty() {
                            r.parts(declared.iter().map(|p| (p.key.clone(), value.clone())));
                        }
                    }
                }
            }
            b
        }
        Measure::Shares { whole, parts } | Measure::Stacked { whole, parts } => {
            let w = column(whole)?;
            let spec = &table.columns()[w];
            let label = bind.label.clone().unwrap_or_else(|| spec.label.clone());
            let format = bind.format.clone().unwrap_or_else(|| spec.format.clone());
            let columns = part_columns(table, parts)?;
            let declared = declared_parts(table, &columns, &bind.hatched);
            let mut b = if matches!(bind.measure, Measure::Shares { .. }) {
                BarsBuilder::shares(hour, &label, format, &declared)
            } else {
                BarsBuilder::stacked(hour, &label, format, &declared)
            };
            match (&population.breakdown, columns.is_empty()) {
                (Some(why), _) => {
                    b.unsplit(why.as_str());
                }
                (None, true) => {
                    b.unsplit(NO_PARTS);
                }
                (None, false) => {}
            }
            for pick in order(bind, table, w, &[], name, chosen, &mut nothing).0 {
                let i = match pick {
                    Pick::Row(i) => i,
                    Pick::Missing { key, value } => {
                        b.share_row(key.as_str(), absent_who(bind, &key), value.clone(), declared.iter().map(|p| (p.key.clone(), value.clone())));
                        continue;
                    }
                };
                let row = &table.rows()[i];
                let whole = value_of(&row.cells[w]);
                match below_zero(&whole) {
                    Some(n) => {
                        let why = || withheld(format!("{label} is below zero here ({n}), so it cannot be drawn as a bar split into its parts."));
                        b.share_row(row.key.as_str(), subject(i), whole.clone(), declared.iter().map(|p| (p.key.clone(), why())));
                    }
                    None => {
                        b.share_row(row.key.as_str(), subject(i), whole, breakdown(table, i, &columns, &declared));
                    }
                }
            }
            b
        }
        Measure::Paired { left, right, stacked } => {
            let (l, r) = (column(left)?, column(right)?);
            let format = bind.format.clone().unwrap_or_else(|| table.columns()[l].format.clone());
            let (left, right) = (&table.columns()[l].label, &table.columns()[r].label);
            let mut b = if *stacked { BarsBuilder::stacked_pair(hour, left, right, format) } else { BarsBuilder::butterfly(hour, left, right, format) };
            if !*stacked {
                if let Some((tone, decimals)) = bind.ratio {
                    b.ratio(tone, decimals);
                }
                if let Some(header) = &bind.name_header {
                    b.name_header(header);
                }
                if bind.direction == Direction::Descending {
                    b.ordered_by(Head::Left);
                }
                match (bind.top, &bind.only) {
                    (Some(n), None) => b.foot(&top_by(n, left)),
                    _ => b.foot(&chosen_by(left)),
                };
            }
            for pick in order(bind, table, l, &[r], name, chosen, &mut nothing).0 {
                match pick {
                    Pick::Row(i) => {
                        let cells = &table.rows()[i].cells;
                        let (first, second) = (value_of(&cells[l]), value_of(&cells[r]));
                        let (left, right) = if *stacked { (second, first) } else { (first, second) };
                        b.sides_row(table.rows()[i].key.as_str(), subject(i), left, right);
                    }
                    Pick::Missing { key, value } => {
                        b.sides_row(key.as_str(), absent_who(bind, &key), value.clone(), value);
                    }
                }
            }
            b
        }
        Measure::Net { value, inflow, outflow } => {
            let (v, inward, outward) = (column(value)?, column(inflow)?, column(outflow)?);
            let spec = &table.columns()[v];
            let label = bind.label.clone().unwrap_or_else(|| spec.label.clone());
            let format = bind.format.clone().unwrap_or_else(|| spec.format.clone());
            let pair = (&*table.columns()[inward].label, &*table.columns()[outward].label);
            let mut b = BarsBuilder::net(hour, &label, format, pair, table.columns()[inward].format.clone());
            for pick in order(bind, table, v, &[inward, outward], name, chosen, &mut nothing).0 {
                match pick {
                    Pick::Row(i) => {
                        let cells = &table.rows()[i].cells;
                        b.row(table.rows()[i].key.as_str(), subject(i), value_of(&cells[v])).in_out(value_of(&cells[inward]), value_of(&cells[outward]));
                    }
                    Pick::Missing { key, value } => {
                        b.row(key.as_str(), absent_who(bind, &key), value.clone()).in_out(value.clone(), value);
                    }
                }
            }
            b
        }
        Measure::Opponents { value, against } => {
            let v = column(value)?;
            let theirs = |what: &str| column(&Arc::from(format!("{against}{what}")));
            let (their_value, their_name) = (theirs("value")?, theirs("name")?);
            let (their_paint, their_art) = (table.column(&format!("{against}paint")), table.column(&format!("{against}art")));
            let spec = &table.columns()[v];
            let label = bind.label.clone().unwrap_or_else(|| spec.label.clone());
            let format = bind.format.clone().unwrap_or_else(|| spec.format.clone());
            let mut b = BarsBuilder::opponents(hour, &label, format);
            for pick in order(bind, table, v, &[their_value], name, chosen, &mut nothing).0 {
                match pick {
                    Pick::Row(i) => {
                        let row = &table.rows()[i];
                        let opponent = format!("{}{against}", row.key.as_str());
                        let them = (opponent.as_str(), who(table, i, Some(their_name), their_paint, their_art), value_of(&row.cells[their_value]));
                        b.pair_row(row.key.as_str(), Some((subject(i), value_of(&row.cells[v]))), Some(them));
                    }
                    Pick::Missing { key, value } => {
                        b.pair_row(key.as_str(), Some((absent_who(bind, &key), value)), None);
                    }
                }
            }
            b
        }
    };
    if let Some(why) = &unranked {
        builder.unranked(why);
        followed_rank = None;
    }
    builder.axis(bind.axis);
    builder.legend(bind.legend);
    builder.hidden(&bind.hidden);
    if let Some(kept) = &bind.kept {
        builder.kept(kept.clone());
    }
    let prefixed = |art: &[(Arc<str>, widget_data::Art)]| art.iter().map(|(key, art)| (Arc::from(format!("{}{key}", super::model::col::PART)), art.clone())).collect();
    match &bind.own_parts {
        Some(art) => builder.own_parts(prefixed(art)),
        None => builder.part_art(prefixed(&bind.part_art)),
    };
    if let Measure::Race { .. } | Measure::RaceParts { .. } | Measure::Need { .. } = bind.measure {
        builder.sorted(bind.direction);
        if bind.ranks {
            builder.ranked();
        }
    }
    if let Some(header) = bind.readout_header.as_deref().filter(|_| bind.readout.is_some()) {
        builder.readout_header(header);
    }
    if let Some(unit) = &bind.unit {
        builder.unit(unit);
    }
    if bind.counts {
        builder.counted();
    }
    if !bind.segment_labels {
        builder.unlabelled();
    }
    if let Some(empty) = nothing.or_else(|| bind.nothing.clone()) {
        builder.empty_state(empty);
    }
    if let Some(followed) = &follow {
        builder.follow(followed.as_str());
    }
    builder.emphasis(bind.emphasis).cues(bind.cues);
    for key in &bind.facts {
        let c = column(key)?;
        let spec = &table.columns()[c];
        for (i, row) in table.rows().iter().enumerate() {
            let cell = table.cell(i, c);
            if matches!(cell, Cell::Text(_) | Cell::Value(_)) {
                builder.fact_of(&row.key, &spec.label, cell.clone(), &spec.format);
            }
        }
    }
    if let Some(line) = &bind.info {
        builder.info(line);
    }
    let mut model = builder.finish().map_err(BindError::Build)?;
    if let Some(filtered) = &shown {
        model.spec.0.named_parts = Arc::clone(&filtered.named);
    }
    if let (Some(detail), Some(action)) = (bind.detail.as_deref().and_then(|d| widget_data::Text::new(d).ok()), model.rows.column(super::model::col::ACTION)) {
        for i in 0..model.rows.len() {
            model.rows.set(i, action, Cell::Text(TextValue::Known(detail.clone())));
        }
    }
    if let (Some(tags), Some(country)) = (table.column(&bind.country), model.rows.column(super::model::col::COUNTRY)) {
        for i in 0..model.rows.len() {
            let key = &model.rows.rows()[i].key;
            let tag = match table.position(key) {
                Some(at) => table.cell(at, tags).text().and_then(TextValue::text).cloned(),
                None if absent.contains(key) => widget_data::Text::new(key.as_str()).ok(),
                None => None,
            };
            if let Some(tag) = tag.and_then(|t| widget_data::Text::new(t.as_str().split_once('#').map_or(t.as_str(), |(tag, _)| tag)).ok()) {
                model.rows.set(i, country, Cell::Text(TextValue::Known(tag)));
            }
        }
    }
    if let (Some(shorts), Some(short)) = (table.column(super::model::col::SHORT), model.rows.column(super::model::col::SHORT)) {
        for i in 0..model.rows.len() {
            let at = table.position(&model.rows.rows()[i].key);
            if let Some(text) = at.and_then(|at| table.cell(at, shorts).text().and_then(TextValue::text).cloned()) {
                model.rows.set(i, short, Cell::Text(TextValue::Known(text)));
            }
        }
    }
    if let (Some((key, rank)), Some(column)) = (followed_rank, model.rows.column(super::model::col::RANK)) {
        let at = model.rows.position(&key);
        let known = at.is_some_and(|i| model.rows.cell(i, model.rows.column(super::model::col::VALUE).unwrap_or(0)).value().and_then(Value::measured).is_some());
        if let (Some(i), true) = (at, known) {
            model.rows.set(i, column, Cell::Int(rank));
        }
    }
    if bind.summed {
        model.spec.0.total = summed(bind, table);
    }
    Valid::new(model).map_err(|r| BindError::Build(BuildError::Refused(r)))
}

fn summed(bind: &Bind, table: &Table) -> Option<widget_data::frame::Total> {
    let whole = match &bind.measure {
        Measure::Race { value } | Measure::RaceParts { value, .. } => value,
        Measure::Shares { whole, .. } => whole,
        _ => return None,
    };
    let column = table.column(whole)?;
    let values: Vec<Value> = table.rows().iter().map(|row| value_of(&row.cells[column])).collect();
    let value = Value::sum(values.iter()).unwrap_or_else(|_| Value::NotRecorded(Reason::new(UNSUMMED).expect("fixed reason")));
    Some(widget_data::frame::Total { value, format: bind.format.clone().unwrap_or(Format::Integer), unit: bind.unit.clone(), out: None })
}

const UNSUMMED: &str = "The countries' figures are too large to add together.";
