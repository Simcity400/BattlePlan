use std::collections::BTreeMap;
use std::io;

use replay_columnar::manifest::Status;
use replay_columnar::state::Kind;
use replay_columnar::store::{Store, TableState, TableView, Value};
use replay_data::rows::TableId;
use widget_data::model::{CodecError, Reader, Writer};

pub trait DirectTable: Sync {
    fn table(&self) -> TableId;
    fn status(&self) -> Status;
    fn reason(&self) -> Option<&str>;
    fn columns(&self) -> &[usize];
    fn kinds(&self) -> &[Kind];
    fn sampled(&self) -> Option<i32> {
        None
    }
    fn rows(&self) -> Vec<(u32, u128)>;
    fn len(&self) -> usize {
        self.rows().len()
    }
    fn slot(&self, key: u128) -> Option<u32>;
    fn key(&self, slot: u32) -> Option<u128>;
    fn read_row(&self, slot: u32) -> bool;
    fn number(&self, column: usize, slot: u32) -> Option<i64>;
    fn recorded(&self, column: usize, slot: u32) -> bool;
    fn text(&self, column: usize, slot: u32) -> Option<&[u8]>;
    fn list(&self, column: usize, slot: u32) -> Option<&[u8]>;
    fn find_text_icase_keys(&self, column: usize, targets: &[&[u8]]) -> Vec<u128> {
        let mut out = Vec::new();
        for (slot, key) in self.rows() {
            if let Some(bytes) = self.text(column, slot) {
                let c_bytes = match bytes.iter().position(|&b| b == 0) {
                    Some(z) => &bytes[..z],
                    None => bytes,
                };
                if targets.iter().any(|t| c_bytes.len() == t.len() && c_bytes.eq_ignore_ascii_case(t)) {
                    out.push(key);
                }
            }
        }
        out
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Source<'a> {
    Store {
        input: &'a StoreInput,
        store: &'a Store,
    },
    Direct(&'a dyn DirectTable),
}

impl<'a> Source<'a> {
    pub(crate) fn table(self) -> TableId {
        match self {
            Self::Store { input, .. } => input.table,
            Self::Direct(d) => d.table(),
        }
    }

    pub(crate) fn status(self) -> Status {
        match self {
            Self::Store { input, store } => store.table_state(input.index).map_or(Status::NotRecorded, TableState::status),
            Self::Direct(d) => d.status(),
        }
    }

    pub(crate) fn anew(self) -> bool {
        match self {
            Self::Store { input, .. } => input.anew,
            Self::Direct(_) => true,
        }
    }

    pub(crate) fn resumed(self) -> bool {
        match self {
            Self::Store { input, .. } => input.resumed,
            Self::Direct(_) => false,
        }
    }

    pub(crate) fn is_log(self) -> bool {
        match self {
            Self::Store { input, .. } => input.log.is_some(),
            Self::Direct(_) => false,
        }
    }

    pub(crate) fn inserted(self) -> &'a [u32] {
        match self {
            Self::Store { input, .. } => &input.inserted,
            Self::Direct(_) => &[],
        }
    }

    pub(crate) fn deleted(self) -> &'a [(u32, u128)] {
        match self {
            Self::Store { input, .. } => &input.deleted,
            Self::Direct(_) => &[],
        }
    }

    pub(crate) fn written(self) -> (&'a [Vec<u32>], &'a [usize]) {
        match self {
            Self::Store { input, .. } => (&input.written, &input.columns),
            Self::Direct(d) => (&[], d.columns()),
        }
    }

