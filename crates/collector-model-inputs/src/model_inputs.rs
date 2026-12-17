use crate::{
    clock::qpc,
    table_capture::{Arena, CaptureRows, grow_capacity},
    table_conversion::{table, table_iter, unavailable},
};
use collector_projection::projection::Projection;
use engine_allocation::{copy_vec, map_slice, owned_vec};
use engine_deployment::{cdeployment_status, subunit_designs, unit_bonuses};
use engine_native_memory::{Memory, walk::Outcome};
use engine_native::{cproduction_status, creferenced_division_template::Span};
use replay_data::scope::{self, CaptureMode};
use replay_data::{
    BranchId, Hour, cadence::SKIPPED_REASON, cadence::should_walk,
    rows::ArchetypeWeight, rows::AvailableEquipmentVariantRow, rows::CountryEquipmentModuleRow,
    rows::CountryLocalSubunitRow, rows::CountryUnitBonusRow, rows::LocalSubunitRequirement,
    rows::Recorded, rows::RowCodec, rows::SubunitAdjuster, rows::SubunitAdjusters,
    rows::SubunitDesign, rows::SubunitDesignRow, rows::SubunitListing, rows::SubunitModuleNeed,
    rows::TableId, rows::TableRows, rows::UnitBonusGrant, rows::UnitBonusStat,
    rows::UnitBonusTarget, rows::tables, sliced::SliceUpdate,
};
use replay_frame::frame::{TableInput, TableView};
use std::{ops::Range, sync::Arc};

pub const N: usize = 5;
pub const TABLES: [TableId; N] = [
    TableId::CountryLocalSubunits,
    TableId::AvailableEquipmentVariants,
    TableId::CountryUnitBonuses,
    TableId::SubunitDesigns,
    TableId::CountryEquipmentModules,
];

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct Capacities {
    local_rows: usize,
    requirements: usize,
    rosters: usize,
    bonuses: unit_bonuses::Counts,
    designs: subunit_designs::Counts,
}

collector_primitives::capacity_max!(Capacities {
    local_rows,
    requirements,
    rosters,
    bonuses { rows, targets, grants, stats, label_bytes },
    designs { rows, values, requirements, tokens, grants, grant_stats, module_needs },
});

impl Capacities {
    pub fn presize(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
    ) -> Result<(), &'static str> {
        self.rosters = self.rosters.max(
            match cproduction_status::count_available_equipment(memory, base, state) {
                Outcome::Rows { len } => len,
                Outcome::Truncated { len, unread_rows } => len
                    .checked_add(unread_rows as usize)
                    .ok_or("equipment roster sizing overflow")?,
                Outcome::Unavailable { reason } => return Err(reason),
            },
        );
        let local = cdeployment_status::count_local_subunits(memory, base, state);
        if let Outcome::Unavailable { reason } = local.outcome {
            return Err(reason);
        }
        self.local_rows = self.local_rows.max(local.required_rows);
        self.requirements = self.requirements.max(local.required_requirements);
        let bonuses = unit_bonuses::walk(memory, base, state, unit_bonuses::Buffers::demand());
        if let Outcome::Unavailable { reason } = bonuses.outcome {
            return Err(reason);
        }
        let (held, required) = (&mut self.bonuses, bonuses.required);
        held.rows = held.rows.max(required.rows);
        held.targets = held.targets.max(required.targets);
        held.grants = held.grants.max(required.grants);
        held.stats = held.stats.max(required.stats);
        held.label_bytes = held.label_bytes.max(required.label_bytes);
        let designs = subunit_designs::walk(memory, base, state, subunit_designs::Buffers::demand());
        if let Outcome::Unavailable { reason } = designs.outcome {
            return Err(reason);
        }
        let (held, required) = (&mut self.designs, designs.required);
        held.rows = held.rows.max(required.rows);
        held.values = held.values.max(required.values);
        held.requirements = held.requirements.max(required.requirements);
        held.tokens = held.tokens.max(required.tokens);
        held.grants = held.grants.max(required.grants);
        held.grant_stats = held.grant_stats.max(required.grant_stats);
        held.module_needs = held.module_needs.max(required.module_needs);
        Ok(())
    }
}

pub struct Captured {
    local: CaptureRows<cdeployment_status::LocalSubunitRow>,
    requirements: Arena<cdeployment_status::LocalRequirement>,
    required_local_rows: usize,
    rosters: CaptureRows<cproduction_status::AvailableEquipmentRow>,
    bonuses: CaptureRows<unit_bonuses::Row>,
    bonus_targets: Arena<unit_bonuses::Target>,
    bonus_grants: Arena<unit_bonuses::Grant>,
    bonus_stats: Arena<unit_bonuses::Stat>,
    bonus_labels: Arena<u8>,
    required_bonus_rows: usize,
    designs: CaptureRows<subunit_designs::Row>,
    design_groups: Option<local_store::DesignGroups>,
    design_values: Arena<i64>,
    design_requirements: Arena<cdeployment_status::LocalRequirement>,
    design_tokens: Arena<u32>,
    design_grants: Arena<unit_bonuses::Grant>,
    design_grant_stats: Arena<unit_bonuses::Stat>,
    design_module_needs: Arena<subunit_designs::ModuleNeed>,
    required_design_rows: usize,
    modules: Option<Arc<TableRows>>,
    modules_outcome: Outcome,
    transient_released: bool,
}

