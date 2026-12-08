use super::*;

pub struct ProjectDispatch<'a> {
    pub lanes: usize,
    pub acquire: &'a mut dyn FnMut(Vec<ProjectPart>) -> Result<Vec<ProjectPart>, &'static str>,
}
pub struct ProjectPart {
    ordinal: usize,
    owners: Vec<u32>,
    countries: Vec<engine_native_memory::country_identity::Country>,
    use_countries: bool,
    projects: Vec<nproject_cproject::Row>,
    history: Vec<nproject_sproject_history::Row>,
    outcomes: (Outcome, Outcome),
    census_error: Option<&'static str>,
    runtime: runtime::Runtime,
    acquire_runtime: bool,
    force_runtime: bool,
    runtime_phase: bool,
    acquired: bool,
    runtime_done: bool,
    has_duplicate_key: bool,
    stamps: Vec<Option<(Option<(u64, u64)>, Option<(u64, u64)>)>>,
    unregistered: Vec<(usize, u32, u32)>,
    unregistered_checked: bool,
    unregistered_failed: bool,
    census_prune: bool,
    build_snapshots: bool,
    snapshots: Vec<runtime::Snapshot>,
}
impl ProjectPart {
    pub(super) fn allocated_bytes(&self) -> usize {
        self.owners.capacity() * size_of::<u32>()
            + self.countries.capacity()
                * size_of::<engine_native_memory::country_identity::Country>()
            + self.projects.capacity() * size_of::<nproject_cproject::Row>()
            + self.history.capacity() * size_of::<nproject_sproject_history::Row>()
            + self.runtime.allocated_bytes()
            + self.unregistered.capacity() * size_of::<(usize, u32, u32)>()
            + self.stamps.capacity()
                * size_of::<Option<(Option<(u64, u64)>, Option<(u64, u64)>)>>()
            + self.snapshots.capacity() * size_of::<runtime::Snapshot>()
    }

    fn reset(&mut self) {
        self.owners.clear();
        self.countries.clear();
        self.use_countries = false;
        self.projects.clear();
        self.history.clear();
        self.outcomes = (Outcome::Rows { len: 0 }, Outcome::Rows { len: 0 });
        self.census_error = None;
        self.runtime.clear();
        self.acquire_runtime = false;
        self.force_runtime = false;
        self.runtime_phase = false;
        self.acquired = false;
        self.runtime_done = false;
        self.has_duplicate_key = false;
        self.stamps.clear();
        self.unregistered.clear();
        self.unregistered_checked = false;
        self.unregistered_failed = false;
        self.census_prune = false;
        self.build_snapshots = false;
        self.snapshots.clear();
    }

    pub fn capture(&mut self, memory: &impl Memory, base: usize, game_state: usize) {
        let _reads = read_accounting::table(TABLES[1]);
        if self.runtime_phase {
            self.runtime_done = false;
            let proj_len = self.outcomes.0.len();
            self.runtime.acquire(
                memory,
                base,
                &self.projects[..proj_len],
                self.force_runtime,
                false,
                None,
            );
            if self.census_prune {
                self.runtime.prune_rows(&self.projects[..proj_len]);
            }
            if self.build_snapshots {
                self.runtime.decode();
                self.runtime
                    .snapshot_into(&self.projects[..proj_len], &mut self.snapshots);
            }
            self.runtime_done = true;
            return;
        }
        self.acquired = false;
        let report = if self.use_countries {
            nproject_cproject::walk_partition_countries(
                memory,
                base,
                game_state,
                &self.countries,
                engine_native_memory::walk::Buffer::Growing(&mut self.projects),
                engine_native_memory::walk::Buffer::Growing(&mut self.history),
            )
        } else {
            nproject_cproject::walk_partition(
                memory,
                base,
                game_state,
                engine_native_memory::walk::Buffer::Growing(&mut self.projects),
                engine_native_memory::walk::Buffer::Growing(&mut self.history),
                &mut |id| self.owners.binary_search(&id).is_ok(),
            )
        };
        self.outcomes = report.outcomes;
        self.census_error = report.census_error;
        self.has_duplicate_key = false;
        self.stamps.clear();
        self.unregistered.clear();
        self.unregistered_checked = false;
        self.unregistered_failed = false;
        if self.census_error.is_none()
            && matches!(self.outcomes, (Outcome::Rows { .. }, Outcome::Rows { .. }))
        {
            let proj_len = self.outcomes.0.len();
            let hist_len = self.outcomes.1.len();
            self.projects[..proj_len].sort_unstable_by_key(|row| row.key());
            self.history[..hist_len]
                .sort_unstable_by_key(|row| (row.owner, row.project, row.ordinal));
            self.has_duplicate_key = self.projects[..proj_len]
                .windows(2)
                .any(|pair| pair[0].key() == pair[1].key());
            let record_stamps = engine_allocation::advisory(|| {
                engine_allocation::reserve(&mut self.stamps, proj_len)
            })
            .is_ok();
            let reader = collector_observers::project_variable_changes::stamp_reader();
            for row in &self.projects[..proj_len] {
                let Some(store) = row.source_pointer.checked_add(nproject_cproject::VARIABLES)
                else {
                    self.unregistered_failed = true;
                    break;
                };
                let stamp = reader
                    .as_ref()
                    .and_then(|r| r.stamps(store, row.owner, row.local_id));
                if record_stamps {
                    self.stamps.push(stamp);
                }
                if stamp.is_none() {
                    if engine_allocation::advisory(|| {
                        engine_allocation::reserve(&mut self.unregistered, 1)
                    })
                    .is_err()
                    {
                        self.unregistered_failed = true;
                        break;
                    }
                    self.unregistered.push((store, row.owner, row.local_id));
                }
            }
            self.unregistered_checked = true;
        }
        self.acquired = true;
    }
    pub fn runtime_phase(&self) -> bool {
        self.runtime_phase
    }

