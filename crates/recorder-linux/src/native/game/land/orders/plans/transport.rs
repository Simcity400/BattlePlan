use super::{ArmyOrderRow, Census, Game, Result, TableRows, cgame_state, cunit, group, order};
use crate::native::game::{
    STATE,
    land::{Army, PROVINCE_STATE, carmy, movement::strategic, orders::ARMY_LEADER},
    modifiers::{COUNTRY_MODIFIERS, Modifiers},
};
use engine_executable::modifier_keys as keys;
use engine_native::{ccountry, crelation, cstate, ctheatre, cunit_leader, modifier_accumulator};
use engine_native_memory::cpdx_array::Array;
use replay_data::rows::{
    DivisionOrderTransportInputs, InvasionPreparationRow, ParadropPreparationTerms,
    ParadropTransportModifiers,
};

const NAVAL_WEIGHT: usize = 0x2b8;
const PARADROP_ELIGIBLE: usize = 0x5a5;

fn effective(game: &Game, accumulator: usize, key: u32) -> Result<i64> {
    let value = modifier_accumulator::lookup_at(game, accumulator, key)?;
    if !value.present {
        return Ok(0);
    }
    Ok(Modifiers::read(game)?
        .registered_operands(game, key)?
        .effective(value.raw))
}

impl Census<'_> {
    pub(super) fn invasions(&self) -> Result<TableRows> {
        let mut rows = Vec::new();
        for visit in self.visits.iter().filter(|visit| visit.pointer != 0) {
            let (root, row) = self.order(visit)?;
            if row.order_type == order::TYPE_INVASION {
                rows.push(self.invasion(root, visit.pointer, row)?);
            }
        }
        rows.sort_unstable_by_key(|row| (row.owner_group, row.instance));
        Ok(TableRows::InvasionPreparations(rows))
    }

    fn invasion(
        &self,
        root: &group::Root,
        order: usize,
        row: &ArmyOrderRow,
    ) -> Result<InvasionPreparationRow> {
        let game = self.game;
        game.check(order, super::ORDER, "native invasion order mismatch")?;
        if game.pointer(order, order::OWNER)? != root.pointer
            || game.field::<u32>(order, order::ID)? != row.instance
            || game.field::<i32>(order, order::TYPE)? != order::TYPE_INVASION
        {
            return Err("native invasion order changed");
        }
        let links = game.array(self.state, cgame_state::COUNTRY_LINKS, 4)?;
        let country = strategic::country(game, self.state, links, root.country)?;
        let target = self.target(row)?;
        let key = keys::INVASION_PREPARATION;
        let accumulator = country + COUNTRY_MODIFIERS;
        let mut inputs = InvasionPreparationRow {
            owner_group: root.handle,
            instance: row.instance,
            progress: game.field(order, order::ACCUMULATED_PREPARATION)?,
            target,
            country_term: effective(game, accumulator, key)?,
            days_term: effective(game, accumulator, keys::NAVAL_INVASION_PREP_DAYS)?,
            unit_owner: self.route_owner(root.pointer, order, links)?,
            ..Default::default()
        };
        let pair = game.movement_relation_pointer(self.state, links, root.country, target)?;
        if pair != 0 {
            let relation = pair + crelation::status::MODIFIER_ACCUMULATOR;
            if (target as i32) > 0
                && strategic::slot(game, links, target)?
                    != strategic::slot(game, links, root.country)?
            {
                inputs.relation_term = Some(effective(game, relation, key)?);
            }
            inputs.relation_bonus = Some(effective(
                game,
                relation,
                keys::INVASION_PREPARATION_AGAINST,
            )?);
        }
        let leader = game.pointer(root.pointer, group::LEADER)?;
        let provider = game.pointer(root.pointer, group::HQ_PROVIDER)?;
        if leader != 0 && provider != 0 {
            game.reference(leader, ARMY_LEADER, cunit_leader::REFERENCE_TYPE)?;
            inputs.leader_term = Some(effective(
                game,
                game.combat_leader_modifiers(leader, false)?,
                key,
            )?);
            let unit = provider
                .checked_sub(cunit::SCHEDULED_MEMBER)
                .ok_or("invalid native invasion provider")?;
            if game.unit(unit)?.1 != 0 {
                return Err("native invasion headquarters unit mismatch");
            }
            inputs.leader_applies =
                u8::from(self.status.primary_order(unit, &Army::read(game, unit)?)? == order);
        }
        Ok(inputs)
    }

    fn route_owner(&self, group: usize, order: usize, links: Array) -> Result<u32> {
        let game = self.game;
        let owner = |unit| {
            if game.unit(unit)?.1 != 0 {
                return Err("native invasion route unit mismatch");
            }
            game.field(unit, cunit::LOGICAL_OWNER)
        };
        for (object, offset) in [
            (order, order::ASSIGNED_MEMBER_DATA),
            (group, group::MEMBER_DATA),
        ] {
            let members = game.array(object, offset, 8)?;
            if members.count != 0 {
                let member = game.pointer(members.data, 0)?;
                let unit = member
                    .checked_sub(cunit::SCHEDULED_MEMBER)
                    .ok_or("invalid native invasion member")?;
                return owner(unit);
            }
        }
        let theatre = game.pointer(group, group::THEATRE)?;
        game.check(
            theatre,
            crate::native::game::land::THEATRE,
            "native invasion theatre mismatch",
        )?;
        let volunteers = game.field::<i32>(theatre, ctheatre::VOLUNTEERS_THEATRE)?;
        let raw = if volunteers > 0 {
            volunteers as u32
        } else {
            game.field(theatre, ctheatre::OWNER)?
        };
        let country = strategic::country(game, self.state, links, raw)?;
        let roster = game.array(country, ccountry::DIVISIONS, 8)?;
        if roster.count == 0 {
            Ok(0)
        } else {
            owner(game.pointer(roster.data, 0)?)
        }
    }

    pub(super) fn transport(
        &self,
        unit: usize,
        order: usize,
        row: &ArmyOrderRow,
        inputs: &mut DivisionOrderTransportInputs,
    ) {
        let game = self.game;
        let Ok(body) = Army::read(game, unit) else {
            return;
        };
        let Ok(stats) = game.division_stats(&body) else {
            return;
        };
        if row.order_type == order::TYPE_INVASION {
            if body.pointer(carmy::NAVAL_TRANSFER_MEMBERSHIP) == Ok(0) {
                inputs.naval_weight = stats.field(NAVAL_WEIGHT).ok();
            }
            return;
        }
        if self.status.primary_order(unit, &body) != Ok(order) {
            return;
        }
        inputs.paradrop_eligible = stats.field(PARADROP_ELIGIBLE).ok();
        if inputs
            .paradrop_eligible
            .is_some_and(|eligible| eligible != 0)
            && body
                .pointer(cunit::LOCATION)
                .and_then(|p| game.province_id(p, self.provinces))
                == Ok(row.paradrop_target)
        {
            inputs.paradrop_modifiers = self.transport_modifiers(unit, &body).ok();
        }
    }

    fn transport_modifiers(&self, unit: usize, body: &Army) -> Result<ParadropTransportModifiers> {
        let game = self.game;
        let links = game.array(self.state, cgame_state::COUNTRY_LINKS, 4)?;
        let country =
            strategic::country(game, self.state, links, body.field(cunit::ROSTER_OWNER)?)?;
        let country_term = effective(
            game,
            country + COUNTRY_MODIFIERS,
            keys::PARATROOPER_WEIGHT_FACTOR,
        )?;
        let commander_term = game
            .combat_leader_source(unit)?
            .map(|(leader, separate)| {
                effective(
                    game,
                    game.combat_leader_modifiers(leader, separate)?,
                    keys::PARATROOPER_WEIGHT_FACTOR,
                )
            })
            .transpose()?;
        Ok(ParadropTransportModifiers {
            country_term,
            commander_term,
        })
    }

    fn target(&self, row: &ArmyOrderRow) -> Result<u32> {
        let Some(&id) = row.path.first() else {
            return Ok(0);
        };
        let game = self.game;
        let address = self
            .provinces
            .element(id, 8)
            .ok_or("native paradrop path outside provinces")?;
        let province = game.pointer(address, 0)?;
        if id == 0 || game.province_id(province, self.provinces)? != id {
            return Err("native paradrop province mismatch");
        }
        let state = game.pointer(province, PROVINCE_STATE)?;
        if state == 0 {
            return Ok(0);
        }
        game.check(state, STATE, "native paradrop state mismatch")?;
        game.field(state, cstate::CONTROLLER)
    }

    pub(super) fn preparation(
        &self,
        root: &group::Root,
        row: &ArmyOrderRow,
    ) -> Result<ParadropPreparationTerms> {
        let game = self.game;
        let links = game.array(self.state, cgame_state::COUNTRY_LINKS, 4)?;
        let country = strategic::country(game, self.state, links, root.country)?;
        let target = self.target(row)?;
        let key = keys::AIR_INVASION_PREPARATION;
        let accumulator = country + COUNTRY_MODIFIERS;
        let country_term = effective(game, accumulator, key)?;
        let mut relation_term = None;
        if (target as i32) > 0
            && strategic::slot(game, links, target)? != strategic::slot(game, links, root.country)?
        {
            let pair = game.movement_relation_pointer(self.state, links, root.country, target)?;
            if pair != 0 {
                relation_term = Some(effective(
                    game,
                    pair + crelation::status::MODIFIER_ACCUMULATOR,
                    key,
                )?);
            }
        }
        let leader = game.pointer(root.pointer, group::LEADER)?;
        let leader_term = if leader == 0 {
            None
        } else {
            game.reference(leader, ARMY_LEADER, cunit_leader::REFERENCE_TYPE)?;
            Some(effective(
                game,
                game.combat_leader_modifiers(leader, false)?,
                key,
            )?)
        };
        Ok(ParadropPreparationTerms {
            target,
            country_term,
            relation_term,
            leader_term,
            days_term: effective(game, accumulator, keys::AIR_INVASION_PREP_DAYS)?,
        })
    }
}
