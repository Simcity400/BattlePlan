use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{Fold, Hour};
use dataset::handover::{self, Kept};
use dataset::keyed::Keyed;
use dataset::rows::{Population, reason};
use dataset::{Shown, State};
use crate::pairs::{FROM, TO};
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Format, Value};

pub const SINCE: &str = "since";
pub const BANKED: &str = "banked:";
pub const DECIMALS: u8 = 5;
pub const HOURS_PER_DAY: i128 = 24;
const UNREAD: &str = "The rate was not recorded at some hours, so the total is at least what was counted";
const TOO_LARGE: &str = "The total is too large to show";

pub fn banked(key: &str) -> String {
    format!("{BANKED}{key}")
}

#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub measured: fn(&str) -> bool,
    pub named: &'static [&'static str],
    pub descriptor: &'static dataset::Descriptor,
    pub gap: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
enum Rate {
    Known(i128),
    Unread(String),
}

#[derive(Clone, Debug, PartialEq)]
struct Held {
    from: Option<u32>,
    to: u32,
    since: i32,
    rates: BTreeMap<String, Rate>,
    banked: BTreeMap<String, i128>,
    lower: Option<String>,
    unread: BTreeMap<String, String>,
    named: Vec<Cell>,
    key: Option<Vec<u8>>,
}

type Id = (u32, u32, u64);

fn id_of(key: &str) -> Option<(Option<u32>, u32, u64)> {
    let mut parts = key.split('>');
    let from = parts.next()?;
    let to = parts.next()?.parse().ok()?;
    let design = parts.next().map_or(Some(0), |d| d.parse().ok())?;
    let from = if from == "?" { None } else { Some(from.parse().ok()?) };
    Some((from, to, design))
}

fn raw5(value: &Value) -> Option<i128> {
    let v = value.measured()?;
    match DECIMALS.checked_sub(v.scale()) {
        Some(up) => v.units().checked_mul(10_i128.pow(u32::from(up))),
        None => Some(v.units() / 10_i128.pow(u32::from(v.scale() - DECIMALS))),
    }
}

fn rate_of(value: Option<&Value>) -> Rate {
    match value {
        None | Some(Value::Zero) => Rate::Known(0),
        Some(v @ (Value::Known(_) | Value::Partial { .. })) => raw5(v).map_or_else(|| Rate::Unread(TOO_LARGE.to_owned()), Rate::Known),
        Some(Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why)) => Rate::Unread(why.as_str().to_owned()),
    }
}

pub fn total_ic(raw24: i128) -> Value {
    let per = HOURS_PER_DAY * 10_i128.pow(u32::from(DECIMALS));
    if raw24 == 0 {
        return Value::Zero;
    }
    if let Some(fixed) = Fixed::from_ratio(raw24, per) {
        return Value::known(fixed);
    }
    let millionths = (raw24 * 1_000_000 * 2 + per * raw24.signum()) / (per * 2);
    Fixed::new(millionths, 6).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known)
}

fn put_cell_list(w: &mut Writer, cells: &[Cell]) {
    w.usize(cells.len());
    for cell in cells {
        widget_data::model::Codec::encode(cell, w);
    }
}

fn take_cell_list(r: &mut Reader<'_>) -> Result<Vec<Cell>, CodecError> {
    let n = r.usize()?;
    (0..n).map(|_| <Cell as widget_data::model::Codec>::decode(r)).collect()
}

fn put_held(held: &Held, w: &mut Writer) {
    w.opt(&held.from, |w, f| w.i64(i64::from(*f)));
    w.i64(i64::from(held.to));
    w.i64(i64::from(held.since));
    w.usize(held.rates.len());
    for (key, rate) in &held.rates {
        w.str(key);
        match rate {
            Rate::Known(raw) => {
                w.u8(0);
                w.i128(*raw);
            }
            Rate::Unread(why) => {
                w.u8(1);
                w.str(why);
            }
        }
    }
    w.usize(held.banked.len());
    for (key, raw) in &held.banked {
        w.str(key);
        w.i128(*raw);
    }
    w.opt(&held.lower, |w, why| w.str(why));
    put_cell_list(w, &held.named);
    w.opt(&held.key, |w, key| w.list(key, |w, b| w.u8(*b)));
    if !held.unread.is_empty() {
        w.usize(held.unread.len());
        for (column, why) in &held.unread {
            w.str(column);
            w.str(why);
        }
    }
}

