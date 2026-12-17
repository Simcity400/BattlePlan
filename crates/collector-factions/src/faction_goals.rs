use crate::faction_goal_changes::Changes;
use engine_allocation as allocation;
use engine_native_memory::Memory;
use engine_native_parts::cfaction_goal_status as native;
use replay_data::{
    rows::FactionGoalEntryRow, rows::FactionGoalStatusRow, rows::RowCodec, rows::TableRows,
    rows::tables,
};
use replay_frame::frame::TableInput;
use std::sync::Arc;

pub const TABLES: [replay_data::rows::TableId; 2] = [
    replay_data::rows::TableId::FactionGoalStatus,
    replay_data::rows::TableId::FactionGoalEntries,
];

#[derive(Default)]
pub struct Captured {
    pub headers: Option<Arc<TableRows>>,
    pub entries: Option<Arc<TableRows>>,
    pub failure: Option<&'static str>,
}
impl Captured {
    pub fn inputs(&self) -> [TableInput; 2] {
        match (&self.headers, &self.entries, self.failure) {
            (Some(headers), Some(entries), None) => [
                TableInput::SharedComplete(Arc::clone(headers)),
                TableInput::SharedComplete(Arc::clone(entries)),
            ],
            _ => std::array::from_fn(|_| {
                collector_projection::table_conversion::unavailable(
                    self.failure
                        .unwrap_or("faction goal acquisition unavailable"),
                )
                .into()
            }),
        }
    }
}

#[derive(Default)]
struct Progress {
    certificate: Option<(u64, u64)>,
    failure: Option<&'static str>,
}

#[derive(Default)]
struct Held {
    pointer: usize,
    id: u64,
    certificate: Option<(u64, u64)>,
    failure: Option<&'static str>,
    seen: u64,
    data: native::Snapshot,
    progress: Vec<Progress>,
}

#[derive(Default)]
struct Tables {
    headers: Option<Arc<TableRows>>,
    entries: Option<Arc<TableRows>>,
    spare_headers: Vec<Arc<TableRows>>,
    spare_entries: Vec<Arc<TableRows>>,
}
pub fn writable(
    current: &mut Option<Arc<TableRows>>,
    spares: &mut Vec<Arc<TableRows>>,
    empty: impl FnOnce() -> TableRows,
) -> Result<Arc<TableRows>, &'static str> {
    if let Some(previous) = current.take() {
        allocation::reserve(spares, 1)
            .map_err(|_| "faction goal table retention allocation failed")?;
        spares.push(previous);
    }
    let reused = spares
        .iter()
        .position(|value| Arc::strong_count(value) == 1)
        .map(|index| spares.swap_remove(index));
    let mut kept_unique = false;
    spares.retain(|value| {
        if Arc::strong_count(value) == 1 {
            if kept_unique {
                return false;
            }
            kept_unique = true;
        }
        true
    });
    Ok(reused.unwrap_or_else(|| Arc::new(empty())))
}

