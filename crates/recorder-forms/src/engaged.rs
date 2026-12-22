use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;

use engagement_fold::engaged::Snapshot;
use engagement_fold::fold::{self, Read, Recording};
use engagement_fold::form::{self, AtHour};
use recording_format::{Carry, Cell as FileCell, Class, ColumnKind, FormDecl, FormKind, Refresh, Seed, Standing, TableId, TableSpec};
use recording_writer::{FormTables, HourIn, RunBegin};
use replay_columnar::store::Store;
use replay_data::{BranchId, Hour, format::FormatVersion, scope::CaptureMode};
use recording::columns::{cells_view, stored_frame};
use replay_frame::frame::{DecodedFrame, SharedView, not_selected};
use widget_data::model::{CodecError, Reader, Writer};

pub const HANDED_OVER: &str = "The engagement history could not hand its state over at the stop, so it is not written for the rest of this run";

pub fn frame(store: &Store, branch: BranchId, hour: Hour) -> io::Result<DecodedFrame> {
    stored_frame(fold::tables().into_iter().map(|table| (table, store.view(table.index()))), (branch, hour), CaptureMode::Full, FormatVersion::CURRENT.version())
}

const SNAPSHOT_TABLES: [replay_data::rows::TableId; 8] = [
    replay_data::rows::TableId::CountryLinks,
    replay_data::rows::TableId::Players,
    replay_data::rows::TableId::HumanControllers,
    replay_data::rows::TableId::FactionMembers,
    replay_data::rows::TableId::WarRelations,
    replay_data::rows::TableId::Subjects,
    replay_data::rows::TableId::CountryCounterInputs,
    replay_data::rows::TableId::ReservedCountryNaming,
];

const fn find_col(names: &[&str], wanted: &str) -> usize {
    let mut i = 0;
    let b = wanted.as_bytes();
    while i < names.len() {
        let a = names[i].as_bytes();
        if a.len() == b.len() {
            let mut k = 0;
            let mut eq = true;
            while k < a.len() {
                if a[k] != b[k] {
                    eq = false;
                    break;
                }
                k += 1;
            }
            if eq {
                return i;
            }
        }
        i += 1;
    }
    panic!("CountryCounterInputRow column missing")
}

const COUNTER_INPUT_COLS: [usize; 4] = {
    let names = <replay_data::rows::CountryCounterInputRow as replay_data::rows::Fields>::NAMES;
    [
        find_col(names, "forward_visibility"),
        find_col(names, "zero_war"),
        find_col(names, "zero_subject"),
        find_col(names, "directed_wars"),
    ]
};

fn table_changed_for_engaged(
    id: replay_data::rows::TableId,
    held: &replay_columnar::store::TableHour,
) -> bool {
    if held.whole
        || held.status_changed
        || !held.inserted.is_empty()
        || !held.deleted.is_empty()
        || !held.witnessed.is_empty()
        || !held.touched.is_empty()
        || held.appended != 0
        || !held.forgotten.is_empty()
    {
        return true;
    }
    if !held.present {
        return false;
    }
    if id == replay_data::rows::TableId::CountryCounterInputs {
        return COUNTER_INPUT_COLS.iter().any(|&col| held.has_written_col(col));
    }
    held.has_written()
}

fn engaged_tables() -> &'static [replay_data::rows::TableId] {
    static TABLES: std::sync::OnceLock<Vec<replay_data::rows::TableId>> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        fold::tables()
            .into_iter()
            .filter(|t| !matches!(t, replay_data::rows::TableId::Countries | replay_data::rows::TableId::Campaign | replay_data::rows::TableId::NavalCombatShips))
            .collect()
    })
}

