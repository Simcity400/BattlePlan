use super::*;
use crate::native::game::{
    BUILDING, BUILDING_DATABASE, BUILDING_DATABASE_TYPE, BUILDING_STATUS, BUILDING_TEMPLATE,
    PROVINCE, STATE,
    buildings::{OWNER, TEMPLATE},
    cores,
};
use engine_native::{cbuilding, cprovince::buildings, cstate};
use engine_native_parts::{cair_wing_pool, cbuilding_template};
use engine_occupation::cresistance;

const STATE_TEMPLATE: Rva = Rva(0x43a6d88);
const TEMPLATE_POINTER: usize = 0x20;
const TEMPLATE_CENTRE: usize = 0x140;
const DEFINITION_POSITION: usize = 0xb8;
pub(super) const DEFINITION: usize = 0xd8;
pub(super) const PROVINCE_STATE: usize = 0xe0;
const PROVINCE_UNITS: usize = 0x130;
const PROVINCE_CONTROLLER: usize = 0x1a8;
const WING_SUPPORTED: usize = 0x28;
const ANTI_AIR_TYPES: usize = 0x220;
const TEMPLATE_ENABLED: usize = 0x18;
const TEMPLATE_ORDINAL: usize = 0x2b8;

impl Tooltip<'_> {
    pub(super) fn target(&self, instance: &Instance, out: &mut Operands) -> Result<usize> {
        let game = self.game;
        let scope = game.raid_scope(&instance.body, TARGET)?;
        let country = scope
            .country_with(
                |id| game.field(self.location(id, true)?, PROVINCE_CONTROLLER),
                |id| game.field(self.location(id, false)?, cstate::CONTROLLER),
            )?
            .unwrap_or_default();
        let state_id = scope.state_with(|id| {
            let state = game.pointer(self.location(id, true)?, PROVINCE_STATE)?;
            if state == 0 {
                return Ok(0);
            }
            game.check(state, STATE, "native raid target province state mismatch")?;
            game.field(state, air::STATE_ID)
        })?;
        let state = self.location(state_id.unwrap_or(0), false)?;
        let province = if scope.province != 0 {
            self.location(scope.province, true)?
        } else if scope.building_location != 0
            && scope.building_flags & buildings::PROVINCE_FLAG != 0
        {
            self.location(scope.building_location, true)?
        } else if scope.leader_province != 0 {
            self.location(scope.leader_province, true)?
        } else if state != 0 {
            self.nearest(state)?
        } else {
            0
        };
        if state != 0 {
            out.push(
                TARGET_STATE,
                TARGET_STATE_RESISTANCE,
                game.field(state, cstate::RESISTANCE + cresistance::LEVEL)?,
            )?;
        }
        if province != 0 {
            for (ordinal, unit) in game
                .pointers(province, PROVINCE_UNITS)?
                .into_iter()
                .enumerate()
            {
                out.push(
                    TARGET_UNIT_OWNERS,
                    ordinal as u32,
                    i64::from(game.field::<u32>(unit, cunit::ROSTER_OWNER)?),
                )?;
            }
        }
        out.push(CONTEXT, TARGET_COUNTRY, i64::from(country))?;
        if province != 0 {
            out.push(
                CONTEXT,
                TARGET_PROVINCE,
                i64::from(game.raid_province(province)?),
            )?;
            let province_state = game.pointer(province, PROVINCE_STATE)?;
            if province_state != 0 {
                game.check(province_state, STATE, "invalid native raid core state")?;
                let cores = cores::words(game, game.array(province_state, cstate::CORES, 4)?)?;
                for (ordinal, core) in cores.into_iter().enumerate() {
                    out.push(TARGET_CORES, ordinal as u32, i64::from(core))?;
                }
            }
        }
        if state != 0 {
            if let Some(at) = game.array(state, cores::STATE_PROVINCES, 8)?.element(0, 8) {
                let first = game.pointer(at, 0)?;
                game.check(first, PROVINCE, "invalid native raid province")?;
                let region = game.pointer(first, air::PROVINCE_REGION)?;
                if let Some(id) = self.region(region)? {
                    out.push(CONTEXT, TARGET_REGION, i64::from(id))?;
                    self.interception(country, region, id, out)?;
                }
            }
            self.anti_air(state, out)?;
        }
        Ok(province)
    }

    pub(super) fn location(&self, id: u32, province: bool) -> Result<usize> {
        if id == 0 {
            return Ok(0);
        }
        let game = self.game;
        let (roster, class, identity) = if province {
            (cgame_state::PROVINCES, PROVINCE, cprovince::ID)
        } else {
            (cgame_state::STATES, STATE, air::STATE_ID)
        };
        let Some(slot) = game.array(self.state, roster, 8)?.element(id, 8) else {
            return Ok(0);
        };
        let pointer = game.pointer(slot, 0)?;
        if pointer != 0 {
            game.check(pointer, class, "native raid location type mismatch")?;
            if game.field::<u32>(pointer, identity)? != id {
                return Err("native raid location identity mismatch");
            }
        }
        Ok(pointer)
    }

    fn nearest(&self, state: usize) -> Result<usize> {
        let game = self.game;
        let template = game.pointer(state, TEMPLATE_POINTER)?;
        game.check(
            template,
            STATE_TEMPLATE,
            "native raid state template mismatch",
        )?;
        let centre = Block::<8>::read(game, template + TEMPLATE_CENTRE)?;
        let mut nearest = None;
        for province in game.pointers(state, cores::STATE_PROVINCES)? {
            game.check(province, PROVINCE, "native raid province type mismatch")?;
            let definition = game.pointer(province, DEFINITION)?;
            let point = Block::<8>::read(game, definition + DEFINITION_POSITION)?;
            let dx = point.field::<i32>(0)?.wrapping_sub(centre.field(0)?);
            let dy = point.field::<i32>(4)?.wrapping_sub(centre.field(4)?);
            let distance = dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy));
            if nearest.is_none_or(|(_, previous)| distance < previous) {
                nearest = Some((province, distance));
            }
        }
        nearest
            .map(|(p, _)| p)
            .ok_or("native raid state has no provinces")
    }

    fn interception(&self, country: u32, region: usize, id: u32, out: &mut Operands) -> Result<()> {
        let Some(owner) = self.owner(country)? else {
            return Ok(());
        };
        let game = self.game;
        let mut ordinal = 0u32;
        for pool in game.pointers(owner, cstrategic_air::POOLS)? {
            game.check(pool, air::POOL, "native raid interception pool mismatch")?;
            for wing in game.pointers(pool, cair_wing_pool::WINGS)? {
                let body = Block::<{ air::MISSION_REGION + 8 }>::read(game, wing)?;
                game.wing_id(&body, pool)?;
                if body.pointer(air::MISSION_REGION)? != region {
                    continue;
                }
                let associated = body.pointer(air::MISSION_WING)?;
                game.check(
                    associated,
                    air::WING,
                    "native raid interceptor wing mismatch",
                )?;
                out.push(
                    INTERCEPTION_ENABLED,
                    ordinal,
                    i64::from(body.field::<u32>(air::MISSION_MASK)?),
                )?;
                out.push(
                    INTERCEPTION_SUPPORTED,
                    ordinal,
                    i64::from(game.field::<u32>(associated, WING_SUPPORTED)?),
                )?;
                out.push(INTERCEPTION_REGION, ordinal, i64::from(id))?;
                out.push(
                    INTERCEPTION_PLANES,
                    ordinal,
                    i64::from(body.field::<i32>(air::PLANES)?),
                )?;
                ordinal = ordinal
                    .checked_add(1)
                    .ok_or("native raid interceptor index overflow")?;
            }
        }
        Ok(())
    }

    fn anti_air(&self, state: usize, out: &mut Operands) -> Result<()> {
        let game = self.game;
        let status = state + cstate::BUILDING_STATUS;
        game.check(
            status,
            BUILDING_STATUS,
            "native raid building status mismatch",
        )?;
        let indices = game.array(status, buildings::BUILDING_INDICES, 4)?;
        if indices.count == 0 {
            return Ok(());
        }
        let buildings = game.array(status, buildings::BUILDINGS, 8)?;
        let database = game.pointer(game.site(BUILDING_DATABASE)?, 0)?;
        game.check(
            database,
            BUILDING_DATABASE_TYPE,
            "native raid building database mismatch",
        )?;
        for kind in game.pointers(database, ANTI_AIR_TYPES)? {
            game.check(
                kind,
                BUILDING_TEMPLATE,
                "native raid anti-air type mismatch",
            )?;
            if game.field::<u8>(kind, TEMPLATE_ENABLED)? == 0 {
                continue;
            }
            let ordinal = game.field(kind, TEMPLATE_ORDINAL)?;
            let at = indices
                .element(ordinal, 4)
                .ok_or("native anti-air ordinal outside index")?;
            let index: i32 = game.field(at, 0)?;
            if index == buildings::NO_BUILDING_INDEX {
                continue;
            }
            let slot = buildings
                .element(index as u32, 8)
                .ok_or("native anti-air building outside roster")?;
            let building = game.pointer(slot, 0)?;
            game.check(building, BUILDING, "native raid anti-air building mismatch")?;
            if game.pointer(building, TEMPLATE)? != kind || game.pointer(building, OWNER)? != status
            {
                return Err("native anti-air building ownership mismatch");
            }
            out.push(
                ANTI_AIR_LEVELS,
                game.field(kind, cbuilding_template::TYPE_ID)?,
                i64::from(game.field::<i16>(building, cbuilding::HEALTHY_LEVEL)?),
            )?;
        }
        Ok(())
    }
}
