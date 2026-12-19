use super::{
    BUILDING, Body, BuildingDamage, Game, Locations, OWNER, Result, cgame_state, health, value,
};
use crate::native::game::Snapshot;
use engine_native::{cbuilding, cprovince::buildings};
use engine_production::cbuilding_production_line as line;
use replay_data::rows::{NuclearStrikePart, TableId, TableRows};
use std::collections::HashMap;

type Key = (bool, u32, u32);

#[derive(Default)]
pub(super) struct HealthChanges {
    pending: Option<BuildingHealth>,
    deltas: Vec<(Key, i64)>,
}

struct BuildingHealth {
    building: usize,
    owner: usize,
    key: Key,
    missing: i64,
}

impl BuildingHealth {
    fn deficit(body: &Body) -> Result<i64> {
        let level = body.field::<i16>(cbuilding::LEVEL)?;
        Ok(i64::from(level) * cbuilding::PARTIAL_HEALTH_PER_LEVEL - value(body)?)
    }

    fn repair(game: &Game, state: usize, line: usize) -> Result<Option<Self>> {
        if game.field::<i32>(line, line::REPAIR_LEVELS_REMAINING)? <= 0 {
            return Ok(None);
        }
        Self::read(game, state, game.pointer(line, line::BUILDING)?).map(Some)
    }

    fn read(game: &Game, state: usize, building: usize) -> Result<Self> {
        let body = Body::read(game, building)?;
        if body.pointer(0)? != game.site(BUILDING)? {
            return Err("native building health target type mismatch");
        }
        let locations = Locations {
            states: game.array(state, cgame_state::STATES, 8)?,
            provinces: game.array(state, cgame_state::PROVINCES, 8)?,
        };
        let owner = body.pointer(OWNER)?;
        let (identity, _) = locations.target(game, owner)?;
        let province = identity.flags & buildings::PROVINCE_FLAG != 0;
        Ok(Self {
            building,
            owner,
            key: (province, identity.location, body.field(cbuilding::TYPE_ID)?),
            missing: Self::deficit(&body)?,
        })
    }

    fn restored(&self, game: &Game) -> Result<i64> {
        let body = Body::read(game, self.building)?;
        if body.pointer(0)? != game.site(BUILDING)?
            || body.pointer(OWNER)? != self.owner
            || body.field::<u32>(cbuilding::TYPE_ID)? != self.key.2
        {
            return Err("native repair target changed");
        }
        self.missing
            .checked_sub(Self::deficit(&body)?)
            .filter(|&amount| amount >= 0)
            .ok_or("unexpected building damage during repair")
    }
}

impl BuildingDamage {
    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn scorch(
        &mut self,
        game: &Game,
        state: usize,
        building: usize,
        damage: i64,
    ) {
        if damage == 0 {
            return;
        }
        match BuildingHealth::read(game, state, building) {
            Ok(target) if (1..=target.missing).contains(&damage) => {
                self.changes.deltas.push((target.key, damage));
            }
            Ok(_) => self.fail("native scorch exceeds the building's damage"),
            Err(reason) => self.fail(reason),
        }
    }

    pub(in crate::native) fn repair_start(&mut self, game: &Game, line: usize, state: usize) {
        if self.changes.pending.is_some() {
            self.fail("nested native repair line");
        }
        if self.failure.is_none() {
            match BuildingHealth::repair(game, state, line) {
                Ok(repair) => self.changes.pending = repair,
                Err(reason) => self.fail(reason),
            }
        }
    }

    pub(in crate::native) fn repair_finish(&mut self, game: &Game) {
        if let Some(repair) = self.changes.pending.take() {
            match repair.restored(game) {
                Ok(0) => {}
                Ok(amount) => self.changes.deltas.push((repair.key, -amount)),
                Err(reason) => self.fail(reason),
            }
        }
    }
}

#[derive(Default)]
pub(in crate::native) struct DamageOutput {
    previous: Option<Damage>,
    received: BuildingDamage,
    ended: Option<i32>,
}

#[derive(Default)]
struct Damage {
    damaged: HashMap<Key, i64>,
}

impl DamageOutput {
    pub(in crate::native) fn observe(&mut self, hour: i32, at_entry: bool, batch: BuildingDamage) {
        if !at_entry && self.ended.replace(hour).is_some() {
            self.received.fail("multiple native building damage intervals before one snapshot");
        }
        if batch.pending.is_some() || batch.changes.pending.is_some() {
            self.received.fail("unclosed native building damage call");
        }
        self.received.failure = self.received.failure.or(batch.failure);
        self.received.events.extend(batch.events);
        self.received.changes.deltas.extend(batch.changes.deltas);
    }

    pub(in crate::native) fn assemble(
        &mut self,
        snapshot: &mut Snapshot,
        hour: i32,
        continuous: bool,
        sequence: &mut u64,
    ) {
        let previous = self.previous.take();
        let batch = std::mem::take(&mut self.received);
        let ended = self.ended.take();
        let current = Damage::read(snapshot);
        let result = if continuous {
            current
                .as_ref()
                .map_err(|&reason| reason)
                .and_then(|current| {
                    let mut previous =
                        previous.ok_or("previous native building health unavailable")?;
                    if ended != Some(hour) {
                        return Err("native building damage events were not observed for this hour");
                    }
                    previous.strikes(snapshot, hour)?;
                    previous.verify(current, batch, hour, sequence)
                })
        } else {
            Err(replay_data::events::PARTIAL_INTERVAL)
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

    fn strikes(&mut self, snapshot: &Snapshot, hour: i32) -> Result<()> {
        for table in &snapshot.tables {
            let TableRows::NuclearStrikes(rows) = table else {
                continue;
            };
            for row in rows {
                if row.hour != hour || !row.complete(NuclearStrikePart::Buildings) {
                    return Err("native nuclear building damage incomplete or outside the hour");
                }
                for loss in &row.buildings {
                    self.apply(
                        loss.state,
                        loss.province,
                        loss.building_type,
                        loss.amount_raw,
                    )?;
                }
            }
        }
        Ok(())
    }

    fn apply(
        &mut self,
        state: u32,
        province: Option<u32>,
        building: u32,
        amount: i64,
    ) -> Result<()> {
        let key = (province.is_some(), province.unwrap_or(state), building);
        self.adjust(key, amount)
    }

    fn adjust(&mut self, key: Key, amount: i64) -> Result<()> {
        let missing = self.damaged.entry(key).or_default();
        *missing = missing
            .checked_add(amount)
            .filter(|&value| value >= 0)
            .ok_or("invalid native building damage total")?;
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
        for event in &batch.events {
            if event.game_hour != hour && event.game_hour.checked_add(1) != Some(hour) {
                return Err("native building damage belongs to another hour");
            }
            self.apply(
                event.state,
                event.province,
                event.building_type,
                event.amount_raw,
            )?;
        }
        for (key, amount) in batch.changes.deltas {
            self.adjust(key, amount)?;
        }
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
