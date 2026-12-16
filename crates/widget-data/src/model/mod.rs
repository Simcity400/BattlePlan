pub mod cell;
pub mod codec;
pub mod darkness;
pub mod log;
pub mod series;
pub mod table;

use std::fmt;
use std::sync::Arc;

pub use cell::{Cell, Paint, RowKey, UnknownRole};
pub use codec::{Codec, CodecError, Reader, Writer};
pub use darkness::Darkness;
pub use log::{AppendError, Log, LogDelta};
pub use series::{Line, Reading, Series, SeriesDelta, SeriesError, SeriesStep, Summary};
pub use table::{Column, Row, RowCells, Table, TableDelta, TableError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub row: Option<RowKey>,
    pub column: Option<std::sync::Arc<str>>,
    pub rule: String,
}

impl Refusal {
    pub fn new(rule: impl Into<String>) -> Self {
        Refusal { row: None, column: None, rule: rule.into() }
    }

    pub fn row(self, row: RowKey) -> Self {
        Refusal { row: Some(row), ..self }
    }

    pub fn column(self, column: impl Into<std::sync::Arc<str>>) -> Self {
        Refusal { column: Some(column.into()), ..self }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.rule)?;
        if let Some(row) = &self.row {
            write!(f, " (row {row:?})")?;
        }
        if let Some(column) = &self.column {
            write!(f, " (column {column:?})")?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeltaError {
    Position,
    Bound,
    Reading,
    Kind,
    Refused(Refusal),
    Overflow,
}

impl fmt::Display for DeltaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let DeltaError::Refused(r) = self {
            return write!(f, "the delta is refused: {r}");
        }
        f.write_str(match self {
            DeltaError::Refused(_) => "",
            DeltaError::Position => "the delta moves a row past the end of the model, or two rows to one position",
            DeltaError::Bound => "the delta leaves the log holding more rows than its bound",
            DeltaError::Reading => "the delta gives a line a reading it cannot take",
            DeltaError::Kind => "the delta is for a different kind of model",
            DeltaError::Overflow => "the delta numbers a row past the last position a log can hold",
        })
    }
}

impl std::error::Error for DeltaError {}

pub trait Model: Sized {
    type Delta: Codec + PartialEq;

    fn diff(&self, next: &Self) -> Self::Delta;

    fn change(&mut self, delta: &Self::Delta) -> Result<(), DeltaError>;

    fn check(&self) -> Result<(), Refusal>;

    fn admits(&self, delta: &Self::Delta) -> Result<(), Refusal>;

    fn summary(&self) -> Option<&str> {
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Valid<M>(M);

impl<M: Model> Valid<M> {
    pub fn new(model: M) -> Result<Valid<M>, Refusal> {
        model.check()?;
        Ok(Valid(model))
    }

    pub fn read(bytes: &[u8]) -> Result<Valid<M>, CodecError>
    where
        M: Codec,
    {
        let model = M::from_bytes(bytes)?;
        model.check().map_err(CodecError::Refused)?;
        Ok(Valid(model))
    }

    pub fn apply(&mut self, delta: &M::Delta) -> Result<(), DeltaError> {
        self.0.admits(delta).map_err(DeltaError::Refused)?;
        self.0.change(delta)
    }

    pub fn into_model(self) -> M {
        self.0
    }
}

impl<M> std::ops::Deref for Valid<M> {
    type Target = M;

    fn deref(&self) -> &M {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Spec<S>(pub S);

impl<S: Clone + PartialEq + Codec> Model for Spec<S> {
    type Delta = Option<S>;

    fn check(&self) -> Result<(), Refusal> {
        Ok(())
    }

    fn admits(&self, _: &Option<S>) -> Result<(), Refusal> {
        Ok(())
    }

    fn diff(&self, next: &Self) -> Option<S> {
        (self.0 != next.0).then(|| next.0.clone())
    }

    fn change(&mut self, delta: &Option<S>) -> Result<(), DeltaError> {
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

    pub fn entries(&self) -> impl Iterator<Item = (&str, &Cell)> {
        self.0.iter().map(|(k, c)| (&**k, c))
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

    fn check(&self) -> Result<(), Refusal> {
        Ok(())
    }

    fn admits(&self, _: &ScalarsDelta) -> Result<(), Refusal> {
        Ok(())
    }

    fn diff(&self, next: &Self) -> ScalarsDelta {
        let set = next.0.iter().filter(|(k, c)| self.get(k) != c || !self.0.iter().any(|(j, _)| j == k)).cloned().collect();
        let removed = self.0.iter().filter(|(k, _)| !next.0.iter().any(|(j, _)| j == k)).map(|(k, _)| k.clone()).collect();
        ScalarsDelta { set, removed }
    }

    fn change(&mut self, d: &ScalarsDelta) -> Result<(), DeltaError> {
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

impl Codec for () {
    fn encode(&self, _: &mut Writer) {}

    fn decode(_: &mut Reader<'_>) -> Result<(), CodecError> {
        Ok(())
    }
}

impl Model for () {
    type Delta = ();

    fn diff(&self, _: &()) {}

    fn change(&mut self, _: &()) -> Result<(), DeltaError> {
        Ok(())
    }

    fn check(&self) -> Result<(), Refusal> {
        Ok(())
    }

    fn admits(&self, _: &()) -> Result<(), Refusal> {
        Ok(())
    }
}