fn cached_frame(
    store: &Store,
    branch: BranchId,
    hour: Hour,
    first: bool,
    cache: &mut Vec<Option<SharedView>>,
) -> io::Result<(DecodedFrame, bool)> {
    let tables = engaged_tables();
    if cache.len() != tables.len() {
        cache.clear();
        cache.resize_with(tables.len(), || None);
    }
    let log = &store.log().tables;
    let format = FormatVersion::CURRENT.version();
    let mut views: [SharedView; replay_data::rows::TABLE_COUNT] = std::array::from_fn(|_| not_selected());
    let mut snapshot_dirty = first;
    let has_naval_combats = store.view(replay_data::rows::TableId::NavalCombats.index()).rows().next().is_some();
    let has_land_combats = store.view(replay_data::rows::TableId::LandCombats.index()).rows().next().is_some();
    for (slot, &id) in tables.iter().enumerate() {
        if !has_naval_combats
            && matches!(
                id,
                replay_data::rows::TableId::TaskForces
                    | replay_data::rows::TableId::NavalCombatDetails
                    | replay_data::rows::TableId::NavalCombatParticipants
            )
        {
            cache[slot] = None;
            continue;
        }
        if !has_land_combats && id == replay_data::rows::TableId::LandCombatSides {
            cache[slot] = None;
            continue;
        }
        let index = id.index();
        let table = store.view(index);
        let stale = first
            || cache[slot].is_none()
            || matches!(table.status(), replay_columnar::manifest::Status::Truncated { .. })
            || log.get(index).is_none_or(|held| table_changed_for_engaged(id, held));
        if stale {
            cache[slot] = Some(cells_view(id, &table, table.status(), table.view(), CaptureMode::Full, format)?.into());
            if SNAPSHOT_TABLES.contains(&id) {
                snapshot_dirty = true;
            }
        }
        if let Some(view) = &cache[slot] {
            views[index] = view.clone();
        }
    }
    Ok((DecodedFrame { branch, hour, tables: views, metrics: Default::default() }, snapshot_dirty))
}

pub fn declare(tables: &mut FormTables<'_>) -> u32 {
    let form = tables.form(FormDecl::derived(form::NAME.to_owned(), FormKind::Points, Carry::Local, Seed::Run, false, form::VERSION));
    tables.declare(TableSpec::state(TableId::Form(form), Refresh::Hourly, false, &[(ColumnKind::Number, Class::Rare)]))
}

enum State {
    Off,
    Folding {
        table: u32,
        fold: Box<Recording>,
        shown: BTreeMap<u128, i64>,
        loaded: bool,
        cached: Vec<Option<SharedView>>,
        cached_inputs: Option<Arc<Snapshot>>,
        steady: u8,
    },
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
    pub fn table(&self) -> Option<u32> {
        match &self.state {
            State::Off => None,
            State::Withholding { table, .. } | State::Folding { table, .. } => Some(*table),
        }
    }

    pub fn begin_run(&mut self, begin: &RunBegin<'_>, tables: &mut FormTables<'_>) {
        self.begin_run_inner(begin, tables, true);
    }

    pub fn begin_run_uncarried(&mut self, begin: &RunBegin<'_>, tables: &mut FormTables<'_>) {
        self.begin_run_inner(begin, tables, false);
    }

    fn begin_run_inner(&mut self, begin: &RunBegin<'_>, tables: &mut FormTables<'_>, keep_before: bool) {
        let table = declare(tables);
        let loaded = begin.start.loaded == Some(begin.start.first);
        let mut fold = Recording::new(begin.start.join.is_some());
        if !keep_before {
            fold = fold.without_checkpoint_frame();
        }
        self.state = State::Folding {
            table,
            fold: Box::new(fold),
            shown: BTreeMap::new(),
            loaded,
            cached: Vec::new(),
            cached_inputs: None,
            steady: 0,
        };
    }

    pub fn is_steady(&self) -> bool {
        matches!(self.state, State::Folding { steady, .. } if steady >= 2)
    }

    pub fn advance_steady(&mut self, hour: Hour) {
        if let State::Folding { fold, .. } = &mut self.state {
            fold.advance_steady(hour);
        }
    }

