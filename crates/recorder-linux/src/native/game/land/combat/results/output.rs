use super::{LandResults, Result, combat};
use engine_land_inputs::{land_edges::DamagePool, land_events::UNKNOWN_INTERVAL};
use replay_data::rows::{
    DestroyedDivisionsRow, DivisionEquipmentDeletionRow, EquipmentDestructionCause,
    LandEventCoverageRow, TableId, TableRows,
};
use replay_frame::frame::FrameInput;
use std::collections::HashSet;

#[derive(Default)]
pub(in crate::native) struct Output {
    batch: Option<LandResults>,
    pub(in crate::native) engagements: super::super::engagements::Output,
    previous: Option<Census>,
    sequence: u64,
    edge_sequence: u64,
    destruction_sequence: u64,
    damage: DamagePool,
    epoch: u64,
    lost: u64,
}

pub(super) struct Census {
    pub(super) battles: HashSet<u64>,
    pub(super) participants: HashSet<(u64, u64, u8)>,
    land_counter: u32,
    divisions: Option<Vec<u64>>,
}

struct Interval {
    rows: [TableRows; 2],
    edges: Result<TableRows>,
    damage: Result<TableRows>,
}

impl Census {
    fn read(frame: &FrameInput) -> Option<Self> {
        let TableRows::Clock(clock) = frame.sampled_rows(TableId::Clock)? else {
            return None;
        };
        let clock = clock.first()?;
        let TableRows::LandCombats(battles) = frame.sampled_rows(TableId::LandCombats)? else {
            return None;
        };
        let divisions = match frame.sampled_rows(TableId::Divisions) {
            Some(TableRows::Divisions(rows)) => Some(
                rows.iter()
                    .filter(|row| row.reveal_skip == 0)
                    .map(|row| row.id)
                    .collect(),
            ),
            _ => None,
        };
        let mut participants = HashSet::new();
        for battle in battles {
            participants.extend(battle.attackers.iter().map(|&id| (battle.id, id, 0)));
            participants.extend(battle.defenders.iter().map(|&id| (battle.id, id, 1)));
        }
        Some(Self {
            battles: battles.iter().map(|row| row.id).collect(),
            participants,
            land_counter: clock.land_combat_id? as u32,
            divisions,
        })
    }

    fn validate_divisions(
        &self,
        previous: &Self,
        retirements: &[DivisionEquipmentDeletionRow],
        destroyed: &[DestroyedDivisionsRow],
    ) -> Result<()> {
        let (Some(old), Some(new)) = (&previous.divisions, &self.divisions) else {
            return Err("native division census unavailable");
        };
        let mut survivors = new.iter().copied().peekable();
        for &id in old {
            while survivors.next_if(|&current| current < id).is_some() {}
            if survivors.next_if_eq(&id).is_none()
                && retirements
                    .binary_search_by_key(&id, |row| row.division_handle)
                    .is_err()
            {
                return Err("native division disappeared without a retirement witness");
            }
        }
        let mut deaths: HashSet<_> = destroyed
            .iter()
            .map(|row| (row.division, row.destination.is_some()))
            .collect();
        if deaths.len() != destroyed.len() {
            return Err("duplicate native division destruction");
        }
        for row in retirements {
            if !row.disposition.is_temporary_transfer()
                && new.binary_search(&row.division_handle).is_ok()
            {
                return Err("retired native division still in the roster");
            }
            let overrun = match row.cause {
                Some(EquipmentDestructionCause::DivisionDestroyed) => false,
                Some(EquipmentDestructionCause::DivisionOverrun) => true,
                _ => continue,
            };
            if !deaths.remove(&(row.division_handle, overrun)) {
                return Err("native combat retirement without a matching destruction");
            }
        }
        if !deaths.is_empty() {
            return Err("native division destruction without a matching retirement");
        }
        Ok(())
    }

    fn validate(
        &self,
        previous: &Self,
        batch: &LandResults,
        coverage: &LandEventCoverageRow,
    ) -> Result<()> {
        let mut accounted = self.battles.clone();
        for row in &batch.results {
            if !coverage.contains_hour(row.end_hour) || !accounted.insert(row.combat) {
                return Err("native land finalizer outside the hour or duplicated");
            }
        }
        if !previous.battles.is_subset(&accounted) {
            return Err("native land combat ended outside the observed finalizers");
        }
        let expected = self.land_counter.wrapping_sub(previous.land_counter);
        let mut ordinary = 0;
        for &handle in accounted.difference(&previous.battles) {
            let serial = (handle >> 32) as u32;
            if handle as u32 == combat::TYPE_WORD {
                let delta = serial.wrapping_sub(previous.land_counter);
                if delta == 0 || delta > expected {
                    return Err("native land combat identity outside the allocation interval");
                }
                ordinary += 1;
            }
        }
        if ordinary != expected {
            return Err("native land combat allocation missing from roster and finalizers");
        }
        if batch.history_hour != Some(coverage.to_hour) {
            return Err("native combat history does not cover this interval");
        }
        Ok(())
    }
}

