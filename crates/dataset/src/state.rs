use std::sync::Arc;

use widget_core::model::{Codec, CodecError, DeltaError, Model, Reader, Table, TableDelta, Writer};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct State {
    pub table: Table,
    pub missing: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct StateDelta {
    pub table: TableDelta,
    pub missing: Option<Option<Arc<str>>>,
}

impl State {
    pub fn new(table: Table) -> Self {
        Self { table, missing: None }
    }

    pub fn refused(columns: &Table, reason: impl Into<Arc<str>>) -> Self {
        Self { table: Table::new(columns.columns().to_vec()), missing: Some(reason.into()) }
    }
}

impl Model for State {
    type Delta = StateDelta;

    fn check(&self) -> Result<(), widget_core::model::Refusal> {
        Ok(())
    }

    fn admits(&self, _: &StateDelta) -> Result<(), widget_core::model::Refusal> {
        Ok(())
    }

    fn diff(&self, next: &Self) -> StateDelta {
        StateDelta { table: self.table.diff(&next.table), missing: (self.missing != next.missing).then(|| next.missing.clone()) }
    }

    fn change(&mut self, delta: &StateDelta) -> Result<(), DeltaError> {
        self.table.change(&delta.table)?;
        if let Some(missing) = &delta.missing {
            self.missing.clone_from(missing);
        }
        Ok(())
    }
}

impl Codec for State {
    fn encode(&self, w: &mut Writer) {
        self.table.encode(w);
        w.opt(&self.missing, |w, m| w.str(m));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(State { table: Table::decode(r)?, missing: r.opt(Reader::str)? })
    }
}

impl Codec for StateDelta {
    fn encode(&self, w: &mut Writer) {
        self.table.encode(w);
        w.opt(&self.missing, |w, m| w.opt(m, |w, m| w.str(m)));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(StateDelta { table: TableDelta::decode(r)?, missing: r.opt(|r| r.opt(Reader::str))? })
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StateCodec;

fn codec_error(_: CodecError) -> timeline::CodecError {
    timeline::CodecError("dataset state does not decode")
}

impl timeline::Codec for StateCodec {
    type State = Arc<State>;

    fn encode_full(&mut self, state: &Arc<State>, out: &mut Vec<u8>) {
        let mut w = Writer { bytes: std::mem::take(out) };
        state.encode(&mut w);
        *out = w.bytes;
    }

    fn decode_full(&mut self, bytes: &[u8]) -> Result<Arc<State>, timeline::CodecError> {
        State::from_bytes(bytes).map(Arc::new).map_err(codec_error)
    }

    fn encode_delta(&mut self, base: &Arc<State>, new: &Arc<State>, out: &mut Vec<u8>) {
        let mut w = Writer { bytes: std::mem::take(out) };
        base.diff(new).encode(&mut w);
        *out = w.bytes;
    }

    fn apply_delta(&mut self, state: &mut Arc<State>, delta: &[u8]) -> Result<(), timeline::CodecError> {
        let delta = StateDelta::from_bytes(delta).map_err(codec_error)?;
        Arc::make_mut(state).change(&delta).map_err(|_| timeline::CodecError("dataset state delta does not apply"))
    }
}