fn held_of(r: &mut Reader<'_>) -> Result<Held, CodecError> {
    let from = r.opt(|r| u32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?;
    let to = u32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
    let since = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
    let mut rates = BTreeMap::new();
    for _ in 0..r.usize()? {
        let key = r.str()?.to_string();
        let rate = match r.u8()? {
            0 => Rate::Known(r.i128()?),
            1 => Rate::Unread(r.str()?.to_string()),
            t => return Err(CodecError::BadTag(t)),
        };
        rates.insert(key, rate);
    }
    let mut banked = BTreeMap::new();
    for _ in 0..r.usize()? {
        let key = r.str()?.to_string();
        banked.insert(key, r.i128()?);
    }
    let lower = r.opt(|r| Ok(r.str()?.to_string()))?;
    let named = take_cell_list(r)?;
    let key = r.opt(|r| r.list(Reader::u8))?;
    let mut unread = BTreeMap::new();
    if !r.is_done() {
        for _ in 0..r.usize()? {
            unread.insert(r.str()?.to_string(), r.str()?.to_string());
        }
    }
    Ok(Held { from, to, since, rates, banked, lower, unread, named, key })
}

fn put_columns(columns: &[Column], w: &mut Writer) {
    w.usize(columns.len());
    for c in columns {
        widget_data::model::Codec::encode(c, w);
    }
}

fn columns_of(r: &mut Reader<'_>) -> Result<Vec<Column>, CodecError> {
    let n = r.usize()?;
    (0..n).map(|_| <Column as widget_data::model::Codec>::decode(r)).collect()
}

const HELD: u8 = handover::OWN;
const COLUMNS: u8 = handover::OWN + 1;

pub struct Totals {
    inner: Box<dyn Fold>,
    spec: Spec,
    held: Kept<Id, Held>,
    measured: Vec<Column>,
    told: Option<Vec<Column>>,
    shown: Shown<Id>,
    keyed: Keyed,
    refused: Option<String>,
    rebuilding: bool,
    inner_whole: bool,
    independent: bool,
}

fn base(spec: &Spec) -> Vec<Column> {
    let label = |key: &'static str| spec.descriptor.column(key).map_or(key, |column| column.label);
    let mut columns = vec![Column::new(FROM, label(FROM)).format(Format::Integer), Column::new(TO, label(TO)).format(Format::Integer)];
    columns.extend(spec.named.iter().map(|&key| Column::new(key, label(key))));
    columns.push(Column::new(SINCE, label(SINCE)).format(Format::Integer));
    columns
}

impl Totals {
    pub fn new(inner: Box<dyn Fold>, spec: Spec) -> Self {
        Self { inner, spec, held: Kept::new(), measured: Vec::new(), told: None, shown: Shown::new(base(&spec)), keyed: Keyed::default(), refused: None, rebuilding: false, inner_whole: false, independent: false }
    }

    /// A missing rate limits only its own total when the measures are independent.
    /// Recording gaps still affect every measure.
    pub fn independent_rates(mut self) -> Self {
        self.independent = true;
        self
    }

    fn columns(&self) -> Vec<Column> {
        let mut columns = base(&self.spec);
        columns.extend(self.measured.iter().cloned());
        columns.extend(self.measured.iter().map(|c| {
            let mut b = c.clone();
            b.key = Arc::from(banked(&c.key));
            b.format = Format::Integer;
            b
        }));
        for column in &mut columns {
            if let Some(spec) = self.spec.descriptor.column(&column.key) {
                column.label = Arc::from(spec.label);
            }
        }
        columns
    }

    fn rebank(held: &mut Held, hour: i32) {
        let hours = i128::from(hour.saturating_sub(held.since).max(0));
        for (key, rate) in &held.rates {
            if let Rate::Known(raw) = rate {
                *held.banked.entry(key.clone()).or_default() += raw * hours;
            }
        }
        held.since = hour;
    }

    fn lower_all(&mut self, hour: i32, why: &str) -> Vec<Id> {
        let ids: Vec<Id> = self.held.keys().copied().collect();
        let mut changed = Vec::new();
        for id in ids {
            let needs_change = self
                .held
                .get(&id)
                .is_some_and(|held| held.rates.values().any(|rate| *rate != Rate::Known(0)) || held.lower.is_none());
            if !needs_change {
                continue;
            }
            if let Some(held) = self.held.get_mut(&id) {
                if held.rates.values().any(|rate| *rate != Rate::Known(0)) {
                    Self::rebank(held, hour);
                    for rate in held.rates.values_mut() {
                        *rate = Rate::Known(0);
                    }
                }
                if held.lower.is_none() {
                    held.lower = Some(why.to_owned());
                }
                changed.push(id);
            }
        }
        changed
    }

    fn count(&mut self, at: &Hour<'_>) -> (bool, Vec<Id>) {
        let state = self.inner.shown();
        if let Some(why) = state.missing.as_deref() {
            let why = why.to_owned();
            let changed = self.lower_all(at.hour, &why);
            return (false, changed);
        }
        let mut columns_changed = false;
        let mut changed_ids = Vec::new();
        let table = &state.table;
        let measured: Vec<usize> = (0..table.columns().len()).filter(|&c| (self.spec.measured)(&table.columns()[c].key)).collect();
        for &c in &measured {
            let column = &table.columns()[c];
            if !self.measured.iter().any(|m| m.key == column.key) {
                self.measured.push(column.clone());
                columns_changed = true;
            }
        }
        if columns_changed {
            self.measured.sort_by(|a, b| a.key.cmp(&b.key));
        }
        let named: Vec<Option<usize>> = self.spec.named.iter().map(|k| table.column(k)).collect();
        let keys = self.inner.keys();
        let mut seen: BTreeSet<Id> = BTreeSet::new();
        for (row, r) in table.rows().iter().enumerate() {
            let Some((from, to, design)) = id_of(r.key.as_str()) else { continue };
            let id = (from.unwrap_or(u32::MAX), to, design);
            seen.insert(id);
            let rates: BTreeMap<String, Rate> = measured.iter().map(|&c| (table.columns()[c].key.to_string(), rate_of(table.cell(row, c).value()))).collect();
            let cells: Vec<Cell> = named.iter().map(|c| c.map_or(Cell::Empty, |c| table.cell(row, c).clone())).collect();
            let key = keys.and_then(|k| k.get_bytes(&r.key)).map(std::borrow::Cow::into_owned);
            if let Some(existing) = self.held.get(&id) {
                let key_changed = key.is_some() && existing.key != key;
                let rates_changed = existing.rates != rates;
                let named_changed = existing.named != cells;
                if !(key_changed || rates_changed || named_changed) {
                    continue;
                }
            }
            changed_ids.push(id);
            let held = self.held.get_or_insert_with(id, || Held { from, to, since: at.hour, rates: BTreeMap::new(), banked: BTreeMap::new(), lower: None, unread: BTreeMap::new(), named: Vec::new(), key: None });
            if key.is_some() && held.key != key {
                held.key = key;
            }
            if held.rates != rates {
                Self::rebank(held, at.hour);
                for (column, rate) in &rates {
                    let Rate::Unread(why) = rate else { continue };
                    let reason = || if why.is_empty() { UNREAD.to_owned() } else { why.clone() };
                    if self.independent {
                        held.unread.entry(column.clone()).or_insert_with(reason);
                    } else {
                        held.lower.get_or_insert_with(reason);
                    }
                }
                held.rates = rates;
            }
            if held.named != cells {
                held.named = cells;
            }
        }
        let gone: Vec<Id> = self.held.iter().filter(|(id, held)| !seen.contains(id) && held.rates.values().any(|r| *r != Rate::Known(0))).map(|(id, _)| *id).collect();
        for id in gone {
            changed_ids.push(id);
            if let Some(held) = self.held.get_mut(&id) {
                Self::rebank(held, at.hour);
                for rate in held.rates.values_mut() {
                    *rate = Rate::Known(0);
                }
            }
        }
        (columns_changed, changed_ids)
    }

    fn emit_row(shown: &mut Shown<Id>, keyed: &mut Keyed, spec: &Spec, measured: &[Column], width: usize, first: usize, id: Id, held: &Held) {
        let mut cells = Vec::with_capacity(width);
        cells.push(held.from.map_or(Cell::Empty, |f| Cell::Value(Value::known(Fixed::from(i64::from(f))))));
        cells.push(Cell::Value(Value::known(Fixed::from(i64::from(held.to)))));
        cells.extend(held.named.iter().cloned().chain(std::iter::repeat(Cell::Empty)).take(spec.named.len()));
        cells.push(Cell::Value(Value::known(Fixed::from(i64::from(held.since)))));
        for c in measured {
            cells.push(Cell::Value(match held.rates.get(&*c.key) {
                Some(Rate::Known(raw)) => Fixed::new(*raw, DECIMALS).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), |f| if *raw == 0 { Value::Zero } else { Value::known(f) }),
                Some(Rate::Unread(why)) => Value::NotRecorded(reason(why)),
                None => Value::Zero,
            }));
        }
        for c in measured {
            let raw = held.banked.get(&*c.key).copied().unwrap_or(0);
            let lower = held.lower.as_ref().or_else(|| held.unread.get(&*c.key));
            cells.push(Cell::Value(match (Fixed::new(raw, 0), lower) {
                (Err(_), _) => Value::NotRecorded(reason(TOO_LARGE)),
                (Ok(fixed), Some(why)) => Value::partial(fixed, reason(why), Bound::AtLeast),
                (Ok(_), None) if raw == 0 => Value::Zero,
                (Ok(fixed), None) => Value::known(fixed),
            }));
        }
        debug_assert_eq!(cells.len(), first + 2 * measured.len());
        let key = match (held.from, id.2) {
            (Some(from), 0) if spec.named.is_empty() => format!("{from}>{}", held.to),
            (Some(from), design) => format!("{from}>{}>{design}", held.to),
            (None, design) => format!("?>{}>{design}", held.to),
        };
        let row = RowKey::new(key);
        if let Some(bytes) = held.key.as_deref()
            && dataset::keyed::NameKey::of(bytes).is_ok()
        {
            keyed.set_encoded(&row, bytes.to_vec());
        }
        shown.set(id, row, cells);
    }

    fn emit(&mut self) {
        self.emit_changed(None);
    }

    fn emit_changed(&mut self, changed: Option<&[Id]>) {
        if changed.is_none() {
            let kept: BTreeSet<String> = self.held.iter().flat_map(|(_, held)| held.rates.keys().chain(held.banked.keys()).cloned()).collect();
            for key in kept {
                if !self.measured.iter().any(|m| *m.key == *key) {
                    self.measured.push(Column::new(key.as_str(), key.as_str()).format(Format::Number(widget_data::NumberFormat::new(DECIMALS))));
                }
            }
            self.measured.sort_by(|a, b| a.key.cmp(&b.key));
        }
        let columns = self.columns();
        let reset = self.shown.columns() != columns.as_slice();
        if reset {
            self.shown.reset(columns);
        }
        let width = self.shown.columns().len();
        let first = base(&self.spec).len();
        let measured = self.measured.clone();
        match changed {
            Some(ids) if !reset => {
                for &id in ids {
                    if let Some(held) = self.held.get(&id) {
                        Self::emit_row(&mut self.shown, &mut self.keyed, &self.spec, &measured, width, first, id, held);
                    }
                }
            }
            _ => {
                self.shown.clear();
                for (&id, held) in self.held.iter() {
                    Self::emit_row(&mut self.shown, &mut self.keyed, &self.spec, &measured, width, first, id, held);
                }
            }
        }
        self.shown.populate(Population::default());
    }
}

