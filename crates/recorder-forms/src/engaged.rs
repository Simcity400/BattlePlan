use std::collections::BTreeMap;
use std::io;

use engagement_fold::fold::{self, Recording};
use engagement_fold::form::{self, AtHour};
use recording_format::{Carry, Cell as FileCell, Class, ColumnKind, FormDecl, FormKind, Refresh, Seed, Standing, TableId, TableSpec};
use recording_writer::{FormTables, HourIn, RunBegin};
use replay_columnar::store::Store;
use replay_data::{BranchId, Hour, format::FormatVersion, scope::CaptureMode};
use replay_frame::frame::{DecodedFrame, stored_frame};
use widget_core::model::{CodecError, Reader, Writer};

pub const HANDED_OVER: &str = "The engagement history could not hand its state over at the stop, so it is not written for the rest of this run";

pub fn frame(store: &Store, branch: BranchId, hour: Hour) -> io::Result<DecodedFrame> {
    stored_frame(fold::tables().into_iter().map(|table| (table, store.view(table.index()))), (branch, hour), CaptureMode::Full, FormatVersion::CURRENT.version())
}

pub fn declare(tables: &mut FormTables<'_>) -> u32 {
    let form = tables.form(FormDecl { name: form::NAME.to_owned(), kind: FormKind::Points, carry: Carry::Local, seed: Seed::Run, carry_table: false });
    tables.declare(TableSpec::state(TableId::Form(form), Refresh::Hourly, false, &[(ColumnKind::Number, Class::Rare)]))
}

enum State {
    Off,
    Folding { table: u32, fold: Box<Recording>, shown: BTreeMap<u128, i64>, loaded: bool },
    Withholding { table: u32, why: String, told: bool },
}

pub struct EngagedForm {
    state: State,
}

impl Default for EngagedForm {
    fn default() -> Self {
        Self { state: State::Off }
    }
}

impl EngagedForm {
    pub fn begin_run(&mut self, begin: &RunBegin<'_>, tables: &mut FormTables<'_>) {
        let table = declare(tables);
        let loaded = begin.start.loaded == Some(begin.start.first);
        self.state = State::Folding { table, fold: Box::new(Recording::new(begin.start.join.is_some())), shown: BTreeMap::new(), loaded };
    }

    pub fn compute(&mut self, hour: &HourIn<'_>) -> Option<BTreeMap<u128, i64>> {
        let State::Folding { fold, loaded, .. } = &mut self.state else { return None };
        let read = frame(hour.store, hour.branch, hour.hour).ok();
        fold.hour(hour.hour, read.as_ref(), hour.first && *loaded, false);
        Some(AtHour::of(fold).rows())
    }

    pub fn apply(&mut self, first: bool, rows: Option<BTreeMap<u128, i64>>, tables: &mut FormTables<'_>) {
        match &mut self.state {
            State::Off => {}
            State::Withholding { table, why, told } => {
                if !*told {
                    let reason = tables.lexicon().id(why.as_str());
                    tables.state(*table).standing(Standing::Withheld(reason));
                    *told = true;
                }
            }
            State::Folding { table, shown, .. } => {
                let Some(rows) = rows else { return };
                let state = tables.state(*table);
                if first {
                    state.standing(Standing::Complete);
                }
                for (&key, &value) in &rows {
                    if shown.get(&key) != Some(&value) {
                        let ordinal = state.born(key);
                        state.set(ordinal, form::VALUE, FileCell::number(value));
                    }
                }
                for &key in shown.keys() {
                    if !rows.contains_key(&key)
                        && let Some(ordinal) = state.ordinal(key).filter(|&ordinal| state.is_alive(ordinal))
                    {
                        state.died(ordinal);
                    }
                }
                *shown = rows;
            }
        }
    }

    pub fn hour(&mut self, hour: &HourIn<'_>, tables: &mut FormTables<'_>) {
        let read = matches!(self.state, State::Folding { .. }).then(|| frame(hour.store, hour.branch, hour.hour).ok()).flatten();
        self.hour_frame(hour.hour, hour.first, read.as_ref(), tables);
    }

    pub fn hour_frame(&mut self, hour: Hour, first: bool, frame: Option<&DecodedFrame>, tables: &mut FormTables<'_>) {
        match &mut self.state {
            State::Off => {}
            State::Withholding { table, why, told } => {
                if !*told {
                    let reason = tables.lexicon().id(why.as_str());
                    tables.state(*table).standing(Standing::Withheld(reason));
                    *told = true;
                }
            }
            State::Folding { table, fold, shown, loaded } => {
                fold.hour(hour, frame, first && *loaded, false);
                let rows = AtHour::of(fold).rows();
                let state = tables.state(*table);
                if first {
                    state.standing(Standing::Complete);
                }
                for (&key, &value) in &rows {
                    if shown.get(&key) != Some(&value) {
                        let ordinal = state.born(key);
                        state.set(ordinal, form::VALUE, FileCell::number(value));
                    }
                }
                for &key in shown.keys() {
                    if !rows.contains_key(&key)
                        && let Some(ordinal) = state.ordinal(key).filter(|&ordinal| state.is_alive(ordinal))
                    {
                        state.died(ordinal);
                    }
                }
                *shown = rows;
            }
        }
    }

    pub fn save(&self, w: &mut Writer) {
        match &self.state {
            State::Off => w.u8(0),
            State::Withholding { table, why, told } => {
                w.u8(1);
                w.u64(u64::from(*table));
                w.str(why);
                w.bool(*told);
            }
            State::Folding { table, fold, shown, loaded } => {
                let mut bytes = Vec::new();
                if fold.put(&mut bytes).is_err() {
                    w.u8(1);
                    w.u64(u64::from(*table));
                    w.str(HANDED_OVER);
                    w.bool(false);
                    return;
                }
                w.u8(2);
                w.u64(u64::from(*table));
                w.list(&shown.iter().map(|(&key, &value)| (key, value)).collect::<Vec<_>>(), |w, &(key, value)| {
                    w.uv(key);
                    w.i64(value);
                });
                w.bool(*loaded);
                w.usize(bytes.len());
                w.bytes.extend_from_slice(&bytes);
            }
        }
    }

    pub fn load(&mut self, r: &mut Reader<'_>) -> io::Result<()> {
        let codec = |why: CodecError| io::Error::new(io::ErrorKind::InvalidData, format!("{}: the saved state does not read: {why:?}", form::NAME));
        let table = |r: &mut Reader<'_>| -> Result<u32, CodecError> { u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber) };
        self.state = match r.u8().map_err(codec)? {
            0 => State::Off,
            1 => State::Withholding { table: table(r).map_err(codec)?, why: r.str().map_err(codec)?.to_string(), told: r.bool().map_err(codec)? },
            2 => {
                let table = table(r).map_err(codec)?;
                let shown = r.list(|r| Ok((r.uv()?, r.i64()?))).map_err(codec)?.into_iter().collect();
                let loaded = r.bool().map_err(codec)?;
                let len = r.usize().map_err(codec)?;
                let bytes = r.raw(len).map_err(codec)?;
                State::Folding { table, fold: Box::new(Recording::take(bytes)?), shown, loaded }
            }
            tag => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{}: the saved state starts with {tag}, which this build does not read", form::NAME))),
        };
        Ok(())
    }
}

#[cfg(test)]
#[path = "engaged/tests.rs"]
mod tests;
