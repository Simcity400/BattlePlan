use crate::{
    clock::qpc,
    slicing::{SliceFingerprints, SliceSelection},
    table_capture::{Arena, CaptureRows},
    table_conversion::{table, table_iter, unavailable},
};
use collector_projection::projection::{
    Projection, Witness, held_input, project_table, scalar_table,
};
use engine_allocation::{copy_vec, owned_vec, reserve_exact};
use engine_characters::advisor_tokens;
use engine_native_memory::{Memory, walk::Outcome};
use engine_native_politics::ccountry_characters as native;
use replay_data::{
    cadence::SKIPPED_REASON, cadence::should_walk, rows::AdvisorTokenRow,
    rows::CountryCharacterRow, rows::HiredAdvisorRow, rows::TableId, rows::tables,
};
use replay_frame::frame::{TableInput, TableView};

pub const N: usize = 5;
pub const TABLES: [TableId; N] = [
    TableId::HiredAdvisors,
    TableId::CountryCharacters,
    TableId::AdvisorTokens,
    TableId::CountryRetiredCharacters,
    TableId::AvailableAdvisors,
];

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct Capacities {
    rows: usize,
    bytes: usize,
    active: usize,
    tokens: usize,
    token_bytes: usize,
    retired: usize,
    available: usize,
    available_bytes: usize,
}

collector_primitives::capacity_max!(Capacities {
    rows,
    bytes,
    active,
    tokens,
    token_bytes,
    retired,
    available,
    available_bytes
});

impl Capacities {
    pub fn presize(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
    ) -> Result<(), &'static str> {
        let (rows, bytes) = native::demand_appointed(memory, base, state)?;
        self.raise_for_appointed_advisors(rows, bytes);
        Ok(())
    }
    pub fn raise_for_appointed_advisors(&mut self, count: usize, bytes: usize) {
        use crate::country_scale::{raise, rows};
        raise(&mut self.rows, rows(count, 1));
        raise(&mut self.bytes, rows(bytes, 1));
    }
    pub fn raise_for_character_records(&mut self, active: usize, retired: usize) {
        use crate::country_scale::{raise, rows};
        raise(&mut self.active, rows(active, 1));
        raise(&mut self.retired, rows(retired, 1));
    }

    pub fn raise_for_advisor_tokens(&mut self, tokens: usize, bytes: usize) {
        use crate::country_scale::{raise, rows};
        raise(&mut self.tokens, rows(tokens, 1));
        raise(&mut self.token_bytes, rows(bytes, 1));
    }

    pub fn raise_for_available_advisors(&mut self, count: usize, bytes: usize) {
        use crate::country_scale::{raise, rows};
        raise(&mut self.available, rows(count, 1));
        raise(&mut self.available_bytes, rows(bytes, 1));
    }
}

pub struct Captured {
    rows: CaptureRows<native::Row>,
    bytes: Arena<u8>,
    active: CaptureRows<native::ActiveRow>,
    tokens: CaptureRows<advisor_tokens::Row>,
    token_bytes: Arena<u8>,
    retired: CaptureRows<native::ActiveRow>,
    available: CaptureRows<native::Row>,
    available_bytes: Arena<u8>,
    available_selection: SliceSelection,
    witness: [Option<Witness>; N],
}

impl Captured {
    pub fn available_selection(&self) -> &SliceSelection {
        &self.available_selection
    }

    pub fn reset_selection(&mut self, hour: i32, force_full: bool) {
        self.available_selection.reset(hour, force_full);
    }

