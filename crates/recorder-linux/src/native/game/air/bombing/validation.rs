use super::{BuildingDamage, Result, health};
use crate::native::game::Snapshot;
use engine_native::cbuilding;
use replay_data::rows::{BuildingBombingDamageRow, TableId, TableRows};
use std::collections::HashMap;

#[derive(Default)]
pub(in crate::native) struct DamageOutput {
    previous: Option<Damage>,
    received: Option<BuildingDamage>,
}

#[derive(Default)]
struct Damage {
    // Total health missing, independent of newly constructed healthy levels.
    damaged: HashMap<(bool, u32, u32), i64>,
}

impl DamageOutput {
    pub(in crate::native) fn observe(&mut self, mut batch: BuildingDamage) {
        if self.received.is_some() {
            batch.fail("multiple native building damage intervals before one snapshot");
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
        let current = Damage::read(snapshot);
        let result = if continuous {
            current
                .as_ref()
                .map_err(|&reason| reason)
                .and_then(|current| {
                    let previous = previous.ok_or("previous native building health unavailable")?;
                    let batch =
                        received.ok_or("native building damage events were not observed")?;
                    previous.verify(current, batch, hour, sequence)
                })
        } else {
            Err("event ledger first/branch/recovery interval is partial")
        };
        self.previous = current.ok();
        snapshot.record(TableId::BuildingBombingDamage, result);
    }
}

impl Damage {
    fn read(snapshot: &Snapshot) -> Result<Self> {
        let mut damage = Self::default();
        let mut states = false;
        let mut provinces = false;
        for table in &snapshot.tables {
            let (province, rows) = match table {
                TableRows::StateBuildings(rows) => {
                    states = true;
                    (false, rows)
                }
                TableRows::ProvinceBuildings(rows) => {
                    provinces = true;
                    (true, rows)
                }
                _ => continue,
            };
            for row in rows {
                let value = health(row.level, row.healthy_level, row.partial_health)?;
                let missing = i64::from(row.level) * cbuilding::PARTIAL_HEALTH_PER_LEVEL - value;
                if missing != 0 {
                    damage
                        .damaged
                        .insert((province, row.location, row.building_type), missing);
                }
            }
        }
        if !states || !provinces {
            return Err("native province or state building roster unavailable");
        }
        Ok(damage)
    }

    fn apply(&mut self, event: &BuildingBombingDamageRow, hour: i32) -> Result<()> {
        if event.game_hour != hour {
            return Err("native building damage belongs to another hour");
        }
        let key = (
            event.province.is_some(),
            event.province.unwrap_or(event.state),
            event.building_type,
        );
        let missing = self.damaged.entry(key).or_default();
        *missing = missing
            .checked_add(event.amount_raw)
            .ok_or("native building damage total overflow")?;
        if *missing == 0 {
            self.damaged.remove(&key);
        }
        Ok(())
    }

    fn verify(
        mut self,
        current: &Self,
        mut batch: BuildingDamage,
        hour: i32,
        sequence: &mut u64,
    ) -> Result<TableRows> {
        if let Some(reason) = batch.failure {
            return Err(reason);
        }
        if batch.pending.is_some() {
            return Err("unclosed native building damage call");
        }
        for event in &batch.events {
            self.apply(event, hour)?;
        }
        // Scripted damage can run outside combat. Do not assign unexplained
        // changes in health to a particular strike or attacking country.
        if current.damaged != self.damaged {
            return Err("native damage events do not match building health");
        }
        let end = sequence
            .checked_add(batch.events.len() as u64)
            .ok_or("native damage event id overflow")?;
        for (id, event) in (*sequence..end).zip(&mut batch.events) {
            event.id = id;
        }
        *sequence = end;
        Ok(TableRows::BuildingBombingDamage(batch.events))
    }
}