impl Captured {
    pub fn fail_capture(&mut self, hour: i32, force_full: bool, reason: &'static str) {
        self.local
            .fail(super::failed_capture(TABLES[0], hour, force_full, reason));
        self.rosters
            .fail(super::failed_capture(TABLES[1], hour, force_full, reason));
        self.bonuses
            .fail(super::failed_capture(TABLES[2], hour, force_full, reason));
        self.designs
            .fail(super::failed_capture(TABLES[3], hour, force_full, reason));
        self.modules = None;
        self.modules_outcome = super::failed_capture(TABLES[4], hour, force_full, reason);
    }
    pub fn vacant() -> Self {
        Self::with_capacities(&Capacities::default())
    }
    pub fn with_capacities(capacity: &Capacities) -> Self {
        Self {
            local: CaptureRows::new(capacity.local_rows),
            requirements: Arena::new(capacity.requirements),
            required_local_rows: 0,
            rosters: CaptureRows::new(capacity.rosters),
            bonuses: CaptureRows::new(capacity.bonuses.rows),
            bonus_targets: Arena::new(capacity.bonuses.targets),
            bonus_grants: Arena::new(capacity.bonuses.grants),
            bonus_stats: Arena::new(capacity.bonuses.stats),
            bonus_labels: Arena::new(capacity.bonuses.label_bytes),
            required_bonus_rows: 0,
            designs: CaptureRows::new(capacity.designs.rows),
            design_groups: None,
            design_values: Arena::new(capacity.designs.values),
            design_requirements: Arena::new(capacity.designs.requirements),
            design_tokens: Arena::new(capacity.designs.tokens),
            design_grants: Arena::new(capacity.designs.grants),
            design_grant_stats: Arena::new(capacity.designs.grant_stats),
            design_module_needs: Arena::new(capacity.designs.module_needs),
            required_design_rows: 0,
            modules: None,
            modules_outcome: Outcome::Unavailable { reason: MODULES_NOT_CAPTURED },
            transient_released: false,
        }
    }
    pub fn release_transient(&mut self) {
        if self.allocated_bytes() <= 8 * 1024 * 1024 {
            return;
        }
        self.local.release();
        self.requirements = Arena::new(0);
        self.rosters.release();
        self.bonuses.release();
        self.bonus_targets = Arena::new(0);
        self.bonus_grants = Arena::new(0);
        self.bonus_stats = Arena::new(0);
        self.bonus_labels = Arena::new(0);
        self.designs.release();
        self.design_groups = None;
        self.design_values = Arena::new(0);
        self.design_requirements = Arena::new(0);
        self.design_tokens = Arena::new(0);
        self.design_grants = Arena::new(0);
        self.design_grant_stats = Arena::new(0);
        self.design_module_needs = Arena::new(0);
        self.transient_released = true;
    }
    pub fn reset(&mut self) {
        self.local.reset();
        self.requirements.reset();
        self.required_local_rows = 0;
        self.rosters.reset();
        self.bonuses.reset();
        self.bonus_targets.reset();
        self.bonus_grants.reset();
        self.bonus_stats.reset();
        self.bonus_labels.reset();
        self.required_bonus_rows = 0;
        self.designs.reset();
        self.design_groups = None;
        self.design_values.reset();
        self.design_requirements.reset();
        self.design_tokens.reset();
        self.design_grants.reset();
        self.design_grant_stats.reset();
        self.design_module_needs.reset();
        self.required_design_rows = 0;
        self.modules = None;
        self.modules_outcome = Outcome::Unavailable { reason: MODULES_NOT_CAPTURED };
    }
    pub fn allocated_bytes(&self) -> usize {
        self.local.allocated_bytes()
            + self.requirements.allocated_bytes()
            + self.rosters.allocated_bytes()
            + self.bonuses.allocated_bytes()
            + self.bonus_targets.allocated_bytes()
            + self.bonus_grants.allocated_bytes()
            + self.bonus_stats.allocated_bytes()
            + self.bonus_labels.allocated_bytes()
            + self.designs.allocated_bytes()
            + self.design_values.allocated_bytes()
            + self.design_requirements.allocated_bytes()
            + self.design_tokens.allocated_bytes()
            + self.design_grants.allocated_bytes()
            + self.design_grant_stats.allocated_bytes()
            + self.design_module_needs.allocated_bytes()
    }
    pub fn grow(&mut self, capacity: &mut Capacities) {
        grow_capacity(&mut capacity.local_rows, self.required_local_rows);
        grow_capacity(&mut capacity.bonuses.rows, self.required_bonus_rows);
        grow_capacity(&mut capacity.designs.rows, self.required_design_rows);
        if self.transient_released
            && !matches!(self.local.outcome, Outcome::Truncated { .. })
            && !matches!(self.rosters.outcome, Outcome::Truncated { .. })
            && !matches!(self.bonuses.outcome, Outcome::Truncated { .. })
            && !matches!(self.designs.outcome, Outcome::Truncated { .. })
            && self.requirements.required == 0
            && self.bonus_targets.required == 0
            && self.bonus_grants.required == 0
            && self.bonus_stats.required == 0
            && self.bonus_labels.required == 0
            && self.design_values.required == 0
            && self.design_requirements.required == 0
            && self.design_tokens.required == 0
            && self.design_grants.required == 0
            && self.design_grant_stats.required == 0
            && self.design_module_needs.required == 0
        {
            return;
        }
        self.transient_released = false;
        self.local.grow(&mut capacity.local_rows);
        self.requirements.grow(&mut capacity.requirements);
        self.rosters.grow(&mut capacity.rosters);
        let bonuses = &mut capacity.bonuses;
        self.bonuses.grow(&mut bonuses.rows);
        self.bonus_targets.grow(&mut bonuses.targets);
        self.bonus_grants.grow(&mut bonuses.grants);
        self.bonus_stats.grow(&mut bonuses.stats);
        self.bonus_labels.grow(&mut bonuses.label_bytes);
        let designs = &mut capacity.designs;
        self.designs.grow(&mut designs.rows);
        self.design_values.grow(&mut designs.values);
        self.design_requirements.grow(&mut designs.requirements);
        self.design_tokens.grow(&mut designs.tokens);
        self.design_grants.grow(&mut designs.grants);
        self.design_grant_stats.grow(&mut designs.grant_stats);
        self.design_module_needs.grow(&mut designs.module_needs);
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        hour: i32,
        force_full: bool,
    ) -> [u64; N] {
        self.capture_carried(memory, base, game_state, hour, force_full, CaptureMode::Full, None)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the slow lanes supply the capture scope independently of cadence and store availability"
    )]
    pub fn capture_carried(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        hour: i32,
        force_full: bool,
        mode: CaptureMode,
        mut store: Option<&mut LocalStore>,
    ) -> [u64; N] {
        self.reset();
        let skipped = Outcome::Unavailable {
            reason: SKIPPED_REASON,
        };
        let mut ticks = [0; N];
        if should_walk(TABLES[0], hour, force_full) {
            let _reads = crate::read_accounting::table(TABLES[0]);
            let started = qpc();
            let walk = match store.as_deref_mut() {
                Some(store) if crate::local_subunit_changes::CARRY => local_store::capture(
                    memory,
                    base,
                    game_state,
                    store,
                    &crate::local_subunit_changes::Observer,
                    &mut self.local.rows,
                    &mut self.requirements.first,
                ),
                _ => cdeployment_status::walk_local_subunits(
                    memory,
                    base,
                    game_state,
                    &mut self.local.rows,
                    &mut self.requirements.first,
                ),
            };
            self.local.outcome = walk.outcome;
            self.required_local_rows = walk.required_rows;
            self.requirements.len = walk.requirements_len;
            self.requirements.required = walk.required_requirements;
            ticks[0] = qpc().saturating_sub(started).max(0) as u64;
        } else {
            self.local.outcome = skipped;
        }
        if should_walk(TABLES[1], hour, force_full) {
            let _reads = crate::read_accounting::table(TABLES[1]);
            let started = qpc();
            self.rosters.outcome = cproduction_status::walk_available_equipment(
                memory,
                base,
                game_state,
                &mut self.rosters.rows,
            );
            ticks[1] = qpc().saturating_sub(started).max(0) as u64;
        } else {
            self.rosters.outcome = skipped;
        }
        let excluded = Outcome::Unavailable {
            reason: collector_extended_support::outcomes::NOT_RECORDED,
        };
        if !scope::records(mode, TABLES[4]) {
            self.modules_outcome = excluded;
            if let Some(store) = store.as_deref_mut() {
                store.equipment_modules().forget();
            }
        } else {
            let _reads = crate::read_accounting::table(TABLES[4]);
            let started = qpc();
            let mut scratch = local_store::EquipmentModules::default();
            let held = store.as_deref_mut().map_or(&mut scratch, LocalStore::equipment_modules);
            if force_full {
                held.forget();
            }
            match publish_modules(memory, base, game_state, held) {
                Ok((rows, len)) => {
                    self.modules = Some(rows);
                    self.modules_outcome = Outcome::Rows { len };
                }
                Err(reason) => self.modules_outcome = Outcome::Unavailable { reason },
            }
            ticks[4] = qpc().saturating_sub(started).max(0) as u64;
        }
        if !scope::records(mode, TABLES[2]) {
            self.bonuses.outcome = excluded;
        } else if should_walk(TABLES[2], hour, force_full) {
            let _reads = crate::read_accounting::table(TABLES[2]);
            let started = qpc();
            let walk = unit_bonuses::walk(
                memory,
                base,
                game_state,
                unit_bonuses::Buffers::growing(
                    &mut self.bonuses.rows,
                    &mut self.bonus_targets.first,
                    &mut self.bonus_grants.first,
                    &mut self.bonus_stats.first,
                    &mut self.bonus_labels.first,
                ),
            );
            let (written, required) = (walk.written, walk.required);
            self.bonuses.outcome = walk.outcome;
            self.required_bonus_rows = required.rows;
            (self.bonus_targets.len, self.bonus_targets.required) =
                (written.targets, required.targets);
            (self.bonus_grants.len, self.bonus_grants.required) = (written.grants, required.grants);
            (self.bonus_stats.len, self.bonus_stats.required) = (written.stats, required.stats);
            (self.bonus_labels.len, self.bonus_labels.required) =
                (written.label_bytes, required.label_bytes);
            ticks[2] = qpc().saturating_sub(started).max(0) as u64;
        } else {
            self.bonuses.outcome = skipped;
        }
        if !scope::records(mode, TABLES[3]) {
            self.designs.outcome = excluded;
            if let Some(store) = store {
                store.forget_designs();
            }
        } else if should_walk(TABLES[3], hour, force_full) {
            let _reads = crate::read_accounting::table(TABLES[3]);
            let started = qpc();
            let walk = match store {
                Some(store) if crate::local_subunit_changes::CARRY => local_store::capture_designs(
                    memory,
                    base,
                    game_state,
                    force_full,
                    store,
                    &crate::local_subunit_changes::Observer,
                    self,
                ),
                _ => subunit_designs::walk(memory, base, game_state, self.design_buffers()),
            };
            let (written, required) = (walk.written, walk.required);
            self.designs.outcome = walk.outcome;
            self.required_design_rows = required.rows;
            (self.design_values.len, self.design_values.required) = (written.values, required.values);
            (self.design_requirements.len, self.design_requirements.required) =
                (written.requirements, required.requirements);
            (self.design_tokens.len, self.design_tokens.required) = (written.tokens, required.tokens);
            (self.design_grants.len, self.design_grants.required) = (written.grants, required.grants);
            (self.design_grant_stats.len, self.design_grant_stats.required) =
                (written.grant_stats, required.grant_stats);
            (self.design_module_needs.len, self.design_module_needs.required) =
                (written.module_needs, required.module_needs);
            ticks[3] = qpc().saturating_sub(started).max(0) as u64;
        } else {
            self.designs.outcome = skipped;
        }
        ticks
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [
            self.local.outcome,
            self.rosters.outcome,
            self.bonuses.outcome,
            self.designs.outcome,
            self.modules_outcome,
        ]
    }
    pub fn table_inputs(&self, projection: Option<&mut Projection<'_>>) -> [TableInput; N] {
        [
            self.local_table().into(),
            self.roster_table().into(),
            self.bonus_table().into(),
            self.design_input(projection),
            self.module_input(),
        ]
    }
    fn module_input(&self) -> TableInput {
        match (&self.modules, self.modules_outcome) {
            (Some(rows), Outcome::Rows { .. }) => TableInput::SharedComplete(Arc::clone(rows)),
            (_, Outcome::Unavailable { reason }) => TableInput::Sampled(unavailable(reason)),
            _ => TableInput::Sampled(unavailable(MODULES_NOT_CAPTURED)),
        }
    }
    fn design_buffers(&mut self) -> subunit_designs::Buffers<'_> {
        subunit_designs::Buffers::growing(
            &mut self.designs.rows,
            &mut self.design_values.first,
            &mut self.design_requirements.first,
            &mut self.design_tokens.first,
            &mut self.design_grants.first,
            &mut self.design_grant_stats.first,
            &mut self.design_module_needs.first,
        )
    }

    fn design_input(&self, projection: Option<&mut Projection<'_>>) -> TableInput {
        let Some(projection) = projection else {
            return self.design_table().into();
        };
        projection.timed(TableId::SubunitDesigns, || {
            if matches!(
                self.designs.outcome,
                Outcome::Unavailable {
                    reason: SKIPPED_REASON
                }
            ) {
                if let Some(mut ledger) =
                    projection.take_custom::<SubunitDesignLedger>(TableId::SubunitDesigns)
                    && let Some((token, _)) = projection.slice_meta(TableId::SubunitDesigns)
                    && token.baseline() == ledger.stamp
                {
                    ledger.stamp = projection.current_stamp();
                    projection.put_custom(TableId::SubunitDesigns, ledger);
                    projection.note_compared(TableId::SubunitDesigns, None);
                    return TableInput::ComparedEqual(token);
                }
                return unavailable(SKIPPED_REASON).into();
            }
            let prev = projection.take_custom::<SubunitDesignLedger>(TableId::SubunitDesigns);
            let (Outcome::Rows { .. }, Some(groups)) = (self.designs.outcome, &self.design_groups)
            else {
                return self.design_table().into();
            };
            let mut current: Vec<(u32, u64, usize)> = Vec::new();
            let mut uniform = engine_allocation::reserve(&mut current, groups.len()).is_ok();
            if uniform {
                for (index, group) in groups.iter().enumerate() {
                    if group.is_empty() {
                        continue;
                    }
                    let Some(scope) = group.uniform_scope() else {
                        uniform = false;
                        break;
                    };
                    current.push((scope, group.id(), index));
                }
            }
            if uniform {
                current.sort_unstable_by_key(|&(scope, _, _)| scope);
                uniform = current.windows(2).all(|pair| pair[0].0 < pair[1].0);
            }
            if !uniform {
                return self.design_table().into();
            }
            let next_scopes = || -> Option<Vec<(u32, u64)>> {
                let mut scopes = engine_allocation::vec(current.len()).ok()?;
                scopes.extend(current.iter().map(|&(scope, id, _)| (scope, id)));
                Some(scopes)
            };
            if !projection.has_shared_rows(TableId::SubunitDesigns)
                && let Some((token, _)) = projection.slice_meta(TableId::SubunitDesigns)
                && let Some(prev) = prev.as_deref()
                && prev.stamp == token.baseline()
            {
                let mut ranges: Vec<Range<u128>> = Vec::new();
                let mut changed_groups: Vec<usize> = Vec::new();
                let mut changed_row_count = 0usize;
                let mut i = 0;
                let mut j = 0;
                let mut ok = true;
                while i < prev.scopes.len() || j < current.len() {
                    let push_range = |ranges: &mut Vec<Range<u128>>, scope: u32| -> bool {
                        let range = scope_range(scope);
                        if let Some(last) = ranges.last_mut()
                            && last.end == range.start
                        {
                            last.end = range.end;
                            return true;
                        }
                        if ranges.len() == ranges.capacity()
                            && engine_allocation::reserve(ranges, 1).is_err()
                        {
                            return false;
                        }
                        ranges.push(range);
                        true
                    };
                    match (prev.scopes.get(i), current.get(j)) {
                        (Some(&(ps, pid)), Some(&(cs, cid, gidx))) if ps == cs => {
                            if pid != cid {
                                if !push_range(&mut ranges, cs)
                                    || (changed_groups.len() == changed_groups.capacity()
                                        && engine_allocation::reserve(&mut changed_groups, 1)
                                            .is_err())
                                {
                                    ok = false;
                                    break;
                                }
                                changed_groups.push(gidx);
                                changed_row_count += groups[gidx].row_count();
                            }
                            i += 1;
                            j += 1;
                        }
                        (Some(&(ps, _)), Some(&(cs, _, _))) if ps < cs => {
                            if !push_range(&mut ranges, ps) {
                                ok = false;
                                break;
                            }
                            i += 1;
                        }
                        (Some(&(ps, _)), None) => {
                            if !push_range(&mut ranges, ps) {
                                ok = false;
                                break;
                            }
                            i += 1;
                        }
                        (_, Some(&(cs, _, gidx))) => {
                            if !push_range(&mut ranges, cs)
                                || (changed_groups.len() == changed_groups.capacity()
                                    && engine_allocation::reserve(&mut changed_groups, 1).is_err())
                            {
                                ok = false;
                                break;
                            }
                            changed_groups.push(gidx);
                            changed_row_count += groups[gidx].row_count();
                            j += 1;
                        }
                        (None, None) => break,
                    }
                }
                if ok {
                    if ranges.is_empty() {
                        if let Some(scopes) = next_scopes()
                            && let Ok(ledger) = engine_allocation::boxed(SubunitDesignLedger {
                                stamp: projection.current_stamp(),
                                scopes,
                            })
                        {
                            projection.put_custom(TableId::SubunitDesigns, ledger);
                        }
                        local_store::freeze_groups_if_large(groups);
                        projection.note_compared(TableId::SubunitDesigns, None);
                        return TableInput::ComparedEqual(token);
                    }
                    let groups_valid = changed_groups.iter().all(|&gidx| {
                        groups[gidx]
                            .with_view(|group| {
                                group.rows.iter().all(|row| design_row_inside(group, row))
                            })
                            .unwrap_or(false)
                    });
                    if !groups_valid {
                        return unavailable("sub-unit design spans outside captured arenas").into();
                    }
                    if let Ok(mut rows) = engine_allocation::vec(changed_row_count) {
                        let mut converted = true;
                        for &gidx in &changed_groups {
                            let start = rows.len();
                            if groups[gidx]
                                .with_view(|group| {
                                    for row in group.rows {
                                        rows.push(convert_design_row(group, row));
                                    }
                                })
                                .is_none()
                            {
                                converted = false;
                                break;
                            }
                            if !rows[start..].windows(2).all(|p| p[0].key() < p[1].key()) {
                                rows[start..].sort_unstable_by_key(RowCodec::key);
                            }
                        }
                        if converted && rows.windows(2).all(|p| p[0].key() < p[1].key()) {
                            let updated = rows.len();
                            if let Some(scopes) = next_scopes()
                                && let Ok(ledger) = engine_allocation::boxed(SubunitDesignLedger {
                                    stamp: projection.current_stamp(),
                                    scopes,
                                })
                            {
                                projection.put_custom(TableId::SubunitDesigns, ledger);
                            }
                            local_store::freeze_groups_if_large(groups);
                            projection.note_compared(TableId::SubunitDesigns, Some(updated));
                            return TableInput::SliceUpdate {
                                token,
                                update: Arc::new(SliceUpdate::ranged(
                                    ranges,
                                    TableRows::SubunitDesigns(rows),
                                )),
                            };
                        }
                    }
                }
            }
            match self.design_table() {
                TableView::Complete(rows) => {
                    if let Some(scopes) = next_scopes()
                        && let Ok(ledger) = engine_allocation::boxed(SubunitDesignLedger {
                            stamp: projection.current_stamp(),
                            scopes,
                        })
                    {
                        projection.put_custom(TableId::SubunitDesigns, ledger);
                    }
                    local_store::freeze_groups_if_large(groups);
                    TableInput::SharedComplete(Arc::new(rows))
                }
                other => {
                    local_store::freeze_groups_if_large(groups);
                    other.into()
                }
            }
        })
    }

    fn design_table(&self) -> TableView {
        if let Some(groups) = &self.design_groups {
            let Outcome::Rows { len } = self.designs.outcome else {
                return match self.designs.outcome {
                    Outcome::Unavailable { reason } => unavailable(reason),
                    Outcome::Truncated { .. } => unavailable("sub-unit design groups truncated"),
                    Outcome::Rows { .. } => unreachable!(),
                };
            };
            let Ok(mut out) = engine_allocation::vec(len) else {
                return unavailable("sub-unit design allocation failed");
            };
            for group in groups.iter() {
                let ok = group
                    .with_view(|view| {
                        if !view.rows.iter().all(|row| design_row_inside(view, row)) {
                            return false;
                        }
                        for row in view.rows {
                            out.push(convert_design_row(view, row));
                        }
                        true
                    })
                    .unwrap_or(false);
                if !ok {
                    return unavailable("sub-unit design spans outside captured arenas");
                }
            }
            if out.len() != len {
                return unavailable("walker row count exceeds allocated buffer");
            }
            if !out.windows(2).all(|pair| pair[0].key() < pair[1].key()) {
                out.sort_unstable_by_key(RowCodec::key);
                if out.windows(2).any(|rows| rows[0].key() == rows[1].key()) {
                    return unavailable("walker produced duplicate engine ids");
                }
            }
            return TableView::Complete(TableRows::SubunitDesigns(out));
        }
        let (Some(values), Some(requirements), Some(tokens), Some(grants), Some(grant_stats), Some(module_needs)) = (
            self.design_values.first.get(..self.design_values.len),
            self.design_requirements.first.get(..self.design_requirements.len),
            self.design_tokens.first.get(..self.design_tokens.len),
            self.design_grants.first.get(..self.design_grants.len),
            self.design_grant_stats.first.get(..self.design_grant_stats.len),
            self.design_module_needs.first.get(..self.design_module_needs.len),
        ) else {
            return unavailable("sub-unit design arena invalid");
        };
        let Some(rows) = self.designs.rows.get(..self.designs.outcome.len()) else {
            return unavailable("sub-unit design row count invalid");
        };
        self.design_rows(std::iter::once(subunit_designs::HeldDesigns {
            rows, values, requirements, tokens, grants, grant_stats, module_needs,
        }))
    }

    fn design_rows<'a>(&self, groups: impl Iterator<Item = subunit_designs::HeldDesigns<'a>> + Clone) -> TableView {
        let rows = groups.flat_map(|group| group.rows.iter().map(move |row| (group, row)));
        if !rows.clone().all(|(group, row)| design_row_inside(group, row)) {
            return unavailable("sub-unit design spans outside captured arenas");
        }
        table_iter::<tables::SubunitDesigns, _>(self.designs.outcome, rows, |(group, row)| {
            convert_design_row(group, row)
        })
    }
    fn local_table(&self) -> TableView {
        let Some(requirements) = self.requirements.first.get(..self.requirements.len) else {
            return unavailable("local subunit requirement arena invalid");
        };
        let Some(rows) = self.local.rows.get(..self.local.outcome.len()) else {
            return unavailable("local subunit row count invalid");
        };
        let span = |row: &cdeployment_status::LocalSubunitRow| {
            row.requirements
                .start
                .checked_add(row.requirements.len)
                .and_then(|end| requirements.get(row.requirements.start..end))
        };
        if rows.iter().any(|row| span(row).is_none()) {
            return unavailable("local subunit requirements outside captured arena");
        }
        table::<tables::CountryLocalSubunits, _>(self.local.outcome, rows, |row| {
            CountryLocalSubunitRow {
                country: row.country,
                token: row.token,
                requirements: owned_vec(map_slice(span(row).unwrap(), |requirement| {
                    LocalSubunitRequirement {
                        archetype_token: requirement.archetype_token,
                        amount_raw: requirement.amount_raw,
                    }
                })),
            }
        })
    }
    fn roster_table(&self) -> TableView {
        table::<tables::AvailableEquipmentVariants, _>(
            self.rosters.outcome,
            &self.rosters.rows,
            |row| AvailableEquipmentVariantRow {
                country: row.country,
                roster_kind: row.roster_kind,
                ordinal: row.ordinal,
                variant: row.variant,
            },
        )
    }
    fn bonus_table(&self) -> TableView {
        let (Some(targets), Some(grants), Some(stats), Some(labels)) = (
            self.bonus_targets.first.get(..self.bonus_targets.len),
            self.bonus_grants.first.get(..self.bonus_grants.len),
            self.bonus_stats.first.get(..self.bonus_stats.len),
            self.bonus_labels.first.get(..self.bonus_labels.len),
        ) else {
            return unavailable("unit bonus arena invalid");
        };
        let Some(rows) = self.bonuses.rows.get(..self.bonuses.outcome.len()) else {
            return unavailable("unit bonus row count invalid");
        };
        let inside = |row: &unit_bonuses::Row| {
            span(labels, row.label).is_some()
                && span(targets, row.targets).is_some_and(|targets| {
                    targets.iter().all(|target| {
                        span(stats, target.stats).is_some()
                            && span(grants, target.grants).is_some_and(|grants| {
                                grants
                                    .iter()
                                    .all(|grant| span(stats, grant.stats).is_some())
                            })
                    })
                })
        };
        if !rows.iter().all(inside) {
            return unavailable("unit bonus spans outside captured arenas");
        }
        let stat = |stat: &unit_bonuses::Stat| UnitBonusStat {
            selector: stat.selector,
            value_raw: stat.value_raw,
        };
        table::<tables::CountryUnitBonuses, _>(self.bonuses.outcome, rows, |row| {
            CountryUnitBonusRow {
                country: row.country,
                ordinal: row.ordinal,
                source_kind: row.source_kind,
                source_id: row.source_id,
                source_number: row.source_number,
                label: owned_vec(copy_vec(span(labels, row.label).unwrap())),
                targets: owned_vec(map_slice(span(targets, row.targets).unwrap(), |target| {
                    UnitBonusTarget {
                        category: target.category,
                        token: target.token,
                        combat_width_raw: target.combat_width_raw,
                        stats: owned_vec(map_slice(span(stats, target.stats).unwrap(), stat)),
                        grants: owned_vec(map_slice(
                            span(grants, target.grants).unwrap(),
                            |grant| UnitBonusGrant {
                                category_token: grant.category_token,
                                add: grant.add,
                                display_as_percentage: grant.display_as_percentage,
                                stats: owned_vec(map_slice(
                                    span(stats, grant.stats).unwrap(),
                                    stat,
                                )),
                            },
                        )),
                    }
                })),
            }
        })
    }
}

