use super::{
    Gun, Observation, OwnerTransportSpeedRow, Result, Row, Rva, STRATEGIC_REGION, Value, World,
    carmy, cbuilding, cgame_state, cunit, definition, info, rail,
};
use engine_railways::rail_neighbor as edge;
use game_base::{fixed5::SCALE, movement::unit::eta_ratio, railways::level_efficiency};
use replay_data::rows::{FreshRailwayCounterEta, PacketHour, RailwayGunEtaOperands};

const VARIANT: usize = 0x334;
const SUPPLY_CAPACITY: usize = 0x400;
const SUPPLY_REMAINING: usize = 0x410;
const RAIL_MAX: (Rva, Rva) = (Rva(0x45b1498), Rva(0x4460120));
const LAND_SCALE: (Rva, Rva) = (Rva(0x45b09b8), Rva(0x445dbb8));
const NAVAL_SCALE: (Rva, Rva) = (Rva(0x45b2ee8), Rva(0x44657f8));
const SUPPLY_PENALTY: (Rva, Rva) = (Rva(0x45b4498), Rva(0x4469e30));
const MAXIMUM_LEVEL: (Rva, Rva) = (Rva(0x45b4908), Rva(0x446abc0));

impl World<'_> {
    fn scale(&self, value: i64, (amount, registration): (Rva, Rva)) -> Result<i64> {
        let factor = self
            .game
            .scalar_define(amount, registration)
            .ok_or("native railway speed define mismatch")?;
        Ok(value.wrapping_mul(factor) / SCALE)
    }

    fn supply_factor(&self, body: &Gun) -> Result<i64> {
        if body.field::<u8>(cunit::EXILED)? != 0 {
            return Ok(SCALE);
        }
        let capacity = body.field::<i64>(SUPPLY_CAPACITY)?;
        let supplied = if capacity > 0 {
            eta_ratio(body.field(SUPPLY_REMAINING)?, capacity)?.clamp(0, SCALE)
        } else {
            0
        };
        if supplied == SCALE {
            return Ok(SCALE);
        }
        Ok(SCALE.wrapping_add(self.scale(SCALE - supplied, SUPPLY_PENALTY)?))
    }

    pub(super) fn fresh(&self, body: &Gun, naval: bool) -> FreshRailwayCounterEta {
        let mut fresh = FreshRailwayCounterEta {
            sample_hour: PacketHour::Host,
            orders_group: body
                .pointer(carmy::ORDERS_GROUP)
                .and_then(|pointer| self.group(pointer))
                .ok(),
            ..Default::default()
        };
        if !naval {
            fresh.maximum_speed = body
                .field(VARIANT)
                .and_then(|handle| self.game.railway_maximum_speed(self.state, handle))
                .ok();
            fresh.land_supply_factor = self.supply_factor(body).ok();
        }
        fresh
    }

    fn rail_percentage(&self, gun: &Observation, next: u32) -> Result<i64> {
        let game = self.game;
        let Some(level) = gun.row.railway_building_level else {
            return Ok(0);
        };
        if game.field::<i32>(gun.rail, info::COOLDOWN_TICKS)? > 0 {
            return Ok(0);
        }
        let pairs = game.array(gun.rail, info::NEIGHBOR_PAIRS, edge::STRIDE)?;
        for index in 0..pairs.count {
            let pointer = pairs
                .element(index, edge::STRIDE)
                .ok_or("native railway edge missing")?;
            if game.field::<u32>(pointer, edge::PROVINCE_ID)? != next {
                continue;
            }
            let edge_level = game.field::<i32>(pointer, edge::LEVEL)?;
            let healthy = game.field(gun.building, cbuilding::HEALTHY_LEVEL)?;
            let partial = if level != 0 && healthy != level {
                game.field(gun.building, cbuilding::PARTIAL_HEALTH)?
            } else {
                0
            };
            let efficiency = level_efficiency(level, healthy, partial)?;
            let maximum = game
                .scalar_define::<i32>(MAXIMUM_LEVEL.0, MAXIMUM_LEVEL.1)
                .ok_or("native maximum railway level mismatch")?;
            return if maximum == 0 {
                Ok(0)
            } else {
                eta_ratio(
                    i64::from(edge_level).wrapping_mul(efficiency),
                    i64::from(maximum) * SCALE,
                )
            };
        }
        Ok(0)
    }

    fn land(&self, province: usize, id: u32) -> Result<bool> {
        let definition = self.game.pointer(province, rail::DEFINITION)?;
        if self.game.field::<u32>(definition, definition::ID)? != id {
            return Err("native railway movement province definition mismatch");
        }
        Ok(self
            .game
            .field::<u8>(definition, definition::TERRAIN_FLAGS)?
            & definition::LAND_FLAG
            != 0)
    }

    fn current_speed(
        &self,
        gun: &Observation,
        next: u32,
        speeds: &[OwnerTransportSpeedRow],
    ) -> Result<i64> {
        let row = &gun.row;
        let from = self.province(row.province)?;
        let to = self.province(next)?;
        if row.naval_transfer != 0 || !self.land(from, row.province)? || !self.land(to, next)? {
            let regions = self
                .game
                .array(self.state, cgame_state::STRATEGIC_REGIONS, 8)?;
            let region = self
                .game
                .mission_region(self.game.pointer(from, STRATEGIC_REGION)?, regions)?
                .ok_or("native railway transport region absent")?;
            let index = speeds
                .binary_search_by_key(&(row.logical_owner, region), |entry| {
                    (entry.owner, entry.region)
                })
                .map_err(|_| "native railway transport speed absent")?;
            let speed = speeds[index]
                .speed
                .ok_or("native railway transport speed unavailable")?;
            return self.scale(speed, NAVAL_SCALE);
        }
        let Value(Some(fresh)) = &row.fresh else {
            return Err("native railway speed inputs missing");
        };
        let base = fresh
            .maximum_speed
            .ok_or("native railway equipment speed absent")?;
        let supply = fresh
            .land_supply_factor
            .ok_or("native railway supply factor absent")?;
        let rail_bonus = self.scale(self.rail_percentage(gun, next)?, RAIL_MAX)?;
        let speed = self.scale(base.wrapping_add(rail_bonus), LAND_SCALE)?;
        Ok(speed.wrapping_mul(supply) / SCALE)
    }

    pub(super) fn finish(&self, mut gun: Observation, speeds: &[OwnerTransportSpeedRow]) -> Row {
        if let Some(&next) = gun.row.ordinary_path.first() {
            gun.row.eta = Value(
                self.current_speed(&gun, next, speeds)
                    .ok()
                    .map(|current_speed| RailwayGunEtaOperands {
                        numerator: gun.numerator,
                        current_speed,
                    }),
            );
        }
        gun.row
    }
}
