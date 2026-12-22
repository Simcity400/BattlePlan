use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Format, Value};

use crate::fold::{Fold, Hour};
use crate::handover::{self, Kept};
use crate::keyed::Keyed;
use crate::rows::{Population, reason};
use crate::{Changed, Shown, chain_row_id};

pub const FROM: &str = "from";
pub const TO: &str = "to";
pub const SINCE: &str = "since";
pub const BANKED: &str = "banked:";
pub const DECIMALS: u8 = 5;
const UNREAD: &str = "The rate was not recorded at some hours, so the total is at least what was counted";
pub const TOO_LARGE: &str = "The total is too large to show";

pub fn banked(key: &str) -> String {
    format!("{BANKED}{key}")
}

#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub measured: fn(&str) -> bool,
    pub named: &'static [&'static str],
    pub descriptor: &'static crate::Descriptor,
    pub gap: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
enum Rate {
    Known(i128),
    Unread(Arc<str>),
}

#[derive(Clone, Debug, PartialEq)]
struct Held {
    from: Option<u32>,
    to: u32,
    since: i32,
    rates: BTreeMap<Arc<str>, Rate>,
    banked: BTreeMap<Arc<str>, i128>,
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

pub fn raw5(value: &Value) -> Option<i128> {
    let v = value.measured()?;
    match DECIMALS.checked_sub(v.scale()) {
        Some(up) => v.units().checked_mul(10_i128.pow(u32::from(up))),
        None => Some(v.units() / 10_i128.pow(u32::from(v.scale() - DECIMALS))),
    }
}

fn rate_of(value: Option<&Value>) -> Rate {
    match value {
        None | Some(Value::Zero) => Rate::Known(0),
        Some(v @ (Value::Known(_) | Value::Partial { .. })) => raw5(v).map_or_else(|| Rate::Unread(Arc::from(TOO_LARGE)), Rate::Known),
        Some(Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why)) => Rate::Unread(Arc::from(why.as_str())),
    }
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
        let key = r.str()?;
        let rate = match r.u8()? {
            0 => Rate::Known(r.i128()?),
            1 => Rate::Unread(r.str()?),
            t => return Err(CodecError::BadTag(t)),
        };
        rates.insert(key, rate);
    }
    let mut banked = BTreeMap::new();
    for _ in 0..r.usize()? {
        let key = r.str()?;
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
    moved: Changed,
    rows: HashMap<u128, Id>,
    recount: bool,
    head: Option<Vec<Column>>,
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
        Self { inner, spec, held: Kept::new(), measured: Vec::new(), told: None, shown: Shown::new(base(&spec)), keyed: Keyed::default(), refused: None, rebuilding: false, inner_whole: false, independent: false, moved: Changed::default(), rows: HashMap::new(), recount: true, head: None }
    }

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

    fn told_columns_moved(&mut self) -> bool {
        if self.head.is_none() {
            self.head = Some(self.columns());
        }
        self.head.as_deref() != Some(self.shown.columns())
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

    fn measure(&mut self, columns: &[Column]) -> bool {
        let mut added = false;
        for column in columns.iter().filter(|column| (self.spec.measured)(&column.key)) {
            if !self.measured.iter().any(|m| m.key == column.key) {
                self.measured.push(column.clone());
                added = true;
            }
        }
        if added {
            self.measured.sort_by(|a, b| a.key.cmp(&b.key));
            self.head = None;
        }
        added
    }

    fn count(&mut self, hour: i32, rekeyed: &[RowKey], whole: bool) -> (bool, Vec<Id>) {
        if let Some(why) = self.inner.shown_view().missing().map(|why| why.to_string()) {
            self.recount = true;
            return (false, self.lower_all(hour, &why));
        }
        let whole = std::mem::take(&mut self.recount) || whole || self.moved.reset;
        let columns = if whole { self.inner.shown_view().columns().to_vec() } else { Vec::new() };
        let columns_changed = self.measure(&columns);
        let view = self.inner.shown_view();
        let measured: Vec<(usize, Arc<str>)> = view.columns().iter().enumerate().filter(|(_, column)| (self.spec.measured)(&column.key)).map(|(at, column)| (at, Arc::clone(&column.key))).collect();
        let named: Vec<Option<usize>> = self.spec.named.iter().map(|key| view.columns().iter().position(|column| *column.key == **key)).collect();
        let positions: Vec<usize> = if whole {
            (0..view.len()).collect()
        } else {
            let mut positions: Vec<usize> = self.moved.inserted.iter().copied().chain(self.moved.cells.iter().map(|&(row, _)| row)).collect();
            positions.sort_unstable();
            positions.dedup();
            positions
        };
        let mut gone: BTreeSet<Id> = if whole {
            self.rows.clear();
            self.held.keys().copied().collect()
        } else {
            self.moved.removed_row_ids.iter().filter_map(|row| self.rows.remove(row)).collect()
        };
        let mut changed = Vec::new();
        let mut cells = Vec::new();
        for row in positions {
            let read = view.with_row(row, &mut cells, |key, cells| {
                let (from, to, design) = id_of(key)?;
                let rates: BTreeMap<Arc<str>, Rate> = measured.iter().map(|(column, name)| (Arc::clone(name), rate_of(cells[*column].value()))).collect();
                let named: Vec<Cell> = named.iter().map(|column| column.map_or(Cell::Empty, |column| cells[column].clone())).collect();
                Some((chain_row_id(key), RowKey::new(key), from, (from.unwrap_or(u32::MAX), to, design), rates, named))
            });
            let Some((row_id, row_key, from, id, rates, named)) = read else { continue };
            self.rows.insert(row_id, id);
            gone.remove(&id);
            let key = self.inner.keys().and_then(|keys| keys.get_bytes(&row_key)).map(std::borrow::Cow::into_owned);
            if let Some(existing) = self.held.get(&id)
                && (key.is_none() || existing.key == key)
                && existing.rates == rates
                && existing.named == named
            {
                continue;
            }
            changed.push(id);
            let held = self.held.get_or_insert_with(id, || Held { from, to: id.1, since: hour, rates: BTreeMap::new(), banked: BTreeMap::new(), lower: None, unread: BTreeMap::new(), named: Vec::new(), key: None });
            if key.is_some() && held.key != key {
                held.key = key;
            }
            if held.rates != rates {
                Self::rebank(held, hour);
                for (column, rate) in &rates {
                    let Rate::Unread(why) = rate else { continue };
                    let reason = || if why.is_empty() { UNREAD.to_owned() } else { why.to_string() };
                    if self.independent {
                        held.unread.entry(column.to_string()).or_insert_with(reason);
                    } else {
                        held.lower.get_or_insert_with(reason);
                    }
                }
                held.rates = rates;
            }
            if held.named != named {
                held.named = named;
            }
        }
        if !whole {
            for row in rekeyed {
                let Some(&id) = self.rows.get(&chain_row_id(row.as_str())) else { continue };
                let key = self.inner.keys().and_then(|keys| keys.get_bytes(row)).map(std::borrow::Cow::into_owned);
                if key.is_some() && self.held.get(&id).is_some_and(|held| held.key != key) {
                    if let Some(held) = self.held.get_mut(&id) {
                        held.key = key;
                    }
                    changed.push(id);
                }
            }
        }
        for id in gone {
            if self.held.get(&id).is_some_and(|held| held.rates.values().any(|rate| *rate != Rate::Known(0))) {
                changed.push(id);
                if let Some(held) = self.held.get_mut(&id) {
                    Self::rebank(held, hour);
                    for rate in held.rates.values_mut() {
                        *rate = Rate::Known(0);
                    }
                }
            }
        }
        (columns_changed, changed)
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
            && crate::keyed::NameKey::of(bytes).is_ok()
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
            let kept: BTreeSet<Arc<str>> = self.held.iter().flat_map(|(_, held)| held.rates.keys().chain(held.banked.keys()).cloned()).collect();
            for key in kept {
                if !self.measured.iter().any(|m| m.key == key) {
                    self.measured.push(Column::new(Arc::clone(&key), Arc::clone(&key)).format(Format::Number(widget_data::NumberFormat::new(DECIMALS))));
                }
            }
            self.measured.sort_by(|a, b| a.key.cmp(&b.key));
            self.head = None;
        }
        let reset = self.told_columns_moved();
        if reset {
            let columns = self.columns();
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
        let changed = self.inner.take_changed(&mut self.moved);
        let rekeyed = self.inner.keys_mut().map(Keyed::take_changed).unwrap_or_default();
        if let Some(why) = at.try_holders().and_then(|h| h.holding().refused()) {
            let why = why.to_owned();
            self.recount = true;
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
        if !changed && rekeyed.is_empty() && self.refused.is_none() && !at.fresh && !rebuilding && !whole {
            return;
        }
        let refused = self.refused.take().is_some();
        let (columns_changed, ids) = self.count(at.hour, &rekeyed, at.fresh || refused || rebuilding || whole);
        if columns_changed || refused || rebuilding || self.shown.columns().len() != base(&self.spec).len() + 2 * self.measured.len() {
            self.emit();
        } else if !ids.is_empty() {
            self.emit_changed(Some(&ids));
        }
    }

    fn gap(&mut self, why: &str) {
        self.inner.gap(why);
        let _ = self.inner.settle();
        self.recount = true;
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
        self.recount = true;
        self.lower_all(hour, why);
        self.emit();
    }

    fn joined(&mut self, seam: crate::fold::Seam) {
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

    fn take_changed(&mut self, out: &mut crate::Changed) -> bool {
        self.held.settle();
        self.keyed.settle();
        self.shown.take_changed(out)
    }

    fn table(&self) -> &dyn crate::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn crate::ShownOut {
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
            self.head = None;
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
            self.head = None;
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