const MODULES_NOT_CAPTURED: &str = "unlocked equipment modules not captured";

fn publish_modules(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    held: &mut local_store::EquipmentModules,
) -> Result<(Arc<TableRows>, usize), &'static str> {
    let changed = held.memo.refresh(memory, base, game_state).inspect_err(|_| held.published = None)?;
    if !changed && let Some(rows) = &held.published {
        return Ok((Arc::clone(rows), held.memo.countries().len()));
    }
    held.published = None;
    let allocation = "unlocked equipment module publication allocation failed";
    let mut rows = engine_allocation::vec(held.memo.countries().len()).map_err(|_| allocation)?;
    for unlocks in held.memo.countries() {
        rows.push(CountryEquipmentModuleRow {
            country: unlocks.country,
            unlocked: copy_vec(&unlocks.unlocked).map_err(|_| allocation)?,
            newest: copy_vec(&unlocks.newest).map_err(|_| allocation)?,
        });
    }
    rows.sort_unstable_by_key(|row| row.country);
    if rows.windows(2).any(|pair| pair[0].country == pair[1].country) {
        held.forget();
        return Err("two countries share a native country id");
    }
    let len = rows.len();
    let rows = Arc::new(TableRows::CountryEquipmentModules(rows));
    held.published = Some(Arc::clone(&rows));
    Ok((rows, len))
}