impl Fold for Totals {
    fn hour(&mut self, at: &Hour<'_>) {
        let whole = std::mem::take(&mut self.inner_whole);
        if whole {
            self.inner.hour(&at.whole());
        } else {
            self.inner.hour(at);
        }
        let changed = self.inner.settle();
        let keys_changed = self.inner.keys_mut().is_some_and(|keys| !keys.take_changed().is_empty());
        if let Some(why) = at.try_holders().and_then(|h| h.holding().refused()) {
            let why = why.to_owned();
            let ids = self.lower_all(at.hour, &why);
            self.refused = Some(why.to_string());
            if std::mem::take(&mut self.rebuilding) {
                self.emit();
            } else if !ids.is_empty() {
                self.emit_changed(Some(&ids));
            }
            return;
        }
        let rebuilding = std::mem::take(&mut self.rebuilding);
        if !changed && !keys_changed && self.refused.is_none() && !at.fresh && !rebuilding && !whole {
            return;
        }
        let refused = self.refused.take().is_some();
        let (columns_changed, ids) = self.count(at);
        if columns_changed || refused || rebuilding || self.shown.columns().len() != self.columns().len() {
            self.emit();
        } else if !ids.is_empty() {
            self.emit_changed(Some(&ids));
        }
    }

    fn gap(&mut self, why: &str) {
        self.inner.gap(why);
        let _ = self.inner.settle();
        let ids: Vec<Id> = self.held.keys().copied().collect();
        for id in ids {
            if let Some(held) = self.held.get_mut(&id) {
                for rate in held.rates.values_mut() {
                    *rate = Rate::Known(0);
                }
                held.lower.get_or_insert_with(|| why.to_owned());
            }
        }
        self.emit();
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        self.inner.gap_at(hour, why);
        let _ = self.inner.settle();
        self.lower_all(hour, why);
        self.emit();
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        if seam.missed() {
            let gap = self.spec.gap;
            let ids: Vec<Id> = self.held.keys().copied().collect();
            for id in ids {
                if let Some(held) = self.held.get_mut(&id) {
                    held.lower.get_or_insert_with(|| gap.to_owned());
                }
            }
            self.emit();
        }
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.held.settle();
        self.keyed.settle();
        self.shown.take(out)
    }