impl Output {
    pub(in crate::native) fn observe(&mut self, mut batch: LandResults) {
        if self.batch.is_some() {
            batch.fail("multiple native land result updates in one interval");
        }
        self.lost = self.lost.saturating_add(batch.lost);
        self.batch = Some(batch);
    }

    fn destructions(
        &mut self,
        frame: &FrameInput,
        observed: Option<(&Census, &Census)>,
        coverage: &LandEventCoverageRow,
    ) -> Result<TableRows> {
        let (previous, current) = observed.ok_or(UNKNOWN_INTERVAL)?;
        let batch = self
            .batch
            .as_mut()
            .ok_or("native division destruction observer missing")?;
        if let Some(reason) = batch.wipe_failure {
            return Err(reason);
        }
        let Some(TableRows::DivisionEquipmentDeletions(retirements)) =
            frame.sampled_rows(TableId::DivisionEquipmentDeletions)
        else {
            return Err("native division retirement observation unavailable");
        };
        current.validate_divisions(previous, retirements, &batch.destroyed)?;
        let mut sequence = self.destruction_sequence;
        for row in &mut batch.destroyed {
            if !coverage.contains_hour(row.hour) {
                return Err("native division destruction outside the hour");
            }
            sequence = sequence
                .checked_add(1)
                .ok_or("native division destruction sequence overflow")?;
            row.id = sequence;
        }
        self.destruction_sequence = sequence;
        Ok(TableRows::DestroyedDivisions(std::mem::take(
            &mut batch.destroyed,
        )))
    }

    fn interval(
        &mut self,
        coverage: &LandEventCoverageRow,
        previous: &Census,
        current: &Census,
    ) -> Result<Interval> {
        let mut batch = self
            .batch
            .take()
            .ok_or("native land result interval was not observed")?;
        if let Some(reason) = batch.failure {
            return Err(reason);
        }
        if batch.state == 0 || batch.pending() {
            return Err("native land finalizer observation incomplete");
        }
        current.validate(previous, &batch, coverage)?;
        self.engagements.check_land(
            &previous.participants,
            &current.participants,
            &batch.results,
        );
        let mut sequence = self.sequence;
        for row in &mut batch.results {
            sequence = sequence
                .checked_add(1)
                .ok_or("native land result sequence overflow")?;
            row.id = sequence;
        }
        self.sequence = sequence;
        batch
            .observers
            .sort_unstable_by_key(|row| (row.combat, row.ordinal));
        let edges = batch.edges.finish(
            previous,
            current,
            &batch.results,
            coverage,
            &mut self.edge_sequence,
        );
        let damage = match &edges {
            Ok(rows) => batch
                .hits
                .finish(rows, &mut self.damage)
                .map(TableRows::LandDivisionDamage),
            Err(reason) => Err(*reason),
        };
        let edges = edges.map(|mut rows| {
            rows.sort_unstable_by_key(|row| (row.combat, row.id));
            TableRows::LandCombatEdges(rows)
        });
        Ok(Interval {
            rows: [
                TableRows::LandCombatResults(batch.results),
                TableRows::LandCombatResultObservers(batch.observers),
            ],
            edges,
            damage,
        })
    }

    pub(in crate::native) fn assemble(
        &mut self,
        frame: &mut FrameInput,
        active: bool,
        follows: bool,
    ) {
        let current = Census::read(frame);
        let previous = self.previous.take();
        let observed = previous
            .as_ref()
            .zip(current.as_ref())
            .filter(|_| active && follows);
        let mut coverage = LandEventCoverageRow {
            from_hour: if follows {
                frame.hour.saturating_sub(1)
            } else {
                frame.hour
            },
            to_hour: frame.hour,
            lost_events: self.lost,
            ..Default::default()
        };
        let destroyed = self.destructions(frame, observed, &coverage);
        let accounted = destroyed.is_ok();
        let interval = match observed {
            Some((old, new)) => self.interval(&coverage, old, new),
            None => {
                self.batch = None;
                Err(UNKNOWN_INTERVAL)
            }
        };
        self.previous = current;
        coverage.complete = interval.is_ok() && accounted;
        if !coverage.complete {
            self.epoch = self.epoch.saturating_add(1);
        }
        coverage.epoch = self.epoch;
        frame.record_read(
            TableId::LandEventCoverage,
            Ok(TableRows::LandEventCoverage(vec![coverage])),
        );
        let (edges, damage) = match interval {
            Ok(interval) => {
                for table in interval.rows {
                    frame.record_read(table.table(), Ok(table));
                }
                (interval.edges, interval.damage)
            }
            Err(reason) => {
                for id in [
                    TableId::LandCombatResults,
                    TableId::LandCombatResultObservers,
                ] {
                    frame.record_read(id, Err(reason));
                }
                (Err(reason), Err(reason))
            }
        };
        if damage.is_err() {
            self.damage = DamagePool::new();
        }
        for (id, result) in [
            (TableId::DestroyedDivisions, destroyed),
            (TableId::LandCombatEdges, edges),
            (TableId::LandDivisionDamage, damage),
        ] {
            frame.record_read(id, result);
        }
    }
}