fn span<T>(values: &[T], range: Span) -> Option<&[T]> {
    range
        .start
        .checked_add(range.len)
        .and_then(|end| values.get(range.start..end))
}

mod local_store;
struct SubunitDesignLedger {
    stamp: (u64, BranchId, Hour),
    scopes: Vec<(u32, u64)>,
}

fn scope_range(scope: u32) -> Range<u128> {
    let start = u128::from(scope) << 32;
    let end = (u128::from(scope) + 1) << 32;
    start..end
}

fn design_row_inside(group: subunit_designs::HeldDesigns<'_>, row: &subunit_designs::Row) -> bool {
    let subunit_designs::HeldDesigns {
        values,
        requirements,
        tokens,
        grants,
        grant_stats,
        module_needs,
        ..
    } = group;
    span(values, row.stats).is_some()
        && span(module_needs, row.module_needs).is_some()
        && span(requirements, row.requirements).is_some()
        && span(tokens, row.essentials).is_some()
        && span(tokens, row.categories).is_some()
        && span(requirements, row.weights).is_some()
        && row
            .adjusters
            .is_none_or(|adjusters| span(values, adjusters).is_some())
        && span(grants, row.battalion_mults).is_some_and(|grants| {
            grants
                .iter()
                .all(|grant| span(grant_stats, grant.stats).is_some())
        })
}

