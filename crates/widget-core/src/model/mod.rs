pub mod cell;
pub mod codec;
pub mod log;
pub mod series;
pub mod table;

use std::fmt;
use std::sync::Arc;

pub use cell::{Cell, Paint, RowKey};
pub use codec::{Codec, CodecError, Reader, Writer};
pub use log::{AppendError, Log, LogDelta};
pub use series::{Line, Reading, Series, SeriesDelta, SeriesError, SeriesStep, Summary};
pub use table::{Column, Row, Table, TableDelta, TableError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeltaError {
    DuplicateKey,
    Width,
    UnknownKey,
    Column,
    Position,
    Bound,
    Reading,
    Kind,
    Schema,
    Overflow,
}

impl fmt::Display for DeltaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DeltaError::DuplicateKey => "the delta names one row key twice, or adds a row key the model already holds",
            DeltaError::Width => "the delta adds a row with the wrong number of cells",
            DeltaError::UnknownKey => "the delta names a row the model does not hold",
            DeltaError::Column => "the delta names a column the model does not have",
            DeltaError::Position => "the delta moves a row past the end of the model, or two rows to one position",
            DeltaError::Bound => "the delta leaves the log holding more rows than its bound",
            DeltaError::Reading => "the delta gives a line a reading it cannot take",
            DeltaError::Kind => "the delta is for a different kind of model",
            DeltaError::Overflow => "the delta numbers a row past the last position a log can hold",
            DeltaError::Schema => "the delta leaves a table whose columns do not fit the model's form",
        })
    }
}

impl std::error::Error for DeltaError {}

pub trait Model: Sized {
    type Delta: Codec + PartialEq;

    fn diff(&self, next: &Self) -> Self::Delta;

    fn apply(&mut self, delta: &Self::Delta) -> Result<(), DeltaError>;
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Spec<S>(pub S);

impl<S: Clone + PartialEq + Codec> Model for Spec<S> {
    type Delta = Option<S>;

    fn diff(&self, next: &Self) -> Option<S> {
        (self.0 != next.0).then(|| next.0.clone())
    }

    fn apply(&mut self, delta: &Option<S>) -> Result<(), DeltaError> {
        if let Some(s) = delta {
            self.0 = s.clone();
        }
        Ok(())
    }
}

impl<S: Codec> Codec for Option<S> {
    fn encode(&self, w: &mut Writer) {
        w.opt(self, |w, s| s.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        r.opt(S::decode)
    }
}

impl<S: Codec> Codec for Spec<S> {
    fn encode(&self, w: &mut Writer) {
        self.0.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        S::decode(r).map(Spec)
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Scalars(Vec<(Arc<str>, Cell)>);

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ScalarsDelta {
    pub set: Vec<(Arc<str>, Cell)>,
    pub removed: Vec<Arc<str>>,
}

impl Scalars {
    pub fn get(&self, key: &str) -> &Cell {
        static EMPTY: Cell = Cell::Empty;
        self.0.iter().find(|(k, _)| &**k == key).map_or(&EMPTY, |(_, c)| c)
    }

    pub fn set(&mut self, key: impl Into<Arc<str>>, cell: Cell) {
        let key = key.into();
        match self.0.binary_search_by(|(k, _)| k.cmp(&key)) {
            Ok(i) => self.0[i].1 = cell,
            Err(i) => self.0.insert(i, (key, cell)),
        }
    }
}

impl Model for Scalars {
    type Delta = ScalarsDelta;

    fn diff(&self, next: &Self) -> ScalarsDelta {
        let set = next.0.iter().filter(|(k, c)| self.get(k) != c || !self.0.iter().any(|(j, _)| j == k)).cloned().collect();
        let removed = self.0.iter().filter(|(k, _)| !next.0.iter().any(|(j, _)| j == k)).map(|(k, _)| k.clone()).collect();
        ScalarsDelta { set, removed }
    }

    fn apply(&mut self, d: &ScalarsDelta) -> Result<(), DeltaError> {
        self.0.retain(|(k, _)| !d.removed.contains(k));
        for (k, c) in &d.set {
            self.set(k.clone(), c.clone());
        }
        Ok(())
    }
}

impl Codec for Scalars {
    fn encode(&self, w: &mut Writer) {
        w.list(&self.0, |w, (k, c)| {
            w.str(k);
            c.encode(w);
        });
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let s = r.list(|r| Ok((r.str()?, Cell::decode(r)?)))?;
        if !s.is_sorted_by(|a, b| a.0 < b.0) {
            return Err(CodecError::BadNumber);
        }
        Ok(Scalars(s))
    }
}

impl Codec for ScalarsDelta {
    fn encode(&self, w: &mut Writer) {
        w.list(&self.set, |w, (k, c)| {
            w.str(k);
            c.encode(w);
        });
        w.list(&self.removed, |w, k| w.str(k));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let set = r.list(|r| Ok((r.str()?, Cell::decode(r)?)))?;
        Ok(ScalarsDelta { set, removed: r.list(Reader::str)? })
    }
}

#[cfg(test)]
mod tests;