    fn complete(&self) -> bool {
        self.acquired
            && (!self.runtime_phase || self.runtime_done)
            && matches!(self.outcomes, (Outcome::Rows { .. }, Outcome::Rows { .. }))
    }
}
pub(super) struct Acquired {
    parts: Vec<ProjectPart>,
    failure: Option<&'static str>,
}
impl Acquired {
    fn refused(reason: &'static str) -> Self {
        Self {
            parts: Vec::new(),
            failure: Some(reason),
        }
    }
    pub(super) fn runtime_acquired(&self) -> bool {
        self.parts.first().is_some_and(|part| part.acquire_runtime)
    }
    pub(super) fn census_pruned(&self) -> bool {
        self.parts.first().is_some_and(|part| part.census_prune)
    }
    pub(super) fn join(
        mut self,
        projects: &mut Vec<nproject_cproject::Row>,
        history: &mut Vec<nproject_sproject_history::Row>,
        runtime: &mut runtime::Runtime,
        snapshots: &mut Vec<runtime::Snapshot>,
        pool: &mut Vec<ProjectPart>,
    ) -> (Outcome, Outcome, bool) {
        let (out, snapshots_ready) = self.join_inner(projects, history, runtime, snapshots);
        for mut part in self.parts.drain(..) {
            part.reset();
            if pool.len() < pool.capacity() || engine_allocation::reserve(pool, 1).is_ok() {
                pool.push(part);
            }
        }
        (out.0, out.1, snapshots_ready)
    }

