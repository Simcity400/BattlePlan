use super::{LandResults, Result, combat};
use engine_land_inputs::{land_edges::DamagePool, land_events::UNKNOWN_INTERVAL};
use engine_native::cship;
use replay_data::rows::{
    DestroyedDivisionsRow, DivisionEquipmentDeletionRow, EquipmentDestructionCause,
    LandEventCoverageRow, TableId, TableRows,
};
use replay_frame::frame::{FrameInput, READ_TIME_NOT_RECORDED, TableInput, TableView};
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
    unit_counter: Option<i32>,
    divisions: Option<Vec<Division>>,
}

struct Interval {
    rows: [TableRows; 2],
    edges: Result<TableRows>,
    damage: Result<TableRows>,
}

#[derive(PartialEq)]
struct Division {
    id: u64,
    roster_owner: u32,
    logical_owner: u32,
    expeditionary_owner: u32,
}

fn new_units(frame: &FrameInput, previous: i32, current: i32) -> Option<HashSet<u64>> {
    let first = u32::try_from(previous).ok()?;
    let end = u32::try_from(current).ok()?;
    let issued = end.checked_sub(first)?;
    let mut seen = HashSet::new();
    if issued == 0 {
        return Some(seen);
    }
    let mut observe = |id: u64| {
        if id as u32 == cship::HANDLE_TYPE && (first..end).contains(&((id >> 32) as u32)) {
            seen.insert(id);
        }
    };
    if let Some(TableRows::Divisions(rows)) = frame.sampled_rows(TableId::Divisions) {
        rows.iter().for_each(|row| observe(row.id));
    }
    if let Some(TableRows::Ships(rows)) = frame.sampled_rows(TableId::Ships) {
        rows.iter().for_each(|row| observe(row.id));
    }
    if let Some(TableRows::TaskForces(rows)) = frame.sampled_rows(TableId::TaskForces) {
        rows.iter().for_each(|row| observe(row.id));
    }
    if let Some(TableRows::RailwayGunCounterInputs(rows)) =
        frame.sampled_rows(TableId::RailwayGunCounterInputs)
    {
        rows.iter().for_each(|row| observe(row.gun));
    }
    (seen.len() == issued as usize).then_some(seen)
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
                    .map(|row| Division {
                        id: row.id,
                        roster_owner: row.roster_owner,
                        logical_owner: row.logical_owner,
                        expeditionary_owner: row.expeditionary_owner,
                    })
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
            unit_counter: clock.unit,
            divisions,
        })
    }

    fn accounted_divisions(
        &self,
        previous: &Self,
        frame: &FrameInput,
        retirements: &[DivisionEquipmentDeletionRow],
        destroyed: &[DestroyedDivisionsRow],
    ) -> bool {
        let (Some(old), Some(new)) = (&previous.divisions, &self.divisions) else {
            return false;
        };
        let Some(minted) = previous
            .unit_counter
            .zip(self.unit_counter)
            .and_then(|(first, end)| new_units(frame, first, end))
        else {
            return false;
        };
        let mut deaths: HashSet<_> = destroyed
            .iter()
            .map(|row| (row.division, row.owner, row.destination.is_some()))
            .collect();
        let mut survivors = new.iter().filter(|division| !minted.contains(&division.id));
        let mut retired = retirements.iter().peekable();
        for division in old {
            if let Some(row) = retired.next_if(|row| row.division_handle == division.id) {
                let owner = if division.expeditionary_owner as i32 > 0 {
                    division.expeditionary_owner
                } else {
                    division.roster_owner
                };
                if row.country != owner || row.expeditionary_owner != division.expeditionary_owner {
                    return false;
                }
                if let Some(
                    cause @ (EquipmentDestructionCause::DivisionDestroyed
                    | EquipmentDestructionCause::DivisionOverrun),
                ) = row.cause
                {
                    let overrun = cause == EquipmentDestructionCause::DivisionOverrun;
                    if !deaths.remove(&(division.id, division.logical_owner, overrun)) {
                        return false;
                    }
                }
            } else if survivors.next() != Some(division) {
                return false;
            }
        }
        survivors.next().is_none() && retired.next().is_none() && deaths.is_empty()
    }

    fn validate(&self, previous: &Self, batch: &LandResults, hour: i32) -> Result<()> {
        let mut accounted = self.battles.clone();
        for row in &batch.results {
            if row.end_hour != hour || !accounted.insert(row.combat) {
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
        if batch.history_hour != Some(hour) {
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
        retirements: &[DivisionEquipmentDeletionRow],
    ) -> Result<TableRows> {
        let (previous, current) = observed.ok_or(UNKNOWN_INTERVAL)?;
        let batch = self
            .batch
            .as_mut()
            .ok_or("native division destruction observer missing")?;
        if let Some(reason) = batch.wipe_failure {
            return Err(reason);
        }
        if !current.accounted_divisions(previous, frame, retirements, &batch.destroyed) {
            return Err("native division destruction roster differs from observed retirements");
        }
        let mut sequence = self.destruction_sequence;
        for row in &mut batch.destroyed {
            if row.hour != frame.hour {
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

    fn interval(&mut self, hour: i32, previous: &Census, current: &Census) -> Result<Interval> {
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
        current.validate(previous, &batch, hour)?;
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
            hour,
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
        retirements: &[DivisionEquipmentDeletionRow],
    ) -> bool {
        let current = Census::read(frame);
        let previous = self.previous.take();
        let observed = previous
            .as_ref()
            .zip(current.as_ref())
            .filter(|_| active && follows);
        let destroyed = self.destructions(frame, observed, retirements);
        let accounted = destroyed.is_ok();
        let interval = match observed {
            Some((old, new)) => self.interval(frame.hour, old, new),
            None => {
                self.batch = None;
                Err(UNKNOWN_INTERVAL)
            }
        };
        self.previous = current;
        let complete = interval.is_ok() && accounted;
        if !complete {
            self.epoch = self.epoch.saturating_add(1);
        }
        let mut record = |id: TableId, view| {
            frame.tables[id.index()] = TableInput::Sampled(view);
            frame.metrics.table_ns[id.index()] = READ_TIME_NOT_RECORDED;
        };
        let coverage = LandEventCoverageRow {
            id: 0,
            epoch: self.epoch,
            from_hour: if follows {
                frame.hour.saturating_sub(1)
            } else {
                frame.hour
            },
            to_hour: frame.hour,
            complete,
            lost_events: self.lost,
        };
        record(
            TableId::LandEventCoverage,
            TableView::Complete(TableRows::LandEventCoverage(vec![coverage])),
        );
        let (edges, damage) = match interval {
            Ok(interval) => {
                for table in interval.rows {
                    record(table.table(), TableView::Complete(table));
                }
                (interval.edges, interval.damage)
            }
            Err(reason) => {
                for id in [
                    TableId::LandCombatResults,
                    TableId::LandCombatResultObservers,
                ] {
                    record(
                        id,
                        TableView::Unavailable {
                            reason: reason.into(),
                        },
                    );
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
            match result {
                Ok(rows) => record(id, TableView::Complete(rows)),
                Err(reason) => record(
                    id,
                    TableView::Unavailable {
                        reason: reason.into(),
                    },
                ),
            }
        }
        accounted
    }
}
