use super::{LandResults, Result, combat};
use replay_data::rows::{LandEventCoverageRow, TableId, TableRows};
use replay_frame::frame::{FrameInput, READ_TIME_NOT_RECORDED, TableInput, TableView};
use std::collections::HashSet;

#[derive(Default)]
pub(in crate::native) struct Output {
    batch: Option<LandResults>,
    previous: Option<Census>,
    sequence: u64,
    epoch: u64,
}

struct Census {
    battles: HashSet<u64>,
    land_counter: u32,
    shared_counter: u32,
    unit_counter: Option<i32>,
    divisions: Option<Vec<u64>>,
}

fn sampled(frame: &FrameInput, table: TableId) -> Option<&TableRows> {
    match &frame.tables[table.index()] {
        TableInput::Sampled(TableView::Complete(rows)) => Some(rows),
        _ => None,
    }
}

impl Census {
    fn read(frame: &FrameInput) -> Option<Self> {
        let TableRows::Clock(clock) = sampled(frame, TableId::Clock)? else {
            return None;
        };
        let clock = clock.first()?;
        let TableRows::LandCombats(battles) = sampled(frame, TableId::LandCombats)? else {
            return None;
        };
        let divisions = match sampled(frame, TableId::Divisions) {
            Some(TableRows::Divisions(rows)) => Some(rows.iter().map(|row| row.id).collect()),
            _ => None,
        };
        Some(Self {
            battles: battles.iter().map(|row| row.id).collect(),
            land_counter: clock.land_combat_id? as u32,
            shared_counter: clock.debug_current_ref_id?,
            unit_counter: clock.unit,
            divisions,
        })
    }

    fn unchanged_divisions(&self, previous: &Self) -> bool {
        self.unit_counter.is_some()
            && self.unit_counter == previous.unit_counter
            && self.divisions.is_some()
            && self.divisions == previous.divisions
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
        // Ordinary combat handles use a dedicated incrementing counter. Check
        // all new handles, including battles opened and closed in the same hour.
        let expected = self.land_counter.wrapping_sub(previous.land_counter);
        let mut ordinary = 0;
        let mut borders = 0;
        for &handle in accounted.difference(&previous.battles) {
            if handle as u32 == combat::TYPE_WORD {
                let delta = ((handle >> 32) as u32).wrapping_sub(previous.land_counter);
                if delta == 0 || delta > expected {
                    return Err("native land combat identity outside the allocation interval");
                }
                ordinary += 1;
            } else {
                borders += 1;
            }
        }
        if ordinary != expected {
            return Err("native land combat allocation missing from roster and finalizers");
        }
        // Border wars use the shared reference allocator. Unexplained allocations
        // can include an entire scripted border war between the two samples.
        if borders != self.shared_counter.wrapping_sub(previous.shared_counter) {
            return Err("native border combat allocation interval incomplete");
        }
        Ok(())
    }
}

impl Output {
    pub(in crate::native) fn observe(&mut self, mut batch: LandResults) {
        if self.batch.is_some() {
            batch.fail("multiple native land result updates in one interval");
        }
        self.batch = Some(batch);
    }

    fn interval(&mut self, hour: i32, previous: &Census, current: &Census) -> Result<[TableRows; 2]> {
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
        let mut sequence = self.sequence;
        for row in &mut batch.results {
            sequence = sequence.checked_add(1).ok_or("native land result sequence overflow")?;
            row.id = sequence;
        }
        self.sequence = sequence;
        batch.observers.sort_unstable_by_key(|row| (row.combat, row.ordinal));
        Ok([
            TableRows::LandCombatResults(batch.results),
            TableRows::LandCombatResultObservers(batch.observers),
        ])
    }

    pub(in crate::native) fn assemble(&mut self, frame: &mut FrameInput, active: bool, follows: bool) {
        let current = Census::read(frame);
        let previous = self.previous.take();
        let observed = previous.as_ref().zip(current.as_ref()).filter(|_| active && follows);
        let unchanged = observed.is_some_and(|(old, new)| new.unchanged_divisions(old));
        let interval = match observed {
            Some((old, new)) => self.interval(frame.hour, old, new),
            None => {
                self.batch = None;
                Err("native land results first or discontinuous interval")
            }
        };
        self.previous = current;
        let complete = interval.is_ok() && unchanged;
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
            lost_events: 0,
        };
        record(
            TableId::LandEventCoverage,
            TableView::Complete(TableRows::LandEventCoverage(vec![coverage])),
        );
        let destroyed = if unchanged {
            TableView::Complete(TableRows::DestroyedDivisions(Vec::new()))
        } else {
            TableView::Unavailable {
                reason: "native division destruction interval unobserved".into(),
            }
        };
        record(TableId::DestroyedDivisions, destroyed);
        match interval {
            Ok(rows) => {
                for table in rows {
                    record(table.table(), TableView::Complete(table));
                }
            }
            Err(reason) => {
                for id in [TableId::LandCombatResults, TableId::LandCombatResultObservers] {
                    record(id, TableView::Unavailable { reason: reason.into() });
                }
            }
        }
    }
}