#[derive(Default)]
pub struct Store {
    held: Vec<Held>,
    tables: Tables,
    before: Option<(u64, u64)>,
    quiet: Option<(u64, u64)>,
    quiet_carried: bool,
    failure: Option<&'static str>,
    changed: bool,
    unpublished: bool,
    generation: u64,
    seen: usize,
    force: bool,
    pub read: usize,
    pub carried: usize,
    pub read_ticks: u64,
    invalidated: bool,
    bytes: usize,
}
impl Store {
    pub fn begin(&mut self, changes: &impl Changes, force: bool) {
        self.before = changes.quiet();
        self.failure = self
            .before
            .is_none()
            .then_some("faction goals could not be followed in the game");
        self.force = force || std::mem::take(&mut self.invalidated);
        self.changed = self.force;
        self.quiet_carried = false;
        self.read = 0;
        self.read_ticks = 0;
        self.carried = 0;
        self.seen = 0;
        if let Some(next) = self.generation.checked_add(1) {
            self.generation = next;
        } else {
            self.before = None;
            self.failure = Some("faction acquisition generation exhausted");
        }
    }
    pub fn invalidate(&mut self) {
        self.invalidated = true;
        self.quiet = None;
    }
    pub fn allocated_bytes(&self) -> usize {
        self.bytes
    }
    pub fn visit(
        &mut self,
        memory: &impl Memory,
        base: usize,
        pointer: usize,
        id: u64,
        changes: &impl Changes,
    ) {
        if self.before.is_none() {
            return;
        }
        let index = match self.held.binary_search_by_key(&id, |held| held.id) {
            Ok(index) => index,
            Err(index) => {
                if allocation::reserve(&mut self.held, 1).is_err() {
                    self.failure
                        .get_or_insert("faction goal owner storage allocation failed");
                    return;
                }
                self.held.insert(
                    index,
                    Held {
                        pointer,
                        id,
                        ..Default::default()
                    },
                );
                self.changed = true;
                index
            }
        };
        let held = &mut self.held[index];
        if held.seen != self.generation {
            self.seen += 1;
            held.seen = self.generation;
        }
        let status = match pointer.checked_add(native::STATUS) {
            Some(status) => status,
            None => {
                self.failure
                    .get_or_insert("faction goal owner address overflow");
                return;
            }
        };
        let unchanged = !self.force
            && held.pointer == pointer
            && held.certificate.is_some()
            && (self.before == self.quiet || held.certificate == changes.sequence(status));
        if unchanged && self.before == self.quiet {
            self.quiet_carried = true;
            self.carried += 1;
            return;
        }
        let started = collector_primitives::clock::qpc();
        let _reads = collector_memory::read_accounting::table(
            replay_data::rows::TableId::FactionGoalEntries,
        );
        let mut read = false;
        if !unchanged {
            self.changed = true;
            held.pointer = pointer;
            held.failure = None;
            held.certificate = None;
            held.progress.clear();
            let before = changes.sequence(status);
            if before.is_none() {
                self.failure
                    .get_or_insert("faction goal owner registration unavailable");
                return;
            }
            read = true;
            match native::read_structure_into(memory, base, pointer, &mut held.data) {
                Ok(()) if before == changes.sequence(status) => {
                    held.certificate = before;
                }
                Ok(()) => {
                    self.failure
                        .get_or_insert("faction goal writer changed during acquisition");
                }
                Err(reason) => {
                    if before == changes.sequence(status) {
                        held.certificate = before;
                        held.failure = Some(reason);
                    }
                    self.failure.get_or_insert(reason);
                }
            }
        }
        if let Some(reason) = held.failure {
            self.failure.get_or_insert(reason);
        } else if held.certificate.is_some() {
            if allocation::resize_default(&mut held.progress, held.data.goals.len()).is_err() {
                self.failure
                    .get_or_insert("faction goal cache certificate allocation failed");
            } else if !unchanged || self.before != self.quiet {
                for (ordinal, progress) in held.progress.iter_mut().enumerate() {
                    let receiver =
                        held.data.goal_addresses[ordinal].checked_add(native::GOAL_PROGRESS_STATUS);
                    let before = receiver.and_then(|receiver| changes.sequence(receiver));
                    if before.is_none() {
                        self.failure
                            .get_or_insert("faction goal progress registration unavailable");
                        continue;
                    }
                    if progress.certificate != before {
                        self.changed = true;
                        read = true;
                        progress.certificate = None;
                        progress.failure = None;
                        let result = native::read_progress_into(
                            memory,
                            held.data.goal_addresses[ordinal],
                            &mut held.data.goals[ordinal],
                            &mut held.data.active_sections[ordinal],
                        );
                        if before == receiver.and_then(|receiver| changes.sequence(receiver)) {
                            progress.certificate = before;
                            progress.failure = result.err();
                        } else {
                            self.failure
                                .get_or_insert("faction goal progress changed during acquisition");
                        }
                    }
                    if let Some(reason) = progress.failure {
                        self.failure.get_or_insert(reason);
                    }
                }
                if changes.sequence(status) != held.certificate {
                    self.failure
                        .get_or_insert("faction goal writer changed during acquisition");
                }
            }
        }
        if read {
            self.read += 1;
            self.read_ticks += collector_primitives::clock::qpc()
                .saturating_sub(started)
                .max(0) as u64;
        } else {
            self.carried += 1;
        }
    }