    pub fn compute(&mut self, hour: &HourIn<'_>) -> Option<BTreeMap<u128, i64>> {
        let State::Folding { fold, loaded, cached, cached_inputs, steady, .. } = &mut self.state else { return None };
        let any_changed = hour.first || {
            let log = &hour.store.log().tables;
            let has_naval_combats = hour.store.view(replay_data::rows::TableId::NavalCombats.index()).rows().next().is_some();
            let has_land_combats = hour.store.view(replay_data::rows::TableId::LandCombats.index()).rows().next().is_some();
            engaged_tables().iter().any(|&id| {
                if !has_naval_combats
                    && matches!(
                        id,
                        replay_data::rows::TableId::TaskForces
                            | replay_data::rows::TableId::NavalCombatDetails
                            | replay_data::rows::TableId::NavalCombatParticipants
                    )
                {
                    return false;
                }
                if !has_land_combats && id == replay_data::rows::TableId::LandCombatSides {
                    return false;
                }
                matches!(hour.store.view(id.index()).status(), replay_columnar::manifest::Status::Truncated { .. })
                    || log.get(id.index()).is_none_or(|held| table_changed_for_engaged(id, held))
            })
        };
        if !any_changed && *steady >= 2 {
            fold.advance_steady(hour.hour);
            return None;
        }
        let built = match cached_frame(hour.store, hour.branch, hour.hour, hour.first, cached) {
            Ok(built) => Some(built),
            Err(_) => {
                cached.clear();
                *cached_inputs = None;
                *steady = 0;
                None
            }
        };
        let read = match built.as_ref() {
            Some((frame, snapshot_dirty)) => {
                let sides = (0..fold::KINDS).map(|kind| fold::sides_of(kind, frame)).collect::<io::Result<Vec<_>>>().ok();
                let sides = sides.map(|s| (frame, s));
                let inputs = if sides.is_some() {
                    if *snapshot_dirty || cached_inputs.is_none() {
                        *cached_inputs = fold::read_inputs(frame).ok().map(Arc::new);
                    }
                    cached_inputs.clone()
                } else {
                    if *snapshot_dirty {
                        *cached_inputs = None;
                    }
                    None
                };
                let witness = sides.as_ref().filter(|_| inputs.is_some()).and_then(|(frame, _)| fold::witness(*frame).ok());
                Read { sides, inputs, witness }
            }
            None => Read { sides: None, inputs: None, witness: None },
        };
        let ok = read.sides.is_some() && read.inputs.is_some() && read.witness.is_some();
        fold.step(hour.hour, read, (hour.first && *loaded).then_some(hour.hour), false);
        if ok && !any_changed && !hour.first {
            *steady = steady.saturating_add(1);
        } else {
            *steady = 0;
        }
        Some(AtHour::rows_of(fold))
    }

    pub fn apply(&mut self, first: bool, rows: Option<BTreeMap<u128, i64>>, tables: &mut FormTables<'_>) {
        match &mut self.state {
            State::Off => {}
            State::Withholding { table, why, told } => {
                if !*told {
                    let reason = tables.intern(why.as_str());
                    tables.state(*table).standing(Standing::Withheld(reason));
                    *told = true;
                }
            }
            State::Folding { table, shown, .. } => {
                let Some(rows) = rows else { return };
                if !first && shown.is_empty() && rows.is_empty() {
                    return;
                }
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
                    let reason = tables.intern(why.as_str());
                    tables.state(*table).standing(Standing::Withheld(reason));
                    *told = true;
                }
            }
            State::Folding { table, fold, shown, loaded, .. } => {
                fold.hour(hour, frame, first && *loaded, false);
                let rows = AtHour::rows_of(fold);
                if !first && shown.is_empty() && rows.is_empty() {
                    return;
                }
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
            State::Folding { table, fold, shown, loaded, .. } => {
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
                State::Folding { table, fold: Box::new(Recording::take(bytes)?), shown, loaded, cached: Vec::new(), cached_inputs: None, steady: 0 }
            }
            tag => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{}: the saved state starts with {tag}, which this build does not read", form::NAME))),
        };
        Ok(())
    }
}
