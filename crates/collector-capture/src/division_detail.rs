use collector_memory::read_accounting;
use collector_primitives::clock::qpc;
use collector_primitives::table_capture::CaptureRows;
use collector_primitives::table_capture::grow_capacity;
use collector_primitives::table_capture::grow_vec;
use collector_production::production;
use engine_deployment::{
    army_upgrade_request_row, carmy_upgrades_requests, carmy_upgrades_status, cupgrade_delivery,
};
use engine_native_memory::{Memory, walk::Outcome};
use engine_native::cequipment_variant::pool::{
    self as cequipment_variant_pool,
    DivisionSource,
};
use replay_data::rows::TableId;

const EMPTY: Outcome = Outcome::Unavailable {
    reason: "division details not captured",
};

pub(crate) struct DivisionEquipmentPart {
    pub(crate) base: usize,
    pub(crate) sources: std::sync::Arc<[DivisionSource]>,
    pub(crate) equipment: Vec<cequipment_variant_pool::DivisionRow>,
    pub(crate) outcome: Outcome,
    pub(crate) ticks: u64,
}

impl DivisionEquipmentPart {
    pub(crate) fn capture(&mut self, memory: &impl Memory) {
        let _reads = read_accounting::table(TableId::DivisionEquipment);
        let started = qpc();
        self.outcome = cequipment_variant_pool::walk_divisions(
            memory,
            self.base,
            &self.sources,
            &mut self.equipment,
        );
        self.ticks = qpc().saturating_sub(started).max(0) as u64;
    }
}

#[derive(Debug)]
pub(crate) struct OwnedDetails {
    equipment: Vec<cequipment_variant_pool::DivisionRow>,
    groups: Vec<carmy_upgrades_requests::Row>,
    requests: Vec<army_upgrade_request_row::Row>,
    deliveries: Vec<cupgrade_delivery::Row>,
    produced: Vec<cupgrade_delivery::ProducedRow>,
    outcomes: [Outcome; 5],
    required: [usize; 5],
}

impl Default for OwnedDetails {
    fn default() -> Self {
        Self {
            equipment: Vec::new(),
            groups: Vec::new(),
            requests: Vec::new(),
            deliveries: Vec::new(),
            produced: Vec::new(),
            outcomes: [EMPTY; 5],
            required: [0; 5],
        }
    }
}

impl OwnedDetails {

    pub(crate) fn clear(&mut self) {
        self.outcomes = [EMPTY; 5];
    }

    pub(crate) fn release_daily(&mut self) {
        self.clear();
    }

    pub(crate) fn mark_skipped(&mut self) {
        self.outcomes = [Outcome::Unavailable {
            reason: replay_data::cadence::SKIPPED_REASON,
        }; 5];
    }

    fn capacities(&self) -> [usize; 5] {
        [
            self.equipment.len(),
            self.groups.len(),
            self.requests.len(),
            self.deliveries.len(),
            self.produced.len(),
        ]
    }

    pub(crate) fn ready_for(&mut self, capacities: [usize; 5]) -> bool {
        for (required, capacity) in self.required.iter_mut().zip(capacities) {
            *required = (*required).max(capacity);
        }
        self.capacities()
            .into_iter()
            .zip(capacities)
            .all(|(available, required)| available >= required)
    }

    pub(crate) fn grow(&mut self, source_capacity: usize) {
        self.required[1] = self.required[1].max(source_capacity);
        let mut capacities = self.capacities();
        for (capacity, required) in capacities.iter_mut().zip(self.required) {
            grow_capacity(capacity, required);
        }
        grow_vec(&mut self.equipment, capacities[0]);
        grow_vec(&mut self.groups, capacities[1]);
        grow_vec(&mut self.requests, capacities[2]);
        grow_vec(&mut self.deliveries, capacities[3]);
        grow_vec(&mut self.produced, capacities[4]);
    }

    pub(crate) fn allocated_bytes(&self) -> usize {
        self.equipment.capacity() * size_of::<cequipment_variant_pool::DivisionRow>()
            + self.groups.capacity() * size_of::<carmy_upgrades_requests::Row>()
            + self.requests.capacity() * size_of::<army_upgrade_request_row::Row>()
            + self.deliveries.capacity() * size_of::<cupgrade_delivery::Row>()
            + self.produced.capacity() * size_of::<cupgrade_delivery::ProducedRow>()
    }