    fn join_inner(
        &mut self,
        projects: &mut Vec<nproject_cproject::Row>,
        history: &mut Vec<nproject_sproject_history::Row>,
        runtime: &mut runtime::Runtime,
        snapshots: &mut Vec<runtime::Snapshot>,
    ) -> ((Outcome, Outcome), bool) {
        projects.clear();
        history.clear();
        snapshots.clear();
        let census_error = self
            .failure
            .or_else(|| self.parts.iter().find_map(|part| part.census_error));
        if let Some(reason) = census_error {
            return (
                (
                    Outcome::Unavailable { reason },
                    Outcome::Unavailable { reason },
                ),
                false,
            );
        }
        let first_error = |table: usize| {
            self.parts.iter().find_map(|part| {
                let outcome = if table == 0 {
                    part.outcomes.0
                } else {
                    part.outcomes.1
                };
                match outcome {
                    Outcome::Unavailable { reason } => Some(reason),
                    _ => None,
                }
            })
        };
        let mut project_error = first_error(0);
        let mut history_error = first_error(1);
        let mut snapshots_ready = false;
        let result = (|| {
            let project_count: usize = self.parts.iter().map(|part| part.outcomes.0.len()).sum();
            let history_count: usize = self.parts.iter().map(|part| part.outcomes.1.len()).sum();
            engine_allocation::reserve(projects, project_count)
                .map_err(|_| "project row join allocation failed")?;
            engine_allocation::reserve(history, history_count)
                .map_err(|_| "project history join allocation failed")?;
            let all_snapshots = !self.parts.is_empty()
                && self
                    .parts
                    .iter()
                    .all(|part| part.build_snapshots && part.snapshots.len() == part.outcomes.0.len());
            let (owners, pending) = self
                .parts
                .iter()
                .filter(|part| part.acquire_runtime)
                .try_fold((0usize, 0usize), |(owners, pending), part| {
                    let (_, more_pending) = part.runtime.cold_counts();
                    Ok::<_, &'static str>((
                        owners
                            .checked_add(part.runtime.owner_count())
                            .ok_or("project runtime join count overflow")?,
                        pending
                            .checked_add(more_pending)
                            .ok_or("project runtime join count overflow")?,
                    ))
                })?;
            runtime.reserve_cold(owners, pending)?;
            if all_snapshots && engine_allocation::reserve(snapshots, project_count).is_ok() {
                for part in &mut self.parts {
                    projects.extend(part.projects.drain(..part.outcomes.0.len()));
                    history.extend(part.history.drain(..part.outcomes.1.len()));
                    snapshots.append(&mut part.snapshots);
                    if part.acquire_runtime {
                        runtime.append_cold(&mut part.runtime)?;
                    }
                }
                snapshots_ready = true;
            } else {
                for part in &mut self.parts {
                    projects.extend(part.projects.drain(..part.outcomes.0.len()));
                    history.extend(part.history.drain(..part.outcomes.1.len()));
                    if part.acquire_runtime {
                        runtime.append_cold(&mut part.runtime)?;
                    }
                }
            }
            if !projects.is_sorted_by_key(|row| row.key()) {
                projects.sort_unstable_by_key(|row| row.key());
                snapshots.clear();
                snapshots_ready = false;
            }
            if !history.is_sorted_by_key(|row| (row.owner, row.project, row.ordinal)) {
                history.sort_unstable_by_key(|row| (row.owner, row.project, row.ordinal));
            }
            runtime.order_pending();
            if project_error.is_none()
                && projects
                    .windows(2)
                    .any(|pair| pair[0].key() == pair[1].key())
            {
                project_error = Some("duplicate country-local project id");
            }
            if history_error.is_none()
                && history.windows(2).any(|pair| {
                    (pair[0].owner, pair[0].project, pair[0].ordinal)
                        == (pair[1].owner, pair[1].project, pair[1].ordinal)
                })
            {
                history_error = Some("duplicate country-local project history row");
            }
            Ok(())
        })();
        match result {
            Ok(()) => (
                (
                    project_error.map_or(
                        Outcome::Rows {
                            len: projects.len(),
                        },
                        |reason| Outcome::Unavailable { reason },
                    ),
                    history_error.map_or(Outcome::Rows { len: history.len() }, |reason| {
                        Outcome::Unavailable { reason }
                    }),
                ),
                snapshots_ready && project_error.is_none(),
            ),
            Err(reason) => (
                (
                    Outcome::Unavailable { reason },
                    Outcome::Unavailable { reason },
                ),
                false,
            ),
        }
    }
}
#[expect(
    clippy::too_many_arguments,
    reason = "partitioned project acquisition passes memory, selection, runtime store, census/snapshot flags, dispatch and part pool"
)]
pub(super) fn capture(
    _memory: &impl Memory,
    _base: usize,
    _state: usize,
    read: &[(u32, u32)],
    selected_countries: Option<&[engine_native_memory::country_identity::Country]>,
    runtime: &mut runtime::Runtime,
    force_full: bool,
    full_census: bool,
    build_snapshots: bool,
    dispatch: Option<ProjectDispatch<'_>>,
    pool: &mut Vec<ProjectPart>,
) -> Option<Acquired> {
    let dispatch = dispatch.filter(|dispatch| dispatch.lanes > 1 && read.len() >= 2)?;
    let parts = engine_allocation::advisory(|| {
        if let Some(countries) = selected_countries {
            if countries.len() < 2 {
                return None;
            }
            let width = countries.len().div_ceil(dispatch.lanes);
            let mut parts = engine_allocation::vec(countries.len().div_ceil(width)).ok()?;
            for (ordinal, chunk) in countries.chunks(width).enumerate() {
                let mut part = pool.pop().unwrap_or_else(|| ProjectPart {
                    ordinal,
                    owners: Vec::new(),
                    countries: Vec::new(),
                    use_countries: false,
                    projects: Vec::new(),
                    history: Vec::new(),
                    outcomes: (Outcome::Rows { len: 0 }, Outcome::Rows { len: 0 }),
                    census_error: None,
                    runtime: runtime::Runtime::default(),
                    acquire_runtime: false,
                    force_runtime: false,
                    runtime_phase: false,
                    acquired: false,
                    runtime_done: false,
                    has_duplicate_key: false,
                    stamps: Vec::new(),
                    unregistered: Vec::new(),
                    unregistered_checked: false,
                    unregistered_failed: false,
                    census_prune: false,
                    build_snapshots: false,
                    snapshots: Vec::new(),
                });
                part.reset();
                part.ordinal = ordinal;
                part.use_countries = true;
                engine_allocation::reserve(&mut part.countries, chunk.len()).ok()?;
                part.countries.extend_from_slice(chunk);
                engine_allocation::reserve(&mut part.owners, chunk.len()).ok()?;
                part.owners.extend(chunk.iter().map(|c| c.id));
                part.owners.sort_unstable();
                part.owners.dedup();
                parts.push(part);
            }
            return Some(parts);
        }
        let owners = engine_allocation::collect_vec(
            read.chunk_by(|a, b| a.0 == b.0).map(|group| group[0].0),
        )
        .ok()?;
        if owners.len() < 2 {
            return None;
        }
        let width = owners.len().div_ceil(dispatch.lanes);
        let mut parts = engine_allocation::vec(owners.len().div_ceil(width)).ok()?;
        for (ordinal, chunk) in owners.chunks(width).enumerate() {
            let mut part = pool.pop().unwrap_or_else(|| ProjectPart {
                ordinal,
                owners: Vec::new(),
                countries: Vec::new(),
                use_countries: false,
                projects: Vec::new(),
                history: Vec::new(),
                outcomes: (Outcome::Rows { len: 0 }, Outcome::Rows { len: 0 }),
                census_error: None,
                runtime: runtime::Runtime::default(),
                acquire_runtime: false,
                force_runtime: false,
                runtime_phase: false,
                acquired: false,
                runtime_done: false,
                has_duplicate_key: false,
                stamps: Vec::new(),
                unregistered: Vec::new(),
                unregistered_checked: false,
                unregistered_failed: false,
                census_prune: false,
                build_snapshots: false,
                snapshots: Vec::new(),
            });
            part.reset();
            part.ordinal = ordinal;
            engine_allocation::reserve(&mut part.owners, chunk.len()).ok()?;
            part.owners.extend_from_slice(chunk);
            part.owners.sort_unstable();
            part.owners.dedup();
            parts.push(part);
        }
        Some(parts)
    })?;
    let count = parts.len();
    let mut parts = match (dispatch.acquire)(parts) {
        Ok(parts) => parts,
        Err(reason) => return Some(Acquired::refused(reason)),
    };
    parts.sort_unstable_by_key(|part| part.ordinal);
    if parts.len() != count
        || parts
            .iter()
            .enumerate()
            .any(|(i, part)| i != part.ordinal || !part.acquired)
    {
        return Some(Acquired::refused(
            "project partition acquisition incomplete",
        ));
    }
    if parts.iter().any(|part| !part.complete()) {
        return Some(Acquired {
            parts,
            failure: None,
        });
    }
    let total_rows: usize = parts.iter().map(|part| part.outcomes.0.len()).sum();
    let was_empty = runtime.is_empty();
    let parallel_runtime = parts.len() >= 2
        && (was_empty
            || (total_rows >= 8
                && runtime.pending_is_empty()
                && (force_full
                    || runtime.quiet_misses_at_least(
                        parts.iter().map(|part| {
                            (
                                &part.projects[..part.outcomes.0.len()],
                                part.stamps.as_slice(),
                            )
                        }),
                        collector_observers::project_variable_changes::global_quiet(),
                        8,
                    ))));
    let unique_stores = if parallel_runtime {
        let mut dup_key = parts.iter().any(|part| part.has_duplicate_key);
        if !dup_key {
            let mut prev_last: Option<u64> = None;
            let mut ordered = true;
            for part in &parts {
                let slice = &part.projects[..part.outcomes.0.len()];
                if let Some(first) = slice.first() {
                    if let Some(prev) = prev_last {
                        if first.key() == prev {
                            dup_key = true;
                            break;
                        }
                        if first.key() < prev {
                            ordered = false;
                            break;
                        }
                    }
                    prev_last = Some(slice.last().unwrap().key());
                }
            }
            if !dup_key && !ordered {
                dup_key = engine_allocation::advisory(|| {
                    let mut keys = engine_allocation::vec(total_rows).ok()?;
                    for part in &parts {
                        keys.extend(
                            part.projects[..part.outcomes.0.len()]
                                .iter()
                                .map(|row| row.key()),
                        );
                    }
                    keys.sort_unstable();
                    Some(keys.windows(2).any(|pair| pair[0] == pair[1]))
                })
                .unwrap_or(true);
            }
        }
        if dup_key {
            false
        } else {
            engine_allocation::advisory(|| {
                let mut pointers = engine_allocation::vec(total_rows).ok()?;
                for part in &parts {
                    pointers.extend(
                        part.projects[..part.outcomes.0.len()]
                            .iter()
                            .map(|row| row.source_pointer),
                    );
                }
                pointers.sort_unstable();
                Some(!pointers.windows(2).any(|pair| pair[0] == pair[1]))
            })
            .unwrap_or(false)
        }
    } else {
        false
    };
    if parallel_runtime
        && unique_stores
        && prepare_runtime(
            &mut parts,
            runtime,
            force_full || was_empty,
            full_census,
            build_snapshots,
        )
    {
        parts = match (dispatch.acquire)(parts) {
            Ok(parts) => parts,
            Err(reason) => return Some(Acquired::refused(reason)),
        };
        parts.sort_unstable_by_key(|part| part.ordinal);
        if parts.len() != count
            || parts
                .iter()
                .enumerate()
                .any(|(i, part)| part.ordinal != i || !part.complete() || !part.runtime_phase)
        {
            return Some(Acquired::refused(
                "project runtime partition acquisition incomplete",
            ));
        }
    }
    Some(Acquired {
        parts,
        failure: None,
    })
}
fn prepare_runtime(
    parts: &mut [ProjectPart],
    runtime: &mut runtime::Runtime,
    force_runtime: bool,
    full_census: bool,
    build_snapshots: bool,
) -> bool {
    if parts.iter().any(|part| part.unregistered_failed) {
        return false;
    }
    let any_unchecked = parts.iter().any(|part| !part.unregistered_checked);
    let total_unregistered: usize = parts.iter().map(|part| part.unregistered.len()).sum();
    if total_unregistered > 0 || any_unchecked {
        let mut to_register: Vec<(usize, u32, u32)> = Vec::new();
        if total_unregistered > 0
            && engine_allocation::advisory(|| {
                engine_allocation::reserve(&mut to_register, total_unregistered)
            })
            .is_err()
        {
            return false;
        }
        let reader = any_unchecked.then(collector_observers::project_variable_changes::stamp_reader).flatten();
        for part in parts.iter() {
            if part.unregistered_checked {
                to_register.extend_from_slice(&part.unregistered);
            } else {
                for row in &part.projects[..part.outcomes.0.len()] {
                    let Some(store) = row.source_pointer.checked_add(nproject_cproject::VARIABLES)
                    else {
                        return false;
                    };
                    let already = reader
                        .as_ref()
                        .and_then(|r| r.stamps(store, row.owner, row.local_id))
                        .is_some();
                    if !already {
                        if engine_allocation::advisory(|| {
                            engine_allocation::reserve(&mut to_register, 1)
                        })
                        .is_err()
                        {
                            return false;
                        }
                        to_register.push((store, row.owner, row.local_id));
                    }
                }
            }
        }
        drop(reader);
        if to_register.len() > 1 {
            to_register.sort_unstable_by_key(|&(_, owner, local_id)| (owner, local_id));
        }
        if !to_register.is_empty()
            && !collector_observers::project_variable_changes::register_batch(&to_register)
        {
            return false;
        }
    }
    if !runtime.is_empty() {
        for i in 0..parts.len() {
            let res = engine_allocation::advisory(|| {
                let part = &mut parts[i];
                runtime.take_owners(&part.owners, &mut part.runtime)
            });
            if res.is_err() {
                for restored in &mut parts[..=i] {
                    let _ = runtime.append_cold(&mut restored.runtime);
                }
                return false;
            }
        }
    }
    for part in parts {
        part.acquire_runtime = true;
        part.force_runtime = force_runtime;
        part.census_prune = full_census;
        part.build_snapshots = build_snapshots;
        part.runtime_phase = true;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::super::{projects_test_kit as kit, scale_tests::space};
    use super::*;
    fn capture(
        memory: &(impl Memory + Sync),
        state: usize,
        lanes: usize,
    ) -> Vec<([TableView; 2], Vec<(bool, bool)>, bool)> {
        let mut captured = Captured::vacant();
        let mut store = SliceFingerprints::new();
        let changes = crate::country_input_changes::Domain::enabled(100_000);
        let mut output = Vec::new();
        for hour in [1, 2, 24] {
            let mut acquire = |parts: Vec<ProjectPart>| {
                Ok(std::thread::scope(|scope| {
                    let jobs: Vec<_> = parts
                        .into_iter()
                        .map(|mut part| {
                            scope.spawn(move || {
                                part.capture(memory, kit::BASE, state);
                                part
                            })
                        })
                        .collect();
                    jobs.into_iter()
                        .rev()
                        .map(|job| job.join().unwrap())
                        .collect()
                }))
            };
            captured.capture_project_family(
                memory,
                kit::BASE,
                state,
                hour,
                hour == 1,
                &mut store,
                &changes,
                true,
                (lanes > 1).then_some(ProjectDispatch {
                    lanes,
                    acquire: &mut acquire,
                }),
                None,
            );
            captured.decode_owned();
            let [_, projects, history, ..] = captured.tables();
            output.push((
                [projects, history],
                (1..100_000)
                    .map(|id| {
                        (
                            captured.project_selection.live(id),
                            captured.project_selection.contains(id),
                        )
                    })
                    .collect(),
                captured.project_changed.certified,
            ));
        }
        output
    }
    #[test]
    fn uneven_and_fifteen_hundred_country_parts_match_serial_aliases_rows_and_certificates() {
        for count in [35, 67, 1500] {
            let world = space(count, 5);
            let expected = capture(&world.memory(), world.game_state, 1);
            assert!(matches!(expected[0].0[0], TableView::Complete(_)));
            for lanes in [2, 3, 15] {
                assert_eq!(capture(&world.memory(), world.game_state, lanes), expected);
            }
        }
    }
    #[test]
    fn refused_country_pool_or_history_uses_the_serial_failure_precedence() {
        struct Fault<'a> {
            inner: engine_native_memory::memory::SliceMemory<'a>,
            at: usize,
        }
        impl Memory for Fault<'_> {
            fn copy(&self, at: usize, out: &mut [u8]) -> bool {
                !(at <= self.at && self.at < at.saturating_add(out.len()))
                    && self.inner.copy(at, out)
            }
        }
        let world = space(67, 5);
        let mut rows = Vec::new();
        let mut history = Vec::new();
        let (outcome, _) = nproject_cproject::walk_with_history_selected(
            &world.memory(),
            kit::BASE,
            world.game_state,
            engine_native_memory::walk::Buffer::Growing(&mut rows),
            engine_native_memory::walk::Buffer::Growing(&mut history),
            &mut |_| true,
        );
        rows.truncate(outcome.len());
        for at in [
            rows[2].source_pointer,
            rows[rows.len() / 2].source_pointer + nproject_cproject::HISTORY,
            rows.last().unwrap().source_pointer + nproject_cproject::STARTED,
        ] {
            let memory = Fault {
                inner: world.memory(),
                at,
            };
            assert_eq!(
                capture(&memory, world.game_state, 15),
                capture(&memory, world.game_state, 1)
            );
        }
    }
    #[test]
    fn one_shot_lifecycle_and_history_failures_never_retry_and_keep_independent_tables() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct OneShot<'a> {
            inner: engine_native_memory::memory::SliceMemory<'a>,
            at: usize,
            reads: AtomicUsize,
        }
        impl Memory for OneShot<'_> {
            fn copy(&self, at: usize, out: &mut [u8]) -> bool {
                if at <= self.at
                    && self.at < at.saturating_add(out.len())
                    && self.reads.fetch_add(1, Ordering::Relaxed) == 0
                {
                    return false;
                }
                self.inner.copy(at, out)
            }
        }
        let world = space(67, 5);
        let mut rows = Vec::new();
        let mut history = Vec::new();
        let (outcome, _) = nproject_cproject::walk_with_history_selected(
            &world.memory(),
            kit::BASE,
            world.game_state,
            engine_native_memory::walk::Buffer::Growing(&mut rows),
            engine_native_memory::walk::Buffer::Growing(&mut history),
            &mut |_| true,
        );
        rows.truncate(outcome.len());
        let history_pointer = rows
            .iter()
            .find_map(|row| {
                let count = engine_native_memory::read::<u32>(
                    &world.memory(),
                    row.source_pointer + nproject_cproject::HISTORY_COUNT,
                )?;
                (count != 0)
                    .then(|| {
                        engine_native_memory::read::<u64>(
                            &world.memory(),
                            row.source_pointer + nproject_cproject::HISTORY,
                        )
                    })
                    .flatten()
            })
            .unwrap() as usize;
        for (at, table) in [
            (
                rows[rows.len() / 2].source_pointer + nproject_cproject::STARTED,
                0,
            ),
            (history_pointer, 1),
        ] {
            let serial = OneShot {
                inner: world.memory(),
                at,
                reads: AtomicUsize::new(0),
            };
            let parallel = OneShot {
                inner: world.memory(),
                at,
                reads: AtomicUsize::new(0),
            };
            let expected = capture(&serial, world.game_state, 1);
            let actual = capture(&parallel, world.game_state, 15);
            assert_eq!(actual, expected);
            assert!(matches!(actual[0].0[table], TableView::Unavailable { .. }));
            assert!(matches!(actual[0].0[1 - table], TableView::Complete(_)));
            assert_eq!(
                parallel.reads.load(Ordering::Relaxed),
                serial.reads.load(Ordering::Relaxed)
            );
        }
    }
    #[test]
    fn a_later_one_shot_native_failure_precedes_global_duplicate_validation() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct OneShot<'a> {
            inner: engine_native_memory::memory::SliceMemory<'a>,
            at: usize,
            reads: AtomicUsize,
        }
        impl Memory for OneShot<'_> {
            fn copy(&self, at: usize, out: &mut [u8]) -> bool {
                if at <= self.at
                    && self.at < at.saturating_add(out.len())
                    && self.reads.fetch_add(1, Ordering::Relaxed) == 0
                {
                    return false;
                }
                self.inner.copy(at, out)
            }
        }
        let mut world = space(67, 5);
        let mut projects = Vec::new();
        let (outcome, _) = nproject_cproject::walk_with_history_selected(
            &world.memory(),
            kit::BASE,
            world.game_state,
            engine_native_memory::walk::Buffer::Growing(&mut projects),
            engine_native_memory::walk::Buffer::Growing(&mut Vec::new()),
            &mut |_| true,
        );
        projects.truncate(outcome.len());
        let mut ordered: Vec<_> = {
            let memory = world.memory();
            let countries = ccountry::Reader::new(&memory, kit::BASE, world.game_state).unwrap();
            projects
                .into_iter()
                .map(|row| (countries.resolve(row.owner).unwrap().canonical_slot, row))
                .collect()
        };
        ordered.sort_unstable_by_key(|(slot, row)| (*slot, row.local_id));
        let pair = ordered
            .windows(2)
            .find(|pair| pair[0].0 == pair[1].0)
            .unwrap();
        let at = world.offset(pair[1].1.source_pointer + nproject_cproject::ID);
        world.bytes[at..at + 4].copy_from_slice(&pair[0].1.local_id.to_le_bytes());
        let fault = ordered.last().unwrap().1.source_pointer + nproject_cproject::STARTED;
        let memory = || OneShot {
            inner: world.memory(),
            at: fault,
            reads: AtomicUsize::new(0),
        };
        let expected = capture(&memory(), world.game_state, 1);
        assert!(
            matches!(&expected[0].0[0], TableView::Unavailable { reason } if reason == "project lifecycle unreadable")
        );
        assert_eq!(capture(&memory(), world.game_state, 15), expected);
    }
    #[test]
    fn missing_or_unrun_project_parts_refuse_without_a_serial_retry() {
        let world = space(67, 5);
        let memory = world.memory();
        let countries = ccountry::Reader::new(&memory, kit::BASE, world.game_state).unwrap();
        let read: Vec<_> = (1..countries.count())
            .filter_map(|slot| countries.at(slot).unwrap())
            .map(|c| (c.id, c.id))
            .collect();
        for unrun in [false, true] {
            let mut acquire = |mut parts: Vec<ProjectPart>| {
                if !unrun {
                    for part in &mut parts {
                        part.capture(&memory, kit::BASE, world.game_state);
                    }
                    parts.pop();
                }
                Ok(parts)
            };
            assert!(
                super::capture(
                    &memory,
                    kit::BASE,
                    world.game_state,
                    &read,
                    None,
                    &mut runtime::Runtime::default(),
                    true,
                    true,
                    false,
                    Some(ProjectDispatch {
                        lanes: 15,
                        acquire: &mut acquire
                    }),
                    &mut Vec::new(),
                )
                .is_some()
            );
        }
    }
    #[test]
    fn required_project_part_allocation_denial_is_terminal() {
        const NAME: &str = "required_project_part_allocation_denial_is_terminal";
        const ENV: &str = "BATTLEPLAN_COLD_PROJECT_TEST";
        if std::env::var(ENV).ok().as_deref() != Some(NAME) {
            assert!(
                std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", &format!("projects::cold_parts::tests::{NAME}")])
                    .env(ENV, NAME)
                    .status()
                    .unwrap()
                    .success()
            );
            return;
        }
        fn failed() {
            crate::allocation::record_failure(
                crate::allocation::Phase::Extended,
                crate::allocation::Code::Reserve,
            );
        }
        let world = space(35, 5);
        let memory = world.memory();
        let countries = ccountry::Reader::new(&memory, kit::BASE, world.game_state).unwrap();
        let country = (1..countries.count())
            .find_map(|slot| countries.at(slot).unwrap())
            .unwrap();
        let mut part = ProjectPart {
            ordinal: 0,
            owners: vec![country.id],
            countries: Vec::new(),
            use_countries: false,
            projects: Vec::new(),
            history: Vec::new(),
            outcomes: (Outcome::Rows { len: 0 }, Outcome::Rows { len: 0 }),
            census_error: None,
            runtime: runtime::Runtime::default(),
            acquire_runtime: false,
            force_runtime: false,
            runtime_phase: false,
            acquired: false,
            runtime_done: false,
            has_duplicate_key: false,
            stamps: Vec::new(),
            unregistered: Vec::new(),
            unregistered_checked: false,
            unregistered_failed: false,
            census_prune: false,
            build_snapshots: false,
            snapshots: Vec::new(),
        };
        crate::allocation::reset();
        engine_allocation::set_hooks(None, Some(failed));
        engine_allocation::set_stop_hook(Some(crate::allocation::failed));
        collector_test_support::with_allocations_denied(|| {
            part.capture(&memory, kit::BASE, world.game_state)
        });
        assert!(!part.complete());
        assert!(engine_allocation::capture_stopped());
        assert!(crate::allocation::failed());
    }
    #[test]
    fn advisory_plan_denial_leaves_serial_work_available() {
        let read: Vec<_> = (1..=67).map(|id| (id, id)).collect();
        let mut acquire =
            |_: Vec<ProjectPart>| panic!("denied optional plan must dispatch nothing");
        let world = space(67, 5);
        let result = collector_test_support::with_allocations_denied(|| {
            super::capture(
                &world.memory(),
                kit::BASE,
                world.game_state,
                &read,
                None,
                &mut runtime::Runtime::default(),
                true,
                true,
                false,
                Some(ProjectDispatch {
                    lanes: 15,
                    acquire: &mut acquire,
                }),
                &mut Vec::new(),
            )
        });
        assert!(result.is_none());
    }
}