fn convert_design_row(
    group: subunit_designs::HeldDesigns<'_>,
    row: &subunit_designs::Row,
) -> SubunitDesignRow {
    let stat = |stat: &unit_bonuses::Stat| UnitBonusStat {
        selector: stat.selector,
        value_raw: stat.value_raw,
    };
    SubunitDesignRow {
        scope: row.scope,
        token: row.token,
        design: SubunitDesign {
            stats: owned_vec(copy_vec(span(group.values, row.stats).unwrap())),
            transport: row.transport,
            fuel_factor: row.fuel_factor,
            combat_width: row.combat_width,
            group: row.group,
            types: row.types,
            affects_speed: row.affects_speed,
            requirements: owned_vec(map_slice(
                span(group.requirements, row.requirements).unwrap(),
                |requirement| LocalSubunitRequirement {
                    archetype_token: requirement.archetype_token,
                    amount_raw: requirement.amount_raw,
                },
            )),
            essentials: owned_vec(copy_vec(span(group.tokens, row.essentials).unwrap())),
            categories: owned_vec(copy_vec(span(group.tokens, row.categories).unwrap())),
            battalion_mults: owned_vec(map_slice(
                span(group.grants, row.battalion_mults).unwrap(),
                |grant| UnitBonusGrant {
                    category_token: grant.category_token,
                    add: grant.add,
                    display_as_percentage: grant.display_as_percentage,
                    stats: owned_vec(map_slice(
                        span(group.grant_stats, grant.stats).unwrap(),
                        stat,
                    )),
                },
            )),
            fill_weights: owned_vec(map_slice(
                span(group.requirements, row.weights).unwrap(),
                |weight| ArchetypeWeight {
                    archetype_token: weight.archetype_token,
                    weight_raw: weight.amount_raw,
                },
            )),
        },
        listing: Recorded::Value(SubunitListing {
            ordinal: row.ordinal,
            unlocked: row.unlocked != 0,
            module_needs: owned_vec(map_slice(
                span(group.module_needs, row.module_needs).unwrap(),
                |need| SubunitModuleNeed {
                    group: need.group,
                    token: need.token,
                    amount: need.amount,
                },
            )),
        }),
        cost_modifier: Recorded::Value(row.cost_modifier),
        adjusters: match row
            .adjusters
            .and_then(|adjusters| span(group.values, adjusters))
            .map(|values| values.as_chunks::<3>())
        {
            Some((all, [])) if all.len() >= SubunitAdjusters::FIXED => {
                let adjuster = |&[attack, defence, movement]: &[i64; 3]| SubunitAdjuster {
                    attack,
                    defence,
                    movement,
                };
                let (fixed, terrain) = all.split_at(SubunitAdjusters::FIXED);
                Recorded::Value(SubunitAdjusters {
                    fixed: owned_vec(map_slice(fixed, adjuster)),
                    terrain: owned_vec(map_slice(terrain, adjuster)),
                })
            }
            _ => Recorded::NotRecorded,
        },
    }
}

