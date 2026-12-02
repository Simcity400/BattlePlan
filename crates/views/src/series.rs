use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::{Descriptor, State};
use dataset::chart_read::{self, Read};
use dataset::level::{Bucket, Held, RECORDED, bucket_start};
use widget_bars::{BarsBuilder, BarsModel, PartSpec, Who as BarWho};
use widget_core::model::series::{Exact, Summary, flag};
use widget_core::model::{Cell, Column, Paint, Row, RowKey, Table, TableDelta, Valid};
use widget_core::{Art, Direction, Fixed, Format, TextValue, Value};
use dataset::stream::Dark;
use widget_time_chart::{Darkness, Form, Role, TimeChartBuilder, TimeChartModel, Who};

use crate::common::{COUNTRIES, COUNTRY, FOLLOW, TOP};
use crate::window::{Base, Gain, Slice};
use crate::{Beside, Options, Side};

#[derive(Clone, Debug)]
pub struct Look {
    pub measure: &'static str,
    pub format: Format,
    pub decimals: u8,
    pub step: bool,
    pub absent: &'static str,
}

pub const LABELS: crate::Read = crate::Read { dataset: &dataset::countries::COUNTRIES, params: &[] };
pub const OPTIONS: &[crate::OptionSpec] = &[TOP, FOLLOW, COUNTRIES];
pub const PART_OPTIONS: &[crate::OptionSpec] = &[COUNTRY];

pub const fn part_key(slot: u64, part: u32) -> u64 {
    (slot << 32) | part as u64
}

pub const fn split(key: u64) -> (u64, u32) {
    (key >> 32, key as u32)
}

#[derive(Clone, Copy, Debug)]
pub enum Names {
    Columns(&'static Descriptor),
    Labels(&'static Descriptor),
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
        match self.drawn {
            [] => Some(Role::Primary),
            drawn => drawn.iter().find(|(p, _)| *p == part).map(|(_, role)| *role),
        }
    }
}

const UNNAMED: &str = "This chart reads no country names (world.countries), so its lines are not named.";
const NOT_HELD: &str = "world.countries holds no country in this line's slot at this hour.";

#[derive(Clone, Debug, Default)]
pub struct Labels {
    state: Option<Arc<State>>,
    why: Option<Arc<str>>,
    slots: HashMap<u64, usize>,
    source: Option<&'static str>,
}

fn slot_of(key: &RowKey) -> Option<u64> {
    key.as_str().rsplit_once('#').and_then(|(_, slot)| slot.parse().ok())
}

impl Labels {
    pub fn of(beside: &Beside<'_>) -> Labels {
        match beside.of(&dataset::countries::COUNTRIES) {
            None => Labels { why: Some(Arc::from(UNNAMED)), ..Labels::default() },
            Some(Side::Without(why)) => Labels { why: Some(Arc::clone(why)), ..Labels::default() },
            Some(Side::Read(state)) => Labels::read(state),
        }
    }

    pub fn from(beside: &Beside<'_>, labels: &'static Descriptor) -> Labels {
        if labels.name == dataset::countries::COUNTRIES.name {
            return Labels::of(beside);
        }
        let source = Some(labels.name);
        match beside.of(labels) {
            None => Labels { why: Some(Arc::from(format!("This chart reads no names from {}, so its lines are not named.", labels.name))), source, ..Labels::default() },
            Some(Side::Without(why)) => Labels { why: Some(Arc::clone(why)), source, ..Labels::default() },
            Some(Side::Read(state)) => Labels { source, ..Labels::read(state) },
        }
    }

    pub fn read(state: &Arc<State>) -> Labels {
        if let Some(why) = &state.missing {
            return Labels { why: Some(Arc::clone(why)), ..Labels::default() };
        }
        let slots = state.table.rows().iter().enumerate().filter_map(|(at, row)| Some((slot_of(&row.key)?, at))).collect();
        Labels { state: Some(Arc::clone(state)), why: None, slots, source: None }
    }