    fn settle(&mut self) -> bool {
        self.held.settle();
        self.keyed.settle();
        self.shown.settle()
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.held.settle();
        self.keyed.settle();
        self.shown.take_changed(out)
    }

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let columns = handover::bytes(|w| put_columns(&self.measured, w));
        out(handover::key(COLUMNS, 0), &columns);
        self.shown.export(handover::SHOWN, out) && self.held.export(HELD, out, put_held) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, HELD, COLUMNS, handover::KEYS])?;
        if let Some((_, bytes)) = handover::of(records, COLUMNS).next() {
            self.measured = handover::read("total columns", bytes, columns_of)?;
            self.measured.sort_by(|a, b| a.key.cmp(&b.key));
            self.told = Some(self.measured.clone());
        }
        self.shown.import(handover::SHOWN, records)?;
        self.held.import(HELD, records, held_of)?;
        self.inner_whole = true;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        if self.told.as_ref() != Some(&self.measured) {
            let columns = handover::bytes(|w| put_columns(&self.measured, w));
            out(handover::key(COLUMNS, 0), Some(&columns));
            self.told = Some(self.measured.clone());
        }
        let shown = self.shown.changed(handover::SHOWN, out);
        let held = self.held.changed(HELD, out, put_held);
        let keyed = self.keyed.changed(out);
        shown && held && keyed
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let columns = handover::bytes(|w| put_columns(&self.measured, w));
        out(handover::key(COLUMNS, 0), &columns);
        self.held.export_by_key(HELD, out, put_held)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[HELD, COLUMNS])?;
        if let Some((_, bytes)) = handover::of(records, COLUMNS).next() {
            self.measured = handover::read("total columns", bytes, columns_of)?;
            self.measured.sort_by(|a, b| a.key.cmp(&b.key));
            self.told = Some(self.measured.clone());
        }
        self.held.import_by_key(HELD, records, held_of)?;
        self.rebuilding = true;
        self.inner_whole = true;
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        if self.told.as_ref() != Some(&self.measured) {
            let columns = handover::bytes(|w| put_columns(&self.measured, w));
            out(handover::key(COLUMNS, 0), Some(&columns));
            self.told = Some(self.measured.clone());
        }
        self.held.changed_by_key(HELD, out, put_held)
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}

