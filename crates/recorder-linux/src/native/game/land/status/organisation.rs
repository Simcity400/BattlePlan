use super::super::PROVINCE_CONTROLLER as CONTROLLER;
use super::{Division, Game, Result, Rules, Value, carmy, cunit, fraction, movement};
use engine_native::{cland_combat as combat, cland_combatant as side, cprovince::definition};

const DEFINITION: usize = 0xd8;
const MOVEMENT_MODIFIER: usize = 0x98;

impl Division<'_> {
    pub(super) fn route_province(&self, game: &Game, id: u32) -> Result<usize> {
        let pointer = game.pointer(
            self.provinces
                .element(id, 8)
                .ok_or("native route outside provinces")?,
            0,
        )?;
        if game.province_id(pointer, self.provinces)? != id {
            return Err("native route province mismatch");
        }
        Ok(pointer)
    }

    pub(super) fn border_stats(&self, stats: &movement::Stats) -> Result<Option<[i64; 3]>> {
        let Some(movement) = self.movement else {
            return Ok(None);
        };
        let Value(Some(references)) = &movement.combat_references else {
            return Ok(None);
        };
        if !references
            .entries
            .iter()
            .any(|entry| entry.kind == cunit::COMBAT_BORDER_WAR)
        {
            return Ok(None);
        }
        Ok(Some([
            stats.field(0xa0)?,
            stats.field(0xb8)?,
            stats.field(0xc0)?,
        ]))
    }

    fn land_speed_demand(&self, game: &Game, rules: &Rules) -> Result<bool> {
        let movement = self.movement.ok_or("native organisation route missing")?;
        if movement.path.is_empty() || movement.naval_transfer != 0 {
            return Ok(false);
        }
        let province = |id| self.route_province(game, id);
        let terrain = |pointer| {
            let id = game.province_id(pointer, self.provinces)?;
            let definition = game.pointer(pointer, DEFINITION)?;
            if game.field::<u32>(definition, definition::ID)? != id {
                return Err("native route definition mismatch");
            }
            Ok((id, game.field(definition, definition::TERRAIN_FLAGS)?))
        };
        let (ordinary, _) = carmy::organisation_movement::land_speed_demand(
            terrain(self.body.pointer(cunit::LOCATION)?),
            movement
                .path
                .iter()
                .map(|&id| province(id).and_then(terrain)),
        );
        if !ordinary? {
            return Ok(false);
        }
        if movement.strategic_redeployment == 0 {
            return Ok(true);
        }
        match movement.strategic_action {
            Value(carmy::StrategicAction::Available(inputs)) => Ok(inputs.blocked()),
            Value(carmy::StrategicAction::Withheld(reason)) => Err(reason.reason()),
            _ => game
                .strategic_redeployment(rules.state, self.links, self.body)
                .map(|inputs| inputs.blocked())
                .map_err(carmy::StrategicActionFailure::reason),
        }
    }

    pub(super) fn combat_movement(&self, game: &Game, rules: &Rules) -> Result<Option<i64>> {
        let movement = self.movement.ok_or("native division route unavailable")?;
        if movement.combat_count == 0
            || self.body.field::<u8>(cunit::WITHDRAWAL)? != 0
            || !self.land_speed_demand(game, rules)?
        {
            return Ok(None);
        }
        let battles = game.pointers(self.pointer, cunit::COMBAT_REFERENCE_DATA)?;
        if battles.len() != movement.combat_count as usize {
            return Err("native division combat roster changed");
        }
        for battle in battles {
            let (entry, class) = game.battle(battle)?;
            let attacking = game.pointer(battle, combat::ATTACKER)?;
            game.check(attacking, class, "native movement attacker type mismatch")?;
            if game.pointer(attacking, side::COMBAT)? != battle {
                return Err("native movement attacker identity mismatch");
            }
            if game
                .pointers(attacking, side::UNITS)?
                .contains(&self.pointer)
            {
                return (entry.kind != cunit::COMBAT_NAVAL)
                    .then(|| game.field(battle, MOVEMENT_MODIFIER))
                    .transpose();
            }
        }
        Ok(None)
    }

    pub(super) fn movement_organisation(
        &self,
        game: &Game,
        rules: &Rules,
    ) -> Result<Option<[i64; 2]>> {
        let movement = self.movement.ok_or("native organisation route missing")?;
        let Some(&destination) = movement.path.last() else {
            return Ok(None);
        };
        if movement.naval_transfer != 0 {
            return Ok(None);
        }
        let current = self.body.field(carmy::ORGANISATION)?;
        let maximum = self.maximum(1)?;
        if fraction(current, maximum)?.clamp(0, 100_000) >= rules.low_organisation
            || !self.land_speed_demand(game, rules)?
        {
            return Ok(None);
        }
        let controller = game.field::<i32>(self.route_province(game, destination)?, CONTROLLER)?;
        let target = self.body.field(cunit::LOGICAL_OWNER)?;
        if controller <= 0 || self.slot(game, controller as u32)? == self.slot(game, target)? {
            return Ok(None);
        }
        let pair =
            game.movement_relation_pointer(rules.state, self.links, controller as u32, target)?;
        Ok(game.movement_war(pair)?.then_some([current, maximum]))
    }
}