    pub fn who(&self, key: u64) -> (TextValue, Option<Paint>, Option<Art>) {
        let found = self.state.as_ref().and_then(|state| Some((state, *self.slots.get(&key)?)));
        let Some((state, row)) = found else {
            let why = match (&self.why, self.source) {
                (Some(why), _) => reason(why),
                (None, Some(source)) => reason(&format!("{source} holds no name for this line at this hour.")),
                (None, None) => reason(if self.state.is_some() { NOT_HELD } else { UNNAMED }),
            };
            return (TextValue::NotRecorded(why), None, None);
        };
        let t = &state.table;
        let cell = |key: &str| t.column(key).map(|c| t.cell(row, c));
        let name = match cell(dataset::NAME.key) {
            Some(Cell::Text(text)) => text.clone(),
            _ => TextValue::NotRecorded(reason(NO_NAME)),
        };
        let paint = match cell(dataset::PAINT.key) {
            Some(Cell::Paint(paint)) => Some(*paint),
            _ => None,
        };
        let art = match cell(dataset::ART.key) {
            Some(Cell::Art(art)) => Some(art.clone()),
            _ => None,
        };
        (name, paint, art)
    }

    pub fn slots(&self, tag: &str) -> Vec<u64> {
        self.state.as_ref().map(|state| dataset::rows::holders(&state.table, tag).filter_map(slot_of).collect()).unwrap_or_default()
    }

    pub fn row_key(&self, key: u64) -> Option<&RowKey> {
        let state = self.state.as_ref()?;
        let row = *self.slots.get(&key)?;
        state.table.rows().get(row).map(|r| &r.key)
    }
}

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
                Some("%") => Format::RecordedPercent,
                _ if spec.decimals == 0 => Format::Integer,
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
    let composite = descriptor.columns.len() > 1 || held.iter().any(|(&k, h)| k != RECORDED && *h != Held::Absent && k > u64::from(u32::MAX));
    let mut table = Table::new(columns);
    let unnamed = TextValue::NotRecorded(reason(UNNAMED));
    for (&k, h) in held {
        if k == RECORDED || *h == Held::Absent {
            continue;
        }
        let (slot, part_cell, decimals, row_key) = if composite {
            let (slot, part) = split(k);
            let decimals = descriptor.columns.get(usize::try_from(part).unwrap_or(usize::MAX)).or_else(|| descriptor.columns.first()).map_or(0, |c| c.decimals);
            (slot, Cell::Int(i64::from(part)), decimals, format!("#{slot}:{part}"))
        } else {
            let decimals = descriptor.columns.first().map_or(0, |c| c.decimals);
            (k, Cell::Empty, decimals, format!("#{k}"))
        };
        let value = match h {
            Held::Value(v) => Fixed::new(i128::from(*v), decimals).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
            Held::Missing(why) => Value::NotRecorded(reason(why)),
            Held::Dark(dark) => Value::NotRecorded(reason(dark.reason())),
            Held::Absent => continue,
        };
        let cells = vec![
            Cell::Text(unnamed.clone()),
            Cell::Empty,
            Cell::Empty,
            Cell::Value(value),
            Cell::Int(i64::try_from(slot).unwrap_or(i64::MAX)),
            part_cell,
            Cell::Int(k as i64),
        ];
        let _ = table.push(RowKey::new(row_key), cells);
    }
    Arc::new(State::new(table))
}

