use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dataset::{Descriptor, State};
use dataset::chart_read::{self, Read};
use dataset::level::{Bucket, Held, RECORDED, bucket_start};
use widget_models::bars::{BarsBuilder, BarsModel, PartSpec, Who as BarWho};
use widget_data::model::series::{Exact, Summary, flag};
use widget_data::model::{Cell, Column, Paint, Row, RowKey, Table, TableDelta, Valid};
use widget_data::series::slot_of;
use widget_data::{Art, Bound, Direction, Fixed, Format, Scale, Text, TextValue, Value};
use dataset::stream::Dark;
use widget_models::time_chart::{Darkness, Form, Role, TimeChartBuilder, TimeChartModel, Who};

use crate::common::{COUNTRIES, COUNTRY, FOLLOW, TOP};
use crate::window::{Base, Gain, Opened, Slice};
use crate::{Beside, Options, WindowSide};

#[derive(Clone, Debug)]
pub struct Look {
    pub measure: &'static str,
    pub format: Format,
    pub decimals: u8,
    pub step: bool,
    pub absent: &'static str,
}

#[derive(Clone, Debug)]
pub struct Fact {
    pub part: u32,
    pub label: &'static str,
    pub format: Format,
    pub decimals: u8,
}

#[derive(Clone, Debug)]
pub struct Named {
    pub from: u32,
    pub label: &'static str,
    pub format: Format,
    pub decimals: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Axis {
    #[default]
    Fitted,
    FromZero,
    Fixed { min: i64, max: i64 },
}

pub const LABELS: crate::Read = crate::Read { dataset: &dataset::countries::COUNTRIES, params: &[] };
pub const HOLDERS: crate::Read = crate::Read { dataset: &dataset::holders::HOLDERS, params: &[] };
pub const OPTIONS: &[crate::OptionSpec] = &[TOP, FOLLOW, COUNTRIES];
pub const PART_OPTIONS: &[crate::OptionSpec] = &[COUNTRY];
pub const EACH_OPTIONS: &[crate::OptionSpec] = &[COUNTRIES, COUNTRY];

fn paired_label(names: &Descriptor, part: u32) -> Option<String> {
    names.columns.get(usize::try_from(part).unwrap_or(usize::MAX)).map(|c| if c.label.is_empty() { c.key.to_owned() } else { c.label.to_owned() })
}

pub const fn part_key(slot: u64, part: u32) -> u64 {
    (slot << 32) | part as u64
}

pub const fn split(key: u64) -> (u64, u32) {
    (key >> 32, key as u32)
}

#[derive(Clone, Copy, Debug)]
pub enum Names {
    Columns(&'static Descriptor),
    Arted(&'static Descriptor, &'static [&'static str]),
    Painted(&'static Descriptor, &'static [(u32, Paint)]),
    Labels(&'static Descriptor),
    LabelsOr(&'static Descriptor, &'static Descriptor),
    Family(&'static Descriptor),
}

impl Names {
    fn labels(self, beside: &Beside<'_>) -> Option<Labels> {
        match self {
            Names::Labels(source) => Some(Labels::from(beside, source)),
            Names::LabelsOr(source, fallback) => Some(Labels::from(beside, source).or_else(Labels::from(beside, fallback))),
            Names::Columns(_) | Names::Arted(..) | Names::Painted(..) | Names::Family(_) => None,
        }
    }
}

fn painted(names: Names, part: u32) -> Option<Paint> {
    match names {
        Names::Painted(_, paints) => paints.iter().find(|(p, _)| *p == part).map(|(_, paint)| *paint),
        Names::Columns(_) | Names::Arted(..) | Names::Labels(_) | Names::LabelsOr(..) | Names::Family(_) => None,
    }
}

#[derive(Clone, Debug, Default)]
pub struct Family {
    names: HashMap<u32, (TextValue, Option<Paint>, u32)>,
    unnamed: Arc<str>,
}

impl Family {
    pub fn of(beside: &Beside<'_>, source: &'static Descriptor) -> Family {
        let unnamed = |why: &str| Family { names: HashMap::new(), unnamed: Arc::from(why) };
        let state = match beside.of(source) {
            None => return unnamed(&format!("This chart reads no part names from {}, so its parts are not named.", source.name)),
            Some(crate::Side::Without(why)) => return unnamed(why),
            Some(crate::Side::Read(state)) => state,
        };
        if let Some(why) = &state.missing {
            return unnamed(why);
        }
        let mut names: HashMap<u32, (TextValue, Option<Paint>, u32)> = HashMap::new();
        for (at, column) in state.table.columns().iter().enumerate() {
            let Some(key) = column.key.strip_prefix(dataset::catalogue::PART) else { continue };
            let id = dataset::parts::series_id(key);
            let order = u32::try_from(at).unwrap_or(u32::MAX);
            let name = TextValue::from_option(Some(&*column.label).filter(|label| !label.trim().is_empty()), reason(NO_NAME));
            if names.insert(id, (name, column.paint, order)).is_some() {
                names.insert(id, (TextValue::NotRecorded(reason(dataset::parts::SHARED_ID)), None, order));
            }
        }
        Family { names, unnamed: Arc::from(format!("{} holds no name for this part at this hour.", source.name)) }
    }

    fn look(&self, part: u32) -> (TextValue, Option<Paint>) {
        if part == dataset::parts::UNSPLIT {
            return (TextValue::from_option(Some(dataset::parts::UNSPLIT_NAME), reason(NO_NAME)), Some(dataset::army::UNORDERED));
        }
        self.names.get(&part).map_or_else(|| (TextValue::NotRecorded(reason(&self.unnamed)), None), |(name, paint, _)| (name.clone(), *paint))
    }

    fn order(&self, part: u32) -> u64 {
        self.names.get(&part).map_or(u64::MAX, |(.., order)| u64::from(*order))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Parts {
    pub names: Names,
    pub form: Form,
    pub area: bool,
    pub drawn: &'static [(u32, Role)],
}

impl Parts {
    pub const fn lines(names: Names) -> Parts {
        Parts { names, form: Form::Lines, area: false, drawn: &[] }
    }

    fn role(&self, part: u32) -> Option<Role> {
        match (self.drawn, self.names) {
            (_, Names::Family(_)) if !dataset::parts::is_series_part(part) => None,
            ([], _) => Some(Role::Primary),
            (drawn, _) => drawn.iter().find(|(p, _)| *p == part).map(|(_, role)| *role),
        }
    }
}

pub use crate::labels::{Holding, Labels, Tenancy};
use crate::labels::{NO_HISTORY, NO_NAME, UNNAMED};

pub const WORLD: u64 = 0;

pub const VALUE: &str = "value";
pub const SLOT: &str = "slot";
pub const PART: &str = "part";
pub const KEY: &str = "key";

fn data_paint(paint: Option<Paint>) -> Option<Paint> {
    match paint {
        Some(Paint::Role(_)) | None => None,
        Some(other) => Some(other),
    }
}

fn value_column(descriptor: &Descriptor) -> Column {
    match descriptor.columns.first() {
        Some(spec) => {
            let label = if spec.label.is_empty() { spec.key } else { spec.label };
            let format = match spec.unit {
                Some("%") => Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS),
                _ if spec.scale == Scale::ONE => Format::Integer,
                _ => Format::Decimal1,
            };
            Column::new(spec.key, label).format(format)
        }
        None => {
            let label = if descriptor.title.is_empty() { VALUE } else { descriptor.title };
            Column::new(VALUE, label).format(Format::Integer)
        }
    }
}

fn series_columns(descriptor: &Descriptor) -> Vec<Column> {
    vec![
        Column::new(dataset::NAME.key, dataset::NAME.label),
        Column::new(dataset::PAINT.key, dataset::PAINT.label),
        Column::new(dataset::ART.key, dataset::ART.label),
        value_column(descriptor),
        Column::new(SLOT, "Slot"),
        Column::new(PART, "Part"),
        Column::new(KEY, "Key"),
    ]
}

pub fn state(descriptor: &Descriptor, held: &BTreeMap<u64, Held>) -> Arc<State> {
    let columns = series_columns(descriptor);
    if let Some(Held::Dark(dark)) = held.get(&RECORDED) {
        return Arc::new(State::with_missing(Table::new(columns), said(dark.reason())));
    }
    let factions = descriptor.name == dataset::factions::STRENGTH;
    let composite = !factions && (descriptor.columns.len() > 1 || held.iter().any(|(&k, h)| k != RECORDED && *h != Held::Absent && k > u64::from(u32::MAX)));
    let mut table = Table::new(columns);
    let unnamed = TextValue::NotRecorded(reason(UNNAMED));
    for (&k, h) in held {
        if k == RECORDED || *h == Held::Absent {
            continue;
        }
        let (slot, part_cell, scale, row_key) = if composite {
            let (slot, part) = split(k);
            let scale = descriptor.columns.get(usize::try_from(part).unwrap_or(usize::MAX)).or_else(|| descriptor.columns.first()).map_or(Scale::ONE, |c| c.scale);
            (slot, Cell::Int(i64::from(part)), scale, format!("#{slot}:{part}"))
        } else {
            let scale = descriptor.columns.first().map_or(Scale::ONE, |c| c.scale);
            let row_key = if factions { dataset::factions::key(k) } else { format!("#{k}") };
            (k, Cell::Empty, scale, row_key)
        };
        let value = match h {
            Held::Value(v) => scale.fixed(*v).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
            Held::AtLeast(v, why) => scale.fixed(*v).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), |f| Value::partial(f, reason(why), Bound::AtLeast)),
            Held::Missing(why) => Value::NotRecorded(reason(why)),
            Held::Dark(dark) => Value::NotRecorded(reason(dark.reason())),
            Held::Absent => continue,
        };
        let name = match descriptor.columns.get(usize::try_from(part_cell.int().unwrap_or(0)).unwrap_or(usize::MAX)).or_else(|| descriptor.columns.first()) {
            Some(spec) if slot == WORLD => TextValue::from_option(Some(if spec.label.is_empty() { spec.key } else { spec.label }), reason(UNNAMED)),
            _ => unnamed.clone(),
        };
        let cells = vec![
            Cell::Text(name),
            Cell::Empty,
            Cell::Empty,
            Cell::Value(value),
            if factions { Cell::Empty } else { Cell::Int(i64::try_from(slot).unwrap_or(i64::MAX)) },
            part_cell,
            Cell::Int(k as i64),
        ];
        let _ = table.push(RowKey::new(row_key), cells);
    }
    Arc::new(State::new(table))
}

pub fn label_state(state: &Arc<State>, beside: &Beside<'_>) -> Arc<State> {
    labelled(state, beside, false)
}

pub fn label_every_row(state: &Arc<State>, beside: &Beside<'_>) -> Arc<State> {
    labelled(state, beside, true)
}

fn labelled(state: &Arc<State>, beside: &Beside<'_>, every: bool) -> Arc<State> {
    if state.missing.is_some() {
        return Arc::clone(state);
    }
    let t = &state.table;
    if beside.reads().first().is_some_and(|read| read.dataset.name == dataset::factions::FACTION_NAMES.name) {
        let (Some(key), Some(name)) = (t.column(KEY), t.column(dataset::NAME.key)) else { return Arc::clone(state) };
        let labels = Labels::from(beside, &dataset::factions::FACTION_NAMES);
        let mut named = state.as_ref().clone();
        for (at, row) in t.rows().iter().enumerate() {
            let Some(id) = row.cells[key].int().map(|k| k as u64) else { continue };
            named.table.set(at, name, Cell::Text(labels.who(id).0));
            if every {
                named.table.set(at, key, Cell::Value(Value::known(Fixed::integer(i128::from(id)))));
            }
        }
        return Arc::new(named);
    }
    let Some(slot_col) = t.column(SLOT) else { return Arc::clone(state) };
    let (name_col, paint_col, art_col, part_col) = (t.column(dataset::NAME.key), t.column(dataset::PAINT.key), t.column(dataset::ART.key), t.column(PART));
    let labels = match beside.reads().first() {
        Some(read) => Labels::from(beside, read.dataset),
        None => Labels::of(beside),
    };
    let mut table = Table::new(t.columns().to_vec());
    let mut shared: BTreeMap<Option<i64>, Vec<&Row>> = BTreeMap::new();
    for row in t.rows() {
        let Some(slot) = row.cells[slot_col].int().and_then(|s| u64::try_from(s).ok()) else { continue };
        if !every && labels.shared(slot) {
            shared.entry(part_col.and_then(|c| row.cells[c].int())).or_default().push(row);
            continue;
        }
        let (base, (name, paint, art)) = if labels.vacant(slot) {
            if !every {
                continue;
            }
            let Some(former) = labels.former(slot) else {
                if slot == WORLD {
                    let _ = table.push(row.key.clone(), row.cells.clone());
                }
                continue;
            };
            former
        } else {
            (labels.row_key(slot).unwrap_or_else(|| format!("#{slot}")), labels.who(slot))
        };
        let key = match part_col.and_then(|c| row.cells[c].int()) {
            Some(part) => RowKey::new(format!("{base}:{part}")),
            None => RowKey::new(base),
        };
        let mut cells = row.cells.clone();
        if let Some(c) = name_col {
            cells[c] = Cell::Text(name);
        }
        if let Some(c) = paint_col {
            cells[c] = data_paint(paint).map_or(Cell::Empty, Cell::Paint);
        }
        if let Some(c) = art_col {
            cells[c] = art.map_or(Cell::Empty, Cell::Art);
        }
        let _ = table.push(key, cells);
    }
    for (part, rows) in shared {
        let Some(first) = rows.first() else { continue };
        let mut cells = first.cells.clone();
        let mut any = false;
        for (c, cell) in cells.iter_mut().enumerate() {
            if !rows.iter().all(|r| matches!(r.cells[c], Cell::Value(_))) || Some(c) == part_col || c == slot_col {
                continue;
            }
            let values: Vec<Value> = rows.iter().filter_map(|r| r.cells[c].value().cloned()).collect();
            any |= real(&values);
            *cell = Cell::Value(Value::sum(values.iter()).unwrap_or_else(|_| Value::NotRecorded(reason(UNSUMMED))));
        }
        if !any {
            continue;
        }
        if let Some(c) = name_col {
            cells[c] = Cell::Text(unattributed_name());
        }
        if let Some(c) = paint_col {
            cells[c] = Cell::Empty;
        }
        if let Some(c) = art_col {
            cells[c] = Cell::Empty;
        }
        let key = match part {
            Some(part) => RowKey::new(format!("{UNATTRIBUTED_KEY}:{part}")),
            None => RowKey::new(UNATTRIBUTED_KEY),
        };
        let _ = table.push(key, cells);
    }
    Arc::new(State { table, missing: None, population: state.population.clone() })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixForm {
    Shares,
    Stacked,
}

#[derive(Clone, Debug)]
pub struct MixLook {
    pub measure: &'static str,
    pub format: Format,
    pub form: MixForm,
    pub names: Names,
    pub absent: &'static str,
    pub parts: &'static [u32],
    pub presence: &'static [u32],
}

const NOT_SERIES_STATE: &str = "This mix reads a series at the playhead, and its table holds no series keys";
const NO_COUNTRY_READING: &str = "The recording holds no reading for this country at this hour.";
const NO_ONE_HOLDER: &str = "No single country holds this tag at this hour.";

pub fn pinned_who(labels: &Labels, tag: &str) -> BarWho {
    match labels.slots(tag)[..] {
        [slot] => bar_who(labels, slot),
        _ => BarWho::unpainted(TextValue::NotRecorded(reason(NO_ONE_HOLDER))),
    }
}

pub fn bar_who(labels: &Labels, slot: u64) -> BarWho {
    let (name, paint, art) = labels.who(slot);
    let who = match data_paint(paint) {
        Some(paint) => BarWho::new(name, paint),
        None => BarWho::unpainted(name),
    };
    match art {
        Some(art) => who.art(art),
        None => who,
    }
}

const PART_NOT_NAMED: &str = "Not Recorded";

fn part_specs(look: &MixLook, parts: &[u32], beside: &Beside<'_>) -> Vec<PartSpec> {
    let part_labels = look.names.labels(beside);
    let family = match look.names {
        Names::Family(source) => Some(Family::of(beside, source)),
        Names::Columns(_) | Names::Arted(..) | Names::Painted(..) | Names::Labels(_) | Names::LabelsOr(..) => None,
    };
    parts
        .iter()
        .map(|&part| (part, slot_of(u64::from(part))))
        .map(|(part, fallback)| {
            let (label, paint): (Arc<str>, Paint) = match look.names {
                Names::Columns(descriptor) | Names::Arted(descriptor, _) | Names::Painted(descriptor, _) => {
                    let label = descriptor.columns.get(usize::try_from(part).unwrap_or(usize::MAX)).map_or_else(|| Arc::from(PART_NOT_NAMED), |c| Arc::from(if c.label.is_empty() { c.key } else { c.label }));
                    (label, painted(look.names, part).unwrap_or(fallback))
                }
                Names::Labels(_) | Names::LabelsOr(..) => {
                    let (name, paint, _) = part_labels.as_ref().expect("part labels").who(u64::from(part));
                    let label = name.text().map_or_else(|| Arc::from(PART_NOT_NAMED), |t| Arc::from(t.as_str()));
                    (label, data_paint(paint).unwrap_or(fallback))
                }
                Names::Family(_) => {
                    let (name, paint) = family.as_ref().expect("part family").look(part);
                    let label = name.text().map_or_else(|| Arc::from(PART_NOT_NAMED), |t| Arc::from(t.as_str()));
                    (label, data_paint(paint).unwrap_or(fallback))
                }
            };
            PartSpec::new(part.to_string(), label, paint)
        })
        .collect()
}

pub fn mix(look: &MixLook, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, crate::Blocked> {
    if let Some(why) = &state.missing {
        return Err(crate::not_recorded(why));
    }
    let t = &state.table;
    let key_col = t.column(KEY).ok_or(NOT_SERIES_STATE).map_err(crate::not_recorded)?;
    let val_col = t.columns().iter().position(|c| ![dataset::NAME.key, dataset::PAINT.key, dataset::ART.key, SLOT, PART, KEY].contains(&&*c.key)).ok_or(NOT_SERIES_STATE).map_err(crate::not_recorded)?;
    let mut by_country: BTreeMap<u64, BTreeMap<u32, Value>> = BTreeMap::new();
    let mut seen_parts: BTreeSet<u32> = BTreeSet::new();
    for row in t.rows() {
        let Some(raw) = row.cells[key_col].int().map(|k| k as u64) else { continue };
        let (slot, part) = split(raw);
        if look.presence.contains(&part) {
            by_country.entry(slot).or_default();
            continue;
        }
        if !look.parts.is_empty() && !look.parts.contains(&part) {
            continue;
        }
        let val = row.cells[val_col].value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(look.absent)));
        seen_parts.insert(part);
        by_country.entry(slot).or_default().insert(part, val);
    }
    let parts: Vec<u32> = if !look.parts.is_empty() {
        look.parts.to_vec()
    } else if !seen_parts.is_empty() {
        seen_parts.into_iter().collect()
    } else if let Names::Columns(descriptor) | Names::Arted(descriptor, _) | Names::Painted(descriptor, _) = look.names {
        (0..u32::try_from(descriptor.columns.len()).unwrap_or(0)).collect()
    } else {
        Vec::new()
    };
    let specs = part_specs(look, &parts, beside);
    let labels = Labels::of(beside);
    let chosen = options.countries(COUNTRIES.name);
    let follow = options.country(FOLLOW.name);
    let mut requested: Vec<&str> = chosen.iter().map(|s| &**s).collect();
    if let Some(tag) = follow
        && !requested.contains(&tag)
    {
        requested.push(tag);
    }
    let mut kept_slots: BTreeSet<u64> = BTreeSet::new();
    let mut missing_rows: Vec<(String, Value)> = Vec::new();
    let mut followed_key: Option<String> = None;
    for tag in requested {
        let held = labels.slots(tag);
        let present: Vec<u64> = held.into_iter().filter(|slot| by_country.contains_key(slot)).collect();
        let resolved = match present.as_slice() {
            [one] => {
                kept_slots.insert(*one);
                labels.row_key(*one).unwrap_or_else(|| format!("#{one}"))
            }
            [] => {
                missing_rows.push((tag.to_owned(), Value::NotRecorded(reason(NO_COUNTRY_READING))));
                tag.to_owned()
            }
            many => {
                let names: Vec<String> = many.iter().map(|s| labels.row_key(*s).unwrap_or_else(|| format!("#{s}"))).collect();
                let why = format!("{tag} is held by {} countries at this hour ({}); choose one of them.", many.len(), names.join(", "));
                missing_rows.push((tag.to_owned(), Value::NotApplicable(reason(&why))));
                tag.to_owned()
            }
        };
        if follow == Some(tag) {
            followed_key = Some(resolved);
        }
    }
    let slots: Vec<u64> = if chosen.is_empty() { by_country.iter().filter(|(slot, parts)| !parts.is_empty() || kept_slots.contains(slot)).map(|(&slot, _)| slot).collect() } else { kept_slots.into_iter().collect() };
    let mut b = match look.form {
        MixForm::Shares => BarsBuilder::shares(hour, look.measure, look.format.clone(), &specs),
        MixForm::Stacked => BarsBuilder::stacked(hour, look.measure, look.format.clone(), &specs),
    };
    b.sorted(Direction::Descending).ranked().empty(&nothing_of(look.measure));
    if chosen.is_empty()
        && let Some(top) = options.count(TOP.name)
    {
        b.top(top);
    }
    if let Some(ref key) = followed_key {
        b.follow(key);
    }
    b.emphasis(options.emphasis());
    for slot in slots {
        let row_key = labels.row_key(slot).unwrap_or_else(|| format!("#{slot}"));
        let who = bar_who(&labels, slot);
        let entry = &by_country[&slot];
        let mut raw_values: Vec<(Arc<str>, Value)> = Vec::with_capacity(parts.len());
        let mut sum = Fixed::ZERO;
        let mut missing_whole: Option<Value> = None;
        let mut bounded: Option<(widget_data::Reason, Bound)> = None;
        let mut negative: Option<(Arc<str>, Fixed)> = None;
        for (&part, spec) in parts.iter().zip(&specs) {
            let val = entry.get(&part).cloned().unwrap_or_else(|| Value::NotApplicable(reason(look.absent)));
            match &val {
                Value::NotRecorded(why) if missing_whole.is_none() => missing_whole = Some(Value::NotRecorded(why.clone())),
                _ => {
                    if let Value::Partial { reason, bound, .. } = &val
                        && bounded.as_ref().is_none_or(|(_, held)| *held == Bound::AtLeast)
                    {
                        bounded = Some((reason.clone(), *bound));
                    }
                    if let Some(n) = val.measured() {
                        if n.is_negative() && negative.is_none() {
                            negative = Some((spec.label.clone(), n));
                        }
                        match sum.checked_add(n) {
                            Ok(next) => sum = next,
                            Err(_) if missing_whole.is_none() => missing_whole = Some(Value::NotRecorded(reason(UNSCALED))),
                            Err(_) => {}
                        }
                    }
                }
            }
            raw_values.push((spec.key.clone(), val));
        }
        let whole = match (missing_whole, bounded) {
            (Some(missing), _) => missing,
            (None, Some((why, bound))) => Value::partial(sum, why, bound),
            (None, None) => Value::known(sum),
        };
        let row_parts = match negative {
            Some((label, n)) => {
                let why = reason(&format!("{label} is below zero here ({n}), so this row's breakdown is not shown."));
                specs.iter().map(|s| (s.key.clone(), Value::NotApplicable(why.clone()))).collect()
            }
            None => raw_values,
        };
        let row = b.share_row(&row_key, who, whole, row_parts);
        if let Some(tag) = labels.tag(slot) {
            row.country(&tag);
        }
    }
    for (tag, val) in missing_rows {
        let who = pinned_who(&labels, &tag);
        let empty = specs.iter().map(|s| (s.key.clone(), val.clone())).collect::<Vec<_>>();
        b.share_row(&tag, who, val, empty).country(&tag);
    }
    b.build().map_err(crate::not_built)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub requested: BTreeSet<u64>,
    pub ranked: BTreeSet<u64>,
}

impl Shown {
    pub fn contains(&self, key: u64) -> bool {
        self.requested.contains(&key) || self.ranked.contains(&key)
    }
}

#[derive(Clone, Debug, Default)]
enum Keys {
    #[default]
    Countries,
    Part(u32),
    Paired { first: u32, second: u32, names: &'static Descriptor },
    Parts { parts: &'static Parts, names: Labels, subject: Result<Subject, crate::Blocked>, lone: bool },
    Each { parts: &'static Parts, names: Labels, countries: Result<Vec<usize>, widget_data::missing::Missing> },
    Ranked { drawn: &'static [Drawn], rank: u32 },
}

#[derive(Clone, Debug)]
struct Subject {
    country: usize,
    slot: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartBand {
    pub mask: u32,
    pub value: u32,
}

impl PartBand {
    pub const fn holds(self, part: u32) -> bool {
        part & self.mask == self.value
    }

    pub const fn strip(self, part: u32) -> u32 {
        part & !self.mask
    }
}

#[derive(Clone, Debug, Default)]
pub struct Breakdown {
    pub from: u32,
    pub format: Format,
    pub decimals: u8,
    pub names: BTreeMap<u32, Arc<str>>,
}

#[derive(Clone, Debug)]
pub struct Overlay {
    pub key: u64,
    pub id: Arc<str>,
    pub name: &'static str,
    pub paint: Paint,
    pub role: Role,
}
pub type Drawn = (u32, Role, &'static str);

#[derive(Clone, Debug, Default)]
pub struct Lines {
    pub labels: Labels,
    chart: crate::chart::Asked,
    top: Option<u32>,
    follow: Option<Arc<str>>,
    chosen: Vec<Arc<str>>,
    keys: Keys,
    overlay: Option<Overlay>,
    facts: &'static [Fact],
    world: Option<u64>,
    named: Option<&'static Named>,
    family: Option<Arc<Family>>,
    empty: Option<widget_data::body::Empty>,
    other: Option<&'static str>,
    point: Option<widget_data::drill::Sibling>,
    band: Option<PartBand>,
    breakdown: Option<Arc<Breakdown>>,
    owner_paint: Option<fn(u64) -> Paint>,
}

const UNCHOSEN: &str = "This chart shows the parts of one country, and no country is chosen.";
const NOBODY: &str = "No single country held this line at these hours, so these values are not given to a country.";
pub const UNATTRIBUTED_KEY: &str = "unattributed";
pub const OTHER_KEY: &str = "other";
pub const OTHER: &str = "Other";
const OTHERED: &str = "A country counted in Other changes at this hour, so the chart is projected again";
const UNATTRIBUTED_NAME: &str = "Not attributed to a country";
const UNATTRIBUTED: &str = "More than one country held these slots at these hours, so the recording cannot say which of them produced these values; they are drawn together here and in no country's line.";
const UNSUMMED: &str = "These values are too large to add together.";
const REATTRIBUTED: &str = "A slot held by more than one country reads a value at this hour, so the chart is projected again";

pub fn unattributed_name() -> TextValue {
    Text::new(UNATTRIBUTED_NAME).map_or_else(|_| TextValue::NotRecorded(reason(UNATTRIBUTED)), |text| TextValue::Partial { text, reason: reason(UNATTRIBUTED), bound: Bound::Partial })
}

pub fn nothing_of(measure: &str) -> String {
    format!("No {measure}")
}

pub fn scope(options: &Options, labels: &Labels) -> String {
    match options.countries(COUNTRIES.name) {
        [] => EVERY_COUNTRY.to_owned(),
        tags => labels.names_of(tags).unwrap_or_else(|| CHOSEN_COUNTRIES.to_owned()),
    }
}

pub fn scope_on(options: &Options, labels: &Labels, hour: i32) -> String {
    match hour {
        crate::stamp::UNSTAMPED => scope(options, labels),
        hour => format!("{} \u{b7} {}", scope(options, labels), widget_data::date::format_day(hour)),
    }
}

const EVERY_COUNTRY: &str = "Every Country";
const CHOSEN_COUNTRIES: &str = "Chosen Countries";

pub fn real(values: &[Value]) -> bool {
    values.iter().any(|v| v.measured().is_some_and(|f| f != Fixed::ZERO))
}

type Rank = (u64, u8, u64, Arc<str>);

#[derive(Clone, Debug)]
struct Planned {
    id: Arc<str>,
    rank: Rank,
    segs: Vec<(u64, i32, i32)>,
}

#[derive(Clone, Debug, Default)]
struct Plan {
    lines: Vec<Planned>,
    follow: Option<Arc<str>>,
    unattributed: Vec<(u64, i32, i32)>,
    other: Vec<(u64, i32, i32)>,
}

fn each_of(id: &str) -> Option<(&str, u32)> {
    let (country, part) = id.rsplit_once("~part")?;
    Some((country, part.parse().ok()?))
}

fn joined(name: TextValue, part: Option<&str>) -> TextValue {
    let Some(part) = part.filter(|part| !part.is_empty()) else { return name };
    let text = |t: &widget_data::Text| widget_data::Text::new(format!("{} · {part}", t.as_str()));
    match name {
        TextValue::Known(t) => text(&t).map_or(TextValue::Known(t), TextValue::Known),
        TextValue::Partial { text: t, reason, bound } => match text(&t) {
            Ok(joined) => TextValue::Partial { text: joined, reason, bound },
            Err(_) => TextValue::Partial { text: t, reason, bound },
        },
        other => other,
    }
}

fn part_of(id: &str) -> Option<(u32, Option<&str>)> {
    let rest = id.strip_prefix("part")?;
    match rest.split_once('@') {
        Some((part, country)) => Some((part.parse().ok()?, Some(country))),
        None => Some((rest.parse().ok()?, None)),
    }
}

impl Lines {
    pub fn of(options: &Options, beside: &Beside<'_>) -> Lines {
        Lines {
            labels: Labels::of(beside),
            chart: crate::chart::Asked::of(options),
            top: options.count(TOP.name),
            follow: options.country(FOLLOW.name).map(Arc::from),
            chosen: options.countries(COUNTRIES.name).to_vec(),
            keys: Keys::Countries,
            overlay: None,
            facts: &[],
            world: None,
            named: None,
            family: None,
            empty: None,
            other: None,
            point: None,
            band: None,
            breakdown: None,
            owner_paint: None,
        }
    }

    pub fn painted_by(self, paint: fn(u64) -> Paint) -> Lines {
        Lines { owner_paint: Some(paint), ..self }
    }

    pub fn choosing(self, keys: &[Arc<str>]) -> Lines {
        Lines { chosen: keys.to_vec(), ..self }
    }

    pub fn with_other(self, name: &'static str) -> Lines {
        Lines { other: Some(name), ..self }
    }

    fn sums_other(&self) -> bool {
        self.other.is_some() && self.chosen.is_empty() && self.top.is_some()
    }

    pub fn with_facts(self, facts: &'static [Fact]) -> Lines {
        Lines { facts, ..self }
    }

    pub fn with_world_facts(self, slot: u64, facts: &'static [Fact]) -> Lines {
        Lines { facts, world: Some(slot), ..self }
    }

    pub fn opens(mut self, sibling: widget_data::drill::Sibling) -> Lines {
        self.point = Some(sibling);
        self
    }

    pub fn opens_one(self, options: &Options, view: &str) -> Lines {
        match options.countries(COUNTRIES.name) {
            [] => self.opens(widget_data::drill::Sibling::new(view, &[])),
            [one] => self.opens(widget_data::drill::Sibling::new(view, &[(COUNTRY.name, one)])),
            _ => self,
        }
    }

    pub fn unit(mut self, unit: &str) -> Lines {
        self.chart.unit = Some(Arc::from(unit));
        self
    }

    pub fn nothing(self, label: &str) -> Lines {
        Lines { empty: Some(widget_data::body::Empty::new(label)), ..self }
    }

    pub fn offering(self, pick: widget_data::body::Pick) -> Lines {
        Lines { empty: self.empty.map(|empty| empty.offering(Some(pick))), ..self }
    }

    fn family_part(&self, part: u32) -> bool {
        self.family.is_some() && dataset::parts::is_series_part(part)
    }

    fn part_look(&self, part: u32) -> Option<(TextValue, Option<Paint>)> {
        let Keys::Ranked { drawn, .. } = &self.keys else { return None };
        if self.family_part(part) {
            let (name, _) = self.family.as_ref()?.look(part);
            return Some((name, None));
        }
        let parts = drawn.iter().filter(|d| d.1 == Role::Part);
        let (at, d) = parts.enumerate().find(|(_, d)| d.0 == part)?;
        Some((TextValue::from_option(Some(d.2), reason(NO_NAME)), Some(Paint::Series(u8::try_from(at).unwrap_or(u8::MAX)))))
    }

    fn allows(&self, allowed: &BTreeSet<Arc<str>>, id: &Arc<str>) -> bool {
        allowed.contains(id) || each_of(id).is_some_and(|(country, part)| self.family_part(part) && allowed.contains(country))
    }

    pub fn with_named_facts(self, named: &'static Named) -> Lines {
        Lines { named: Some(named), ..self }
    }

    pub fn banded(self, band: PartBand) -> Lines {
        Lines { band: Some(band), ..self }
    }

    pub fn broken_down(self, breakdown: Breakdown) -> Lines {
        Lines { breakdown: Some(Arc::new(breakdown)), ..self }
    }

    fn broken_down_of(&self, key: u64) -> Option<(&str, u64, &Breakdown)> {
        let breakdown = self.breakdown.as_deref()?;
        let Keys::Part(drawn) = &self.keys else { return None };
        let (slot, part) = split(key);
        let label = breakdown.names.get(&part).filter(|_| part >= breakdown.from)?;
        Some((label, part_key(slot, *drawn), breakdown))
    }

    fn in_band(&self, part: u32) -> Option<u32> {
        match self.band {
            Some(band) if band.holds(part) => Some(band.strip(part)),
            Some(_) => None,
            None => Some(part),
        }
    }

    fn named_of(&self, key: u64) -> Option<(&'static Named, u64, u64)> {
        let named = self.named?;
        let (slot, part) = split(key);
        let target = u64::from(part.checked_sub(named.from)?);
        let drawn = match &self.keys {
            Keys::Part(drawn) => *drawn,
            Keys::Paired { first, .. } => *first,
            _ => return None,
        };
        Some((named, part_key(slot, drawn), target))
    }

    fn named_label(&self, named: &Named, target: u64, hour: i32) -> String {
        let (name, ..) = match self.labels.tenancy() {
            Some(_) => self.labels.who_at(target, hour),
            None => self.labels.who(target),
        };
        let shown = match name.text() {
            Some(text) => text.as_str().to_owned(),
            None => format!("Slot {target}"),
        };
        format!("{}: {shown}", named.label)
    }

    fn fact_of(&self, key: u64) -> Option<(&'static Fact, Option<u64>, bool)> {
        let (slot, part) = split(key);
        let fact = self.facts.iter().find(|f| f.part == part)?;
        if let Some(world) = self.world {
            return (slot == world).then_some((fact, None, true));
        }
        match &self.keys {
            Keys::Part(drawn) if *drawn != part => Some((fact, Some(part_key(slot, *drawn)), false)),
            Keys::Paired { first, second, .. } if part != *first && part != *second => Some((fact, Some(part_key(slot, *first)), false)),
            Keys::Parts { parts, .. } if parts.drawn.is_empty() => Some((fact, None, true)),
            Keys::Parts { parts, .. } if parts.role(part).is_none() => parts.drawn.first().map(|(drawn, _)| (fact, Some(part_key(slot, *drawn)), true)),
            _ => None,
        }
    }

    fn is_fact(&self, part: u32) -> bool {
        self.facts.iter().any(|f| f.part == part)
    }

    pub fn part(options: &Options, beside: &Beside<'_>, part: u32) -> Lines {
        Lines { keys: Keys::Part(part), ..Lines::of(options, beside) }
    }

    pub fn with_overlay(mut self, overlay: Overlay) -> Lines {
        self.overlay = Some(overlay);
        self
    }

    pub fn paired(options: &Options, beside: &Beside<'_>, first: u32, second: u32, names: &'static Descriptor) -> Lines {
        Lines { keys: Keys::Paired { first, second, names }, ..Lines::of(options, beside) }
    }

    pub fn ranked(options: &Options, beside: &Beside<'_>, drawn: &'static [Drawn], rank: u32) -> Lines {
        Lines { keys: Keys::Ranked { drawn, rank }, ..Lines::of(options, beside) }
    }

    pub fn split(options: &Options, beside: &Beside<'_>, total: u32, names: &'static Descriptor) -> Lines {
        Lines { keys: Keys::Ranked { drawn: &[], rank: total }, family: Some(Arc::new(Family::of(beside, names))), ..Lines::of(options, beside) }
    }

    pub fn parts(options: &Options, beside: &Beside<'_>, parts: &'static Parts) -> Lines {
        Lines { chart: crate::chart::Asked::of(options), ..Lines::parts_of(options.country(COUNTRY.name), beside, parts, false) }
    }

    pub fn each(options: &Options, beside: &Beside<'_>, parts: &'static Parts) -> Lines {
        Lines { chart: crate::chart::Asked::of(options), ..Lines::each_of(options, beside, parts) }
    }

    fn each_of(options: &Options, beside: &Beside<'_>, parts: &'static Parts) -> Lines {
        let chosen = options.countries(COUNTRIES.name);
        if chosen.len() < 2 {
            return Lines::parts_of(chosen.first().map(|tag| &**tag).or(options.country(COUNTRY.name)), beside, parts, true);
        }
        let labels = Labels::of(beside);
        let countries = match (labels.why(), labels.tenancy()) {
            (Some(why), _) => Err(why.clone()),
            (None, None) => Err(NO_HISTORY.into()),
            (None, Some(tenancy)) => {
                let held: Vec<usize> = chosen.iter().flat_map(|tag| tenancy.countries(tag).iter().copied()).collect();
                if held.is_empty() {
                    let tags: Vec<&str> = chosen.iter().map(|tag| &**tag).collect();
                    Err(format!("world.holders holds none of the chosen countries ({}) up to this hour, so their parts cannot be found.", tags.join(", ")).into())
                } else {
                    Ok(held)
                }
            }
        };
        let names = parts.names.labels(beside).unwrap_or_default();
        let family = Self::family_of(beside, parts);
        Lines { labels, chart: crate::chart::Asked::default(), top: None, follow: None, chosen: Vec::new(), keys: Keys::Each { parts, names, countries }, overlay: None, facts: &[], world: None, named: None, family, empty: None, other: None, point: None, band: None, breakdown: None, owner_paint: None }
    }

    fn family_of(beside: &Beside<'_>, parts: &Parts) -> Option<Arc<Family>> {
        match parts.names {
            Names::Family(source) => Some(Arc::new(Family::of(beside, source))),
            Names::Columns(_) | Names::Arted(..) | Names::Painted(..) | Names::Labels(_) | Names::LabelsOr(..) => None,
        }
    }

    fn parts_of(chosen: Option<&str>, beside: &Beside<'_>, parts: &'static Parts, lone: bool) -> Lines {
        let labels = Labels::of(beside);
        let subject = match (chosen, labels.why(), labels.tenancy()) {
            (None, _, _) => Err(crate::not_recorded(UNCHOSEN)),
            (Some(_), Some(why), _) => Err(crate::not_recorded(why)),
            (Some(_), None, None) => Err(crate::not_recorded(NO_HISTORY)),
            (Some(tag), None, Some(tenancy)) => match tenancy.countries(tag) {
                [] => Err(crate::not_recorded(format!("world.holders holds no country {tag} up to this hour, so its parts cannot be found."))),
                &[country] => Ok(Subject { country, slot: crate::labels::qualified(tag).map(|(_, slot)| slot) }),
                _ => Err(crate::common::shared_tag()),
            },
        };
        let names = parts.names.labels(beside).unwrap_or_default();
        let family = Self::family_of(beside, parts);
        Lines { labels, chart: crate::chart::Asked::default(), top: None, follow: None, chosen: Vec::new(), keys: Keys::Parts { parts, names, subject, lone }, overlay: None, facts: &[], world: None, named: None, family, empty: None, other: None, point: None, band: None, breakdown: None, owner_paint: None }
    }

    fn check(&self) -> Result<(), crate::Blocked> {
        match &self.keys {
            Keys::Parts { subject: Err(why), .. } => Err(why.clone()),
            Keys::Each { countries: Err(why), .. } => Err(crate::not_recorded(why)),
            _ => Ok(()),
        }
    }

    fn is_overlay_key(&self, key: u64) -> bool {
        self.overlay.as_ref().is_some_and(|o| o.key == key)
    }

    fn admits(&self, key: u64) -> bool {
        if self.is_overlay_key(key) {
            return true;
        }
        if self.named.is_some_and(|n| split(key).1 >= n.from) {
            return false;
        }
        match &self.keys {
            Keys::Countries => true,
            Keys::Part(part) => split(key).1 == *part,
            Keys::Paired { first, second, .. } => split(key).1 == *first || split(key).1 == *second,
            Keys::Parts { parts, .. } | Keys::Each { parts, .. } => self.in_band(split(key).1).is_some_and(|part| parts.role(part).is_some() && !self.is_fact(part)),
            Keys::Ranked { drawn, rank } => *rank == split(key).1 || drawn.iter().any(|d| d.0 == split(key).1) || self.family_part(split(key).1),
        }
    }

    fn ranking(&self, key: u64) -> u64 {
        match &self.keys {
            Keys::Ranked { rank: part, .. } | Keys::Paired { first: part, .. } => part_key(split(key).0, *part),
            _ => key,
        }
    }

    fn shows(&self, shown: &Shown, key: u64) -> bool {
        shown.contains(self.ranking(key))
    }

    fn drawn_part(&self, part: u32) -> Option<(Role, Option<String>)> {
        match &self.keys {
            Keys::Each { parts, names, .. } => Some((parts.role(part).unwrap_or(Role::Primary), self.part_label(parts, names, part))),
            Keys::Ranked { drawn, rank } => drawn
                .iter()
                .find(|d| d.0 == part)
                .map(|d| (d.1, Some(d.2.to_owned())))
                .or_else(|| (*rank == part).then_some((Role::Primary, None)))
                .or_else(|| self.family_part(part).then(|| (Role::Part, self.family.as_ref().and_then(|f| f.look(part).0.text().map(|t| t.as_str().to_owned()))))),
            Keys::Paired { first, names, .. } if part == *first => Some((Role::Primary, paired_label(names, part))),
            Keys::Paired { second, names, .. } if part == *second => Some((Role::Comparison, paired_label(names, part))),
            _ => None,
        }
    }

    fn widen(&self, id: &Arc<str>) -> Vec<Arc<str>> {
        match &self.keys {
            Keys::Ranked { drawn, rank } => {
                let country = each_of(id).map_or(&**id, |(country, _)| country);
                std::iter::once(*rank).chain(drawn.iter().map(|d| d.0)).map(|part| self.ranked_id(country, part)).collect()
            }
            Keys::Paired { first, second, .. } => {
                let country = each_of(id).map_or(&**id, |(country, _)| country);
                [first, second].iter().map(|part| Arc::from(format!("{country}~part{part}"))).collect()
            }
            _ => vec![Arc::clone(id)],
        }
    }

    fn followed_line(&self, id: &Arc<str>) -> Arc<str> {
        match &self.keys {
            Keys::Ranked { rank: part, .. } => self.ranked_id(id, *part),
            Keys::Paired { first: part, .. } => Arc::from(format!("{id}~part{part}")),
            _ => Arc::clone(id),
        }
    }

    fn ranked_id(&self, country: &str, part: u32) -> Arc<str> {
        let plain = matches!(&self.keys, Keys::Ranked { drawn, rank } if drawn.iter().find(|d| d.0 == part).map_or(*rank == part, |d| d.1 == Role::Primary && d.2.is_empty()));
        if plain { Arc::from(country) } else { Arc::from(format!("{country}~part{part}")) }
    }

    fn key_of(&self, slot: u64) -> u64 {
        match &self.keys {
            Keys::Part(part) | Keys::Paired { first: part, .. } | Keys::Ranked { rank: part, .. } => part_key(slot, *part),
            Keys::Countries | Keys::Parts { .. } | Keys::Each { .. } => slot,
        }
    }

    fn owner(&self, key: u64) -> u64 {
        match &self.keys {
            Keys::Countries => key,
            Keys::Part(_) | Keys::Paired { .. } | Keys::Parts { .. } | Keys::Each { .. } | Keys::Ranked { .. } => split(key).0,
        }
    }

    fn form(&self) -> (Form, bool) {
        match &self.keys {
            Keys::Parts { parts, .. } | Keys::Each { parts, .. } => {
                let form = match (parts.form, self.chart.share) {
                    (Form::Lines, _) | (_, None) => parts.form,
                    (_, Some(true)) => Form::Share,
                    (_, Some(false)) => Form::Stacked,
                };
                (form, parts.area)
            }
            Keys::Countries | Keys::Part(_) | Keys::Paired { .. } | Keys::Ranked { .. } => (Form::Lines, false),
        }
    }

    fn selects(&self) -> bool {
        self.top.is_some() || !self.chosen.is_empty()
    }

    fn ranks(&self) -> bool {
        self.chosen.is_empty() && self.top.is_some() && !matches!(self.keys, Keys::Parts { .. } | Keys::Each { .. })
    }

    fn by_tag(&self, tag: &str) -> Vec<u64> {
        if self.labels.countries_only() {
            return Vec::new();
        }
        self.labels.slots(tag).into_iter().map(|slot| self.key_of(slot)).collect()
    }

    fn top_keys(&self, values: Option<&BTreeMap<u64, i64>>) -> BTreeSet<u64> {
        let top = usize::try_from(self.top.unwrap_or(0)).unwrap_or(usize::MAX);
        let mut ranked: Vec<(Value, u64)> = values
            .into_iter()
            .flatten()
            .filter(|(key, _)| **key != RECORDED && !self.is_overlay_key(**key) && self.admits(**key) && self.ranking(**key) == **key && !self.labels.vacant(self.owner(**key)) && !self.labels.shared(self.owner(**key)))
            .map(|(&key, &value)| (Value::known(Fixed::integer(i128::from(value))), key))
            .collect();
        if !widget_data::value::ranks_zero(Direction::Descending, ranked.iter().map(|(value, _)| value)) {
            ranked.retain(|(value, _)| widget_data::value::holds_place([value]));
        }
        ranked.sort_unstable_by(|a, b| a.0.compare(&b.0, Direction::Descending).then(a.1.cmp(&b.1)));
        ranked.into_iter().take(top).map(|(_, key)| key).collect()
    }

    pub fn shown(&self, values: Option<&BTreeMap<u64, i64>>) -> Option<Shown> {
        if !self.selects() {
            return None;
        }
        let mut requested: BTreeSet<u64> = self.follow.as_deref().map(|tag| self.by_tag(tag)).unwrap_or_default().into_iter().collect();
        if let Some(overlay) = &self.overlay {
            requested.insert(overlay.key);
        }
        if !self.chosen.is_empty() {
            requested.extend(self.chosen.iter().flat_map(|tag| self.by_tag(tag)));
            return Some(Shown { requested, ranked: BTreeSet::new() });
        }
        Some(Shown { requested, ranked: self.top_keys(values) })
    }

    fn country_ids(&self, tenancy: &Tenancy, tag: &str) -> Vec<Arc<str>> {
        tenancy.countries(tag).iter().map(|&c| Arc::clone(tenancy.id(c))).collect()
    }

    fn attribute(&self, key: u64, from: i32, to: i32, out: &mut dyn FnMut(Arc<str>, i32, i32)) {
        if let Some(overlay) = self.overlay.as_ref().filter(|o| o.key == key) {
            out(Arc::clone(&overlay.id), from, to);
            return;
        }
        let Some(tenancy) = self.labels.tenancy() else {
            out(Arc::from(line_key(key)), from, to);
            return;
        };
        let owner = self.owner(key);
        match &self.keys {
            Keys::Countries | Keys::Part(_) => {
                for (a, z, held) in tenancy.timeline(owner, from, to) {
                    let id = match held {
                        Holding::One(country) => Arc::clone(tenancy.id(country)),
                        Holding::Many => Arc::from(line_key(key)),
                        Holding::Nobody => continue,
                    };
                    out(id, a, z);
                }
            }
            Keys::Ranked { .. } | Keys::Paired { .. } => {
                let part = split(key).1;
                for (a, z, held) in tenancy.timeline(owner, from, to) {
                    let id = match held {
                        Holding::One(country) => self.ranked_id(tenancy.id(country), part),
                        Holding::Many => Arc::from(line_key(key)),
                        Holding::Nobody => continue,
                    };
                    out(id, a, z);
                }
            }
            Keys::Parts { names, subject, .. } => {
                let Ok(subject) = subject else { return };
                if subject.slot.is_some_and(|slot| slot != owner) {
                    return;
                }
                let Some(part) = self.in_band(split(key).1) else { return };
                for (a, z, held) in tenancy.timeline(owner, from, to) {
                    if held != Holding::One(subject.country) {
                        continue;
                    }
                    match names.tenancy() {
                        Some(named) => {
                            for (pa, pz, by) in named.timeline(u64::from(part), a, z) {
                                let id = match by {
                                    Holding::One(country) => Arc::from(format!("part{part}@{}", named.id(country))),
                                    Holding::Nobody | Holding::Many => Arc::from(format!("part{part}")),
                                };
                                out(id, pa, pz);
                            }
                        }
                        None => out(Arc::from(format!("part{part}")), a, z),
                    }
                }
            }
            Keys::Each { countries, .. } => {
                let Ok(countries) = countries else { return };
                let part = split(key).1;
                for (a, z, held) in tenancy.timeline(owner, from, to) {
                    if let Holding::One(country) = held
                        && countries.contains(&country)
                    {
                        out(Arc::from(format!("{}~part{part}", tenancy.id(country))), a, z);
                    }
                }
            }
        }
    }

    fn rank(&self, id: &Arc<str>) -> Rank {
        if self.overlay.as_ref().is_some_and(|o| &o.id == id) {
            return (u64::MAX, 2, 0, Arc::clone(id));
        }
        if let Ok(key) = id.parse::<u64>() {
            return (self.owner(key), 0, key, Arc::clone(id));
        }
        if let (Some((country, part)), Keys::Each { .. } | Keys::Ranked { .. } | Keys::Paired { .. }) = (each_of(id), &self.keys) {
            let seed = self.labels.tenancy().and_then(|t| t.country(country).map(|c| t.seed(c))).unwrap_or(u64::MAX);
            let later = u64::from(self.part_look(part).is_some()) << 32;
            return (seed, 1, later | u64::from(part), Arc::clone(id));
        }
        if let Some((part, country)) = part_of(id) {
            let painted = match &self.keys {
                Keys::Parts { parts: Parts { names: Names::Painted(_, paints), .. }, .. } => paints.iter().position(|(p, _)| *p == part).map(|at| at as u64),
                _ => None,
            };
            let order = self.family.as_ref().map_or_else(|| painted.unwrap_or(u64::from(part)), |family| family.order(part));
            return (order, u8::from(country.is_some()), u64::from(part), Arc::clone(id));
        }
        let seed = self.labels.tenancy().and_then(|t| t.country(id).map(|c| t.seed(c))).unwrap_or(u64::MAX);
        (seed, 1, 0, Arc::clone(id))
    }

    fn plan(&self, keys: &[u64], first: i32, hour: i32, values: Option<&BTreeMap<u64, i64>>) -> Plan {
        let mut segs: BTreeMap<Arc<str>, Vec<(u64, i32, i32)>> = BTreeMap::new();
        let Some(tenancy) = self.labels.tenancy() else {
            let shown = self.shown(values);
            let mut other = Vec::new();
            for &key in keys {
                if shown.as_ref().is_none_or(|shown| (self.is_overlay_key(key) && shown.contains(key)) || self.shows(shown, key)) {
                    let id = self.overlay.as_ref().filter(|o| o.key == key).map_or_else(|| Arc::from(line_key(key)), |o| Arc::clone(&o.id));
                    segs.entry(id).or_default().push((key, first, hour));
                } else if self.sums_other() && !self.is_overlay_key(key) {
                    other.push((key, first, hour));
                }
            }
            let mut lines: Vec<Planned> = segs.into_iter().map(|(id, segs)| Planned { rank: self.rank(&id), id, segs }).collect();
            lines.sort_by(|a, b| a.rank.cmp(&b.rank));
            let follow = match self.follow.as_deref().map(|tag| self.by_tag(tag)).as_deref() {
                Some([one]) if lines.iter().any(|l| l.segs.iter().any(|(key, ..)| key == one)) => Some(Arc::from(line_key(*one))),
                _ => None,
            };
            return Plan { lines, follow, unattributed: Vec::new(), other };
        };
        let mut from_key: BTreeMap<u64, BTreeSet<Arc<str>>> = BTreeMap::new();
        for &key in keys {
            self.attribute(key, first, hour, &mut |id, a, z| {
                from_key.entry(key).or_default().insert(Arc::clone(&id));
                segs.entry(id).or_default().push((key, a, z));
            });
        }
        let (shared, mut segs): (BTreeMap<Arc<str>, Vec<(u64, i32, i32)>>, BTreeMap<Arc<str>, Vec<(u64, i32, i32)>>) = segs.into_iter().partition(|(id, _)| id.parse::<u64>().is_ok());
        let mut unattributed: Vec<(u64, i32, i32)> = shared.into_values().flatten().collect();
        unattributed.sort_by_key(|&(key, a, _)| (a, key));
        let followed: Vec<Arc<str>> = self.follow.as_deref().map(|tag| self.country_ids(tenancy, tag)).unwrap_or_default();
        let allowed: Option<BTreeSet<Arc<str>>> = if matches!(self.keys, Keys::Parts { .. } | Keys::Each { .. }) {
            None
        } else if !self.chosen.is_empty() {
            Some(self.chosen.iter().flat_map(|tag| self.country_ids(tenancy, tag)).chain(followed.iter().cloned()).flat_map(|id| self.widen(&id)).chain(self.overlay.iter().map(|o| Arc::clone(&o.id))).collect())
        } else if self.top.is_some() {
            Some(self.top_keys(values).iter().flat_map(|key| from_key.get(key).into_iter().flatten().cloned()).chain(followed.iter().cloned()).flat_map(|id| self.widen(&id)).chain(self.overlay.iter().map(|o| Arc::clone(&o.id))).collect())
        } else {
            None
        };
        let mut other: Vec<(u64, i32, i32)> = Vec::new();
        if let Some(allowed) = &allowed {
            let (kept, dropped): (BTreeMap<Arc<str>, Vec<(u64, i32, i32)>>, BTreeMap<Arc<str>, Vec<(u64, i32, i32)>>) = segs.into_iter().partition(|(id, _)| self.allows(allowed, id));
            segs = kept;
            if self.sums_other() {
                other = dropped.into_values().flatten().collect();
                other.sort_by_key(|&(key, a, _)| (a, key));
            }
        }
        let mut lines: Vec<Planned> = segs
            .into_iter()
            .map(|(id, mut segs)| {
                segs.sort_by_key(|&(key, a, _)| (a, key));
                Planned { rank: self.rank(&id), id, segs }
            })
            .collect();
        self.by_size(&mut lines, values);
        lines.sort_by(|a, b| a.rank.cmp(&b.rank));
        let follow = match followed.as_slice() {
            [one] => Some(self.followed_line(one)).filter(|one| lines.iter().any(|l| &l.id == one)),
            _ => None,
        };
        Plan { lines, follow, unattributed, other }
    }

    fn by_size(&self, lines: &mut [Planned], values: Option<&BTreeMap<u64, i64>>) {
        if !matches!(self.keys, Keys::Ranked { .. }) || self.family.is_none() {
            return;
        }
        let mut sizes: BTreeMap<u32, i128> = BTreeMap::new();
        for line in lines.iter() {
            let Some((_, part)) = each_of(&line.id).filter(|&(_, part)| self.family_part(part)) else { continue };
            let size = line.segs.last().and_then(|(key, ..)| values?.get(key)).map_or(0, |&value| i128::from(value));
            *sizes.entry(part).or_default() += size;
        }
        let mut order: Vec<(i128, u32)> = sizes.into_iter().map(|(part, size)| (size, part)).collect();
        order.sort_by(|a, b| (a.1 == dataset::parts::UNSPLIT).cmp(&(b.1 == dataset::parts::UNSPLIT)).then(b.0.cmp(&a.0)).then(a.1.cmp(&b.1)));
        let at: HashMap<u32, u64> = order.into_iter().enumerate().map(|(at, (_, part))| (part, at as u64)).collect();
        for line in lines.iter_mut() {
            if let Some(&at) = each_of(&line.id).and_then(|(_, part)| at.get(&part)) {
                line.rank.2 = (1 << 32) | at;
            }
        }
    }

    fn paints_of(&self, planned: &[Planned]) -> Vec<Paint> {
        let mut colours: Vec<Paint> = planned.iter().map(|line| slot_of(line.rank.0)).collect();
        for (line, colour) in planned.iter().zip(colours.iter_mut()) {
            match each_of(&line.id) {
                Some((_, dataset::parts::UNSPLIT)) if self.family.is_some() => *colour = dataset::army::UNORDERED,
                Some((_, part)) if self.family_part(part) => *colour = Paint::Series(u8::try_from(line.rank.2 & u64::from(u32::MAX)).unwrap_or(u8::MAX)),
                _ => {}
            }
        }
        colours
    }

    fn line_at(&self, key: u64, hour: i32) -> Option<Arc<str>> {
        let mut found = None;
        self.attribute(key, hour, hour, &mut |id, _, _| found = Some(id));
        found
    }

    fn look(&self, id: &str) -> (TextValue, Option<Paint>, Option<Art>, Role) {
        if let Some(overlay) = self.overlay.as_ref().filter(|o| &*o.id == id) {
            return (TextValue::from_option(Some(overlay.name), reason(NO_NAME)), Some(overlay.paint), None, overlay.role);
        }
        if let Ok(key) = id.parse::<u64>() {
            let name = match (self.labels.tenancy(), self.labels.countries_only(), self.labels.why()) {
                (Some(_), _, _) => TextValue::NotRecorded(reason(NOBODY)),
                (None, true, None) => TextValue::NotRecorded(reason(NO_HISTORY)),
                (None, _, _) => {
                    if let Some((name, paint)) = self.part_look(split(key).1) {
                        return (name, paint, None, Role::Part);
                    }
                    let (name, paint, art) = self.labels.who(self.owner(key));
                    let paint = paint.or_else(|| self.owner_paint.map(|of| of(self.owner(key))));
                    return match self.drawn_part(split(key).1).filter(|_| matches!(self.keys, Keys::Ranked { .. } | Keys::Paired { .. })) {
                        Some((role, label)) => (joined(name, label.as_deref()), paint, art, role),
                        None => (name, paint, art, Role::Primary),
                    };
                }
            };
            return (name, None, None, Role::Primary);
        }
        if let Some((_, part)) = each_of(id)
            && let Some((name, paint)) = self.part_look(part)
        {
            return (name, paint, None, Role::Part);
        }
        if let Some((country, part)) = each_of(id)
            && let Some((role, label)) = self.drawn_part(part)
        {
            return match self.labels.tenancy().and_then(|t| t.country(country)) {
                Some(country) => {
                    let (name, paint, art) = self.labels.country_who(country);
                    (joined(name, label.as_deref()), paint, art, role)
                }
                None => (TextValue::NotRecorded(reason(NOBODY)), None, None, role),
            };
        }
        if let (Some((part, country)), Keys::Parts { parts, names, lone, .. }) = (part_of(id), &self.keys) {
            let role = match parts.role(part).unwrap_or(Role::Primary) {
                Role::Comparison if *lone => Role::Primary,
                role => role,
            };
            if let Some(country) = country.and_then(|c| names.tenancy().and_then(|t| t.country(c))) {
                let (name, paint, art) = names.country_who(country);
                return (name, paint, art, role);
            }
            return match parts.names {
                Names::Labels(_) | Names::LabelsOr(..) if names.tenancy().is_some() => (TextValue::NotRecorded(reason(NOBODY)), None, None, role),
                Names::Labels(_) | Names::LabelsOr(..) => {
                    let (name, paint, art) = names.who(u64::from(part));
                    (name, paint, art, role)
                }
                Names::Family(_) => {
                    let (name, paint) = self.family.as_ref().map_or_else(|| (TextValue::NotRecorded(reason(NO_NAME)), None), |family| family.look(part));
                    (name, paint, None, role)
                }
                Names::Columns(descriptor) | Names::Arted(descriptor, _) | Names::Painted(descriptor, _) => {
                    let column = descriptor.columns.get(usize::try_from(part).unwrap_or(usize::MAX));
                    let name = match column {
                        Some(column) => TextValue::from_option(Some(column.label), reason(NO_NAME)),
                        None => TextValue::NotRecorded(reason(&format!("{} names no part {part}.", descriptor.name))),
                    };
                    let art = match (parts.names, column) {
                        (Names::Arted(_, sprites), Some(column)) => sprites.get(usize::try_from(part).unwrap_or(usize::MAX)).map(|sprite| dataset::art::sprite(sprite, column.label)),
                        _ => None,
                    };
                    (name, painted(parts.names, part), art, role)
                }
            };
        }
        match self.labels.tenancy().and_then(|t| t.country(id)) {
            Some(country) => {
                let (name, paint, art) = self.labels.country_who(country);
                (name, paint, art, Role::Primary)
            }
            None => (TextValue::NotRecorded(reason(NOBODY)), None, None, Role::Primary),
        }
    }

    fn part_label(&self, parts: &Parts, names: &Labels, part: u32) -> Option<String> {
        match parts.names {
            Names::Columns(descriptor) | Names::Arted(descriptor, _) | Names::Painted(descriptor, _) => descriptor.columns.get(usize::try_from(part).unwrap_or(usize::MAX)).map(|c| if c.label.is_empty() { c.key.to_owned() } else { c.label.to_owned() }),
            Names::Labels(_) | Names::LabelsOr(..) => names.who(u64::from(part)).0.text().map(|t| t.as_str().to_owned()),
            Names::Family(_) => self.family.as_ref().and_then(|family| family.look(part).0.text().map(|t| t.as_str().to_owned())),
        }
    }

    fn who(&self, id: &str, fallback: Paint) -> Who {
        let (name, paint, art, role) = self.look(id);
        let who = match paint {
            Some(paint) => Who::new(name, paint),
            None => Who::new(name, fallback),
        }
        .role(role);
        match art {
            Some(art) => who.art(art),
            None => who,
        }
    }
}

const NOT_SERIES: &str = "This chart reads a series window, and its source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";
pub const VARIES: &str = "The recording gives more than one reason in these hours; a finer read shows each.";

fn stacked_sum(parts: &[(Summary, (i64, i64))]) -> (Summary, (i64, i64)) {
    let valued: Vec<&(Summary, (i64, i64))> = parts.iter().filter(|(sum, _)| !(sum.is_absent() && !sum.has_value())).collect();
    if valued.iter().any(|(sum, _)| !sum.has_value()) {
        return (Summary { flags: flag::MISSING | BREAKS, ..Summary::EMPTY }, (0, 0));
    }
    if valued.is_empty() {
        return (parts.first().map_or(Summary::EMPTY, |(sum, _)| *sum), (0, 0));
    }
    let exact = valued.iter().all(|(sum, _)| sum.is_exact() && !sum.is_partial());
    let breaks = valued.iter().fold(0, |flags, (sum, _)| flags | (sum.flags & BREAKS));
    let total = |f: fn(&Summary) -> f32| valued.iter().map(|(sum, _)| f(sum)).sum::<f32>();
    let (first, last, min, max) = (total(|s| s.first), total(|s| s.last), total(Summary::drawn_min), total(Summary::drawn_max));
    let flags = flag::VALUE | breaks | if exact { flag::EXACT } else { flag::PARTIAL };
    let sum = if exact { Summary { first, last, min, max, flags, ..Summary::EMPTY } } else { Summary { first, last, partial_min: min, partial_max: max, flags, ..Summary::EMPTY } };
    let extent = valued.iter().fold((0i64, 0i64), |(lo, hi), (_, (a, z))| (lo.saturating_add(*a), hi.saturating_add(*z)));
    (sum, if exact { extent } else { (0, 0) })
}

pub fn line_key(key: u64) -> String {
    key.to_string()
}

fn reason(text: &str) -> widget_data::Reason {
    dataset::rows::reason(if text.trim().is_empty() { UNREASONED } else { text })
}

fn said(why: &Arc<str>) -> Arc<str> {
    if why.trim().is_empty() { Arc::from(UNREASONED) } else { Arc::clone(why) }
}

const UNSCALED: &str = "The stored value does not fit the chart's number at this scale.";

pub fn value(look: &Look, held: &Held) -> Value {
    value_scaled(look, Scale::Decimal(look.decimals), held)
}

pub fn value_scaled(look: &Look, scale: Scale, held: &Held) -> Value {
    match held {
        Held::Value(v) => scale.fixed(*v).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
        Held::AtLeast(v, why) => scale.fixed(*v).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), |f| Value::partial(f, reason(why), Bound::AtLeast)),
        Held::Missing(why) => Value::NotRecorded(reason(why)),
        Held::Dark(dark) => Value::NotRecorded(reason(dark.reason())),
        Held::Absent => Value::NotApplicable(reason(look.absent)),
    }
}

const BREAKS: u8 = flag::BREAK_BEFORE | flag::BREAK_AFTER;

fn dark_only(sum: &Summary) -> bool {
    sum.flags & flag::VALUE == 0 && sum.flags & flag::MISSING != 0
}

fn explained(dark: &Dark) -> (Darkness, Arc<str>) {
    let kind = match dark {
        Dark::Gap(_) => Darkness::Gap,
        Dark::Blind(_) => Darkness::Blind,
    };
    (kind, said(dark.reason()))
}

fn band_of(coverage: &Bucket) -> (Darkness, Arc<str>) {
    let varies = (Darkness::Varies, Arc::from(VARIES));
    if coverage.sum.varied() {
        return varies;
    }
    let Some(first) = coverage.dark.as_ref().map(explained) else { return varies };
    match &coverage.end {
        Held::Dark(end) if explained(end) != first => varies,
        _ => first,
    }
}

fn held(own: Option<&Bucket>, scale: Scale) -> Summary {
    own.map_or(Summary { flags: flag::ABSENT | BREAKS, ..Summary::EMPTY }, |b| b.sum.summary_at(scale))
}

fn partly(coverage: Option<&Bucket>) -> bool {
    coverage.is_some_and(|c| c.sum.flags & flag::VALUE != 0 && c.sum.flags & flag::MISSING != 0)
}

#[derive(Clone, Debug)]
struct Cover {
    dark: Option<(Darkness, Arc<str>)>,
    partly: bool,
}

type Summed = (Summary, (i64, i64));

#[derive(Debug)]
struct Cells<T> {
    base: i64,
    cells: Vec<Option<T>>,
}

impl<T> Default for Cells<T> {
    fn default() -> Self {
        Cells { base: 0, cells: Vec::new() }
    }
}

impl<T: Clone> Cells<T> {
    fn get(&mut self, at: i64, filled: &mut u64, fill: impl FnOnce() -> T) -> T {
        if self.cells.is_empty() {
            self.base = at;
        } else if at < self.base {
            let mut grown: Vec<Option<T>> = Vec::with_capacity(self.cells.len());
            grown.resize_with(usize::try_from(self.base - at).unwrap_or(0), || None);
            grown.append(&mut self.cells);
            self.cells = grown;
            self.base = at;
        }
        let index = usize::try_from(at - self.base).unwrap_or(0);
        if index >= self.cells.len() {
            self.cells.resize_with(index + 1, || None);
        }
        if let Some(cell) = &self.cells[index] {
            return cell.clone();
        }
        *filled += 1;
        let cell = fill();
        self.cells[index] = Some(cell.clone());
        cell
    }

    fn has_range(&self, start: i64, end: i64) -> bool {
        if start >= end {
            return true;
        }
        if self.cells.is_empty() || start < self.base {
            return false;
        }
        let lo = usize::try_from(start - self.base).unwrap_or(usize::MAX);
        let hi = usize::try_from(end - self.base).unwrap_or(usize::MAX);
        hi <= self.cells.len() && self.cells[lo..hi].iter().all(Option::is_some)
    }

    fn keep(&mut self, buckets: &Range<i64>) {
        let end = usize::try_from(buckets.end.saturating_sub(self.base)).unwrap_or(0).min(self.cells.len());
        self.cells.truncate(end);
        let start = usize::try_from(buckets.start.saturating_sub(self.base)).unwrap_or(0).min(self.cells.len());
        self.cells.drain(..start);
        self.base = self.base.saturating_add(i64::try_from(start).unwrap_or(i64::MAX));
    }
}

const MAX_KEPT_LINES: usize = 128;

#[derive(Debug, Default)]
struct Columns {
    cover: Cells<Cover>,
    lines: HashMap<(u64, Scale), (u64, Cells<Summed>)>,
    tick: u64,
}

#[derive(Debug, Default)]
pub struct Kept {
    columns: Mutex<Columns>,
    visits: AtomicU64,
    projected: AtomicU64,
}

impl Kept {
    pub fn saw(&self, _bucket: i64, _buckets: &BTreeMap<u64, Bucket>) {}

    pub fn keep(&self, buckets: Range<i64>) {
        let mut columns = self.lock();
        columns.cover.keep(&buckets);
        columns.lines.retain(|_, (_, cells)| {
            cells.keep(&buckets);
            !cells.cells.is_empty()
        });
    }

    pub fn clear(&self) {
        let mut columns = self.lock();
        columns.cover = Cells::default();
        columns.lines.clear();
        columns.lines.shrink_to_fit();
    }

    pub fn held(&self) -> usize {
        let columns = self.lock();
        columns.cover.cells.len() + columns.lines.values().map(|(_, cells)| cells.cells.len()).sum::<usize>()
    }

    pub fn bytes(&self) -> usize {
        let columns = self.lock();
        let cover = columns.cover.cells.capacity() * std::mem::size_of::<Option<Cover>>();
        let lines = columns.lines.capacity() * (std::mem::size_of::<((u64, Scale), (u64, Cells<Summed>))>() + 8)
            + columns.lines.values().map(|(_, cells)| cells.cells.capacity() * std::mem::size_of::<Option<Summed>>()).sum::<usize>();
        cover + lines
    }

    pub fn tally(&self) -> (u64, u64) {
        (self.visits.load(Ordering::Relaxed), self.projected.load(Ordering::Relaxed))
    }

    pub(crate) fn count(&self, rows: u64) {
        self.visits.fetch_add(1, Ordering::Relaxed);
        self.projected.fetch_add(rows, Ordering::Relaxed);
    }

    fn lock(&self) -> MutexGuard<'_, Columns> {
        self.columns.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Closed<'a> {
    read: &'a Read,
    scale: Scale,
    kept: Option<(&'a Kept, MutexGuard<'a, Columns>)>,
    filled: u64,
}

impl<'a> Closed<'a> {
    fn of(read: &'a Read, scale: Scale, kept: Option<&'a Kept>) -> Closed<'a> {
        Closed { read, scale, kept: kept.map(|kept| (kept, kept.lock())), filled: 0 }
    }

    fn stored(&self, entered: &[u64]) -> BTreeSet<u64> {
        let mut stored: BTreeSet<u64> = entered.iter().copied().collect();
        self.read.closed.keys_in(&mut stored);
        stored.remove(&RECORDED);
        stored
    }

    fn prime_keys(&mut self, keys: &[u64]) {
        let Some((_, columns)) = &mut self.kept else { return };
        if keys.is_empty() || keys.len() > MAX_KEPT_LINES {
            return;
        }
        let (read, scale) = (self.read, self.scale);
        let mut missing_keys = Vec::with_capacity(keys.len());
        read.closed.for_each_slice(|base, chunk, skip, take| {
            let start = read.first + base as i64;
            let end = start + i64::from(take);
            missing_keys.clear();
            for &key in keys {
                let cached = columns.lines.get(&(key, scale)).is_some_and(|(_, cells)| cells.has_range(start, end));
                if !cached {
                    missing_keys.push(key);
                }
            }
            if missing_keys.is_empty() {
                return;
            }
            columns.tick = columns.tick.wrapping_add(1);
            let tick = columns.tick;
            for &key in &missing_keys {
                if !columns.lines.contains_key(&(key, scale)) && columns.lines.len() >= MAX_KEPT_LINES {
                    if let Some(oldest) = columns.lines.iter().min_by_key(|(_, (used, _))| *used).map(|(k, _)| *k) {
                        columns.lines.remove(&oldest);
                    }
                }
                let entry = columns.lines.entry((key, scale)).or_insert_with(|| (tick, Cells::default()));
                entry.0 = tick;
            }
            chunk.sums_for_keys(&missing_keys, skip, take, |key, rel, own| {
                let at = start + i64::from(rel);
                if let Some((_, cells)) = columns.lines.get_mut(&(key, scale)) {
                    cells.get(at, &mut self.filled, || {
                        (own.map_or(Summary { flags: flag::ABSENT | BREAKS, ..Summary::EMPTY }, |s| s.summary_at(scale)), own.map_or((0, 0), |s| s.extent()))
                    });
                }
            });
        });
    }

    fn summed(&mut self, i: usize, key: u64) -> Summed {
        let (read, scale, at) = (self.read, self.scale, self.read.first + i as i64);
        let fill = || {
            let own = read.closed.sum_at(i, key);
            (own.map_or(Summary { flags: flag::ABSENT | BREAKS, ..Summary::EMPTY }, |s| s.summary_at(scale)), own.map_or((0, 0), |s| s.extent()))
        };
        match &mut self.kept {
            Some((_, columns)) => {
                columns.tick = columns.tick.wrapping_add(1);
                let tick = columns.tick;
                if !columns.lines.contains_key(&(key, scale)) && columns.lines.len() >= MAX_KEPT_LINES {
                    if let Some(oldest) = columns.lines.iter().min_by_key(|(_, (used, _))| *used).map(|(k, _)| *k) {
                        columns.lines.remove(&oldest);
                    }
                }
                let entry = columns.lines.entry((key, scale)).or_insert_with(|| (tick, Cells::default()));
                entry.0 = tick;
                entry.1.get(at, &mut self.filled, fill)
            }
            None => fill(),
        }
    }

    fn cover(&mut self, i: usize) -> Cover {
        let (read, at) = (self.read, self.read.first + i as i64);
        let fill = || {
            let recorded = read.closed.recorded_at(i);
            Cover { dark: recorded.filter(|b| dark_only(&b.sum.summary())).map(band_of), partly: partly(recorded) }
        };
        match &mut self.kept {
            Some((_, columns)) => columns.cover.get(at, &mut self.filled, fill),
            None => fill(),
        }
    }
}

impl Drop for Closed<'_> {
    fn drop(&mut self) {
        if let Some((kept, _)) = &self.kept {
            kept.count(self.filled);
        }
    }
}

fn read_of(slice: &Slice) -> Result<&Read, String> {
    match &slice.window.base {
        Base::Series(read) => Ok(read),
        Base::History { .. } | Base::Log(_) => Err(NOT_SERIES.to_owned()),
    }
}

pub fn origin(read: &Read) -> i32 {
    i32::try_from(bucket_start(read.first, read.shift)).unwrap_or(i32::MIN)
}

fn edge(read: &Read) -> i32 {
    i32::try_from(bucket_start(read.first + read.closed.len() as i64, read.shift)).unwrap_or(i32::MAX)
}

type Band = (i32, Option<i32>, Darkness, Arc<str>);

fn coverage_changes(bands: &mut Vec<Band>, hour: i32, held: &Held) {
    let open = bands.last_mut().filter(|g| g.1.is_none());
    let now = match held {
        Held::Dark(dark) => Some(explained(dark)),
        Held::Missing(_) | Held::Value(_) | Held::AtLeast(..) | Held::Absent => None,
    };
    match (now, open) {
        (Some((kind, why)), None) => bands.push((hour, None, kind, why)),
        (Some((kind, why)), Some(g)) if g.2 == kind && g.3 == why => {}
        (Some((kind, why)), Some(g)) if g.0 == hour => (g.2, g.3) = (kind, why),
        (Some((kind, why)), Some(g)) => {
            g.1 = Some(hour - 1);
            bands.push((hour, None, kind, why));
        }
        (None, Some(g)) if g.0 == hour => {
            bands.pop();
        }
        (None, Some(g)) => g.1 = Some(hour - 1),
        (None, None) => {}
    }
}

pub fn gaps(read: &Read, first: i32, gains: &[(i32, Gain)]) -> Vec<Band> {
    let recorded: Vec<(i32, Held)> = gains
        .iter()
        .filter_map(|(_, gain)| match gain {
            Gain::Series(chart_read::Gain::Hour { hour, changes }) => changes.iter().find(|(k, _)| *k == RECORDED).map(|(_, held)| (*hour, held.clone())),
            Gain::Series(chart_read::Gain::Closed { .. }) | Gain::History { .. } | Gain::Log { .. } => None,
        })
        .collect();
    banded(&mut Closed::of(read, Scale::default(), None), first, &recorded)
}

fn banded(closed: &mut Closed<'_>, first: i32, recorded: &[(i32, Held)]) -> Vec<Band> {
    let read = closed.read;
    let mut out: Vec<Band> = Vec::new();
    let span = |i: usize| {
        let at = read.first + i as i64;
        (i32::try_from(bucket_start(at, read.shift)).unwrap_or(i32::MIN).max(first), i32::try_from(bucket_start(at + 1, read.shift) - 1).unwrap_or(i32::MAX))
    };
    for i in 0..read.closed.len() {
        let Some((kind, why)) = closed.cover(i).dark else { continue };
        let (first, last) = span(i);
        match out.last_mut() {
            Some((_, Some(end), k, r)) if *end + 1 == first && *k == kind && *r == why => *end = last,
            _ => out.push((first, Some(last), kind, why)),
        }
    }
    let at = edge(read).max(first);
    if let Some(Held::Dark(dark)) = read.entered.get(&RECORDED) {
        let (kind, why) = explained(dark);
        match out.last_mut() {
            Some((_, end @ Some(_), k, r)) if end.is_some_and(|e| e + 1 == at) && *k == kind && *r == why => *end = None,
            _ => out.push((at, None, kind, why)),
        }
    }
    for (hour, held) in recorded {
        coverage_changes(&mut out, *hour, held);
    }
    out
}

fn held_at(all: &[(i32, Value)], hour: i32) -> Option<Value> {
    all.iter().take_while(|(at, _)| *at <= hour).last().map(|(_, v)| v.clone())
}

fn stint(readings: &mut Vec<(i32, Value)>, all: &[(i32, Value)], from: i32, to: i32, carried: bool) {
    if !carried && let Some(value) = held_at(all, from) {
        readings.push((from, value));
    }
    readings.extend(all.iter().filter(|(at, _)| *at > from && *at <= to).cloned());
}

fn settled(mut readings: Vec<(i32, Value)>) -> Vec<(i32, Value)> {
    readings.sort_by_key(|(at, _)| *at);
    let mut out: Vec<(i32, Value)> = Vec::with_capacity(readings.len());
    for (at, value) in readings {
        match out.last_mut() {
            Some(last) if last.0 == at => last.1 = value,
            _ => out.push((at, value)),
        }
    }
    out
}

struct Window<'a, 'c> {
    look: &'a Look,
    scale: Scale,
    read: &'a Read,
    changed: &'a dyn Fn(u64) -> Vec<(i32, Value)>,
    hourly: Option<&'a BTreeMap<u64, Vec<(i32, Held)>>>,
    stored: &'a BTreeSet<u64>,
    first: i32,
    hour: i32,
    closed: &'a mut Closed<'c>,
}

impl Window<'_, '_> {
    fn readings_of(&self, key: u64) -> Vec<(i32, Value)> {
        let (look, scale, read) = (self.look, self.scale, self.read);
        let mut all: Vec<(i32, Value)> = match self.hourly.filter(|_| !read.closed.is_empty()) {
            Some(hourly) => hourly.get(&key).map(|h| h.iter().map(|(at, held)| (*at, value_scaled(look, scale, held))).collect()).unwrap_or_default(),
            None => read.entered.get(&key).map(|held| (edge(read) - 1, value_scaled(look, scale, held))).into_iter().collect(),
        };
        all.extend((self.changed)(key));
        all
    }

    fn summed(&mut self, b: &mut TimeChartBuilder, key: &str, who: Who, segs: &[(u64, i32, i32)]) {
        let absent = value_scaled(self.look, self.scale, &Held::Absent);
        let pieces: Vec<(i32, i32, Vec<(i32, Value)>)> = segs.iter().map(|&(key, a, z)| (a, z, self.readings_of(key))).collect();
        let mut hours: BTreeSet<i32> = BTreeSet::new();
        for (a, z, all) in &pieces {
            hours.insert((*a).max(self.first));
            hours.extend(all.iter().map(|(at, _)| *at).filter(|at| at > a && at <= z));
            hours.insert(z.saturating_add(1));
        }
        let readings: Vec<(i32, Value)> = hours
            .into_iter()
            .filter(|&h| h <= self.hour)
            .map(|h| {
                let held: Vec<Value> = pieces.iter().filter(|(a, z, _)| *a <= h && h <= *z).filter_map(|(_, _, all)| held_at(all, h)).collect();
                let value = if held.is_empty() { absent.clone() } else { Value::sum(held.iter()).unwrap_or_else(|_| Value::NotRecorded(reason(UNSUMMED))) };
                (h, value)
            })
            .collect();
        let overlap = segs.windows(2).any(|w| w[1].1 <= w[0].2);
        let use_closed = !self.read.closed.is_empty() && self.hourly.is_none();
        if use_closed && segs.len() > 1 {
            let (bucketed, precomputed) = self.summed_closed_group(segs, overlap);
            let values: Vec<Value> = readings.iter().map(|(_, v)| v.clone()).collect();
            if !bucketed && !real(&values) {
                return;
            }
            if overlap && bucketed {
                let (sums, extremes) = precomputed.expect("overlap precomputed sums");
                self.finish_summed_window(b, key, who, segs, readings, sums, extremes);
            } else if overlap {
                b.line(key, who).readings(settled(readings));
            } else {
                self.line(b, key, who, segs);
            }
            return;
        }
        let bucketed = use_closed && segs.iter().any(|&(key, ..)| (0..self.read.closed.len()).any(|i| self.closed.summed(i, key).1 != (0, 0)));
        let values: Vec<Value> = readings.iter().map(|(_, v)| v.clone()).collect();
        if !bucketed && !real(&values) {
            return;
        }
        if overlap && bucketed {
            self.summed_window(b, key, who, segs, readings);
        } else if overlap {
            b.line(key, who).readings(settled(readings));
        } else {
            self.line(b, key, who, segs);
        }
    }

    fn summed_closed_group(&self, segs: &[(u64, i32, i32)], build_window: bool) -> (bool, Option<(Vec<Summary>, Vec<(i64, i64)>)>) {
        #[derive(Clone, Copy)]
        struct Acc {
            any_part: bool,
            first_part: Summary,
            missing: bool,
            valued: usize,
            exact: bool,
            breaks: u8,
            first: f32,
            last: f32,
            min: f32,
            max: f32,
            extent: (i64, i64),
        }
        impl Default for Acc {
            fn default() -> Self {
                Self {
                    any_part: false,
                    first_part: Summary::EMPTY,
                    missing: false,
                    valued: 0,
                    exact: true,
                    breaks: 0,
                    first: 0.0,
                    last: 0.0,
                    min: 0.0,
                    max: 0.0,
                    extent: (0, 0),
                }
            }
        }
        let (scale, read, first) = (self.scale, self.read, self.first);
        let shift = read.shift;
        let len = read.closed.len();
        let bounds: Vec<(i32, i32)> = (0..len)
            .map(|i| {
                let at = read.first + i as i64;
                (
                    i32::try_from(bucket_start(at, shift)).unwrap_or(i32::MIN).max(first),
                    i32::try_from(bucket_start(at + 1, shift) - 1).unwrap_or(i32::MAX),
                )
            })
            .collect();
        let mut by_key: HashMap<u64, Vec<(i32, i32)>> = HashMap::new();
        for &(k, a, z) in segs {
            by_key.entry(k).or_default().push((a, z));
        }
        let mut keys: Vec<u64> = by_key.keys().copied().collect();
        keys.sort_unstable();
        let mut accs = if build_window { vec![Acc::default(); len] } else { Vec::new() };
        let mut bucketed = false;
        let absent_sum = Summary { flags: flag::ABSENT | BREAKS, ..Summary::EMPTY };
        read.closed.for_each_slice(|base, chunk, skip, take| {
            chunk.sums_for_keys(&keys, skip, take, |k, rel, own| {
                let i = base + usize::from(rel);
                let (sum, extent) = (
                    own.map_or(absent_sum, |s| s.summary_at(scale)),
                    own.map_or((0, 0), |s| s.extent()),
                );
                if extent != (0, 0) {
                    bucketed = true;
                }
                if !build_window {
                    return;
                }
                let (s, e) = bounds[i];
                let Some(ranges) = by_key.get(&k) else { return };
                let acc = &mut accs[i];
                for &(a, z) in ranges {
                    if a <= s && z >= e {
                        if !acc.any_part {
                            acc.any_part = true;
                            acc.first_part = sum;
                        }
                        if !(sum.is_absent() && !sum.has_value()) {
                            if !sum.has_value() {
                                acc.missing = true;
                            } else {
                                acc.valued += 1;
                                acc.exact &= sum.is_exact() && !sum.is_partial();
                                acc.breaks |= sum.flags & BREAKS;
                                acc.first += sum.first;
                                acc.last += sum.last;
                                acc.min += sum.drawn_min();
                                acc.max += sum.drawn_max();
                                acc.extent = (
                                    acc.extent.0.saturating_add(extent.0),
                                    acc.extent.1.saturating_add(extent.1),
                                );
                            }
                        }
                    }
                }
            });
        });
        if !build_window || !bucketed {
            return (bucketed, None);
        }
        let mut sums = Vec::with_capacity(len);
        let mut extremes = Vec::with_capacity(len);
        for (i, acc) in accs.into_iter().enumerate() {
            if !acc.any_part {
                let (s, e) = bounds[i];
                let crossed = segs.iter().any(|(_, a, z)| *a <= e && *z >= s);
                sums.push(if crossed { Summary { flags: flag::MISSING | BREAKS, ..Summary::EMPTY } } else { held(None, scale) });
                extremes.push((0, 0));
            } else if acc.missing {
                sums.push(Summary { flags: flag::MISSING | BREAKS, ..Summary::EMPTY });
                extremes.push((0, 0));
            } else if acc.valued == 0 {
                sums.push(acc.first_part);
                extremes.push((0, 0));
            } else {
                let flags = flag::VALUE | acc.breaks | if acc.exact { flag::EXACT } else { flag::PARTIAL };
                let sum = if acc.exact {
                    Summary { first: acc.first, last: acc.last, min: acc.min, max: acc.max, flags, ..Summary::EMPTY }
                } else {
                    Summary { first: acc.first, last: acc.last, partial_min: acc.min, partial_max: acc.max, flags, ..Summary::EMPTY }
                };
                sums.push(sum);
                extremes.push(if acc.exact { acc.extent } else { (0, 0) });
            }
        }
        (true, Some((sums, extremes)))
    }

    fn summed_window(&mut self, b: &mut TimeChartBuilder, key: &str, who: Who, segs: &[(u64, i32, i32)], readings: Vec<(i32, Value)>) {
        let (scale, read, first) = (self.scale, self.read, self.first);
        let shift = read.shift;
        let mut sums: Vec<Summary> = Vec::with_capacity(read.closed.len());
        let mut extremes: Vec<(i64, i64)> = Vec::with_capacity(read.closed.len());
        for i in 0..read.closed.len() {
            let at = read.first + i as i64;
            let (s, e) = (i32::try_from(bucket_start(at, shift)).unwrap_or(i32::MIN).max(first), i32::try_from(bucket_start(at + 1, shift) - 1).unwrap_or(i32::MAX));
            let covering: Vec<u64> = segs.iter().filter(|(_, a, z)| *a <= s && *z >= e).map(|&(key, ..)| key).collect();
            if covering.is_empty() {
                let crossed = segs.iter().any(|(_, a, z)| *a <= e && *z >= s);
                sums.push(if crossed { Summary { flags: flag::MISSING | BREAKS, ..Summary::EMPTY } } else { held(None, scale) });
                extremes.push((0, 0));
                continue;
            }
            let parts: Vec<(Summary, (i64, i64))> = covering.iter().map(|&key| self.closed.summed(i, key)).collect();
            let (sum, extent) = stacked_sum(&parts);
            sums.push(sum);
            extremes.push(extent);
        }
        self.finish_summed_window(b, key, who, segs, readings, sums, extremes);
    }

    fn finish_summed_window(&self, b: &mut TimeChartBuilder, key: &str, who: Who, segs: &[(u64, i32, i32)], readings: Vec<(i32, Value)>, sums: Vec<Summary>, extremes: Vec<(i64, i64)>) {
        let (look, scale, read) = (self.look, self.scale, self.read);
        let (shift, origin, edge) = (read.shift, origin(read), edge(read));
        let entered: Vec<Value> = segs.iter().filter(|(_, a, z)| *a <= edge - 1 && *z >= edge - 1).filter_map(|(key, ..)| read.entered.get(key)).map(|held| value_scaled(look, scale, held)).collect();
        let enter = (!entered.is_empty()).then(|| (edge - 1, Value::sum(entered.iter()).unwrap_or_else(|_| Value::NotRecorded(reason(UNSUMMED)))));
        let after: Vec<(i32, Value)> = readings.into_iter().filter(|(h, _)| *h >= edge).collect();
        b.line(key, who).window(shift, origin, sums, Some(Exact::scaled(scale, extremes)), enter).readings(settled(after));
    }

    fn ends(&self, segs: &[(u64, i32, i32)], z: i32) -> bool {
        z < self.hour && !segs.iter().any(|(_, a, _)| *a == z + 1)
    }

    fn line(&mut self, b: &mut TimeChartBuilder, line_key: &str, who: Who, segs: &[(u64, i32, i32)]) {
        let (look, scale, read, changed) = (self.look, self.scale, self.read, self.changed);
        let absent = value_scaled(look, scale, &Held::Absent);
        let mut readings: Vec<(i32, Value)> = Vec::new();
        if let Some(hourly) = self.hourly.filter(|_| !read.closed.is_empty()) {
            for &(key, a, z) in segs {
                let mut all: Vec<(i32, Value)> = hourly.get(&key).map(|h| h.iter().map(|(at, held)| (*at, value_scaled(look, scale, held))).collect()).unwrap_or_default();
                all.extend(changed(key));
                stint(&mut readings, &all, a, z, false);
                if self.ends(segs, z) {
                    readings.push((z + 1, absent.clone()));
                }
            }
            b.line(line_key, who).readings(settled(readings));
            return;
        }
        let (shift, origin, edge, first) = (read.shift, origin(read), edge(read), self.first);
        let windowed = !read.closed.is_empty() && segs.iter().any(|(key, ..)| self.stored.contains(key));
        for &(key, a, z) in segs {
            let from = a.max(edge);
            if from <= z.min(self.hour) {
                let mut all: Vec<(i32, Value)> = read.entered.get(&key).map(|held| (edge - 1, value_scaled(look, scale, held))).into_iter().collect();
                all.extend(changed(key));
                stint(&mut readings, &all, from, z, windowed && a < edge);
            }
            if self.ends(segs, z) && z + 1 >= edge {
                readings.push((z + 1, absent.clone()));
            }
        }
        if !windowed {
            b.line(line_key, who).readings(settled(readings));
            return;
        }
        let span = |i: usize| {
            let at = read.first + i as i64;
            (i32::try_from(bucket_start(at, shift)).unwrap_or(i32::MIN).max(first), i32::try_from(bucket_start(at + 1, shift) - 1).unwrap_or(i32::MAX))
        };
        let mut sums: Vec<Summary> = Vec::with_capacity(read.closed.len());
        let mut extremes: Vec<(i64, i64)> = Vec::with_capacity(read.closed.len());
        for i in 0..read.closed.len() {
            let (s, e) = span(i);
            match segs.iter().find(|(_, a, z)| *a <= s && *z >= e) {
                Some(&(key, ..)) => {
                    let (sum, extent) = self.closed.summed(i, key);
                    sums.push(sum);
                    extremes.push(extent);
                }
                None if segs.iter().any(|(_, a, z)| *a <= e && *z >= s) => {
                    sums.push(Summary { flags: flag::MISSING | BREAKS, ..Summary::EMPTY });
                    extremes.push((0, 0));
                }
                None => {
                    sums.push(held(None, scale));
                    extremes.push((0, 0));
                }
            }
        }
        let enter = segs.iter().find(|(_, a, z)| *a <= edge - 1 && *z >= edge - 1).and_then(|&(key, ..)| read.entered.get(&key)).map(|held| (edge - 1, value_scaled(look, scale, held)));
        b.line(line_key, who).window(shift, origin, sums, Some(Exact::scaled(scale, extremes)), enter).readings(settled(readings));
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MarkerEntry {
    pub key: String,
    pub hour: i32,
    pub title: TextValue,
    pub detail: Option<TextValue>,
    pub art: Option<Art>,
    pub paint: Option<Paint>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarkerSet {
    pub markers: Vec<MarkerEntry>,
    pub gaps: Vec<(i32, Option<i32>, Darkness, Arc<str>)>,
}

pub enum LogWindow {
    None,
    Without(widget_data::missing::Missing),
    Page(Box<dataset::log_read::Page>),
}

pub fn int_cell(cell: &Cell) -> Option<i64> {
    cell.int().or_else(|| cell.value().and_then(Value::measured).and_then(|v| i64::try_from(v.trunc()).ok()))
}

pub fn single_country_tag(options: &Options) -> Option<&str> {
    let chosen = options.countries(COUNTRIES.name);
    match chosen {
        [one] => Some(&**one),
        [] => options.country(COUNTRY.name).or_else(|| options.country(FOLLOW.name)),
        _ => None,
    }
}

pub fn log_window(beside: &Beside<'_>, descriptor: &Descriptor, hour: i32) -> LogWindow {
    match beside.window(descriptor) {
        None => LogWindow::None,
        Some(WindowSide::Without(why)) => LogWindow::Without(why.clone()),
        Some(WindowSide::Read(slice)) => match crate::log::page(slice, hour) {
            Ok(page) => LogWindow::Page(Box::new(page)),
            Err(why) => LogWindow::Without(why.into()),
        },
    }
}

pub fn log_marker_gaps(page: &dataset::log_read::Page) -> Vec<(i32, Option<i32>, Darkness, Arc<str>)> {
    let mut out: Vec<(i32, Option<i32>, Darkness, Arc<str>)> = page
        .gaps
        .iter()
        .map(|run| (run.first, Some(run.last), run.darkness(), said(run.dark.reason())))
        .collect();
    if let Some(dark) = &page.light {
        let (kind, why) = explained(dark);
        match out.last_mut() {
            Some((_, end @ Some(_), k, r)) if *k == kind && *r == why && end.is_some_and(|e| e >= page.hour) => *end = None,
            _ => out.push((page.hour, None, kind, why)),
        }
    }
    out
}

pub fn without_marker_gap(first: i32, hour: i32, why: &str) -> MarkerSet {
    let _ = hour;
    MarkerSet { markers: Vec::new(), gaps: vec![(first, None, Darkness::Blind, said(&Arc::from(why)))] }
}

fn normalized_gaps(gaps: &[(i32, Option<i32>, Darkness, Arc<str>)], first: i32, hour: i32) -> Vec<(i32, Option<i32>, Darkness, Arc<str>)> {
    let mut spans: Vec<(i32, Option<i32>, Darkness, Arc<str>)> = gaps
        .iter()
        .filter(|(_, _, kind, _)| kind.is_gap())
        .filter_map(|(a, z, kind, why)| {
            let lo = (*a).max(first);
            let hi = z.map(|x| x.min(hour));
            if hi.is_some_and(|x| x < lo) || lo > hour {
                return None;
            }
            Some((lo, hi, *kind, said(why)))
        })
        .collect();
    spans.sort_by_key(|(a, ..)| *a);
    let mut out: Vec<(i32, Option<i32>, Darkness, Arc<str>)> = Vec::with_capacity(spans.len());
    for (lo, hi, kind, why) in spans {
        match out.last_mut() {
            Some((_, end, k, r)) => {
                let end_hi = end.unwrap_or(hour);
                if lo <= end_hi.saturating_add(1) {
                    if *k != kind || *r != why {
                        *k = Darkness::Varies;
                        *r = Arc::from(VARIES);
                    }
                    *end = match (*end, hi) {
                        (None, _) | (_, None) => None,
                        (Some(a), Some(b)) => Some(a.max(b)),
                    };
                } else {
                    out.push((lo, hi, kind, why));
                }
            }
            None => out.push((lo, hi, kind, why)),
        }
    }
    out
}

pub fn empty_chart(look: &Look, slice: &Slice, hour: i32, empty: &widget_data::body::Empty) -> Result<Valid<TimeChartModel>, crate::Blocked> {
    let origin = origin(read_of(slice).map_err(crate::not_recorded)?);
    let mut b = TimeChartBuilder::lines(origin, hour.min(slice.through).max(origin), look.measure, look.format.clone());
    b.empty_state(empty.clone());
    b.build().map_err(crate::not_built)
}

pub fn chart(look: &Look, lines: &Lines, slice: &Slice, hour: i32) -> Result<Valid<TimeChartModel>, crate::Blocked> {
    chart_with(look, Axis::Fitted, lines, slice, hour)
}

pub fn chart_marked(look: &Look, lines: &Lines, slice: &Slice, hour: i32, markers: &MarkerSet) -> Result<Valid<TimeChartModel>, crate::Blocked> {
    chart_scaled_marked(look, Scale::Decimal(look.decimals), Axis::Fitted, lines, slice, hour, Some(markers))
}

const AXIS_EMPTY: &str = "The view declares a fixed axis whose top is not above its bottom";

pub fn chart_with(look: &Look, axis: Axis, lines: &Lines, slice: &Slice, hour: i32) -> Result<Valid<TimeChartModel>, crate::Blocked> {
    chart_scaled(look, Scale::Decimal(look.decimals), axis, lines, slice, hour)
}

pub fn chart_with_marked(look: &Look, axis: Axis, lines: &Lines, slice: &Slice, hour: i32, markers: &MarkerSet) -> Result<Valid<TimeChartModel>, crate::Blocked> {
    chart_scaled_marked(look, Scale::Decimal(look.decimals), axis, lines, slice, hour, Some(markers))
}

pub fn chart_scaled(look: &Look, scale: Scale, axis: Axis, lines: &Lines, slice: &Slice, hour: i32) -> Result<Valid<TimeChartModel>, crate::Blocked> {
    chart_scaled_marked(look, scale, axis, lines, slice, hour, None)
}

pub fn chart_scaled_marked(look: &Look, scale: Scale, axis: Axis, lines: &Lines, slice: &Slice, hour: i32, markers: Option<&MarkerSet>) -> Result<Valid<TimeChartModel>, crate::Blocked> {
    lines.check()?;
    let read = read_of(slice).map_err(crate::not_recorded)?;
    let asked = Asked { look, scale, axis, lines, slice, read, hour: hour.min(slice.through), markers };
    match slice.window.kept().filter(|_| read.shift != 0) {
        Some(kept) => slice.window.opened(read, asked.hour, |opened| charted(&asked, opened, Closed::of(read, scale, Some(&**kept)))),
        None => {
            let opened = slice.window.gains(None, asked.hour, |gains| Opened::of(read, gains));
            charted(&asked, &opened, Closed::of(read, scale, None))
        }
    }
}

struct Asked<'a> {
    look: &'a Look,
    scale: Scale,
    axis: Axis,
    lines: &'a Lines,
    slice: &'a Slice,
    read: &'a Read,
    hour: i32,
    markers: Option<&'a MarkerSet>,
}

fn charted(asked: &Asked<'_>, opened: &Opened, mut closed: Closed<'_>) -> Result<Valid<TimeChartModel>, crate::Blocked> {
    let Asked { look, scale, axis, lines, slice, read, hour, markers } = *asked;
    let shift = read.shift;
    let origin = origin(read);
    let edge = edge(read);
    let first = slice.window.first.max(origin);
    let spans = banded(&mut closed, first, opened.recorded(hour));
    let stored = closed.stored(opened.entered());
    let changed = |key: u64| -> Vec<(i32, Value)> { opened.changes(key, hour).iter().map(|(at, held)| (*at, value_scaled(look, scale, held))).collect() };
    let keys: Vec<u64> = stored.iter().copied().chain(opened.changed(hour)).filter(|&key| lines.admits(key)).collect::<BTreeSet<u64>>().into_iter().collect();
    let values = if lines.ranks() || lines.family.is_some() { slice.window.values_at(hour) } else { None };
    let plan = lines.plan(&keys, first, hour.max(first), values.as_deref());
    let colours = lines.paints_of(&plan.lines);
    let hourly = if shift == 0 { read.hourly() } else { None };
    if !read.closed.is_empty() && hourly.is_none() {
        let mut needed: Vec<u64> = plan
            .lines
            .iter()
            .flat_map(|line| line.segs.iter().map(|(k, ..)| *k))
            .filter(|k| stored.contains(k))
            .collect();
        needed.sort_unstable();
        needed.dedup();
        closed.prime_keys(&needed);
    }
    let (form, area) = lines.form();
    let mut b = match form {
        Form::Lines => TimeChartBuilder::lines(origin, hour.max(origin), look.measure, look.format.clone()),
        Form::Stacked => TimeChartBuilder::stacked(origin, hour.max(origin), look.measure, look.format.clone()),
        Form::Share => TimeChartBuilder::share(origin, hour.max(origin), look.measure, look.format.clone()),
    };
    if look.step {
        b.step();
    }
    match axis {
        Axis::Fitted => {}
        Axis::FromZero => {
            b.min(Fixed::ZERO);
        }
        Axis::Fixed { min, max } => match (scale.fixed(min), scale.fixed(max)) {
            (Ok(lo), Ok(hi)) if hi > lo => {
                b.min(lo);
                b.max(hi);
            }
            _ => return Err(crate::not_recorded(AXIS_EMPTY)),
        },
    }
    if area {
        b.area();
    }
    lines.chart.apply(&mut b);
    if first > origin {
        b.first(first);
    }
    if let Some(id) = &plan.follow {
        b.follow(id);
    }
    if let Some(point) = &lines.point {
        b.point(point.clone());
    }
    if let Some(empty) = &lines.empty {
        b.empty_state(empty.clone());
    } else {
        b.empty(&nothing_of(look.measure));
    }
    for (first, last, kind, why) in &spans {
        b.gap(*first, *last, *kind, why);
    }
    let straddles = bucket_start(read.first, shift) < i64::from(first);
    for i in 0..read.closed.len() {
        if !closed.cover(i).partly || (i == 0 && straddles) {
            continue;
        }
        let at = read.first + i as i64;
        let (a, z) = (i32::try_from(bucket_start(at, shift)).unwrap_or(i32::MIN).max(first), i32::try_from(bucket_start(at + 1, shift) - 1).unwrap_or(i32::MAX));
        b.partly(a, z);
    }
    let mut window = Window { look, scale, read, changed: &changed, hourly: hourly.as_ref(), stored: &stored, first, hour: hour.max(first), closed: &mut closed };
    for (line, colour) in plan.lines.iter().zip(colours) {
        let who = lines.who(&line.id, colour);
        let whole = match line.segs.as_slice() {
            [(key, a, z)] if *a <= first && *z >= hour.max(first) => Some(*key),
            _ => None,
        };
        let Some(key) = whole else {
            window.line(&mut b, &line.id, who, &line.segs);
            continue;
        };
        let mut readings = changed(key);
        if let Some(hourly) = hourly.as_ref().filter(|_| !read.closed.is_empty()) {
            let mut before: Vec<(i32, Value)> = hourly.get(&key).map(|h| h.iter().map(|(at, held)| (*at, value_scaled(look, scale, held))).collect()).unwrap_or_default();
            before.append(&mut readings);
            b.line(&line.id, who).readings(before);
            continue;
        }
        if read.closed.is_empty() || !stored.contains(&key) {
            if let Some(held) = read.entered.get(&key).filter(|_| readings.first().is_none_or(|(at, _)| *at > origin)) {
                readings.insert(0, (origin, value_scaled(look, scale, held)));
            }
            b.line(&line.id, who).readings(readings);
            continue;
        }
        let mut sums: Vec<Summary> = Vec::with_capacity(read.closed.len());
        let mut units: Vec<(i64, i64)> = Vec::with_capacity(read.closed.len());
        for i in 0..read.closed.len() {
            let (sum, extent) = window.closed.summed(i, key);
            sums.push(sum);
            units.push(extent);
        }
        let enter = read.entered.get(&key).map(|held| (edge - 1, value_scaled(look, scale, held)));
        b.line(&line.id, who).window(shift, origin, sums, Some(Exact::scaled(scale, units)), enter).readings(readings);
    }
    let fact_readings = |segs: &[(u64, i32, i32)], part: u32, decimals: u8| -> Vec<(i32, Value)> {
        let scale = Scale::Decimal(decimals);
        let mut out: Vec<(i32, Value)> = Vec::new();
        for &(key, a, z) in segs {
            let fk = part_key(split(key).0, part);
            let mut all: Vec<(i32, Value)> = match hourly.as_ref().filter(|_| !read.closed.is_empty()) {
                Some(h) => h.get(&fk).map(|h| h.iter().map(|(at, held)| (*at, value_scaled(look, scale, held))).collect()).unwrap_or_default(),
                None => read.entered.get(&fk).map(|held| ((edge - 1).max(origin), value_scaled(look, scale, held))).into_iter().collect(),
            };
            all.extend(opened.changes(fk, hour).iter().map(|(at, held)| (*at, value_scaled(look, scale, held))));
            stint(&mut out, &all, a.max(first), z, false);
            if z < hour {
                out.push((z + 1, value_scaled(look, scale, &Held::Absent)));
            }
        }
        settled(out)
    };
    if !lines.facts.is_empty() {
        let mut spanned: Vec<(u64, i32, i32)> = plan.lines.iter().flat_map(|line| line.segs.iter().copied()).collect();
        spanned.sort_unstable_by_key(|&(_, a, _)| a);
        spanned.dedup_by(|next, kept| {
            let joins = next.1 <= kept.2.saturating_add(1);
            if joins {
                kept.2 = kept.2.max(next.2);
            }
            joins
        });
        let mut hovered = false;
        for line in plan.lines.iter().filter(|_| lines.world.is_none()) {
            let Some(&(key, ..)) = line.segs.first() else { continue };
            for f in lines.facts {
                let Some((_, drawn, hover)) = lines.fact_of(part_key(split(key).0, f.part)) else { continue };
                if (hover && hovered) || (!hover && drawn != Some(key)) {
                    continue;
                }
                let readings = fact_readings(if drawn.is_none() { &spanned } else { &line.segs }, f.part, f.decimals);
                if hover {
                    b.fact(f.label, f.format.clone(), readings);
                } else {
                    b.line_fact(&line.id, f.label, f.format.clone(), readings);
                }
            }
            hovered = true;
        }
        if let Some(world) = lines.world {
            let segs: Vec<(u64, i32, i32)> = spanned.iter().map(|&(_, a, z)| (part_key(world, 0), a, z)).collect();
            for f in lines.facts {
                b.fact(f.label, f.format.clone(), fact_readings(&segs, f.part, f.decimals));
            }
        }
    }
    if let Some(named) = lines.named {
        let every: BTreeSet<u64> = stored.iter().copied().chain(opened.changed(hour)).collect();
        for line in &plan.lines {
            let mut parts: BTreeSet<u32> = BTreeSet::new();
            for &(key, ..) in &line.segs {
                let slot = split(key).0;
                if lines.named_of(part_key(slot, named.from)).is_none_or(|(_, drawn, _)| drawn != key) {
                    continue;
                }
                parts.extend(every.range(part_key(slot, named.from)..=part_key(slot, u32::MAX)).map(|&k| split(k).1));
            }
            for part in parts {
                let readings = fact_readings(&line.segs, part, named.decimals);
                b.line_fact(&line.id, &lines.named_label(named, u64::from(part - named.from), hour), named.format.clone(), readings);
            }
        }
    }
    if let (Some(breakdown), Keys::Part(_)) = (lines.breakdown.as_deref(), &lines.keys) {
        let every: BTreeSet<u64> = stored.iter().copied().chain(opened.changed(hour)).collect();
        for line in &plan.lines {
            let mut parts: BTreeSet<u32> = BTreeSet::new();
            for &(key, ..) in &line.segs {
                let slot = split(key).0;
                parts.extend(every.range(part_key(slot, breakdown.from)..=part_key(slot, u32::MAX)).map(|&k| split(k).1).filter(|part| breakdown.names.contains_key(part)));
            }
            let mut named: Vec<(&Arc<str>, u32)> = parts.into_iter().filter_map(|part| Some((breakdown.names.get(&part)?, part))).collect();
            named.sort();
            for (name, part) in named {
                b.line_fact(&line.id, name, breakdown.format.clone(), fact_readings(&line.segs, part, breakdown.decimals));
            }
        }
    }
    if !plan.unattributed.is_empty() {
        window.summed(&mut b, UNATTRIBUTED_KEY, Who::new(unattributed_name(), slot_of(u64::MAX)), &plan.unattributed);
    }
    if let Some(name) = lines.other.filter(|_| !plan.other.is_empty()) {
        window.summed(&mut b, OTHER_KEY, Who::new(TextValue::from_option(Some(name), reason(NO_NAME)), Paint::Role(widget_data::ColourRole::TextTertiary)), &plan.other);
    }
    if let Some(markers) = markers {
        let top_hour = hour.max(first);
        for (a, z, kind, why) in normalized_gaps(&markers.gaps, first, top_hour) {
            b.marker_gap(a, z, kind, &why);
        }
        let mut seen: HashSet<&str> = HashSet::new();
        let mut entries: Vec<&MarkerEntry> = markers.markers.iter().filter(|m| m.hour >= first && m.hour <= top_hour).collect();
        entries.sort_by(|a, b| a.hour.cmp(&b.hour).then_with(|| a.key.cmp(&b.key)));
        for m in entries {
            if !seen.insert(m.key.as_str()) {
                continue;
            }
            let mut mm = b.marker_value(&m.key, m.hour, m.title.clone());
            if let Some(detail) = &m.detail {
                mm = mm.detail_value(detail.clone());
            }
            if let Some(art) = &m.art {
                mm = mm.art(art.clone());
            }
            if let Some(paint) = m.paint {
                let _ = mm.paint(paint);
            }
        }
    }
    b.build().map_err(crate::not_built)
}

#[cfg(test)]
thread_local! {
    pub(crate) static KEY_PROBES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn probe<T>(cost: u64, found: T) -> T {
    #[cfg(test)]
    KEY_PROBES.with(|p| p.set(p.get() + cost));
    #[cfg(not(test))]
    let _ = cost;
    found
}

const RESELECTED: &str = "The lines shown change at this hour, so the chart is projected again";
const ROLED: &str = "A part with its own role enters at this hour, so the chart is projected again";
const REHELD: &str = "A slot changes holder at this hour, so the chart is projected again";
const REMARKED: &str = "The chart's markers changed in a way that needs a fresh projection";
const NAMED: &str = "A named fact enters at this hour, so the chart is projected again";

pub fn step(look: &Look, lines: &Lines, slice: &Slice, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), crate::Blocked> {
    step_scaled(look, Scale::Decimal(look.decimals), lines, slice, model, gains, hour)
}

pub fn step_scaled(look: &Look, scale: Scale, lines: &Lines, slice: &Slice, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), crate::Blocked> {
    step_scaled_with(look, scale, lines, slice, model, gains, hour, |_, _, _| Ok(())).map_err(crate::not_recorded)
}

#[expect(clippy::too_many_arguments, reason = "stepping a marked time chart updates both the primary series and its companion marker log in one delta")]
pub fn step_with_log_markers<F>(
    look: &Look,
    lines: &Lines,
    slice: &Slice,
    beside: &Beside<'_>,
    descriptor: &'static Descriptor,
    enabled: bool,
    model: &mut Valid<TimeChartModel>,
    gains: &[(i32, Gain)],
    hour: i32,
    extract: F,
) -> Result<(), String>
where
    F: Fn(i32, &dataset::log::Birth) -> Option<MarkerEntry>,
{
    step_scaled_with(look, Scale::Decimal(look.decimals), lines, slice, model, gains, hour, |current, base, s| {
        if !enabled {
            return if current.markers.is_empty() && current.marker_gaps.is_empty() { Ok(()) } else { Err(REMARKED.to_owned()) };
        }
        step_log_markers(beside, descriptor, base, hour, current, s, &extract)
    })
}

fn step_log_markers<F>(
    beside: &Beside<'_>,
    descriptor: &Descriptor,
    base: i32,
    hour: i32,
    model: &TimeChartModel,
    s: &mut widget_models::time_chart::ChartStep<'_>,
    extract: &F,
) -> Result<(), String>
where
    F: Fn(i32, &dataset::log::Birth) -> Option<MarkerEntry>,
{
    match beside.window(descriptor) {
        None => {
            if model.markers.is_empty() && model.marker_gaps.is_empty() {
                Ok(())
            } else {
                Err(REMARKED.to_owned())
            }
        }
        Some(WindowSide::Without(why)) => {
            let reason = said(&Arc::from(why.as_str()));
            if model.open_marker_gap().is_some_and(|g| g.reason == &*reason) {
                Ok(())
            } else {
                Err(REMARKED.to_owned())
            }
        }
        Some(WindowSide::Read(mslice)) => {
            if mslice.window.read > base {
                return Err(REMARKED.to_owned());
            }
            let mut bands: Vec<Band> = model.open_marker_gap().map(|g| (g.first, None, g.kind, Arc::from(g.reason.as_str()))).into_iter().collect();
            let mut fresh: Vec<MarkerEntry> = Vec::new();
            let through = hour.min(mslice.through);
            let outcome: Result<(), String> = mslice.window.gains(Some(base), through, |mgains| {
                for (_, gain) in mgains {
                    let Gain::Log { hour: at, entries } = gain else { continue };
                    if *at <= base || *at > through {
                        continue;
                    }
                    for entry in entries {
                        match entry {
                            dataset::log::Entry::Seed | dataset::log::Entry::Amend(_) | dataset::log::Entry::Load => return Err(REMARKED.to_owned()),
                            dataset::log::Entry::Dark(dark) => {
                                let before = bands.last().cloned();
                                coverage_changes(&mut bands, *at, &Held::Dark(dark.clone()));
                                let now = bands.last().cloned();
                                if before != now {
                                    if before.is_some_and(|b| b.1.is_none()) {
                                        s.marker_gap_ends(at - 1);
                                    }
                                    if let Some((first, None, kind, why)) = now.filter(|n| n.0 == *at) {
                                        s.marker_gap_begins(first, kind, &why);
                                    }
                                }
                            }
                            dataset::log::Entry::Sight => {
                                let before = bands.last().cloned();
                                coverage_changes(&mut bands, *at, &Held::Absent);
                                let now = bands.last().cloned();
                                if before != now && before.is_some_and(|b| b.1.is_none()) {
                                    s.marker_gap_ends(at - 1);
                                }
                            }
                            dataset::log::Entry::Born(birth) => {
                                if let Some(m) = extract(*at, birth) {
                                    if m.hour <= base || m.hour > hour {
                                        return Err(REMARKED.to_owned());
                                    }
                                    fresh.push(m);
                                }
                            }
                        }
                    }
                }
                Ok(())
            });
            outcome?;
            if fresh.len() > 1 {
                fresh.sort_by_key(|m| m.hour);
                if fresh.windows(2).any(|w| w[0].hour == w[1].hour) {
                    return Err(REMARKED.to_owned());
                }
            }
            for m in fresh {
                s.marker_painted(&m.key, m.hour, m.title, m.detail, m.art, m.paint);
            }
            Ok(())
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "stepping a series chart needs its look, scale, lines, slice, model, gains, target hour and optional companion step")]
fn step_scaled_with(
    look: &Look,
    scale: Scale,
    lines: &Lines,
    slice: &Slice,
    model: &mut Valid<TimeChartModel>,
    gains: &[(i32, Gain)],
    hour: i32,
    extra: impl FnOnce(&TimeChartModel, i32, &mut widget_models::time_chart::ChartStep<'_>) -> Result<(), String>,
) -> Result<(), String> {
    lines.check().map_err(|why| why.to_string())?;
    let base = model.hour();
    let tenancy = lines.labels.tenancy();
    if tenancy.is_some_and(|t| t.changes_in(base, hour)) {
        return Err(REHELD.to_owned());
    }
    let values = match lines.ranks() {
        true => Some(slice.window.values_after(base, gains, hour.min(slice.through)).ok_or(RESELECTED)?),
        false => None,
    };
    let shown = lines.shown(values.as_deref());
    let ranked_now: Option<BTreeSet<u64>> = shown.as_ref().filter(|_| lines.ranks()).map(|s| s.ranked.clone());
    if tenancy.is_some() {
        if lines.ranks() {
            let before = slice.window.values_at(base).ok_or(RESELECTED)?;
            if Some(lines.top_keys(Some(&before))) != ranked_now {
                return Err(RESELECTED.to_owned());
            }
        }
    } else if let Some(shown) = &shown {
        let dropped = model.keys().filter_map(|k| k.as_str().parse::<u64>().ok()).any(|key| !lines.shows(shown, key));
        let entered = shown.ranked.iter().any(|&key| !model.has_line(&RowKey::new(line_key(key))));
        if dropped || entered {
            return Err(RESELECTED.to_owned());
        }
    }
    let chosen: Option<BTreeSet<Arc<str>>> = tenancy.filter(|_| !lines.chosen.is_empty()).map(|t| lines.chosen.iter().chain(lines.follow.iter()).flat_map(|tag| lines.country_ids(t, tag)).flat_map(|id| lines.widen(&id)).chain(lines.overlay.iter().map(|o| Arc::clone(&o.id))).collect());
    let mut fresh: Vec<Arc<str>> = Vec::new();
    let mut met: HashSet<Arc<str>> = HashSet::new();
    let mut named: Vec<(Arc<str>, String, Format, i32, Value)> = Vec::new();
    let delta = {
        let mut s = model.step(hour).map_err(|e| e.to_string())?;
        let mut bands: Vec<Band> = model.open_gap().map(|g| (g.first, None, g.kind, Arc::from(g.reason.as_str()))).into_iter().collect();
        for (_, gain) in gains {
            let Gain::Series(chart_read::Gain::Hour { hour: at, changes }) = gain else { continue };
            if *at <= base || *at > hour {
                continue;
            }
            for (key, held) in changes {
                if *key == RECORDED {
                    let before = bands.last().cloned();
                    coverage_changes(&mut bands, *at, held);
                    let now = bands.last().cloned();
                    if before != now {
                        if before.is_some_and(|b| b.1.is_none()) {
                            s.gap_ends(at - 1);
                        }
                        if let Some((first, None, kind, why)) = now.filter(|n| n.0 == *at) {
                            s.gap_begins(first, kind, &why);
                        }
                    }
                    continue;
                }
                if let Some((n, drawn, target)) = lines.named_of(*key) {
                    if let Some(id) = lines.line_at(drawn, *at) {
                        named.push((id, lines.named_label(n, target, hour), n.format.clone(), *at, value_scaled(look, Scale::Decimal(n.decimals), held)));
                    }
                    continue;
                }
                if let Some((label, drawn, breakdown)) = lines.broken_down_of(*key) {
                    if let Some(id) = lines.line_at(drawn, *at).filter(|id| model.has_line(&RowKey::new(&**id))) {
                        s.fact_as(&id, label, breakdown.format.clone(), *at, &value_scaled(look, Scale::Decimal(breakdown.decimals), held));
                    }
                    continue;
                }
                if let Some((f, drawn, hover)) = lines.fact_of(*key) {
                    let anchored = match drawn {
                        Some(drawn) => lines.line_at(drawn, *at).filter(|id| model.has_line(&RowKey::new(&**id))),
                        None => model.keys().next().map(|_| Arc::from("")),
                    };
                    if let Some(id) = anchored {
                        s.fact_as(if hover { "" } else { &*id }, f.label, f.format.clone(), *at, &value_scaled(look, Scale::Decimal(f.decimals), held));
                    }
                    continue;
                }
                if !lines.admits(*key) {
                    continue;
                }
                if tenancy.is_none() && shown.as_ref().is_some_and(|shown| !lines.shows(shown, *key)) {
                    if lines.sums_other() && !lines.is_overlay_key(*key) {
                        return Err(OTHERED.to_owned());
                    }
                    continue;
                }
                let Some(id) = lines.line_at(*key, *at) else { continue };
                if tenancy.is_some() && id.parse::<u64>().is_ok() {
                    return Err(REATTRIBUTED.to_owned());
                }
                if !model.has_line(&RowKey::new(&*id)) {
                    if lines.is_overlay_key(*key) {
                        return Err(ROLED.to_owned());
                    }
                    if each_of(&id).is_some_and(|(country, part)| lines.family_part(part) && model.has_line(&RowKey::new(country))) {
                        return Err(RESELECTED.to_owned());
                    }
                    if tenancy.is_some() {
                        if ranked_now.as_ref().is_some_and(|ranked| ranked.contains(&lines.ranking(*key))) {
                            return Err(RESELECTED.to_owned());
                        }
                        if lines.sums_other() {
                            return Err(OTHERED.to_owned());
                        }
                        if ranked_now.is_some() || chosen.as_ref().is_some_and(|chosen| !lines.allows(chosen, &id)) {
                            continue;
                        }
                    }
                    if probe(1, met.insert(Arc::clone(&id))) {
                        fresh.push(Arc::clone(&id));
                    }
                }
                s.reading_at(&id, *at, &value_scaled(look, scale, held));
            }
        }
        extra(model, base, &mut s)?;
        for (id, label, format, at, value) in &named {
            if met.contains(id) || (model.has_line(&RowKey::new(&**id)) && !model.spec().facts.iter().any(|f| &*f.label == label.as_str())) {
                return Err(NAMED.to_owned());
            }
            if model.has_line(&RowKey::new(&**id)) {
                s.fact_as(id, label, format.clone(), *at, value);
            }
        }
        let mut looks = TableDelta::default();
        if !fresh.is_empty() && matches!(lines.keys, Keys::Each { .. } | Keys::Ranked { .. } | Keys::Paired { .. }) {
            return Err(RESELECTED.to_owned());
        }
        if !fresh.is_empty() {
            let mut fresh: Vec<(Rank, Arc<str>)> = fresh.into_iter().map(|id| (lines.rank(&id), id)).collect();
            fresh.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            let held: Vec<(Rank, Arc<str>)> = model.looks.rows().iter().map(|r| Arc::from(r.key.as_str())).map(|id: Arc<str>| (lines.rank(&id), id)).collect();
            let behind = fresh.first().is_some_and(|f| held.last().is_some_and(|h| f.0 < h.0));
            let mut all: Vec<(Rank, Arc<str>, bool)> = Vec::with_capacity(held.len() + fresh.len());
            let (mut i, mut j) = (0, 0);
            while i < held.len() || j < fresh.len() {
                if j < fresh.len() && (i == held.len() || fresh[j].0 < held[i].0) {
                    if behind {
                        looks.moves.push((RowKey::new(&*fresh[j].1), u32::try_from(all.len()).unwrap_or(u32::MAX)));
                    }
                    all.push((fresh[j].0.clone(), Arc::clone(&fresh[j].1), true));
                    j += 1;
                } else {
                    all.push((held[i].0.clone(), Arc::clone(&held[i].1), false));
                    i += 1;
                }
            }
            let paint_column = u32::try_from(widget_models::time_chart::LOOK_COLS.paint).unwrap_or(u32::MAX);
            for (rank, id, new) in &all {
                let colour = slot_of(rank.0);
                let row = RowKey::new(&**id);
                if *new {
                    let (name, paint, art, role) = lines.look(id);
                    if role != Role::Primary {
                        return Err(ROLED.to_owned());
                    }
                    looks.inserted.push(Row::new(row, vec![Cell::Text(name), Cell::Paint(paint.unwrap_or(colour)), art.map_or(Cell::Empty, Cell::Art), Cell::Int(0)]));
                } else if lines.look(id).1.is_none() && model.paint(&row) != colour {
                    looks.cells.push((row, paint_column, Cell::Paint(colour)));
                }
            }
            s.order(all.iter().map(|(_, id, _)| RowKey::new(&**id)).collect());
        }
        let mut delta = s.finish().map_err(|e| e.to_string())?;
        delta.looks = looks;
        delta
    };
    model.apply(&delta).map_err(|e| e.to_string())
}

#[cfg(test)]
mod kept_tests {
    use super::*;
    use dataset::chart_read::Read;
    use dataset::closed::ClosedChunk;
    use dataset::level::{Held, RECORDED};
    use timeline::Span;

    #[test]
    fn kept_lines_cache_stays_bounded_and_clears() {
        let span = Span::new(0, 128).unwrap();
        let mut init = vec![(RECORDED, Held::Value(1))];
        for k in 1..=(MAX_KEPT_LINES as u64 + 16) {
            init.push((k, Held::Value(k as i64)));
        }
        let changes = vec![(0, init)];
        let chunks = ClosedChunk::from_changes(span, 0, &changes, 2, 0..16, false).unwrap();
        let closed_buckets = dataset::closed::ClosedBuckets::from_slices(
            chunks.into_iter().map(|(_, c)| { let n = c.len() as u8; (c, 0, n) }).collect(),
        );
        let read = Read::assembled(2, 0, closed_buckets, BTreeMap::new(), 64, 64);
        let kept = Kept::default();
        {
            let mut closed = Closed::of(&read, Scale::ONE, Some(&kept));
            for k in 1..=(MAX_KEPT_LINES as u64 + 16) {
                let _ = closed.summed(0, k);
            }
        }
        assert!(kept.lock().lines.len() <= MAX_KEPT_LINES, "kept lines exceeded bound");
        assert!(kept.held() > 0);
        kept.clear();
        assert_eq!(kept.held(), 0);
    }
}
