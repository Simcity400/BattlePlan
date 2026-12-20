use super::{AirLosses, Event, Result};
use crate::native::game::Snapshot;
use engine_air_history::{
    air_loss_sites::{FAMILY_BASES, selected_indices},
    cloop_history::{
        DAILY_WINDOW_CAPACITY,
        air_stats::{ENEMY_BUILDINGS_BOMBED, OUR_BUILDINGS_BOMBED},
    },
};
use engine_executable::native_values::air_history::WINDOW_SUM_LIMIT;
use replay_data::rows::{AirHistoryWindow, TableId, TableRows};
use std::collections::HashMap;

#[derive(Default)]
pub(in crate::native) struct LossOutput {
    previous: Option<Counters>,
    received: Option<AirLosses>,
}

#[derive(Default)]
struct Counters {
    windows: HashMap<(u32, u32), AirHistoryWindow>,
    totals: HashMap<(u32, u32, u32), Totals>,
}

#[derive(Default, PartialEq)]
struct Totals {
    families: [i64; FAMILY_BASES.len()],
    enemy_bombed: i64,
}

const _: () = assert!(FAMILY_BASES[0] as usize == OUR_BUILDINGS_BOMBED);

impl LossOutput {
    pub(in crate::native) fn observe(&mut self, mut batch: AirLosses) {
        if self.received.is_some() {
            batch.fail("multiple native air loss intervals before one snapshot");
        }
        self.received = Some(batch);
    }

    pub(in crate::native) fn assemble(
        &mut self,
        snapshot: &mut Snapshot,
        hour: i32,
        continuous: bool,
        sequence: &mut u64,
    ) {
        let previous = self.previous.take();
        let received = self.received.take();
        let current = Counters::read(snapshot);
        let result = if continuous {
            current
                .as_ref()
                .map_err(|&reason| reason)
                .and_then(|current| {
                    let previous =
                        previous.ok_or("previous native air loss counters unavailable")?;
                    let batch = received.ok_or("native air loss events were not observed")?;
                    previous.verify(current, batch, hour, sequence)
                })
        } else {
            Err(replay_data::events::PARTIAL_INTERVAL)
        };
        self.previous = current.ok();
        snapshot.record(TableId::AirLossEvents, result);
    }
}

impl Counters {
    fn read(snapshot: &Snapshot) -> Result<Self> {
        let rows = snapshot
            .tables
            .iter()
            .find_map(|rows| match rows {
                TableRows::AirNavalPatrolHistories(rows) => Some(rows),
                _ => None,
            })
            .ok_or("native air loss history unavailable")?;
        let mut counters = Self::default();
        for row in rows
            .iter()
            .filter(|row| row.level == 0 && !row.is_availability_witness())
        {
            if row.is_window() {
                let window = row.window.ok_or("native air loss window missing")?;
                if !window.complete
                    || window.capacity != DAILY_WINDOW_CAPACITY
                    || window.current >= window.capacity
                {
                    return Err("incomplete native air loss history");
                }
                counters.windows.insert((row.country, row.region), window);
                continue;
            }
            let values = row.channels()?;
            let totals = Totals {
                families: FAMILY_BASES.map(|index| values[index as usize]),
                enemy_bombed: values[ENEMY_BUILDINGS_BOMBED],
            };
            if totals
                .families
                .iter()
                .chain([&totals.enemy_bombed])
                .any(|value| value.unsigned_abs() >= WINDOW_SUM_LIMIT as u64)
            {
                return Err("native air loss counter is saturated");
            }
            if totals != Totals::default() {
                counters
                    .totals
                    .insert((row.country, row.region, row.index), totals);
            }
        }
        Ok(counters)
    }

    fn advance(&mut self, current: &Self) -> Result<()> {
        for (&(owner, region), old) in &self.windows {
            let new = current
                .windows
                .get(&(owner, region))
                .ok_or("native air loss history disappeared")?;
            if old.current == new.current && old.wrapped == new.wrapped {
                continue;
            }
            if (old.current + 1) % old.capacity != new.current
                || new.wrapped != (old.wrapped || new.current == 0)
            {
                return Err("native air loss history moved by more than one day");
            }
            self.totals.remove(&(owner, region, new.current));
        }
        Ok(())
    }

    fn apply(&mut self, event: &Event, hour: i32) -> Result<()> {
        let row = &event.row;
        if row.game_hour != hour {
            return Err("native air loss belongs to another hour");
        }
        let key = (event.owner_slot, row.region, row.daily_slot);
        let totals = self.totals.entry(key).or_default();
        for field in selected_indices(row.family_base, row.native_cause as i32)? {
            let counter = if field as usize == ENEMY_BUILDINGS_BOMBED {
                &mut totals.enemy_bombed
            } else if let Some(index) = FAMILY_BASES.iter().position(|&family| family == field) {
                &mut totals.families[index]
            } else {
                continue;
            };
            *counter = counter
                .checked_add(row.amount_raw)
                .ok_or("native air loss total overflow")?;
        }
        if *totals == Totals::default() {
            self.totals.remove(&key);
        }
        Ok(())
    }

    fn matches(mut self, current: &Self) -> bool {
        let mut balance = HashMap::<u32, i128>::new();
        for (&key, observed) in &current.totals {
            let expected = self.totals.remove(&key).unwrap_or_default();
            if observed.families[1..] != expected.families[1..] {
                return false;
            }
            let own = i128::from(observed.families[0]) - i128::from(expected.families[0]);
            let enemy = i128::from(observed.enemy_bombed) - i128::from(expected.enemy_bombed);
            if own < 0 || enemy < 0 {
                return false;
            }
            if own != enemy {
                let (_, region, _) = key;
                *balance.entry(region).or_default() += own - enemy;
            }
        }
        self.totals.is_empty() && balance.values().all(|&amount| amount == 0)
    }

    fn verify(
        mut self,
        current: &Self,
        batch: AirLosses,
        hour: i32,
        sequence: &mut u64,
    ) -> Result<TableRows> {
        if let Some(reason) = batch.failure {
            return Err(reason);
        }
        if batch.pending.is_some() {
            return Err("unclosed native air loss counter update");
        }
        self.advance(current)?;
        for event in &batch.events {
            self.apply(event, hour)?;
        }
        if !self.matches(current) {
            return Err("native air losses do not match the daily history");
        }
        let end = sequence
            .checked_add(batch.events.len() as u64)
            .ok_or("native air loss event id overflow")?;
        let mut rows = Vec::with_capacity(batch.events.len());
        for (id, mut event) in (*sequence..end).zip(batch.events) {
            event.row.id = id;
            rows.push(event.row);
        }
        *sequence = end;
        Ok(TableRows::AirLossEvents(rows))
    }
}