pub const RANGE_START: &str = "The total at the range's start is not known, so the range's total is not known";
pub const NO_END: &str = "The period's last hour is not known, so its total is not known";

pub fn ic_at(state: &State, row: usize, key: &str, hour: i32) -> Value {
    let table = &state.table;
    let cell = |k: &str| table.column(k).and_then(|c| table.cell(row, c).value().cloned());
    let rate = cell(key).unwrap_or(Value::Zero);
    let since = cell(SINCE).and_then(|v| v.measured()).and_then(|v| i32::try_from(v.trunc()).ok()).unwrap_or(hour);
    let banked_value = cell(&banked(key)).unwrap_or(Value::Zero);
    let Some(banked_raw) = banked_value.measured().map(Fixed::trunc) else { return banked_value };
    let hours = i128::from(hour.saturating_sub(since).max(0));
    let (raw, lower) = match &rate {
        Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why) => (banked_raw, Some(why.clone())),
        r => (banked_raw + raw5(r).unwrap_or(0) * hours, None),
    };
    let lower = lower.or_else(|| match &banked_value {
        Value::Partial { reason, .. } => Some(reason.clone()),
        _ => None,
    });
    match (total_ic(raw), lower) {
        (Value::Known(v), Some(why)) => Value::partial(v.get(), why, Bound::AtLeast),
        (Value::Zero, Some(why)) => Value::partial(Fixed::ZERO, why, Bound::AtLeast),
        (value, _) => value,
    }
}

