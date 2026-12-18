use super::*;
use collector_observers::unit_history_changes as history_changes;
use std::{ops::Range, sync::Arc};

pub struct PreparedDivision {
    pub(super) experience_certificate: Option<(u64, u64)>,
    pub(super) progression_certificate: Option<(u64, u64)>,
    pub(super) officer_certificate: Option<(u64, u64)>,
    pub(super) career_certificate: Option<(u64, u64)>,
    pub(super) experience: Option<Result<i64, &'static str>>,
    pub(super) progression: Option<Result<u64, &'static str>>,
    pub(super) officer: Option<Result<i64, &'static str>>,
    pub(super) career: Option<Result<i32, &'static str>>,
    pub selection: Option<crate::panel_sources::Selection>,
    pub(super) acquired: [bool; 4],
    pub(super) history: Option<crate::division_history::Certificates>,
    pub(super) history_clean: bool,
    pub(super) staged_history: Option<Box<crate::division_history::StagedHistory>>,
}

impl PreparedDivision {
    pub(super) fn owned_scalars(&self) -> bool {
        self.acquired[1..].iter().all(|&acquired| acquired)
            && self.progression.is_some()
            && self.officer.is_some()
            && self.career.is_some()
    }
}

pub struct PreparationPart {
    pub range: Range<usize>,
    rows: Vec<PreparedDivision>,
    orders: [ScalarOrder; 5],
    supply: Vec<Option<Arc<crate::supply_inputs::Sample>>>,
    supply_order: ScalarOrder,
    sources: crate::panel_sources::Preparation,
    source_ready: bool,
    maxima: Vec<Option<Result<DivisionMaxima, &'static str>>>,
    maxima_pointers: Vec<usize>,
    maxima_reads: Vec<Result<DivisionMaxima, &'static str>>,
    history_latest_rows: Vec<(usize, Option<u32>, bool)>,
    history_latest_pointers: Vec<usize>,
    history_latest_reads: Vec<Result<u32, &'static str>>,
    history_ship_text: Vec<u8>,
}
impl Default for PreparationPart {
    fn default() -> Self {
        Self {
            range: 0..0,
            rows: Vec::new(),
            orders: std::array::from_fn(|_| ScalarOrder::default()),
            supply: Vec::new(),
            supply_order: Default::default(),
            sources: Default::default(),
            source_ready: false,
            maxima: Vec::new(),
            maxima_pointers: Vec::new(),
            maxima_reads: Vec::new(),
            history_latest_rows: Vec::new(),
            history_latest_pointers: Vec::new(),
            history_latest_reads: Vec::new(),
            history_ship_text: Vec::new(),
        }
    }
}
impl PreparationPart {
    pub fn allocated_bytes(&self) -> usize {
        self.rows.capacity() * std::mem::size_of::<PreparedDivision>()
            + self
                .rows
                .iter()
                .filter_map(|row| row.staged_history.as_deref())
                .map(crate::division_history::StagedHistory::allocated_bytes)
                .sum::<usize>()
            + self.supply.capacity()
                * std::mem::size_of::<Option<Arc<crate::supply_inputs::Sample>>>()
            + self.supply_order.allocated_bytes()
            + self.sources.allocated_bytes()
            + self
                .orders
                .iter()
                .map(ScalarOrder::allocated_bytes)
                .sum::<usize>()
            + self.maxima.capacity()
                * std::mem::size_of::<Option<Result<DivisionMaxima, &'static str>>>()
            + self.maxima_pointers.capacity() * std::mem::size_of::<usize>()
            + self.maxima_reads.capacity()
                * std::mem::size_of::<Result<DivisionMaxima, &'static str>>()
            + self.history_latest_rows.capacity() * std::mem::size_of::<(usize, Option<u32>, bool)>()
            + self.history_latest_pointers.capacity() * std::mem::size_of::<usize>()
            + self.history_latest_reads.capacity()
                * std::mem::size_of::<Result<u32, &'static str>>()
            + self.history_ship_text.capacity()
    }
    pub fn get(&self, index: usize) -> Option<&PreparedDivision> {
        self.rows.get(index.checked_sub(self.range.start)?)
    }
    pub fn daily_supply(&self, index: usize) -> Option<&Option<Arc<crate::supply_inputs::Sample>>> {
        self.supply.get(index.checked_sub(self.range.start)?)
    }
    pub fn can_settle_sources(&self) -> bool {
        self.source_ready && self.rows.len() == self.range.len() && self.sources.can_settle_owned()
    }
    pub fn source_reads(&self) -> Option<&crate::panel_sources::Preparation> {
        self.source_ready.then_some(&self.sources)
    }
    pub fn maxima(&self, index: usize) -> Option<Result<DivisionMaxima, &'static str>> {
        self.maxima
            .get(index.checked_sub(self.range.start)?)
            .copied()
            .flatten()
    }
    fn stage_maxima(
        &mut self,
        memory: &impl Memory,
        base: usize,
        seeds: &[DivisionSeed],
        store: &ArmyStatStore,
    ) {
        self.maxima.clear();
        self.maxima_pointers.clear();
        self.maxima_reads.clear();
        let identity =
            engine_sites::at(base, engine_native::carmy::VTABLE_RVA).map(|at| at as u64);
        let mut shift = 0;
        let mut first_needed: Option<(usize, usize)> = None;
        for (offset, seed) in seeds.iter().enumerate() {
            if let Some(pointer) = seed.stat_block.filter(|&pointer| {
                pointer != 0
                    && seed.primary_vtable == identity
                    && seed.handle == Some(seed.division)
                    && seed.division != 0
                    && !store.may_carry_maxima(&mut shift, self.range.start + offset, seed)
            }) {
                first_needed = Some((offset, pointer));
                break;
            }
        }
        let Some((first_offset, first_pointer)) = first_needed else {
            if self.maxima_pointers.capacity() > 64 {
                self.maxima_pointers = Vec::new();
            }
            if self.maxima_reads.capacity() > 64 {
                self.maxima_reads = Vec::new();
            }
            return;
        };
        if engine_allocation::advisory(|| engine_allocation::reserve(&mut self.maxima, seeds.len()))
            .is_err()
        {
            return;
        }
        self.maxima.resize(first_offset, None);
        let first_staged = engine_allocation::advisory(|| {
            engine_allocation::reserve(&mut self.maxima_pointers, 1)
        })
        .ok()
        .map(|()| {
            self.maxima_pointers.push(first_pointer);
            Err("division maxima unstaged")
        });
        self.maxima.push(first_staged);
        for (offset, seed) in seeds.iter().enumerate().skip(first_offset + 1) {
            let pointer = seed.stat_block.filter(|&pointer| {
                pointer != 0
                    && seed.primary_vtable == identity
                    && seed.handle == Some(seed.division)
                    && seed.division != 0
                    && !store.may_carry_maxima(&mut shift, self.range.start + offset, seed)
            });
            let staged = pointer.and_then(|pointer| {
                engine_allocation::advisory(|| {
                    engine_allocation::reserve(&mut self.maxima_pointers, 1)
                })
                .ok()?;
                self.maxima_pointers.push(pointer);
                Some(Err("division maxima unstaged"))
            });
            self.maxima.push(staged);
        }
        if !self.maxima_pointers.is_empty() {
            if engine_allocation::advisory(|| {
                engine_allocation::reserve(&mut self.maxima_reads, self.maxima_pointers.len())
            })
            .is_err()
            {
                self.maxima.clear();
                self.maxima_pointers.clear();
                return;
            }
            self.maxima_reads
                .resize(self.maxima_pointers.len(), Err("division maxima unstaged"));
            engine_native_parts::csub_unit_definition::stage_division_maxima(
                memory,
                base,
                &self.maxima_pointers,
                &mut self.maxima_reads,
            );
            for (slot, read) in self.maxima.iter_mut().flatten().zip(&self.maxima_reads) {
                *slot = *read;
            }
        }
        if self.maxima_pointers.len() <= 32 && self.maxima_pointers.capacity() > 64 {
            self.maxima_pointers = Vec::new();
        }
        if self.maxima_reads.len() <= 32 && self.maxima_reads.capacity() > 64 {
            self.maxima_reads = Vec::new();
        }
    }
    pub fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        seeds: &[DivisionSeed],
        store: Option<&ArmyStatStore>,
        changes: &dyn Changes,
    ) {
        self.rows.clear();
        self.supply.clear();
        self.supply_order.clear();
        self.maxima.clear();
        self.history_latest_rows.clear();
        self.history_latest_pointers.clear();
        self.history_latest_reads.clear();
        self.source_ready = false;
        for order in &mut self.orders {
            order.clear();
        }
        let Some(store) = store else {
            return;
        };
        let total_divisions = seeds.len();
        let Some(seeds) = seeds.get(self.range.clone()) else {
            return;
        };
        if engine_allocation::advisory(|| engine_allocation::reserve(&mut self.rows, seeds.len()))
            .is_err()
        {
            return;
        }
        let supply_ready = store.holds_daily_progress()
            && engine_allocation::advisory(|| {
                engine_allocation::reserve(&mut self.supply, seeds.len())
            })
            .is_ok();
        let keep_panel_sources = {
            #[cfg(any(test, feature = "test-support"))]
            {
                true
            }
            #[cfg(not(any(test, feature = "test-support")))]
            {
                static KEEP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                *KEEP.get_or_init(|| std::env::var_os("BATTLEPLAN_KEEP_ORACLE_TABLES").is_some())
            }
        };
        let read_dirty = keep_panel_sources && !seeds.is_empty();
        let countries = if keep_panel_sources {
            let source_reads = self.sources.begin_sharded(
                seeds.len(),
                read_dirty,
                (self.range.start, self.range.end, total_divisions),
            );
            let countries = source_reads
                .then(|| engine_native::ccountry::Reader::new(memory, base, state).ok())
                .flatten();
            self.source_ready = source_reads && countries.is_some();
            countries
        } else {
            self.source_ready = false;
            None
        };
        let vtables = crate::division_experience::Vtables::resolve(base);
        let history_vtables = engine_native_land::unit_history::SeedVtables::resolve(base);
        let mut oc_ptrs = [0_usize; 64];
        let mut oc_vals: [(Result<i64, &'static str>, Result<i32, &'static str>); 64] =
            [(Ok(0), Ok(0)); 64];
        let mut oc_slots = [u8::MAX; 64];
        let observations_ref = store.observations.is_taken().then_some(&store.observations);
        let officer_career_ready = !store.officer.is_empty() && !store.career.is_empty();
        let history_epoch = observations_ref.and_then(|obs| obs.history.epoch());
        let history_all_untouched = officer_career_ready
            && history_epoch.is_some()
            && observations_ref.is_some_and(|obs| obs.history.touched_len() == 0);
        let experience_untouched_epoch = observations_ref
            .filter(|obs| obs.experience.touched_len() == 0)
            .and_then(|obs| obs.experience.epoch());
        let progression_untouched_epoch = observations_ref
            .filter(|obs| obs.progression.touched_len() == 0)
            .and_then(|obs| obs.progression.epoch());
        let mut oc_chunk_start = usize::MAX;
        let mut any_dirty_history = false;
        for (local_index, seed) in seeds.iter().enumerate() {
            let index = self.range.start + local_index;
            let prefetched_oc = if history_all_untouched {
                None
            } else {
                let chunk_start = local_index & !63;
                let chunk_off = local_index & 63;
                if chunk_start != oc_chunk_start {
                    oc_chunk_start = chunk_start;
                    let chunk_end = (chunk_start + 64).min(seeds.len());
                    let mut count = 0_usize;
                    for i in 0..(chunk_end - chunk_start) {
                        oc_slots[i] = u8::MAX;
                        let s = &seeds[chunk_start + i];
                        let needs = !officer_career_ready
                            || match observations_ref {
                                None => true,
                                Some(obs) => {
                                    let officer_rx = s
                                        .pointer
                                        .checked_add(engine_native_land::unit_history::OFFICER);
                                    history_epoch.is_none()
                                        || (obs.history.touched_len() != 0
                                            && (officer_rx.is_some_and(|rx| obs.history.touched(rx))
                                                || obs.history.touched(s.pointer)))
                                }
                            };
                        if needs {
                            oc_slots[i] = count as u8;
                            oc_ptrs[count] = s.pointer;
                            count += 1;
                        }
                    }
                    if count > 0 {
                        engine_native_land::unit_history::batch_officer_and_career(
                            memory,
                            base,
                            &oc_ptrs[..count],
                            &mut oc_vals[..count],
                        );
                    }
                }
                (oc_slots[chunk_off] != u8::MAX)
                    .then(|| oc_vals[oc_slots[chunk_off] as usize])
            };
            let slot_hint = store
                .progression
                .prefetch_slot(index, seed.division, &mut self.orders[1])
                .or_else(|| {
                    store
                        .experience
                        .prefetch_slot(index, seed.division, &mut self.orders[0])
                });
            if supply_ready {
                self.supply.push(store.daily_supply_hint(
                    vtables,
                    index,
                    seed,
                    &mut self.supply_order,
                    slot_hint,
                ));
            }
            let selection = self.source_ready.then(|| {
                self.sources.capture(
                    memory,
                    base,
                    state,
                    countries.as_ref(),
                    &store.sources,
                    seed,
                )
            });
            let observations = observations_ref;
            let officer_receiver = seed
                .pointer
                .checked_add(engine_native_land::unit_history::OFFICER);
            let experience_quiet = if let Some(epoch) = experience_untouched_epoch {
                store.experience.prefetch_quiet_untouched_hint(
                    index,
                    seed,
                    epoch,
                    &mut self.orders[0],
                    slot_hint,
                )
            } else {
                observations.and_then(|observations| {
                    store.experience.prefetch_quiet_hint(
                        index,
                        seed,
                        seed.pointer,
                        &observations.experience,
                        &mut self.orders[0],
                        slot_hint,
                    )
                })
            };
            let progression_quiet = if let Some(epoch) = progression_untouched_epoch {
                store.progression.prefetch_quiet_untouched_hint(
                    index,
                    seed,
                    epoch,
                    &mut self.orders[1],
                    slot_hint,
                )
            } else {
                observations.and_then(|observations| {
                    store.progression.prefetch_quiet_hint(
                        index,
                        seed,
                        seed.pointer,
                        &observations.progression,
                        &mut self.orders[1],
                        slot_hint,
                    )
                })
            };
            let history_untouched_epoch = if prefetched_oc.is_none() && officer_career_ready {
                history_epoch
            } else {
                None
            };
            let officer_quiet = if let Some(epoch) = history_untouched_epoch
                && officer_receiver.is_some()
            {
                store.officer.prefetch_quiet_untouched_hint(
                    index,
                    seed,
                    epoch,
                    &mut self.orders[2],
                    slot_hint,
                )
            } else {
                observations
                    .zip(officer_receiver)
                    .and_then(|(observations, receiver)| {
                        store.officer.prefetch_quiet_hint(
                            index,
                            seed,
                            receiver,
                            &observations.history,
                            &mut self.orders[2],
                            slot_hint,
                        )
                    })
            };
            let experience_certificate = match experience_quiet {
                Some((certificate, _)) => Some(certificate),
                None => changes.experience_range_sequence(seed.pointer),
            };
            let progression_certificate = match progression_quiet {
                Some((certificate, _)) => Some(certificate),
                None => changes.progression_range_sequence(seed.pointer),
            };
            let experience_acquired = experience_certificate.is_some();
            let progression_acquired = progression_certificate.is_some();
            let officer_certificate = match officer_quiet {
                Some((certificate, _)) => Some(certificate),
                None => officer_receiver.and_then(history_changes::range_sequence),
            };
            let officer_acquired = officer_certificate.is_some();
            let career_quiet = if let Some(epoch) = history_untouched_epoch
                && experience_certificate.is_some()
            {
                store.career.prefetch_quiet_untouched_hint(
                    index,
                    seed,
                    epoch,
                    &mut self.orders[3],
                    slot_hint,
                )
            } else {
                experience_certificate
                    .and(observations)
                    .and_then(|observations| {
                        store.career.prefetch_quiet_hint(
                            index,
                            seed,
                            seed.pointer,
                            &observations.history,
                            &mut self.orders[3],
                            slot_hint,
                        )
                    })
            };
            let career_certificate = match career_quiet {
                Some((certificate, _)) => Some(certificate),
                None => experience_certificate
                    .and_then(|_| history_changes::range_sequence(seed.pointer)),
            };
            let career_acquired = career_certificate.is_some();
            let experience = match experience_quiet {
                Some((_, value)) => Some(Ok(value)),
                None => store.experience.prefetch_value_with_vtables_hint(
                    vtables,
                    index,
                    seed,
                    experience_certificate,
                    &mut self.orders[0],
                    slot_hint,
                    || match seed.experience {
                        Some(value) => Ok(value),
                        None => engine_native_memory::read::<i64>(
                            memory,
                            seed.pointer
                                .checked_add(engine_native::carmy::EXPERIENCE)
                                .ok_or("division experience address overflow")?,
                        )
                        .ok_or("division experience unreadable"),
                    },
                ),
            };
            let progression = match progression_quiet {
                Some((_, value)) => Some(Ok(value)),
                None => store.progression.prefetch_value_with_vtables_hint(
                    vtables,
                    index,
                    seed,
                    progression_certificate,
                    &mut self.orders[1],
                    slot_hint,
                    || engine_native::carmy::pending_template(memory, base, seed.pointer),
                ),
            };
            let officer = match officer_quiet {
                Some((_, value)) => Some(Ok(value)),
                None => store.officer.prefetch_value_with_vtables_hint(
                    vtables,
                    index,
                    seed,
                    officer_certificate,
                    &mut self.orders[2],
                    slot_hint,
                    || match prefetched_oc {
                        Some((value, _)) => value,
                        None => engine_native_land::unit_history::officer_experience(
                            memory,
                            base,
                            seed.pointer,
                        ),
                    },
                ),
            };
            let career = match career_quiet {
                Some((_, value)) => Some(Ok(value)),
                None => store.career.prefetch_value_with_vtables_hint(
                    vtables,
                    index,
                    seed,
                    career_certificate,
                    &mut self.orders[3],
                    slot_hint,
                    || match prefetched_oc {
                        Some((_, value)) => value,
                        None => engine_native_land::unit_history::career_counter(
                            memory,
                            seed.pointer,
                        ),
                    },
                ),
            };
            let quiet_history = observations.and_then(|observations| {
                store.history.prefetch_quiet_checked(
                    index,
                    seed,
                    history_vtables,
                    &observations.history,
                    &observations.edits,
                    &mut self.orders[4],
                )
            });
            let mut maybe_clean = false;
            let (history, history_clean) = match quiet_history {
                Some((certs, Some((address, expected)), clean_base)) => {
                    if engine_allocation::advisory(|| {
                        engine_allocation::reserve(&mut self.history_latest_rows, 1)?;
                        engine_allocation::reserve(&mut self.history_latest_pointers, 1)
                    })
                    .is_ok()
                    {
                        self.history_latest_rows
                            .push((self.rows.len(), Some(expected), clean_base));
                        self.history_latest_pointers.push(address);
                        maybe_clean = clean_base;
                    }
                    (Some(certs), false)
                }
                Some((certs, None, clean_base)) => (Some(certs), clean_base),
                None => {
                    let history = store
                        .history
                        .prefetch_certificates(index, seed, &mut self.orders[4])
                        .map(|(certs, latest)| {
                            if let Some(address) = latest
                                && engine_allocation::advisory(|| {
                                    engine_allocation::reserve(&mut self.history_latest_rows, 1)?;
                                    engine_allocation::reserve(
                                        &mut self.history_latest_pointers,
                                        1,
                                    )
                                })
                                .is_ok()
                            {
                                self.history_latest_rows.push((self.rows.len(), None, false));
                                self.history_latest_pointers.push(address);
                            }
                            certs
                        });
                    (history, false)
                }
            };
            if !history_clean && !maybe_clean {
                any_dirty_history = true;
            }
            self.rows.push(PreparedDivision {
                experience_certificate,
                progression_certificate,
                officer_certificate,
                career_certificate,
                experience,
                progression,
                officer,
                career,
                selection,
                acquired: [
                    experience_acquired,
                    progression_acquired,
                    officer_acquired,
                    career_acquired,
                ],
                history,
                history_clean,
                staged_history: None,
            });
        }
        if !self.history_latest_pointers.is_empty()
            && engine_allocation::advisory(|| {
                engine_allocation::reserve(
                    &mut self.history_latest_reads,
                    self.history_latest_pointers.len(),
                )
            })
            .is_ok()
        {
            self.history_latest_reads.resize(
                self.history_latest_pointers.len(),
                Err("unit history province vector invalid"),
            );
            engine_native_land::unit_history::province_counts(
                memory,
                &self.history_latest_pointers,
                &mut self.history_latest_reads,
            );
            for ((&(row, expected, clean_base), &address), &count) in self
                .history_latest_rows
                .iter()
                .zip(&self.history_latest_pointers)
                .zip(&self.history_latest_reads)
            {
                if let Some(history) = &mut self.rows[row].history {
                    history.set_latest_provinces(address, count);
                }
                if clean_base && expected.is_some_and(|exp| count == Ok(exp)) {
                    self.rows[row].history_clean = true;
                } else {
                    any_dirty_history = true;
                }
            }
        } else if !self.history_latest_pointers.is_empty() {
            any_dirty_history = true;
        }
        if any_dirty_history && store.observations.is_taken() {
            self.orders[4].clear();
            let _reads = collector_memory::read_accounting::table(
                replay_data::rows::TableId::DivisionHistory,
            );
            for (offset, seed) in seeds.iter().enumerate() {
                if self.rows[offset].history_clean {
                    continue;
                }
                let prepared = self.rows[offset].history;
                self.rows[offset].staged_history = store.history.stage_prepared_with_vtables(
                    memory,
                    base,
                    history_vtables,
                    self.range.start + offset,
                    seed,
                    prepared,
                    &store.observations.history,
                    &store.observations.edits,
                    &mut self.orders[4],
                    &mut self.history_ship_text,
                );
            }
        }
        if self.source_ready && read_dirty {
            self.sources.capture_dirty(memory, base, &store.sources);
        }
        self.stage_maxima(memory, base, seeds, store);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    struct Warm {
        present: bool,
        experience: AtomicUsize,
        progression: AtomicUsize,
    }
    impl Changes for Warm {
        fn experience_range_sequence(&self, _: usize) -> Option<(u64, u64)> {
            self.experience.fetch_add(1, Relaxed);
            self.present.then_some((1, 1))
        }
        fn progression_range_sequence(&self, _: usize) -> Option<(u64, u64)> {
            self.progression.fetch_add(1, Relaxed);
            self.present.then_some((1, 1))
        }
        fn experience_sequence(&self, _: usize) -> Option<(u64, u64)> {
            panic!("a range takes its certificates once, through its own lookup")
        }
        fn progression_sequence(&self, _: usize) -> Option<(u64, u64)> {
            panic!("a range takes its certificates once, through its own lookup")
        }
        fn take(&self, _: &mut dyn FnMut(usize)) -> Option<u64> {
            panic!("range must not consume marks")
        }
        fn register(&self, _: usize) -> bool {
            panic!("range must not admit stat receivers")
        }
    }

    fn seeds(count: usize) -> Vec<DivisionSeed> {
        (1..=count)
            .map(|id| DivisionSeed {
                division: id as u64,
                pointer: id * 0x1000,
                handle: Some(id as u64),
                class: Some(0),
                primary_vtable: Some(engine_native::carmy::VTABLE_RVA.0 as u64),
                secondary_vtable: Some(engine_native::carmy::SECONDARY_VTABLE_RVA.0 as u64),
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn a_fresh_attach_registers_cold_receivers_across_the_ranges() {
        const COUNT: usize = 5_000;
        let seeds = seeds(COUNT);
        let memory = engine_native_memory::memory::SliceMemory {
            base: 0,
            bytes: &[],
        };
        for parts in [1, 2, 7] {
            let watches = crate::army_stat_changes::Watches::enabled(COUNT);
            let mut store = ArmyStatStore::default();
            store.experience.begin(COUNT).unwrap();
            store.progression.begin(COUNT).unwrap();
            store.experience.finish(true);
            store.progression.finish(true);
            let mut captures: Vec<_> = (0..parts)
                .map(|part| PreparationPart {
                    range: COUNT * part / parts..COUNT * (part + 1) / parts,
                    ..Default::default()
                })
                .collect();
            std::thread::scope(|scope| {
                for capture in &mut captures {
                    let (memory, seeds, store, watches) = (&memory, &seeds, &store, &watches);
                    scope.spawn(move || capture.capture(memory, 0, 0, seeds, Some(store), watches));
                }
            });
            for capture in &captures {
                for index in capture.range.clone() {
                    let row = capture.get(index).unwrap();
                    let pointer = seeds[index].pointer;
                    assert_eq!(row.acquired[..2], [true; 2], "{parts} parts, {index}");
                    assert!(row.experience_certificate.is_some());
                    assert_eq!(row.experience_certificate, watches.experience_sequence(pointer));
                    assert_eq!(
                        row.progression_certificate,
                        watches.progression_sequence(pointer)
                    );
                }
            }
        }
    }

    #[test]
    fn preparation_queries_each_scalar_once_through_its_range_lookup() {
        const COUNT: usize = 5_000;
        let seeds = seeds(COUNT);
        let mut store = ArmyStatStore::default();
        store.experience.begin(COUNT).unwrap();
        store.progression.begin(COUNT).unwrap();
        for seed in &seeds {
            store.experience
                .observe_with(0, seed, Some((1, 1)), || Ok(-(seed.division as i64)))
                .unwrap();
            store.progression
                .observe_with(0, seed, Some((1, 1)), || Ok(seed.division + 1))
                .unwrap();
        }
        store.experience.finish(true);
        store.progression.finish(true);
        let memory = engine_native_memory::memory::SliceMemory {
            base: 0,
            bytes: &[],
        };
        for parts in [1, 7] {
            for present in [false, true] {
                let changes = Warm {
                    present,
                    experience: AtomicUsize::new(0),
                    progression: AtomicUsize::new(0),
                };
                for part in 0..parts {
                    let range = COUNT * part / parts..COUNT * (part + 1) / parts;
                    let mut capture = PreparationPart {
                        range: range.clone(),
                        ..Default::default()
                    };
                    capture.capture(&memory, 0, 0, &seeds, Some(&store), &changes);
                    for index in range {
                        let row = capture.get(index).unwrap();
                        assert_eq!(row.acquired[..2], [present; 2]);
                        assert_eq!(row.experience_certificate, present.then_some((1, 1)));
                        assert_eq!(row.progression_certificate, present.then_some((1, 1)));
                        assert_eq!(row.experience, present.then_some(Ok(-((index + 1) as i64))));
                        assert_eq!(row.progression, present.then_some(Ok((index + 2) as u64)));
                    }
                }
                assert_eq!(changes.experience.load(Relaxed), COUNT);
                assert_eq!(changes.progression.load(Relaxed), COUNT);
            }
        }
    }
}

#[derive(Default)]
pub struct AttackPart {
    pub range: Range<usize>,
    rows: Vec<AttackSlot>,
    results: Vec<AttackResult>,
    len: usize,
    active_len: usize,
}
#[derive(Clone, Copy, Default)]
struct AttackSlot {
    pointer: Option<usize>,
    maxima: Option<DivisionMaxima>,
    result_index: u32,
}
#[derive(Default)]
struct AttackResult {
    value: Option<Result<stats::AttackStats, &'static str>>,
    terrain: Vec<i64>,
    movement: Vec<i64>,
}
impl AttackPart {
    pub fn allocated_bytes(&self) -> usize {
        self.rows.capacity() * std::mem::size_of::<AttackSlot>()
            + self.results.capacity() * std::mem::size_of::<AttackResult>()
            + self
                .results
                .iter()
                .map(|row| {
                    (row.terrain.capacity()
                        + row.movement.capacity()
                        + row
                            .value
                            .as_ref()
                            .and_then(|value| value.as_ref().ok())
                            .map_or(0, |value| {
                                value.terrain.capacity() + value.movement_terrain.capacity()
                            }))
                        * 8
                })
                .sum::<usize>()
    }
    pub fn prepare(
        &mut self,
        seeds: &[DivisionSeed],
        hour: i32,
        held_index: &[Option<u32>],
        store: Option<&ArmyStatStore>,
        maxima: impl Fn(usize) -> Option<DivisionMaxima>,
    ) {
        self.len = 0;
        self.active_len = 0;
        let Some(seeds) = seeds.get(self.range.clone()) else {
            return;
        };
        let additional = seeds.len().saturating_sub(self.rows.len());
        if engine_allocation::advisory(|| engine_allocation::reserve(&mut self.rows, additional))
            .is_err()
        {
            return;
        }
        self.rows
            .resize_with(self.rows.len().max(seeds.len()), AttackSlot::default);
        for result in &mut self.results {
            if let Some(Ok(value)) = result.value.take() {
                result.terrain = value.terrain;
                result.movement = value.movement_terrain;
            }
        }
        let mut active = 0usize;
        for (offset, seed) in seeds.iter().enumerate() {
            let index = self.range.start + offset;
            let row = &mut self.rows[offset];
            let held = store
                .and_then(|store| {
                    held_index
                        .get(index)
                        .copied()
                        .flatten()
                        .and_then(|at| store.held.get(at as usize))
                })
                .filter(|held| Some(held.stat_block) == seed.stat_block);
            let carried = held.is_some() && !witnessed(hour, seed.division >> 32);
            row.pointer = seed.stat_block.filter(|_| seed.division != 0 && !carried);
            row.maxima = maxima(index);
            if row.pointer.is_some() {
                row.result_index = active as u32;
                active += 1;
            } else {
                row.result_index = u32::MAX;
            }
        }
        let extra = active.saturating_sub(self.results.len());
        if extra > 0
            && engine_allocation::advisory(|| engine_allocation::reserve(&mut self.results, extra))
                .is_err()
        {
            return;
        }
        if active > self.results.len() {
            self.results.resize_with(active, AttackResult::default);
        } else if self.results.len() > active.saturating_mul(2).max(16) {
            self.results.truncate(active.max(16));
            self.results.shrink_to_fit();
        }
        self.active_len = active;
        self.len = seeds.len();
    }
    pub fn capture(&mut self, memory: &impl Memory, base: usize) {
        for row in &self.rows[..self.len] {
            if let Some(pointer) = row.pointer
                && let Some(slot) = self.results.get_mut(row.result_index as usize)
            {
                slot.value = Some(stats::capture_attack_stats_holding(
                    memory,
                    base,
                    pointer,
                    &mut slot.terrain,
                    &mut slot.movement,
                    row.maxima,
                ));
            }
        }
    }
    pub fn is_prepared(&self) -> bool {
        self.len == self.range.len()
    }
    pub fn clear(&mut self) {
        self.len = 0;
        self.active_len = 0;
    }
    pub fn get(&self, index: usize) -> Option<Result<&stats::AttackStats, &'static str>> {
        let index = index.checked_sub(self.range.start)?;
        if index >= self.len {
            return None;
        }
        let result_index = self.rows.get(index)?.result_index;
        if result_index == u32::MAX {
            return None;
        }
        self.results
            .get(result_index as usize)?
            .value
            .as_ref()
            .map(|value| value.as_ref().map_err(|&reason| reason))
    }
}