    /// # Safety
    /// Caller holds hourly capture admission for the active session (or isolated fixture control)
    /// so global `faction_goal_changes` sizing demand updates belong to this pass.
    pub unsafe fn finish(&mut self, complete: bool, changes: &impl Changes, output: &mut Captured) {
        self.unpublished |= self.changed;
        // SAFETY: Admitted faction-goal capture records measured owner demand.
        unsafe {
            crate::faction_goal_changes::demand(
                self.held.iter().fold(self.held.len(), |count, held| {
                    count.saturating_add(held.data.goals.len())
                }),
            );
        }
        if !complete {
            self.failure
                .get_or_insert("faction goal identity roster incomplete");
        }
        if self.before.is_none() || (self.quiet_carried && self.before != changes.quiet()) {
            self.failure
                .get_or_insert("faction goals changed in the game while they were read");
        }
        if let Some(reason) = self.failure {
            self.quiet = None;
            *output = Captured {
                failure: Some(reason),
                ..Default::default()
            };
            return;
        }
        if self.seen != self.held.len() {
            self.changed = true;
            self.held.retain(|held| held.seen == self.generation);
        }
        self.unpublished |= self.changed;
        self.changed = self.unpublished;
        if self.unpublished || self.tables.headers.is_none() || self.tables.entries.is_none() {
            if let Err(reason) = self.rebuild() {
                self.quiet = None;
                *output = Captured {
                    failure: Some(reason),
                    ..Default::default()
                };
                return;
            }
            self.unpublished = false;
        }
        self.quiet = self.before;
        if self.changed {
            self.bytes = self.held.capacity() * size_of::<Held>()
                + self
                    .held
                    .iter()
                    .map(|held| {
                        held.data.goals.capacity() * size_of::<native::Goal>()
                            + held.data.goal_addresses.capacity() * size_of::<usize>()
                            + held.progress.capacity() * size_of::<Progress>()
                            + held.data.active_sections.capacity() * size_of::<Vec<u32>>()
                            + held
                                .data
                                .active_sections
                                .iter()
                                .map(|values| values.capacity() * size_of::<u32>())
                                .sum::<usize>()
                            + (held.data.completed.capacity() + held.data.cancelled.capacity())
                                * size_of::<Option<u32>>()
                            + (held.data.extra_slots.capacity() + held.data.term_dates.capacity())
                                * size_of::<i32>()
                    })
                    .sum::<usize>()
                + self
                    .tables
                    .headers
                    .iter()
                    .chain(self.tables.entries.iter())
                    .chain(self.tables.spare_headers.iter())
                    .chain(self.tables.spare_entries.iter())
                    .map(|rows| size_of::<TableRows>() + rows.allocated_bytes())
                    .sum::<usize>()
                + (self.tables.spare_headers.capacity() + self.tables.spare_entries.capacity())
                    * size_of::<Arc<TableRows>>();
        }
        *output = Captured {
            headers: self.tables.headers.as_ref().map(Arc::clone),
            entries: self.tables.entries.as_ref().map(Arc::clone),
            failure: None,
        };
    }
    fn rebuild(&mut self) -> Result<(), &'static str> {
        let mut headers = writable(
            &mut self.tables.headers,
            &mut self.tables.spare_headers,
            || TableRows::FactionGoalStatus(Vec::new()),
        )?;
        let mut entries = writable(
            &mut self.tables.entries,
            &mut self.tables.spare_entries,
            || TableRows::FactionGoalEntries(Vec::new()),
        )?;
        let headers_rows = Arc::get_mut(&mut headers)
            .unwrap()
            .rows_mut::<tables::FactionGoalStatus>()
            .unwrap();
        let entries_rows = Arc::get_mut(&mut entries)
            .unwrap()
            .rows_mut::<tables::FactionGoalEntries>()
            .unwrap();
        headers_rows.clear();
        allocation::reserve(headers_rows, self.held.len())
            .map_err(|_| "faction manifest rows allocation failed")?;
        let count = self
            .held
            .iter()
            .try_fold(0_usize, |count, held| {
                [
                    &held.data.goals.len(),
                    &held.data.completed.len(),
                    &held.data.cancelled.len(),
                    &held.data.extra_slots.len(),
                    &held.data.term_dates.len(),
                ]
                .into_iter()
                .try_fold(count, |count, size| count.checked_add(*size))
            })
            .ok_or("faction goal occurrence count overflow")?;
        allocation::resize_default(entries_rows, count)
            .map_err(|_| "faction goal occurrence rows allocation failed")?;
        fn write<'a>(
            rows: &'a mut [FactionGoalEntryRow],
            next: &mut usize,
            value: FactionGoalEntryRow,
        ) -> &'a mut FactionGoalEntryRow {
            let target = &mut rows[*next];
            *next += 1;
            let sections = std::mem::take(&mut target.active_sections);
            *target = value;
            target.active_sections = sections;
            target.active_sections.clear();
            target
        }
        let mut next = 0;
        for held in &self.held {
            headers_rows.push(FactionGoalStatusRow {
                faction: held.id,
                manifest: held.data.manifest,
            });
            for (ordinal, goal) in held.data.goals.iter().enumerate() {
                let target = write(
                    entries_rows,
                    &mut next,
                    FactionGoalEntryRow {
                        faction: held.id,
                        kind: 0,
                        ordinal: ordinal as u32,
                        token: Some(goal.token),
                        status: goal.status,
                        progress_raw: goal.progress_raw,
                        active_sections: Vec::new(),
                        date: goal.date,
                        slots: 0,
                    },
                );
                let source = &held.data.active_sections[ordinal];
                allocation::reserve(&mut target.active_sections, source.len())
                    .map_err(|_| "faction goal active section allocation failed")?;
                target.active_sections.extend_from_slice(source);
            }
            for (kind, list) in [(1, &held.data.completed), (2, &held.data.cancelled)] {
                for (ordinal, &token) in list.iter().enumerate() {
                    write(
                        entries_rows,
                        &mut next,
                        FactionGoalEntryRow {
                            faction: held.id,
                            kind,
                            ordinal: ordinal as u32,
                            token,
                            ..Default::default()
                        },
                    );
                }
            }
            for (ordinal, &slots) in held.data.extra_slots.iter().enumerate() {
                write(
                    entries_rows,
                    &mut next,
                    FactionGoalEntryRow {
                        faction: held.id,
                        kind: 3,
                        ordinal: ordinal as u32,
                        slots,
                        ..Default::default()
                    },
                );
            }
            for (ordinal, &date) in held.data.term_dates.iter().enumerate() {
                write(
                    entries_rows,
                    &mut next,
                    FactionGoalEntryRow {
                        faction: held.id,
                        kind: 4,
                        ordinal: ordinal as u32,
                        date,
                        ..Default::default()
                    },
                );
            }
        }
        headers_rows.sort_unstable_by_key(RowCodec::key);
        entries_rows.sort_unstable_by_key(RowCodec::key);
        self.tables.headers = Some(headers);
        self.tables.entries = Some(entries);
        Ok(())
    }
}