    pub(crate) fn columns(self) -> &'a [usize] {
        match self {
            Self::Store { input, .. } => &input.columns,
            Self::Direct(d) => d.columns(),
        }
    }

    pub(crate) fn sampled(self) -> Option<i32> {
        match self {
            Self::Store { input, store } => store.table_state(input.index).and_then(TableState::sampled_at),
            Self::Direct(d) => d.sampled(),
        }
    }

    pub(crate) fn witnessed(self) -> &'a [u32] {
        match self {
            Self::Store { input, .. } => &input.witnessed,
            Self::Direct(_) => &[],
        }
    }

    fn view(self) -> Option<TableView<'a>> {
        match self {
            Self::Store { input, store } => Some(match &input.log {
                Some(log) => TableView::new(&log.cells, store.kinds(input.index), store.strings()),
                None => store.view(input.index),
            }),
            Self::Direct(_) => None,
        }
    }

    pub(crate) fn rows(self) -> Vec<(u32, u128)> {
        match self {
            Self::Store { .. } => {
                let view = self.view().expect("store view");
                view.rows().filter_map(|slot| Some((slot, view.key(slot)?))).collect()
            }
            Self::Direct(d) => d.rows(),
        }
    }

    pub(crate) fn len(self) -> usize {
        match self {
            Self::Store { .. } => self.view().expect("store view").live().count(),
            Self::Direct(d) => d.len(),
        }
    }

    pub(crate) fn key(self, slot: u32) -> Option<u128> {
        match self {
            Self::Store { .. } => self.view().expect("store view").key(slot),
            Self::Direct(d) => d.key(slot),
        }
    }

    pub(crate) fn witnessed_row(self, slot: u32) -> bool {
        match self {
            Self::Store { input, store } => match self.status() {
                Status::Complete => self.view().expect("store view").key(slot).is_some(),
                Status::Truncated { .. } => {
                    let read_rows = match &input.log {
                        Some(log) => Some(log.view.as_slice()),
                        None => store.table_state(input.index).and_then(TableState::view),
                    };
                    read_rows.is_some_and(|rows| rows.binary_search(&slot).is_ok())
                }
                Status::NotRecorded | Status::Unavailable { .. } => false,
            },
            Self::Direct(d) => match d.status() {
                Status::Complete => d.key(slot).is_some(),
                Status::Truncated { .. } => d.read_row(slot),
                Status::NotRecorded | Status::Unavailable { .. } => false,
            },
        }
    }

    pub(crate) fn reason(self) -> Option<&'a str> {
        match self {
            Self::Store { store, .. } => match self.status() {
                Status::Unavailable { reason } => Some(store.strings().get(reason).and_then(|text| std::str::from_utf8(text).ok()).unwrap_or("A table's reason is not text")),
                _ => None,
            },
            Self::Direct(d) => d.reason(),
        }
    }

    pub(crate) fn slot(self, key: u128) -> Option<u32> {
        match self {
            Self::Store { .. } => self.view().expect("store view").slot(key),
            Self::Direct(d) => d.slot(key),
        }
    }

    pub(crate) fn kinds(self) -> &'a [Kind] {
        match self {
            Self::Store { input, store } => store.kinds(input.index),
            Self::Direct(d) => d.kinds(),
        }
    }

    pub(crate) fn number(self, column: usize, slot: u32) -> Option<i64> {
        match self {
            Self::Store { .. } => self.view().expect("store view").number(column, slot),
            Self::Direct(d) => d.number(column, slot),
        }
    }

    pub(crate) fn recorded(self, column: usize, slot: u32) -> bool {
        match self {
            Self::Store { .. } => {
                let view = self.view().expect("store view");
                view.key(slot).is_some() && view.recorded(column, slot)
            }
            Self::Direct(d) => d.recorded(column, slot),
        }
    }

    pub(crate) fn text(self, column: usize, slot: u32) -> Option<&'a [u8]> {
        match self {
            Self::Store { .. } => {
                let view = self.view().expect("store view");
                view.text(column, slot).and_then(|id| view.string(id))
            }
            Self::Direct(d) => d.text(column, slot),
        }
    }

    pub(crate) fn list(self, column: usize, slot: u32) -> Option<&'a [u8]> {
        match self {
            Self::Store { .. } => self.view().expect("store view").list(column, slot),
            Self::Direct(d) => d.list(column, slot),
        }
    }

    pub(crate) fn find_text_icase_keys(self, column: usize, targets: &[&[u8]]) -> Vec<u128> {
        match self {
            Self::Store { .. } => {
                let view = self.view().expect("store view");
                let mut out = Vec::new();
                for slot in view.rows() {
                    if let Some(bytes) = view.text(column, slot).and_then(|id| view.string(id)) {
                        let c_bytes = match bytes.iter().position(|&b| b == 0) {
                            Some(z) => &bytes[..z],
                            None => bytes,
                        };
                        if targets.iter().any(|t| c_bytes.len() == t.len() && c_bytes.eq_ignore_ascii_case(t))
                            && let Some(key) = view.key(slot)
                        {
                            out.push(key);
                        }
                    }
                }
                out
            }
            Self::Direct(d) => d.find_text_icase_keys(column, targets),
        }
    }
}