pub use local_store::LocalStore;

#[cfg(test)]
mod tests {
    use super::*;
    use replay_data::rows::TableRows;

    #[test]
    fn requirements_survive_conversion_and_escapes_are_refused() {
        let mut captured = Captured::with_capacities(&Capacities {
            local_rows: 1,
            requirements: 2,
            rosters: 1,
            ..Capacities::default()
        });
        captured.local.rows[0] = cdeployment_status::LocalSubunitRow {
            country: 3,
            token: 5,
            requirements: engine_native::creferenced_division_template::Span { start: 0, len: 2 },
        };
        captured.local.outcome = Outcome::Rows { len: 1 };
        captured.requirements.first[1] = cdeployment_status::LocalRequirement {
            archetype_token: 9,
            amount_raw: -1,
        };
        captured.requirements.len = 2;
        let TableView::Complete(TableRows::CountryLocalSubunits(rows)) = captured.local_table()
        else {
            panic!("complete local subunits");
        };
        assert_eq!((rows[0].country, rows[0].token), (3, 5));
        assert_eq!(
            rows[0].requirements[1],
            LocalSubunitRequirement {
                archetype_token: 9,
                amount_raw: -1
            }
        );
        captured.local.rows[0].requirements.len = 3;
        assert!(matches!(
            captured.local_table(),
            TableView::Unavailable { .. }
        ));
    }