pub fn ic_between(end: &Value, start: Option<&Value>) -> Value {
    let Some(start) = start else { return end.clone() };
    match (end.measured(), start.measured()) {
        (Some(e), Some(s)) => {
            let lower = [end, start].into_iter().find_map(|v| match v {
                Value::Partial { reason, .. } => Some(reason.clone()),
                _ => None,
            });
            match (e.checked_sub(s), lower) {
                (Err(_), _) => Value::NotRecorded(reason(TOO_LARGE)),
                (Ok(d), None) if d.is_zero() => Value::Zero,
                (Ok(d), Some(why)) => Value::partial(d, why, Bound::Partial),
                (Ok(d), None) => Value::known(d),
            }
        }
        _ => match end {
            Value::NotRecorded(_) | Value::NotApplicable(_) | Value::Pending(_) => end.clone(),
            _ => Value::NotRecorded(reason(RANGE_START)),
        },
    }
}

pub fn side_state<'a>(side: Option<&'a crate::Side>, what: &str) -> Result<&'a State, widget_data::missing::Missing> {
    match side {
        Some(crate::Side::Read(state)) => match &state.missing {
            Some(why) => Err(why.clone()),
            None => Ok(state),
        },
        Some(crate::Side::Without(why)) => Err(why.clone()),
        None => Err(format!("This view reads no {what} at this hour").into()),
    }
}

pub struct Period<'a> {
    pub end: &'a State,
    pub start: Option<(&'a State, i32)>,
    pub hour: i32,
}

impl Period<'_> {
    pub fn of<'a>(beside: &crate::Beside<'a>, dataset: &'static dataset::Descriptor, since: Option<i32>, until: Option<i32>) -> Result<Period<'a>, widget_data::missing::Missing> {
        let hour = until.ok_or_else(|| widget_data::missing::Missing::whole(NO_END))?;
        let sides = beside.every(dataset);
        let end = side_state(sides.first().copied(), dataset.name)?;
        let start = match since {
            Some(from) => Some((side_state(sides.get(1).copied(), dataset.name)?, from)),
            None => None,
        };
        Ok(Period { end, start, hour })
    }

    pub fn value(&self, key: &widget_data::model::RowKey, column: &str) -> Value {
        let Some(row) = self.end.table.position(key) else { return Value::Zero };
        let end = ic_at(self.end, row, column, self.hour);
        let start = self.start.map(|(state, from)| state.table.position(key).map_or(Value::Zero, |row| ic_at(state, row, column, from)));
        ic_between(&end, start.as_ref())
    }
}