    pub fn fail_capture(&mut self, hour: i32, force_full: bool, reason: &'static str) {
        self.witness = [None; N];
        self.available_selection.reset(hour, force_full);
        self.rows
            .fail(super::failed_capture(TABLES[0], hour, force_full, reason));
        self.active
            .fail(super::failed_capture(TABLES[1], hour, force_full, reason));
        self.tokens
            .fail(super::failed_capture(TABLES[2], hour, force_full, reason));
        self.retired
            .fail(super::failed_capture(TABLES[3], hour, force_full, reason));
        self.available
            .fail(super::failed_capture(TABLES[4], hour, force_full, reason));
    }
    pub fn vacant() -> Self {
        Self::with_capacities(&Capacities {
            rows: 0,
            bytes: 0,
            active: 0,
            tokens: 0,
            token_bytes: 0,
            retired: 0,
            available: 0,
            available_bytes: 0,
        })
    }
    pub fn with_capacities(capacity: &Capacities) -> Self {
        Self {
            rows: CaptureRows::new(capacity.rows),
            bytes: Arena::new(capacity.bytes),
            active: CaptureRows::new(capacity.active),
            tokens: CaptureRows::new(capacity.tokens),
            token_bytes: Arena::new(capacity.token_bytes),
            retired: CaptureRows::new(capacity.retired),
            available: CaptureRows::new(capacity.available),
            available_bytes: Arena::new(capacity.available_bytes),
            available_selection: SliceSelection::new(),
            witness: [None; N],
        }
    }
    pub fn reset(&mut self) {
        self.witness = [None; N];
        self.rows.reset();
        self.bytes.reset();
        self.active.reset();
        self.tokens.reset();
        self.token_bytes.reset();
        self.retired.reset();
        self.available.reset();
        self.available_bytes.reset();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes()
            + self.bytes.allocated_bytes()
            + self.active.allocated_bytes()
            + self.tokens.allocated_bytes()
            + self.token_bytes.allocated_bytes()
            + self.retired.allocated_bytes()
            + self.available.allocated_bytes()
            + self.available_bytes.allocated_bytes()
    }
    pub fn grow(&mut self, capacity: &mut Capacities) {
        self.rows.grow(&mut capacity.rows);
        self.bytes.grow(&mut capacity.bytes);
        self.active.grow(&mut capacity.active);
        self.tokens.grow(&mut capacity.tokens);
        self.token_bytes.grow(&mut capacity.token_bytes);
        self.retired.grow(&mut capacity.retired);
        self.available.grow(&mut capacity.available);
        self.available_bytes.grow(&mut capacity.available_bytes);
    }
    /// # Safety
    /// Caller holds hourly capture admission for the active session (or isolated fixture control)
    /// so global `advisor_pool_changes` demand updates belong to this capture pass.
    #[expect(
        clippy::too_many_arguments,
        reason = "the hourly capture operands (memory, base, game state, hour, full flag) travel beside the carried store and fingerprints"
    )]
    pub unsafe fn capture_carried(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        hour: i32,
        force_full: bool,
        store: Option<&mut AdvisorStore>,
        fingerprints: Option<&mut SliceFingerprints>,
    ) -> [u64; N] {
        self.capture_with(
            memory,
            base,
            game_state,
            hour,
            force_full,
            store.map(|store| (store, &crate::advisor_pool_changes::Observer as _)),
            fingerprints,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the hourly capture operands (memory, base, game state, hour, full flag) travel beside the reused store and fingerprints"
    )]
    fn capture_with(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        hour: i32,
        force_full: bool,
        mut reuse: Option<(&mut AdvisorStore, &dyn crate::advisor_pool_changes::Changes)>,
        fingerprints: Option<&mut SliceFingerprints>,
    ) -> [u64; N] {
        self.reset();
        let mut ticks = [0; N];
        if should_walk(TABLES[0], hour, force_full) {
            let _reads = crate::read_accounting::table(TABLES[0]);
            let started = qpc();
            let walk = match reuse.as_mut() {
                Some((store, _)) if appointed::CARRY => appointed::capture(
                    memory,
                    base,
                    game_state,
                    store.appointed(),
                    &appointed::Observer,
                    &mut self.rows.rows,
                    &mut self.bytes.first,
                ),
                _ => native::walk(
                    memory,
                    base,
                    game_state,
                    &mut self.rows.rows,
                    &mut self.bytes.first,
                ),
            };
            self.rows.outcome = walk.outcome;
            self.bytes.len = walk.bytes_len;
            self.bytes.required = walk.required_bytes;
            self.witness[0] = match reuse.as_ref() {
                Some((store, _)) if appointed::CARRY => store.published()[0],
                _ => None,
            }
            .map(Witness::generation);
            ticks[0] = qpc().saturating_sub(started).max(0) as u64;
        } else {
            self.rows.outcome = Outcome::Unavailable {
                reason: SKIPPED_REASON,
            };
        }
        let active = should_walk(TABLES[1], hour, force_full);
        let retired = should_walk(TABLES[3], hour, force_full);
        if active || retired {
            let _reads = crate::read_accounting::table(TABLES[1]);
            let started = qpc();
            let [active_outcome, retired_outcome] = match reuse.as_mut() {
                Some((store, _)) if records::CARRY && active && retired => records::capture(
                    memory,
                    base,
                    game_state,
                    store.records(),
                    &appointed::Observer,
                    &mut self.active.rows,
                    &mut self.retired.rows,
                ),
                _ => native::walk_records_buffer(
                    memory,
                    base,
                    game_state,
                    if active {
                        engine_native_memory::walk::Buffer::Growing(&mut self.active.rows)
                    } else {
                        engine_native_memory::walk::Buffer::Count
                    },
                    if retired {
                        engine_native_memory::walk::Buffer::Growing(&mut self.retired.rows)
                    } else {
                        engine_native_memory::walk::Buffer::Count
                    },
                ),
            };
            self.active.outcome = active_outcome;
            self.retired.outcome = retired_outcome;
            let held = match reuse.as_ref() {
                Some((store, _)) if records::CARRY && active && retired => store.published()[1],
                _ => None,
            }
            .map(Witness::generation);
            self.witness[1] = held;
            self.witness[3] = held;
            ticks[1] = qpc().saturating_sub(started).max(0) as u64;
        }
        for (walked, rows) in [(active, &mut self.active), (retired, &mut self.retired)] {
            if !walked {
                rows.outcome = Outcome::Unavailable {
                    reason: SKIPPED_REASON,
                };
            }
        }
        if should_walk(TABLES[2], hour, force_full) {
            let _reads = crate::read_accounting::table(TABLES[2]);
            let started = qpc();
            let walk = match reuse.as_mut() {
                Some((store, changes)) => {
                    let mut carry = TokenReuse::begin(store, *changes);
                    let walk = advisor_tokens::walk_carried(
                        memory,
                        base,
                        game_state,
                        &mut self.tokens.rows,
                        &mut self.token_bytes.first,
                        &mut carry,
                    );
                    carry.finish(matches!(walk.outcome, Outcome::Rows { .. }));
                    walk
                }
                None => advisor_tokens::walk(
                    memory,
                    base,
                    game_state,
                    &mut self.tokens.rows,
                    &mut self.token_bytes.first,
                ),
            };
            self.tokens.outcome = walk.outcome;
            self.token_bytes.len = walk.bytes_len;
            self.token_bytes.required = walk.required_bytes;
            self.witness[2] = reuse
                .as_ref()
                .and_then(|(store, _)| store.published()[2])
                .map(Witness::generation);
            ticks[2] = qpc().saturating_sub(started).max(0) as u64;
        } else {
            self.tokens.outcome = Outcome::Unavailable {
                reason: SKIPPED_REASON,
            };
        }
        if should_walk(TABLES[4], hour, force_full) {
            let _reads = crate::read_accounting::table(TABLES[4]);
            let started = qpc();
            crate::slicing::scan_countries(
                memory,
                base,
                game_state,
                hour,
                force_full,
                &mut self.available_selection,
                fingerprints,
            );
            let selection = &self.available_selection;
            let select = |country: u32| selection.contains(country);
            let walk = match reuse {
                Some((store, changes)) => {
                    let mut carry = PoolReuse::begin(store, changes, hour);
                    let walk = native::walk_available_carried(
                        memory,
                        base,
                        game_state,
                        &mut self.available.rows,
                        &mut self.available_bytes.first,
                        &mut carry,
                        &select,
                    );
                    carry.finish(
                        matches!(walk.outcome, Outcome::Rows { .. }),
                        selection.scanned as usize,
                    );
                    walk
                }
                None => native::walk_available_carried(
                    memory,
                    base,
                    game_state,
                    &mut self.available.rows,
                    &mut self.available_bytes.first,
                    &mut native::Fresh,
                    &select,
                ),
            };
            self.available.outcome = walk.outcome;
            self.available_bytes.len = walk.bytes_len;
            self.available_bytes.required = walk.required_bytes;
            ticks[4] = qpc().saturating_sub(started).max(0) as u64;
        } else {
            self.available.outcome = Outcome::Unavailable {
                reason: SKIPPED_REASON,
            };
        }
        ticks
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [
            self.rows.outcome,
            self.active.outcome,
            self.tokens.outcome,
            self.retired.outcome,
            self.available.outcome,
        ]
    }
    pub fn tables(&self) -> [TableView; N] {
        self.table_inputs(None).map(|input| match input {
            TableInput::Sampled(view) => view,
            _ => unreachable!("projection disabled"),
        })
    }
    pub fn table_inputs(&self, mut projection: Option<&mut Projection<'_>>) -> [TableInput; N] {
        let record = |row: &native::ActiveRow| CountryCharacterRow {
            country: row.country,
            ordinal: row.ordinal,
            character: row.character,
        };
        let key = |row: &native::ActiveRow| (u128::from(row.country) << 32) | u128::from(row.ordinal);
        let witness = self.witness;
        [
            held_input::<tables::HiredAdvisors>(
                projection.as_deref_mut(),
                witness[0],
                |projection| self.hired_input(projection),
            ),
            held_input::<tables::CountryCharacters>(
                projection.as_deref_mut(),
                witness[1],
                |projection| {
                    scalar_table::<tables::CountryCharacters, _>(
                        projection,
                        self.active.outcome,
                        &self.active.rows,
                        key,
                        record,
                    )
                },
            ),
            held_input::<tables::AdvisorTokens>(
                projection.as_deref_mut(),
                witness[2],
                |projection| self.token_input(projection),
            ),
            held_input::<tables::CountryRetiredCharacters>(projection, witness[3], |projection| {
                scalar_table::<tables::CountryRetiredCharacters, _>(
                    projection,
                    self.retired.outcome,
                    &self.retired.rows,
                    key,
                    record,
                )
            }),
            self.available_table().into(),
        ]
    }
    fn available_table(&self) -> TableView {
        let Some(bytes) = self.available_bytes.first.get(..self.available_bytes.len) else {
            return unavailable("available advisor string arena invalid");
        };
        let Some(rows) = self.available.rows.get(..self.available.outcome.len()) else {
            return unavailable("available advisor row count invalid");
        };
        let text = |row: &native::Row| {
            row.idea_start
                .checked_add(row.idea_len)
                .and_then(|end| bytes.get(row.idea_start..end))
        };
        if rows.iter().any(|row| text(row).is_none()) {
            return unavailable("available advisor idea outside captured arena");
        }
        table::<tables::AvailableAdvisors, _>(self.available.outcome, rows, |row| {
            replay_data::rows::AvailableAdvisorRow {
                country: row.country,
                ordinal: row.ordinal,
                character: row.character,
                idea: owned_vec(copy_vec(text(row).unwrap())),
            }
        })
    }
    fn token_input(&self, projection: Option<&mut Projection<'_>>) -> TableInput {
        let Some(bytes) = self.token_bytes.first.get(..self.token_bytes.len) else {
            return unavailable("advisor token arena invalid").into();
        };
        let Some(rows) = self.tokens.rows.get(..self.tokens.outcome.len()) else {
            return unavailable("advisor token row count invalid").into();
        };
        let mut keys = Vec::new();
        if reserve_exact(&mut keys, rows.len()).is_err() {
            return unavailable("collector allocation failed").into();
        }
        for row in rows {
            match row
                .start
                .checked_add(row.len)
                .and_then(|end| bytes.get(row.start..end))
            {
                Some(key) => keys.push(key),
                None => return unavailable("advisor token outside captured arena").into(),
            }
        }
        keys.sort_unstable();
        if keys.windows(2).any(|pair| pair[0] == pair[1]) {
            return unavailable("advisor token set holds a key twice").into();
        }
        if matches!(self.tokens.outcome, Outcome::Rows { .. })
            && let Some(previous) = projection
                .as_deref()
                .and_then(|projection| projection.observed_shared_baseline::<tables::AdvisorTokens>())
            && let Some(previous_rows) = previous.rows::<tables::AdvisorTokens>()
            && previous_rows.len() == keys.len()
            && keys
                .iter()
                .zip(previous_rows)
                .enumerate()
                .all(|(ordinal, (key, row))| row.ordinal as usize == ordinal && *key == row.token)
        {
            return TableInput::SharedComplete(std::sync::Arc::clone(previous));
        }
        let view = table_iter::<tables::AdvisorTokens, _>(
            self.tokens.outcome,
            keys.iter().enumerate(),
            |(ordinal, key)| AdvisorTokenRow {
                ordinal: ordinal as u32,
                token: owned_vec(copy_vec(key)),
            },
        );
        match view {
            TableView::Complete(rows) if projection.is_some() => {
                TableInput::SharedComplete(std::sync::Arc::new(rows))
            }
            view => view.into(),
        }
    }
    fn hired_input(&self, projection: Option<&mut Projection<'_>>) -> TableInput {
        let Some(bytes) = self.bytes.first.get(..self.bytes.len) else {
            return unavailable("hired advisor string arena invalid").into();
        };
        let text =
            |start: usize, len: usize| start.checked_add(len).and_then(|end| bytes.get(start..end));
        let Some(rows) = self.rows.rows.get(..self.rows.outcome.len()) else {
            return unavailable("hired advisor row count invalid").into();
        };
        if rows.iter().any(|row| {
            text(row.idea_start, row.idea_len).is_none()
                || text(row.slot_start, row.slot_len).is_none()
        }) {
            return unavailable("hired advisor strings outside captured arena").into();
        }
        project_table::<tables::HiredAdvisors, _>(
            projection,
            self.rows.outcome,
            rows,
            |row| (u128::from(row.country) << 32) | u128::from(row.ordinal),
            |row, previous| {
                row.character == previous.character
                    && text(row.idea_start, row.idea_len).unwrap() == previous.idea
                    && text(row.slot_start, row.slot_len).unwrap() == previous.slot
            },
            |row| HiredAdvisorRow {
                country: row.country,
                ordinal: row.ordinal,
                character: row.character,
                idea: owned_vec(copy_vec(text(row.idea_start, row.idea_len).unwrap())),
                slot: owned_vec(copy_vec(text(row.slot_start, row.slot_len).unwrap())),
            },
        )
    }
}

mod advisor_store;
mod appointed;
mod records;
pub use advisor_store::AdvisorStore;
use advisor_store::{PoolReuse, TokenReuse};