    #[test]
    fn countries_use_live_roster_and_unit_bonus_demand_and_same_hour_growth() {
        use engine_native::{ccountry, cequipment_variant, cgame_state};
        use engine_native_parts::csub_unit_definition;
        use engine_native_memory::msvc_string;
        const COUNTRIES: usize = 5;
        const STATE: usize = 0x1000;
        const FIRST: usize = 0x20000;
        const STRIDE: usize = 0x1800;
        const DATABASE: usize = 0x11000;
        let variant = FIRST + COUNTRIES * STRIDE;
        let pointers = variant + 0x100;
        let entries = pointers + 64 * 8;
        let definition = entries + 3 * unit_bonuses::STRIDE;
        let exact = definition + 0x400;
        let mut bytes = vec![0; exact + 8];
        let word = |bytes: &mut [u8], at: usize, value: u64| {
            bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
        };
        let array = |bytes: &mut [u8], at: usize, data: usize, count: usize| {
            word(bytes, at, data as u64);
            bytes[at + 8..at + 12].copy_from_slice(&(count as u32).to_le_bytes());
            bytes[at + 12..at + 16].copy_from_slice(&(count as u32).to_le_bytes());
        };
        array(
            &mut bytes,
            STATE + cgame_state::COUNTRIES,
            0x2000,
            COUNTRIES + 1,
        );
        array(
            &mut bytes,
            STATE + cgame_state::COUNTRY_LINKS,
            0xc000,
            COUNTRIES + 1,
        );
        array(
            &mut bytes,
            DATABASE + csub_unit_definition::DATABASE_VECTOR,
            pointers,
            1,
        );
        word(&mut bytes, variant, engine_native_parts::equipment_variant_identity::VTABLE_RVA.0 as u64);
        word(
            &mut bytes,
            variant + cequipment_variant::TYPE,
            0x8000_0001_0000_0046,
        );
        for index in 0..64 {
            word(&mut bytes, pointers + index * 8, variant as u64);
        }
        for entry in (0..3).map(|index| entries + index * unit_bonuses::STRIDE) {
            word(&mut bytes, entry, unit_bonuses::VTABLE_RVA.0 as u64);
            word(
                &mut bytes,
                entry + unit_bonuses::PAYLOAD,
                unit_bonuses::PAYLOAD_VTABLE_RVA.0 as u64,
            );
            word(
                &mut bytes,
                entry + unit_bonuses::LABEL + msvc_string::CAPACITY,
                msvc_string::INLINE_CAPACITY,
            );
        }
        array(
            &mut bytes,
            entries + unit_bonuses::PAYLOAD + unit_bonuses::EXACT_TARGETS,
            exact,
            1,
        );
        word(&mut bytes, exact, definition as u64);
        word(
            &mut bytes,
            definition,
            csub_unit_definition::VTABLE_RVA.0 as u64,
        );
        word(&mut bytes, definition + csub_unit_definition::TOKEN, 41);
        word(&mut bytes, definition + unit_bonuses::STATS, 25_000);
        for index in 0..COUNTRIES {
            let id = index + 1;
            let country = FIRST + index * STRIDE;
            let production = country + 0x1000;
            let deployment = country + 0x1400;
            word(&mut bytes, 0x2000 + id * 8, country as u64);
            bytes[0xc000 + id * 4..0xc004 + id * 4].copy_from_slice(&(id as u32).to_le_bytes());
            word(&mut bytes, country, ccountry::VTABLE_RVA.0 as u64);
            bytes[country + ccountry::ID..country + ccountry::ID + 4]
                .copy_from_slice(&(id as u32).to_le_bytes());
            word(
                &mut bytes,
                country + ccountry::PRODUCTION_STATUS,
                production as u64,
            );
            word(
                &mut bytes,
                production,
                cproduction_status::VTABLE_RVA.0 as u64,
            );
            word(
                &mut bytes,
                production + cproduction_status::COUNTRY,
                country as u64,
            );
            for (offset, count) in [
                (cproduction_status::AVAILABLE_EQUIPMENT, 13),
                (cproduction_status::FOREIGN_EQUIPMENT, 9),
                (cproduction_status::BEST_VARIANT_CANDIDATES, 31),
            ] {
                array(&mut bytes, production + offset, pointers, count);
            }
            word(
                &mut bytes,
                country + ccountry::DEPLOYMENT_MANAGER,
                deployment as u64,
            );
            word(
                &mut bytes,
                deployment,
                cdeployment_status::VTABLE_RVA.0 as u64,
            );
            word(
                &mut bytes,
                deployment + cdeployment_status::OWNER,
                country as u64,
            );
            array(
                &mut bytes,
                deployment + cdeployment_status::UNIT_BONUSES,
                entries,
                3,
            );
        }
        struct Fixture<'a>(&'a [u8]);
        impl Memory for Fixture<'_> {
            fn copy(&self, at: usize, output: &mut [u8]) -> bool {
                if at == csub_unit_definition::DATABASE_RVA.0 && output.len() == 8 {
                    output.copy_from_slice(&(DATABASE as u64).to_le_bytes());
                    return true;
                }
                engine_native_memory::memory::SliceMemory {
                    base: 0,
                    bytes: self.0,
                }
                .copy(at, output)
            }
        }
        let memory = Fixture(&bytes);
        let mut capacity = Capacities::default();
        capacity.presize(&memory, 0, STATE).unwrap();
        assert!(capacity.rosters >= COUNTRIES * 53);
        assert_eq!(
            capacity.bonuses,
            unit_bonuses::Counts {
                rows: COUNTRIES * 3,
                targets: COUNTRIES,
                grants: 0,
                stats: COUNTRIES,
                label_bytes: 0,
            }
        );
        let mut captured = Captured::with_capacities(&capacity);
        captured.capture(&memory, 0, STATE, 0, true);
        assert_eq!(
            captured.rosters.outcome,
            Outcome::Rows {
                len: COUNTRIES * 53
            }
        );
        assert_eq!(
            captured.rosters.rows[COUNTRIES * 53 - 1].country,
            COUNTRIES as u32
        );
        assert_eq!(
            captured.bonuses.outcome,
            Outcome::Rows { len: COUNTRIES * 3 }
        );
        let TableView::Complete(TableRows::CountryUnitBonuses(rows)) = captured.bonus_table()
        else {
            panic!("complete unit bonuses");
        };
        assert_eq!(
            (
                rows[COUNTRIES * 3 - 1].country,
                rows[COUNTRIES * 3 - 1].ordinal
            ),
            (COUNTRIES as u32, 2)
        );
        assert_eq!(
            rows[0].targets[0].stats,
            [UnitBonusStat {
                selector: 0,
                value_raw: 25_000
            }]
        );
        let stats = captured.bonus_stats.len;
        captured.bonus_stats.len = stats - 1;
        assert!(matches!(
            captured.bonus_table(),
            TableView::Unavailable { .. }
        ));
        captured.bonus_stats.len = stats;
        array(
            &mut bytes,
            FIRST + 0x1000 + cproduction_status::BEST_VARIANT_CANDIDATES,
            pointers,
            64,
        );
        let memory = Fixture(&bytes);
        captured.capture(&memory, 0, STATE, 24, true);
        assert_eq!(
            captured.rosters.outcome,
            Outcome::Rows {
                len: COUNTRIES * 53 + 33
            }
        );
        assert_eq!(captured.rosters.rows[13 + 9 + 63].ordinal, 63);
    }

    #[test]
    fn quiet_hours_republish_the_held_module_rows_and_a_forgotten_memo_rebuilds_them() {
        use engine_native::cgame_state;
        const STATE: usize = 0x1000;
        let mut bytes = vec![0; 0x3000];
        for (offset, data) in [(cgame_state::COUNTRIES, 0x2000_u64), (cgame_state::COUNTRY_LINKS, 0x2800)] {
            bytes[STATE + offset..STATE + offset + 8].copy_from_slice(&data.to_le_bytes());
            bytes[STATE + offset + 8..STATE + offset + 12].copy_from_slice(&2_u32.to_le_bytes());
            bytes[STATE + offset + 12..STATE + offset + 16].copy_from_slice(&2_u32.to_le_bytes());
        }
        let memory = engine_native_memory::memory::SliceMemory { base: 0, bytes: &bytes };
        let mut held = local_store::EquipmentModules::default();
        let (first, len) = publish_modules(&memory, 0, STATE, &mut held).unwrap();
        assert_eq!(len, 0);
        let (quiet, _) = publish_modules(&memory, 0, STATE, &mut held).unwrap();
        assert!(Arc::ptr_eq(&first, &quiet), "an unchanged hour shares the held rows");
        held.forget();
        let (rebuilt, _) = publish_modules(&memory, 0, STATE, &mut held).unwrap();
        assert!(!Arc::ptr_eq(&first, &rebuilt));
        let mut captured = Captured::vacant();
        captured.modules = Some(rebuilt);
        captured.modules_outcome = Outcome::Rows { len: 0 };
        assert!(matches!(
            captured.table_inputs(None)[4],
            TableInput::SharedComplete(_)
        ));
        captured.fail_capture(5, true, "worker stopped");
        assert!(matches!(
            &captured.table_inputs(None)[4],
            TableInput::Sampled(TableView::Unavailable { reason }) if reason == "worker stopped"
        ));
    }
}