struct LogMirror {
    cells: TableState,
    slots: BTreeMap<u64, u32>,
    view: Vec<u32>,
}

pub struct StoreInput {
    table: TableId,
    index: usize,
    columns: Vec<usize>,
    column_map: Vec<u16>,
    keyed: bool,
    anew: bool,
    resumed: bool,
    inserted: Vec<u32>,
    deleted: Vec<(u32, u128)>,
    written: Vec<Vec<u32>>,
    witnessed: Vec<u32>,
    log: Option<Box<LogMirror>>,
}

impl StoreInput {
    pub fn table(&self) -> TableId {
        self.table
    }

    pub fn keyed(&self) -> bool {
        self.keyed
    }

    fn clear(&mut self) {
        self.anew = false;
        self.resumed = false;
        self.inserted.clear();
        self.deleted.clear();
        self.written.iter_mut().for_each(Vec::clear);
        self.witnessed.clear();
    }

    fn state_hour(&mut self, store: &Store, whole: bool, resumed: bool) {
        let Some(hour) = store.log().tables.get(self.index) else { return };
        if !whole && !resumed && !hour.present && !hour.whole {
            return;
        }
        let Some(state) = store.table_state(self.index) else { return };
        self.anew = whole || resumed || hour.whole;
        self.resumed = resumed && !whole && !hour.whole;
        if !hour.inserted.is_empty() {
            self.inserted.extend(hour.inserted.iter().copied().filter(|&slot| state.live().get(slot)));
            if self.inserted.len() > 1 && !self.inserted.windows(2).all(|pair| pair[0] < pair[1]) {
                self.inserted.sort_unstable();
                self.inserted.dedup();
            }
        }
        self.deleted.extend_from_slice(&hour.deleted);
        for (column, slots) in hour.written_columns() {
            if let Some(&at) = self.column_map.get(usize::from(column))
                && at != u16::MAX
            {
                let dest = &mut self.written[usize::from(at)];
                let had = !dest.is_empty();
                dest.extend_from_slice(slots);
                if had && dest.len() > 1 {
                    dest.sort_unstable();
                    dest.dedup();
                }
            }
        }
        self.witnessed.extend_from_slice(&hour.witnessed);
    }

    fn log_hour(&mut self, store: &Store, whole: bool) -> io::Result<()> {
        let Some(hour) = store.log().tables.get(self.index) else { return Ok(()) };
        let truncated = store.table_state(self.index).is_some_and(|state| matches!(state.status(), Status::Truncated { .. }));
        let appended = store.view(self.index);
        let log = self.log.as_deref_mut().expect("a log table's mirror");
        if whole {
            log.cells = TableState::new(store.kinds(self.index));
            if self.keyed {
                log.cells.try_index_keys()?;
            }
            log.slots.clear();
            self.anew = true;
        }
        let rows = appended.state();
        for at in 0..hour.appended {
            let ordinal = hour.appended_from + u64::from(at);
            if log.slots.contains_key(&ordinal) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, format!("A log appends row {ordinal}, which it lists already")));
            }
            let key = rows.key(at).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("A log's appended row {at} holds no key")))?;
            let slot = log.cells.put_row_from(key, rows, at, &self.columns)?;
            log.slots.insert(ordinal, slot);
            self.inserted.push(slot);
        }
        for range in &hour.forgotten {
            let gone: Vec<(u64, u32)> = log.slots.range(range.clone()).map(|(&ordinal, &slot)| (ordinal, slot)).collect();
            for (ordinal, slot) in gone {
                log.slots.remove(&ordinal);
                let key = log.cells.remove_row(slot)?;
                match self.inserted.iter().position(|&held| held == slot) {
                    Some(at) => {
                        self.inserted.swap_remove(at);
                    }
                    None => self.deleted.push((slot, key)),
                }
            }
        }
        self.inserted.sort_unstable();
        log.view.clear();
        if truncated {
            log.view.extend(log.cells.live().ones());
        }
        Ok(())
    }
}