    pub(crate) fn prepare_parallel(
        &mut self,
        sources: &[DivisionSource],
        source_outcome: Outcome,
        capacities: [usize; 5],
    ) -> Result<(), &'static str> {
        self.clear();
        self.ready_for(capacities);
        let sources = match production::complete_source(sources, source_outcome) {
            Ok(sources) => sources,
            Err(reason) => {
                self.outcomes = [Outcome::Unavailable { reason }; 5];
                return Err(reason);
            }
        };
        self.grow(sources.len());
        Ok(())
    }

    pub(crate) fn take_equipment(
        &mut self,
        base: usize,
        sources: std::sync::Arc<[DivisionSource]>,
    ) -> DivisionEquipmentPart {
        DivisionEquipmentPart {
            base,
            sources,
            equipment: std::mem::take(&mut self.equipment),
            outcome: EMPTY,
            ticks: 0,
        }
    }

    pub(crate) fn restore_equipment(&mut self, part: Option<DivisionEquipmentPart>) -> u64 {
        let Some(part) = part else {
            self.outcomes[0] = Outcome::Unavailable {
                reason: "division equipment worker unavailable",
            };
            return 0;
        };
        self.equipment = part.equipment;
        self.outcomes[0] = part.outcome;
        part.ticks
    }

    pub(crate) fn capture_upgrades_only(
        &mut self,
        memory: &impl Memory,
        base: usize,
        sources: &[DivisionSource],
    ) -> u64 {
        let _upgrade_reads = read_accounting::table(TableId::ArmyUpgradeGroups);
        let started = qpc();
        let result = carmy_upgrades_status::walk(
            memory,
            base,
            sources,
            &mut self.groups,
            &mut self.requests,
            &mut self.deliveries,
            &mut self.produced,
        );
        self.outcomes[1..].copy_from_slice(&[
            result.groups,
            result.requests,
            result.deliveries,
            result.produced,
        ]);
        qpc().saturating_sub(started).max(0) as u64
    }

    pub(crate) fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        sources: &[DivisionSource],
        source_outcome: Outcome,
        capacities: [usize; 5],
    ) -> [u64; 5] {
        self.clear();
        self.ready_for(capacities);
        let sources = match production::complete_source(sources, source_outcome) {
            Ok(sources) => sources,
            Err(reason) => {
                self.outcomes = [Outcome::Unavailable { reason }; 5];
                return [0; 5];
            }
        };
        self.grow(sources.len());
        let equipment_reads = read_accounting::table(TableId::DivisionEquipment);
        let started = qpc();
        self.outcomes[0] =
            cequipment_variant_pool::walk_divisions(memory, base, sources, &mut self.equipment);
        let equipment_ticks = qpc().saturating_sub(started).max(0) as u64;
        drop(equipment_reads);
        let _upgrade_reads = read_accounting::table(TableId::ArmyUpgradeGroups);
        let started = qpc();
        let result = carmy_upgrades_status::walk(
            memory,
            base,
            sources,
            &mut self.groups,
            &mut self.requests,
            &mut self.deliveries,
            &mut self.produced,
        );
        self.outcomes[1..].copy_from_slice(&[
            result.groups,
            result.requests,
            result.deliveries,
            result.produced,
        ]);
        let upgrade_ticks = qpc().saturating_sub(started).max(0) as u64;
        [equipment_ticks, upgrade_ticks, 0, 0, 0]
    }

    pub(crate) fn install(&mut self, captured: &mut production::Captured) {
        install(
            &mut self.equipment,
            self.outcomes[0],
            &mut captured.division_equipment,
        );
        grow_vec(&mut captured.groups.rows, self.groups.len());
        install(&mut self.groups, self.outcomes[1], &mut captured.groups);
        install(&mut self.requests, self.outcomes[2], &mut captured.requests);
        install(
            &mut self.deliveries,
            self.outcomes[3],
            &mut captured.deliveries,
        );
        install(&mut self.produced, self.outcomes[4], &mut captured.produced);
        captured.divisions_raw_mode = false;
        self.clear();
    }
}

fn install<R>(rows: &mut Vec<R>, outcome: Outcome, captured: &mut CaptureRows<R>) {
    let capacity = captured.rows.len().max(outcome.len());
    std::mem::swap(rows, &mut captured.rows);
    captured.rows.truncate(capacity);
    captured.outcome = outcome;
}
