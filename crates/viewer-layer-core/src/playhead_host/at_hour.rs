use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;
use std::time::Instant;

use recording::{AliveAt, At, ColumnAt, ColumnId, Field, Generation, Interest, Keys, Line, Reader, Refusal};
use replay_columnar::state::Kind;
use replay_data::{Hour, rows::TableId, scope::CaptureMode};

use super::mirror::{Mirror, Mirrors, Names};
use super::{Declaring, declare, hand_naval};
use crate::layers::{Layer, Published, Read, Settling, Upstream, View};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread {
    NotReady,
    Outside { first: Hour, last: Hour },
    Beyond { through: Hour },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayerAt {
    Shown(Hour),
    Waiting,
    NotReady,
    Refused(String),
}

struct Declared {
    table: TableId,
    read: Read,
}

pub struct HourTables {
    reader: Reader,
    line: Line,
    kinds: Arc<Vec<Vec<Kind>>>,
    capture: Option<CaptureMode>,
    declared: Vec<Declared>,
    interest: Vec<Interest>,
    names: Names,
    mirrors: Mirrors,
    hour: Option<Hour>,
}

fn recorded(table: TableId) -> recording::TableId {
    recording::TableId::from(table)
}

fn column_of(table: TableId, field: Field) -> ColumnId {
    ColumnId { table: recorded(table), field }
}

fn value(column: usize) -> Field {
    Field::Value(u16::try_from(column).unwrap_or(u16::MAX))
}

fn refuse(reads: &mut [Result<BTreeSet<usize>, String>], ready: &mut [bool], at: usize, error: io::Error) {
    (reads[at], ready[at]) = (Err(error.to_string()), false);
}

fn named(refusal: &Refusal) -> String {
    match refusal {
        Refusal::Refused { name, detail } => format!("{name}: {detail}"),
        Refusal::Gap(gap) => format!("a gap in the recording: {}", gap.reason),
        Refusal::Outside { first, last } => format!("outside the recorded hours {first} to {last}"),
        Refusal::Beyond { through } => format!("beyond the last recorded hour {through}"),
        Refusal::Cancelled => "the read was cancelled".to_owned(),
        Refusal::Late => "the read was late".to_owned(),
    }
}

impl HourTables {
    pub fn new(reader: Reader, line: Line, kinds: Arc<Vec<Vec<Kind>>>, capture: Option<CaptureMode>) -> Self {
        Self { reader, line, kinds, capture, declared: Vec::new(), interest: Vec::new(), names: Names::default(), mirrors: Mirrors::default(), hour: None }
    }

    pub fn reader(&self) -> &Reader {
        &self.reader
    }

    pub fn line(&self) -> &Line {
        &self.line
    }

    pub fn kinds(&self) -> &[Vec<Kind>] {
        &self.kinds
    }

    pub fn interest(&self) -> &[Interest] {
        &self.interest
    }

    pub fn hour(&self) -> Option<Hour> {
        self.hour
    }

    pub fn mirrors(&self) -> &Mirrors {
        &self.mirrors
    }

    pub fn bytes(&self) -> usize {
        self.mirrors.iter().map(Mirror::bytes).sum::<usize>() + self.names.bytes()
    }

    pub fn declare(&mut self, reads: &BTreeMap<usize, Read>) {
        let kept: BTreeSet<usize> = reads.keys().copied().collect();
        for gone in self.declared.iter().map(|declared| declared.table.index()).filter(|table| !kept.contains(table)) {
            drop(self.mirrors.remove(gone));
        }
        self.declared.clear();
        self.interest.clear();
        for (&index, read) in reads {
            let Some(&table) = TableId::ALL.get(index) else { continue };
            let kinds = self.kinds.get(index).map_or(&[][..], Vec::as_slice);
            let fits = self.mirrors.get(table).is_some_and(|mirror| mirror.held_columns().eq(read.columns.iter().copied().filter(|&column| column < kinds.len())) && mirror.keyed() == read.keyed);
            if !fits {
                drop(self.mirrors.insert(Box::new(Mirror::at_hour(table, kinds, &read.columns, &read.watched, read.keyed, self.capture))));
                self.hour = None;
            }
            self.interest.push(Interest { column: column_of(table, Field::Alive), keys: Keys::All });
            self.interest.extend(read.columns.iter().map(|&column| Interest { column: column_of(table, value(column)), keys: Keys::All }));
            self.declared.push(Declared { table, read: read.clone() });
        }
        self.reader.interest(&self.line, &self.interest);
    }

    pub fn read(&mut self, hour: Hour, generation: &Generation, deadline: Option<Instant>) -> Result<&Mirrors, Unread> {
        let Self { reader, line, kinds, declared, names, mirrors, hour: held, .. } = self;
        let at = At { revision: reader.revision(), line: line.id, hour };
        let mut batch = reader.batch(generation);
        let alive_asked: Vec<_> = declared.iter().map(|table| batch.alive(&at, recorded(table.table), Keys::All)).collect();
        let columns_asked: Vec<_> = declared.iter().flat_map(|table| table.read.columns.iter().map(move |&column| (table.table, column))).map(|(table, column)| batch.column(&at, column_of(table, value(column)), Keys::All)).collect();
        let mut answers = batch.run(deadline);
        let alive: Vec<Result<AliveAt<'_>, Refusal>> = alive_asked.into_iter().map(|slot| answers.take(slot)).collect();
        let columns: Vec<Result<ColumnAt<'_>, Refusal>> = columns_asked.into_iter().map(|slot| answers.take(slot)).collect();
        let refusals = alive.iter().filter_map(|answer| answer.as_ref().err()).chain(columns.iter().filter_map(|answer| answer.as_ref().err()));
        let mut gap = false;
        for refusal in refusals {
            match refusal {
                Refusal::Late | Refusal::Cancelled => {
                    *held = None;
                    return Err(Unread::NotReady);
                }
                Refusal::Outside { first, last } => {
                    *held = None;
                    return Err(Unread::Outside { first: *first, last: *last });
                }
                Refusal::Beyond { through } => {
                    *held = None;
                    return Err(Unread::Beyond { through: *through });
                }
                Refusal::Gap(_) => gap = true,
                Refusal::Refused { .. } => {}
            }
        }
        let mut answered: Vec<ColumnAt<'_>> = Vec::new();
        let mut columns = columns.into_iter();
        for (table, alive) in declared.iter().zip(alive) {
            answered.clear();
            let mut refused = None;
            for answer in columns.by_ref().take(table.read.columns.len()) {
                match answer {
                    Ok(column) => answered.push(column),
                    Err(refusal) => refused = refused.or_else(|| Some(named(&refusal))),
                }
            }
            let Some(mirror) = mirrors.get_mut(table.table) else { continue };
            let why = |refusal: String| format!("{:?} cannot be read: {refusal}", table.table);
            match alive {
                _ if gap => mirror.fill_gap(hour),
                Err(refusal) => mirror.fill_refused(&why(named(&refusal)), hour, names),
                Ok(_) if refused.is_some() => mirror.fill_refused(&why(refused.take().unwrap_or_default()), hour, names),
                Ok(alive) => mirror.fill(kinds.get(table.table.index()).map_or(&[][..], Vec::as_slice), &alive, &answered, hour, names),
            }
        }
        *held = Some(hour);
        Ok(mirrors)
    }
}

pub struct Composer {
    tables: HourTables,
    layers: Vec<Box<dyn Layer>>,
    names: Vec<&'static str>,
    view: View,
    reads: Vec<Result<BTreeSet<usize>, String>>,
    upstream: Vec<Vec<usize>>,
    ready: Vec<bool>,
    composed: u64,
    hour: Option<Hour>,
    pending: Option<Hour>,
}

impl Composer {
    pub fn new(tables: HourTables, layers: Vec<Box<dyn Layer>>, view: View) -> Self {
        let names = layers.iter().map(|layer| layer.name()).collect();
        let mut composer = Self { tables, layers, names, view, reads: Vec::new(), upstream: Vec::new(), ready: Vec::new(), composed: 0, hour: None, pending: None };
        composer.declare();
        composer
    }

    fn declare(&mut self) {
        let kinds = Arc::clone(&self.tables.kinds);
        let Declaring { union, reads, upstream, .. } = declare(&kinds, &mut self.layers, &self.view);
        self.tables.declare(&union);
        self.ready = vec![false; self.layers.len()];
        (self.reads, self.upstream, self.hour) = (reads, upstream, None);
    }

    pub fn set_view(&mut self, view: View) {
        if view != self.view {
            self.view = view;
            self.declare();
        }
    }

    pub fn tables(&self) -> &HourTables {
        &self.tables
    }

    pub fn layers(&self) -> &[Box<dyn Layer>] {
        &self.layers
    }

    pub fn hour(&self) -> Option<Hour> {
        self.hour
    }

    pub fn exact(&self, hour: Hour) -> bool {
        self.hour == Some(hour) && self.pending.is_none()
    }

    pub fn state(&self, at: usize) -> LayerAt {
        match (&self.reads[at], self.ready[at], self.pending, self.hour) {
            (Err(why), ..) => LayerAt::Refused(why.clone()),
            (Ok(_), _, Some(_), _) | (Ok(_), false, ..) | (Ok(_), true, None, None) => LayerAt::NotReady,
            (Ok(_), true, None, Some(hour)) => match self.layers[at].published() {
                Published::Current => LayerAt::Shown(hour),
                Published::At(_) | Published::Cadence(_) | Published::Nothing => LayerAt::Waiting,
            },
        }
    }

    pub fn compose(&mut self, hour: Hour, generation: &Generation, deadline: Option<Instant>) -> Result<(), Unread> {
        let Self { tables, layers, names, reads, upstream, ready, composed, hour: shown, pending, .. } = self;
        let mirrors = match tables.read(hour, generation, deadline) {
            Ok(mirrors) => mirrors,
            Err(unread) => {
                *pending = Some(hour);
                return Err(unread);
            }
        };
        *composed += 1;
        for at in 0..layers.len() {
            ready[at] = false;
            if reads[at].is_err() || upstream[at].iter().any(|&upper| !ready[upper]) {
                continue;
            }
            let (before, rest) = layers.split_at_mut(at);
            match rest[0].compose_with(mirrors, &Upstream::new(before)) {
                Ok(()) => ready[at] = true,
                Err(error) => refuse(reads, ready, at, error),
            }
        }
        let (mut joins, mut dated) = (vec![false; layers.len()], vec![false; layers.len()]);
        for at in 0..layers.len() {
            if !ready[at] {
                continue;
            }
            let (before, rest) = layers.split_at_mut(at);
            let (layer, above) = (&mut rest[0], Upstream::new(before));
            let settled = if layer.timed() {
                dated[at] = true;
                layer.settle_with(mirrors, &above, Settling::Whole)
            } else {
                match layer.ask(mirrors, &above) {
                    Ok(asked) => {
                        joins[at] = asked || upstream[at].iter().any(|&upper| joins[upper]);
                        if joins[at] { Ok(()) } else { layer.settle_with(mirrors, &above, Settling::Whole) }
                    }
                    Err(error) => Err(error),
                }
            };
            if let Err(error) = settled {
                refuse(reads, ready, at, error);
            }
        }
        hand_naval(names, layers, reads, ready);
        for at in 0..layers.len() {
            if dated[at] && ready[at]
                && let Err(error) = layers[at].timed_at(hour, *composed)
            {
                refuse(reads, ready, at, error);
            }
        }
        for at in 0..layers.len() {
            if !(joins[at] && ready[at]) {
                continue;
            }
            let (before, rest) = layers.split_at_mut(at);
            if let Err(error) = rest[0].join(mirrors, &Upstream::new(before), Settling::Whole) {
                refuse(reads, ready, at, error);
            }
        }
        for at in 0..layers.len() {
            if ready[at]
                && let Err(error) = layers[at].stage()
            {
                refuse(reads, ready, at, error);
            }
        }
        (*shown, *pending) = (Some(hour), None);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