pub struct StoreInputs {
    inputs: Vec<StoreInput>,
}

impl StoreInputs {
    pub fn new(store: &Store, tables: &[(TableId, Vec<usize>, bool)]) -> Self {
        let inputs = tables
            .iter()
            .map(|(table, columns, keyed)| {
                let index = table.index();
                let mut columns = columns.clone();
                columns.sort_unstable();
                columns.dedup();
                let log = store.logs().get(index).copied().unwrap_or(false).then(|| {
                    Box::new(LogMirror { cells: TableState::new(store.kinds(index)), slots: BTreeMap::new(), view: Vec::new() })
                });
                let max_col = columns.last().copied().map_or(0, |c| c + 1);
                let mut column_map = vec![u16::MAX; max_col];
                for (at, &col) in columns.iter().enumerate() {
                    column_map[col] = at as u16;
                }
                StoreInput {
                    table: *table,
                    index,
                    written: vec![Vec::new(); columns.len()],
                    columns,
                    column_map,
                    keyed: *keyed,
                    anew: false,
                    resumed: false,
                    inserted: Vec::new(),
                    deleted: Vec::new(),
                    witnessed: Vec::new(),
                    log,
                }
            })
            .collect();
        Self { inputs }
    }

    pub fn inputs(&self) -> &[StoreInput] {
        &self.inputs
    }

    pub fn hour(&mut self, store: &Store, whole: bool) -> io::Result<()> {
        for input in &mut self.inputs {
            input.clear();
            if input.log.is_some() {
                input.log_hour(store, whole)?;
            } else {
                input.state_hour(store, whole, false);
            }
        }
        Ok(())
    }

    pub fn statuses(&self, store: &Store, out: &mut [Option<Status>]) {
        for (held, input) in out.iter_mut().zip(&self.inputs) {
            *held = Some(Source::Store { input, store }.status());
        }
    }

    pub fn resumed_hour(&mut self, store: &Store) -> io::Result<()> {
        for input in &mut self.inputs {
            input.clear();
            if input.log.is_some() {
                input.log_hour(store, false)?;
            } else {
                input.state_hour(store, false, true);
            }
        }
        Ok(())
    }

    pub fn listings(&self) -> Listings {
        let logs = self
            .inputs
            .iter()
            .filter_map(|input| {
                let log = input.log.as_deref()?;
                let width = log.cells.columns().len();
                let rows = log.cells.rows().map(|slot| (slot, log.cells.key(slot).unwrap_or_default(), (0..width).map(|column| HeldCell::of(log.cells.value(column, slot))).collect())).collect();
                Some(HeldLog { table: input.index as u64, slots: log.slots.iter().map(|(&ordinal, &slot)| (ordinal, slot)).collect(), rows })
            })
            .collect();
        Listings { logs }
    }