pub fn label_state(state: &Arc<State>, beside: &Beside<'_>) -> Arc<State> {
    if state.missing.is_some() {
        return Arc::clone(state);
    }
    let t = &state.table;
    let Some(slot_col) = t.column(SLOT) else { return Arc::clone(state) };
    let (name_col, paint_col, art_col, part_col) = (t.column(dataset::NAME.key), t.column(dataset::PAINT.key), t.column(dataset::ART.key), t.column(PART));
    let labels = match beside.reads().first() {
        Some(read) => Labels::from(beside, read.dataset),
        None => Labels::of(beside),
    };
    let mut table = Table::new(t.columns().to_vec());
    for row in t.rows() {
        let Some(slot) = row.cells[slot_col].int().and_then(|s| u64::try_from(s).ok()) else { continue };
        let (name, paint, art) = labels.who(slot);
        let base = labels.row_key(slot).map_or_else(|| format!("#{slot}"), |k| k.as_str().to_owned());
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
    Arc::new(State::new(table))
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
}

const NOT_SERIES_STATE: &str = "This mix reads a series at the playhead, and its table holds no series keys";
const NO_COUNTRY_READING: &str = "The recording holds no reading for this country at this hour.";

fn bar_who(labels: &Labels, slot: u64) -> BarWho {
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

fn part_specs(look: &MixLook, parts: &[u32], beside: &Beside<'_>) -> Vec<PartSpec> {
    let part_labels = match look.names {
        Names::Labels(source) => Some(Labels::from(beside, source)),
        Names::Columns(_) => None,
    };
    let colours = paints(&parts.iter().map(|&p| u64::from(p)).collect::<Vec<u64>>());
    parts
        .iter()
        .zip(colours)
        .map(|(&part, fallback)| {
            let (label, paint): (Arc<str>, Paint) = match look.names {
                Names::Columns(descriptor) => {
                    let label = descriptor.columns.get(usize::try_from(part).unwrap_or(usize::MAX)).map_or_else(|| Arc::from("Not recorded"), |c| Arc::from(if c.label.is_empty() { c.key } else { c.label }));
                    (label, fallback)
                }
                Names::Labels(_) => {
                    let (name, paint, _) = part_labels.as_ref().expect("part labels").who(u64::from(part));
                    let label = name.text().map_or_else(|| Arc::from("Not recorded"), |t| Arc::from(t.as_str()));
                    (label, data_paint(paint).unwrap_or(fallback))
                }
            };
            PartSpec::new(part.to_string(), label, paint)
        })
        .collect()
}

pub fn mix(look: &MixLook, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let t = &state.table;
    let key_col = t.column(KEY).ok_or(NOT_SERIES_STATE)?;
    let val_col = t.columns().iter().position(|c| ![dataset::NAME.key, dataset::PAINT.key, dataset::ART.key, SLOT, PART, KEY].contains(&&*c.key)).ok_or(NOT_SERIES_STATE)?;
    let mut by_country: BTreeMap<u64, BTreeMap<u32, Value>> = BTreeMap::new();
    let mut seen_parts: BTreeSet<u32> = BTreeSet::new();
    for row in t.rows() {
        let Some(raw) = row.cells[key_col].int().map(|k| k as u64) else { continue };
        let (slot, part) = split(raw);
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
    } else if let Names::Columns(descriptor) = look.names {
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
                labels.row_key(*one).map_or_else(|| format!("#{one}"), |k| k.as_str().to_owned())
            }
            [] => {
                missing_rows.push((tag.to_owned(), Value::NotRecorded(reason(NO_COUNTRY_READING))));
                tag.to_owned()
            }
            many => {
                let names: Vec<String> = many.iter().map(|s| labels.row_key(*s).map_or_else(|| format!("#{s}"), |k| k.as_str().to_owned())).collect();
                let why = format!("{tag} is held by {} countries at this hour ({}); choose one of them.", many.len(), names.join(", "));
                missing_rows.push((tag.to_owned(), Value::NotApplicable(reason(&why))));
                tag.to_owned()
            }
        };
        if follow == Some(tag) {
            followed_key = Some(resolved);
        }
    }
    let slots: Vec<u64> = if chosen.is_empty() { by_country.keys().copied().collect() } else { kept_slots.into_iter().collect() };
    let mut b = match look.form {
        MixForm::Shares => BarsBuilder::shares(hour, look.measure, look.format.clone(), &specs),
        MixForm::Stacked => BarsBuilder::stacked(hour, look.measure, look.format.clone(), &specs),
    };
    b.sorted(Direction::Descending).ranked();
    if chosen.is_empty()
        && let Some(top) = options.count(TOP.name)
    {
        b.top(top);
    }
    if let Some(ref key) = followed_key {
        b.follow(key);
    }
    for slot in slots {
        let row_key = labels.row_key(slot).map_or_else(|| format!("#{slot}"), |k| k.as_str().to_owned());
        let who = bar_who(&labels, slot);
        let entry = &by_country[&slot];
        let mut raw_values: Vec<(Arc<str>, Value)> = Vec::with_capacity(parts.len());
        let mut sum = Fixed::ZERO;
        let mut missing_whole: Option<Value> = None;
        let mut negative: Option<(Arc<str>, Fixed)> = None;
        for (&part, spec) in parts.iter().zip(&specs) {
            let val = entry.get(&part).cloned().unwrap_or_else(|| Value::NotApplicable(reason(look.absent)));
            match &val {
                Value::NotRecorded(why) if missing_whole.is_none() => missing_whole = Some(Value::NotRecorded(why.clone())),
                _ => {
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
        let whole = match missing_whole {
            Some(missing) => missing,
            None => Value::known(sum),
        };
        let row_parts = match negative {
            Some((label, n)) => {
                let why = reason(&format!("{label} is below zero here ({n}), so this row's breakdown is not shown."));
                specs.iter().map(|s| (s.key.clone(), Value::NotApplicable(why.clone()))).collect()
            }
            None => raw_values,
        };
        b.share_row(&row_key, who, whole, row_parts);
    }
    for (tag, val) in missing_rows {
        let who = BarWho::unpainted(TextValue::from_option(Some(tag.as_str()), reason(NO_COUNTRY_READING)));
        let empty = specs.iter().map(|s| (s.key.clone(), val.clone())).collect::<Vec<_>>();
        b.share_row(&tag, who, val, empty);
    }
    b.build().map_err(|e| e.to_string())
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
    Parts { parts: &'static Parts, names: Labels, slot: Result<u64, Arc<str>> },
}

#[derive(Clone, Debug, Default)]
pub struct Lines {
    pub labels: Labels,
    top: Option<u32>,
    follow: Option<Arc<str>>,
    chosen: Vec<Arc<str>>,
    keys: Keys,
}

const UNCHOSEN: &str = "This chart shows the parts of one country, and no country is chosen.";

impl Lines {
    pub fn of(options: &Options, beside: &Beside<'_>) -> Lines {
        Lines { labels: Labels::of(beside), top: options.count(TOP.name), follow: options.country(FOLLOW.name).map(Arc::from), chosen: options.countries(COUNTRIES.name).to_vec(), keys: Keys::Countries }
    }

    pub fn part(options: &Options, beside: &Beside<'_>, part: u32) -> Lines {
        Lines { keys: Keys::Part(part), ..Lines::of(options, beside) }
    }

    pub fn parts(options: &Options, beside: &Beside<'_>, parts: &'static Parts) -> Lines {
        let labels = Labels::of(beside);
        let slot = match (options.country(COUNTRY.name), &labels.why) {
            (None, _) => Err(Arc::from(UNCHOSEN)),
            (Some(_), Some(why)) => Err(Arc::clone(why)),
            (Some(tag), None) => match labels.slots(tag).as_slice() {
                [] => Err(Arc::from(format!("world.countries holds no country {tag} at this hour, so its parts cannot be found."))),
                [one] => Ok(*one),
                many => Err(Arc::from(format!("{tag} is held by {} slots at this hour, so its parts cannot be told apart.", many.len()))),
            },
        };
        let names = match parts.names {
            Names::Labels(source) => Labels::from(beside, source),
            Names::Columns(_) => Labels::default(),
        };
        Lines { labels, top: None, follow: None, chosen: Vec::new(), keys: Keys::Parts { parts, names, slot } }
    }

    fn check(&self) -> Result<(), String> {
        match &self.keys {
            Keys::Parts { slot: Err(why), .. } => Err(why.to_string()),
            _ => Ok(()),
        }
    }

    fn admits(&self, key: u64) -> bool {
        match &self.keys {
            Keys::Countries => true,
            Keys::Part(part) => split(key).1 == *part,
            Keys::Parts { parts, slot, .. } => {
                let (of, part) = split(key);
                slot.as_ref().is_ok_and(|slot| *slot == of) && parts.role(part).is_some()
            }
        }
    }

    fn key_of(&self, slot: u64) -> u64 {
        match &self.keys {
            Keys::Part(part) => part_key(slot, *part),
            Keys::Countries | Keys::Parts { .. } => slot,
        }
    }

    fn country(&self, key: u64) -> u64 {
        match &self.keys {
            Keys::Countries => key,
            Keys::Part(_) | Keys::Parts { .. } => split(key).0,
        }
    }

    fn colours(&self, keys: &[u64]) -> Vec<Paint> {
        let colour = |key: u64| match &self.keys {
            Keys::Countries | Keys::Part(_) => self.country(key),
            Keys::Parts { .. } => u64::from(split(key).1),
        };
        paints(&keys.iter().map(|&key| colour(key)).collect::<Vec<u64>>())
    }

    fn form(&self) -> (Form, bool) {
        match &self.keys {
            Keys::Parts { parts, .. } => (parts.form, parts.area),
            Keys::Countries | Keys::Part(_) => (Form::Lines, false),
        }
    }

    fn selects(&self) -> bool {
        self.top.is_some() || !self.chosen.is_empty()
    }

    fn followed(&self) -> Vec<u64> {
        self.follow.as_deref().map(|tag| self.labels.slots(tag).into_iter().map(|slot| self.key_of(slot)).collect()).unwrap_or_default()
    }

    fn ranks(&self) -> bool {
        self.chosen.is_empty() && self.top.is_some()
    }

    pub fn shown(&self, values: Option<&BTreeMap<u64, i64>>) -> Option<Shown> {
        if !self.selects() {
            return None;
        }
        let mut requested: BTreeSet<u64> = self.followed().into_iter().collect();
        if !self.chosen.is_empty() {
            requested.extend(self.chosen.iter().flat_map(|tag| self.labels.slots(tag)).map(|slot| self.key_of(slot)));
            return Some(Shown { requested, ranked: BTreeSet::new() });
        }
        let top = usize::try_from(self.top.unwrap_or(0)).unwrap_or(usize::MAX);
        let mut ranked: Vec<(i64, u64)> = values.into_iter().flatten().filter(|(key, _)| **key != RECORDED && self.admits(**key)).map(|(&key, &value)| (value, key)).collect();
        ranked.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        Some(Shown { requested, ranked: ranked.into_iter().take(top).map(|(_, key)| key).collect() })
    }

    fn follows(&self, keys: &[u64]) -> Option<u64> {
        match self.followed().as_slice() {
            [one] if keys.binary_search(one).is_ok() => Some(*one),
            _ => None,
        }
    }

    fn look(&self, key: u64) -> (TextValue, Option<Paint>, Option<Art>, Role) {
        let Keys::Parts { parts, names, .. } = &self.keys else {
            let (name, paint, art) = self.labels.who(self.country(key));
            return (name, paint, art, Role::Primary);
        };
        let part = split(key).1;
        let role = parts.role(part).unwrap_or(Role::Primary);
        match parts.names {
            Names::Labels(_) => {
                let (name, paint, art) = names.who(u64::from(part));
                (name, paint, art, role)
            }
            Names::Columns(descriptor) => {
                let name = match descriptor.columns.get(usize::try_from(part).unwrap_or(usize::MAX)) {
                    Some(column) => TextValue::from_option(Some(column.label), reason(NO_NAME)),
                    None => TextValue::NotRecorded(reason(&format!("{} names no part {part}.", descriptor.name))),
                };
                (name, None, None, role)
            }
        }
    }

    fn who(&self, key: u64, fallback: Paint) -> Who {
        let (name, paint, art, role) = self.look(key);
        let who = Who::new(name, paint.unwrap_or(fallback)).role(role);
        match art {
            Some(art) => who.art(art),
            None => who,
        }
    }
}

const NOT_SERIES: &str = "This chart reads a series window, and its source answered another kind";
const UNREASONED: &str = "The recording gives no reason.";
const NO_NAME: &str = "The recording holds no name for this series.";
pub const VARIES: &str = "The recording gives more than one reason in these hours; a finer read shows each.";

pub fn line_key(key: u64) -> String {
    key.to_string()
}

fn reason(text: &str) -> widget_core::Reason {
    dataset::rows::reason(if text.trim().is_empty() { UNREASONED } else { text })
}

fn said(why: &Arc<str>) -> Arc<str> {
    if why.trim().is_empty() { Arc::from(UNREASONED) } else { Arc::clone(why) }
}

const UNSCALED: &str = "The stored value does not fit the chart's number at this scale.";

pub fn value(look: &Look, held: &Held) -> Value {
    match held {
        Held::Value(v) => Fixed::new(i128::from(*v), look.decimals).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
        Held::Missing(why) => Value::NotRecorded(reason(why)),
        Held::Dark(dark) => Value::NotRecorded(reason(dark.reason())),
        Held::Absent => Value::NotApplicable(reason(look.absent)),
    }
}

const PALETTE: u8 = 20;

pub fn paints(keys: &[u64]) -> Vec<Paint> {
    let size = usize::from(PALETTE);
    let mut taken = vec![false; size];
    let mut used = 0;
    keys.iter()
        .map(|&key| {
            if used == size {
                taken.fill(false);
                used = 0;
            }
            let mut slot = usize::try_from(key % u64::from(PALETTE)).unwrap_or(0);
            while taken[slot] {
                slot = (slot + 1) % size;
            }
            taken[slot] = true;
            used += 1;
            Paint::Series(u8::try_from(slot).unwrap_or(0))
        })
        .collect()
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

fn held(own: Option<&Bucket>, decimals: u8) -> Summary {
    own.map_or(Summary { flags: flag::ABSENT | BREAKS, ..Summary::EMPTY }, |b| b.sum.summary_scaled(decimals))
}

fn partly(coverage: Option<&Bucket>) -> bool {
    coverage.is_some_and(|c| c.sum.flags & flag::VALUE != 0 && c.sum.flags & flag::MISSING != 0)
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
        Held::Missing(_) | Held::Value(_) | Held::Absent => None,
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
    let mut out: Vec<Band> = Vec::new();
    let span = |i: usize| {
        let at = read.first + i as i64;
        (i32::try_from(bucket_start(at, read.shift)).unwrap_or(i32::MIN).max(first), i32::try_from(bucket_start(at + 1, read.shift) - 1).unwrap_or(i32::MAX))
    };
    for (i, bucket) in read.closed.iter().enumerate() {
        let Some(b) = bucket.get(&RECORDED).filter(|b| dark_only(&b.sum.summary())) else { continue };
        let (first, last) = span(i);
        let (kind, why) = band_of(b);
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
    for (_, gain) in gains {
        let Gain::Series(chart_read::Gain::Hour { hour, changes }) = gain else { continue };
        if let Some((_, held)) = changes.iter().find(|(k, _)| *k == RECORDED) {
            coverage_changes(&mut out, *hour, held);
        }
    }
    out
}

pub fn chart(look: &Look, lines: &Lines, slice: &Slice, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    lines.check()?;
    let read = read_of(slice)?;
    let shift = read.shift;
    let origin = origin(read);
    let hour = hour.min(slice.through);
    let edge = edge(read);
    let first = slice.window.first.max(origin);
    let (gains, spans) = slice.window.gains(None, hour, |g| (g.to_vec(), gaps(read, first, g)));
    let mut stored: BTreeSet<u64> = read.entered.keys().copied().collect();
    for bucket in &read.closed {
        stored.extend(bucket.keys().copied());
    }
    stored.remove(&RECORDED);
    let mut changed: BTreeMap<u64, Vec<(i32, Value)>> = BTreeMap::new();
    for (_, gain) in &gains {
        if let Gain::Series(chart_read::Gain::Hour { hour, changes }) = gain {
            for (key, held) in changes.iter().filter(|(k, _)| *k != RECORDED) {
                changed.entry(*key).or_default().push((*hour, value(look, held)));
            }
        }
    }
    let mut keys: Vec<u64> = stored.iter().chain(changed.keys()).copied().filter(|&key| lines.admits(key)).collect::<BTreeSet<u64>>().into_iter().collect();
    let values = if lines.ranks() { slice.window.values_at(hour) } else { None };
    if let Some(shown) = lines.shown(values.as_deref()) {
        keys.retain(|&key| shown.contains(key));
    }
    let colours = lines.colours(&keys);
    let followed = lines.follows(&keys);
    let hourly = if shift == 0 { read.hourly() } else { None };
    let (form, area) = lines.form();
    let mut b = match form {
        Form::Lines => TimeChartBuilder::lines(origin, hour.max(origin), look.measure, look.format.clone()),
        Form::Stacked => TimeChartBuilder::stacked(origin, hour.max(origin), look.measure, look.format.clone()),
        Form::Share => TimeChartBuilder::share(origin, hour.max(origin), look.measure, look.format.clone()),
    };
    if look.step {
        b.step();
    }
    if area {
        b.area();
    }
    if first > origin {
        b.first(first);
    }
    if let Some(key) = followed {
        b.follow(&line_key(key));
    }
    for (first, last, kind, why) in &spans {
        b.gap(*first, *last, *kind, why);
    }
    for (i, _) in read.closed.iter().enumerate().filter(|(_, m)| partly(m.get(&RECORDED))) {
        let at = read.first + i as i64;
        let (a, z) = (i32::try_from(bucket_start(at, shift)).unwrap_or(i32::MIN).max(first), i32::try_from(bucket_start(at + 1, shift) - 1).unwrap_or(i32::MAX));
        b.partly(a, z);
    }
    for (key, colour) in keys.into_iter().zip(colours) {
        let mut readings = changed.remove(&key).unwrap_or_default();
        let who = lines.who(key, colour);
        let line_key = line_key(key);
        if let Some(hourly) = hourly.as_ref().filter(|_| !read.closed.is_empty()) {
            let mut before: Vec<(i32, Value)> = hourly.get(&key).map(|h| h.iter().map(|(at, held)| (*at, value(look, held))).collect()).unwrap_or_default();
            before.append(&mut readings);
            b.line(&line_key, who).readings(before);
            continue;
        }
        if read.closed.is_empty() || !stored.contains(&key) {
            if let Some(held) = read.entered.get(&key).filter(|_| readings.first().is_none_or(|(at, _)| *at > origin)) {
                readings.insert(0, (origin, value(look, held)));
            }
            b.line(&line_key, who).readings(readings);
            continue;
        }
        let sums: Vec<Summary> = read.closed.iter().map(|m| held(m.get(&key), look.decimals)).collect();
        let exact = Exact::new(look.decimals, read.closed.iter().map(|m| m.get(&key).map_or((0, 0), |b| (b.sum.min, b.sum.max))).collect());
        let enter = read.entered.get(&key).map(|held| (edge - 1, value(look, held)));
        b.line(&line_key, who).window(shift, origin, sums, Some(exact), enter).readings(readings);
    }
    b.build().map_err(|e| e.to_string())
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

pub fn step(look: &Look, lines: &Lines, slice: &Slice, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    lines.check()?;
    let base = model.hour();
    let values = match lines.ranks() {
        true => Some(slice.window.values_after(base, gains, hour.min(slice.through)).ok_or(RESELECTED)?),
        false => None,
    };
    let shown = lines.shown(values.as_deref());
    if let Some(shown) = &shown {
        let dropped = model.keys().filter_map(|k| k.as_str().parse::<u64>().ok()).any(|key| !shown.contains(key));
        let entered = shown.ranked.iter().any(|&key| !model.has_line(&RowKey::new(line_key(key))));
        if dropped || entered {
            return Err(RESELECTED.to_owned());
        }
    }
    let mut fresh: Vec<u64> = Vec::new();
    let mut met: HashSet<u64> = HashSet::new();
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
                if !lines.admits(*key) || shown.as_ref().is_some_and(|shown| !shown.contains(*key)) {
                    continue;
                }
                let line = line_key(*key);
                if !model.has_line(&RowKey::new(line.clone())) && probe(1, met.insert(*key)) {
                    fresh.push(*key);
                }
                s.reading_at(&line, *at, &value(look, held));
            }
        }
        fresh.sort_unstable();
        let mut looks = TableDelta::default();
        if !fresh.is_empty() {
            let held: Vec<u64> = model.looks.rows().iter().filter_map(|r| r.key.as_str().parse().ok()).collect();
            let behind = fresh.first().is_some_and(|f| held.last().is_some_and(|h| f < h));
            let mut all: Vec<u64> = Vec::with_capacity(held.len() + fresh.len());
            let (mut i, mut j) = (0, 0);
            while i < held.len() || j < fresh.len() {
                if j < fresh.len() && (i == held.len() || fresh[j] < held[i]) {
                    if behind {
                        looks.moves.push((RowKey::new(line_key(fresh[j])), u32::try_from(all.len()).unwrap_or(u32::MAX)));
                    }
                    all.push(fresh[j]);
                    j += 1;
                } else {
                    all.push(held[i]);
                    i += 1;
                }
            }
            let paint_column = u32::try_from(widget_time_chart::LOOK_COLS.paint).unwrap_or(u32::MAX);
            for (&key, colour) in all.iter().zip(lines.colours(&all)) {
                let row = RowKey::new(line_key(key));
                if fresh.binary_search(&key).is_ok() {
                    let (name, paint, art, role) = lines.look(key);
                    if role != Role::Primary {
                        return Err(ROLED.to_owned());
                    }
                    looks.inserted.push(Row { key: row, cells: vec![Cell::Text(name), Cell::Paint(paint.unwrap_or(colour)), art.map_or(Cell::Empty, Cell::Art), Cell::Int(0)] });
                } else if lines.look(key).1.is_none() && model.paint(&row) != colour {
                    looks.cells.push((row, paint_column, Cell::Paint(colour)));
                }
            }
            s.order(all.iter().map(|&k| RowKey::new(line_key(k))).collect());
        }
        let mut delta = s.finish().map_err(|e| e.to_string())?;
        delta.looks = looks;
        delta
    };
    model.apply(&delta).map_err(|e| e.to_string())
}