#[cfg(test)]
mod runtime_merge_tests {
    use super::super::variable_test_kit;
    use super::*;
    #[test]
    fn cold_runtime_parts_copy_nonempty_stores_before_mutation_and_freeze_in_key_order() {
        const NAME: &str =
            "cold_runtime_parts_copy_nonempty_stores_before_mutation_and_freeze_in_key_order";
        const ENV: &str = "BATTLEPLAN_PROJECT_COLD_RUNTIME_TEST";
        if std::env::var(ENV).ok().as_deref() != Some(NAME) {
            assert!(
                std::process::Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        &format!("projects::cold_parts::runtime_merge_tests::{NAME}")
                    ])
                    .env(ENV, NAME)
                    .status()
                    .unwrap()
                    .success()
            );
            return;
        }
        collector_observers::project_variable_changes::enabled(true);
        collector_observers::project_variable_changes::project_hooks_enabled(true);
        let fixtures = [
            variable_test_kit::Fixture::new(0x10000, 11),
            variable_test_kit::Fixture::new(0x20000, 22),
        ];
        let mut reference = Captured::vacant();
        let mut parts = Vec::new();
        for (index, fixture) in fixtures.iter().enumerate() {
            let mut row = fixture.row();
            row.owner += index as u32;
            reference.projects.rows.push(row);
            reference
                .project_runtime
                .read(fixture, 0, &[row], true, false, None);
            parts.push(ProjectPart {
                ordinal: index,
                owners: vec![row.owner],
                countries: Vec::new(),
                use_countries: false,
                projects: vec![row],
                history: Vec::new(),
                outcomes: (Outcome::Rows { len: 1 }, Outcome::Rows { len: 0 }),
                census_error: None,
                runtime: runtime::Runtime::default(),
                acquire_runtime: false,
                force_runtime: false,
                runtime_phase: false,
                acquired: true,
                runtime_done: false,
                has_duplicate_key: false,
                stamps: Vec::new(),
                unregistered: Vec::new(),
                unregistered_checked: false,
                unregistered_failed: false,
                census_prune: false,
                build_snapshots: false,
                snapshots: Vec::new(),
            });
        }
        reference.projects.outcome = Outcome::Rows {
            len: fixtures.len(),
        };
        let TableView::Complete(rows::TableRows::Projects(rows)) = &reference.tables()[1] else {
            panic!("complete project rows");
        };
        for (index, row) in rows.iter().enumerate() {
            let rows::Recorded::Value(runtime) = &row.runtime else {
                panic!("runtime");
            };
            let variables = runtime.variables.as_ref().unwrap();
            assert_eq!(variables.seed, [11, 22][index]);
            assert_eq!(variables.entries.len(), 3);
        }
        let expected = variable_test_kit::encoded(&reference);
        collector_observers::project_variable_changes::retain_live(|_, _| false);
        assert!(prepare_runtime(
            &mut parts,
            &mut runtime::Runtime::default(),
            true,
            false,
            false,
        ));
        let (parts, fixtures): (Vec<_>, Vec<_>) = std::thread::scope(|scope| {
            let jobs: Vec<_> = parts
                .into_iter()
                .zip(fixtures)
                .map(|(mut part, fixture)| {
                    scope.spawn(move || {
                        part.capture(&fixture, 0, 0);
                        assert!(part.complete());
                        assert_eq!(part.runtime.pending_count(), 1);
                        fixture.replace(99);
                        fixture.refuse.set(true);
                        (part, fixture)
                    })
                })
                .collect();
            jobs.into_iter()
                .rev()
                .map(|job| job.join().unwrap())
                .unzip()
        });
        let reads: Vec<_> = fixtures.iter().map(|fixture| fixture.reads.get()).collect();
        let mut captured = Captured::vacant();
        let (p_out, h_out, _) = Acquired {
            parts,
            failure: None,
        }
        .join(
            &mut captured.projects.rows,
            &mut captured.history.rows,
            &mut captured.project_runtime,
            &mut captured.runtime_snapshots,
            &mut Vec::new(),
        );
        captured.projects.outcome = p_out;
        captured.history.outcome = h_out;
        assert_eq!(captured.project_runtime.pending_count(), 2);
        captured.decode_owned();
        assert_eq!(variable_test_kit::encoded(&captured), expected);
        assert!(reads.iter().all(|&count| count > 0));
        assert_eq!(
            fixtures
                .iter()
                .map(|fixture| fixture.reads.get())
                .collect::<Vec<_>>(),
            reads
        );
        captured.reset();
        captured.decode_owned();
        assert_eq!(captured.project_runtime.pending_count(), 0);
        assert_eq!(
            fixtures
                .iter()
                .map(|fixture| fixture.reads.get())
                .collect::<Vec<_>>(),
            reads
        );
    }
}