    pub fn restore(&mut self, store: &Store, listings: &Listings) -> io::Result<()> {
        for held in &listings.logs {
            let input = self
                .inputs
                .iter_mut()
                .find(|input| input.index as u64 == held.table && input.log.is_some())
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("The saved log listing names table {}, which this build does not read as a log", held.table)))?;
            let mut cells = TableState::new(store.kinds(input.index));
            if input.keyed {
                cells.try_index_keys()?;
            }
            for (slot, key, row) in &held.rows {
                let values: Vec<Value<'_>> = row.iter().map(HeldCell::value).collect();
                cells.restore_row(*slot, *key, &values)?;
            }
            if let Some(log) = input.log.as_deref_mut() {
                log.cells = cells;
                log.slots = held.slots.iter().copied().collect();
                log.view.clear();
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum HeldCell {
    Unrecorded,
    Missing,
    Number(u64),
    Text(u32),
    List(Vec<u8>),
}

impl HeldCell {
    fn of(value: Value<'_>) -> Self {
        match value {
            Value::Unrecorded => HeldCell::Unrecorded,
            Value::Missing => HeldCell::Missing,
            Value::Number(bits) => HeldCell::Number(bits),
            Value::Text(id) => HeldCell::Text(id),
            Value::List(bytes) => HeldCell::List(bytes.to_vec()),
        }
    }

    fn value(&self) -> Value<'_> {
        match self {
            HeldCell::Unrecorded => Value::Unrecorded,
            HeldCell::Missing => Value::Missing,
            HeldCell::Number(bits) => Value::Number(*bits),
            HeldCell::Text(id) => Value::Text(*id),
            HeldCell::List(bytes) => Value::List(bytes),
        }
    }

    fn put(&self, w: &mut Writer) {
        match self {
            HeldCell::Unrecorded => w.u8(0),
            HeldCell::Missing => w.u8(1),
            HeldCell::Number(bits) => {
                w.u8(2);
                w.u64(*bits);
            }
            HeldCell::Text(id) => {
                w.u8(3);
                w.u64(u64::from(*id));
            }
            HeldCell::List(bytes) => {
                w.u8(4);
                w.list(bytes, |w, &byte| w.u8(byte));
            }
        }
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match r.u8()? {
            0 => HeldCell::Unrecorded,
            1 => HeldCell::Missing,
            2 => HeldCell::Number(r.u64()?),
            3 => HeldCell::Text(u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?),
            4 => HeldCell::List(r.list(|r| r.u8())?),
            tag => return Err(CodecError::BadTag(tag)),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct HeldLog {
    table: u64,
    slots: Vec<(u64, u32)>,
    rows: Vec<(u32, u128, Vec<HeldCell>)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listings {
    logs: Vec<HeldLog>,
}

pub fn u32_of(r: &mut Reader<'_>) -> Result<u32, CodecError> {
    u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)
}

impl Listings {
    pub fn put(&self, w: &mut Writer) {
        w.list(&self.logs, |w, log| {
            w.u64(log.table);
            w.list(&log.slots, |w, &(ordinal, slot)| {
                w.u64(ordinal);
                w.u64(u64::from(slot));
            });
            w.list(&log.rows, |w, (slot, key, cells)| {
                w.u64(u64::from(*slot));
                w.uv(*key);
                w.list(cells, |w, cell| cell.put(w));
            });
        });
    }

    pub fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let logs = r.list(|r| {
            let table = r.u64()?;
            let slots = r.list(|r| Ok((r.u64()?, u32_of(r)?)))?;
            let rows = r.list(|r| Ok((u32_of(r)?, r.uv()?, r.list(HeldCell::take)?)))?;
            Ok(HeldLog { table, slots, rows })
        })?;
        Ok(Listings { logs })
    }
}

pub fn put_status(w: &mut Writer, status: Option<Status>) {
    match status {
        None => w.u8(0),
        Some(Status::NotRecorded) => w.u8(1),
        Some(Status::Complete) => w.u8(2),
        Some(Status::Truncated { missing }) => {
            w.u8(3);
            w.u64(u64::from(missing));
        }
        Some(Status::Unavailable { reason }) => {
            w.u8(4);
            w.u64(u64::from(reason));
        }
    }
}

pub fn take_status(r: &mut Reader<'_>) -> Result<Option<Status>, CodecError> {
    Ok(match r.u8()? {
        0 => None,
        1 => Some(Status::NotRecorded),
        2 => Some(Status::Complete),
        3 => Some(Status::Truncated { missing: u32_of(r)? }),
        4 => Some(Status::Unavailable { reason: u32_of(r)? }),
        tag => return Err(CodecError::BadTag(tag)),
    })
}
