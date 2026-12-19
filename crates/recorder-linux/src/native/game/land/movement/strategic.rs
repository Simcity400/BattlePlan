use super::{Army, Array, Game, Result, cunit};
use crate::native::game::{
    COUNTRY, PROVINCE, STATE,
    diplomacy::{
        COUNTRY_FACTION, FIRST_COUNTRY, RELATION_STATUS, SECOND_COUNTRY, STATUS_OWNER, STATUS_WAR,
        WAR,
        relations::{MILITARY_ACCESS, STATUS_SUBJECT, SUBJECT},
    },
    land::PROVINCE_STATE,
    modifiers::{COUNTRY_MODIFIERS, Modifiers},
};
use engine_executable::modifier_keys as keys;
use engine_native::{
    carmy::{StrategicActionFailure as Failure, StrategicRedeploymentInputs as Inputs},
    ccountry::{self, MovementRelation},
    cgame_state, crelation, cstate, modifier_accumulator,
};
use engine_native_parts::cdiplomacy_status_layout as diplomacy;
use engine_sites::FixedToken;

pub(in crate::native::game::land) fn slot(game: &Game, links: Array, raw: u32) -> Result<u32> {
    if raw == 0 {
        return Ok(0);
    }
    let address = links
        .element(raw, 4)
        .ok_or("native movement country outside links")?;
    let value = game.field::<u32>(address, 0)?;
    (value != 0)
        .then_some(value)
        .ok_or("native movement country unlinked")
}

pub(in crate::native::game::land) fn country(
    game: &Game,
    state: usize,
    links: Array,
    raw: u32,
) -> Result<usize> {
    let countries = game.array(state, cgame_state::COUNTRIES, 8)?;
    let index = slot(game, links, raw)?;
    let address = countries
        .element(index, 8)
        .ok_or("native movement country missing")?;
    let country = game.pointer(address, 0)?;
    game.check(country, COUNTRY, "native movement country type mismatch")?;
    if slot(game, links, game.field(country, ccountry::ID)?)? != index {
        return Err("native movement country identity mismatch");
    }
    Ok(country)
}

impl Game {
    pub(in crate::native::game) fn movement_relation_pointer(
        &self,
        state: usize,
        links: Array,
        owner_raw: u32,
        target_raw: u32,
    ) -> Result<usize> {
        let owner = country(self, state, links, owner_raw)?;
        let source = self.diplomacy(owner)?;
        let matrix = self.array(source, diplomacy::RELATIONS, 8)?;
        let target = if (target_raw as i32) <= 0 {
            0
        } else {
            slot(self, links, target_raw)?
        };
        let position = matrix
            .element(target, 8)
            .ok_or("native movement relation missing")?;
        let pair = self.pointer(position, 0)?;
        if pair != 0 {
            self.check(
                pair,
                RELATION_STATUS,
                "native movement relation type mismatch",
            )?;
            if self.pointer(pair, STATUS_OWNER)? != source
                || slot(
                    self,
                    links,
                    self.field(pair, crelation::status::TARGET_COUNTRY)?,
                )? != target
            {
                return Err("native movement relation identity mismatch");
            }
        }
        Ok(pair)
    }

    pub(in crate::native::game::land) fn movement_war(&self, pair: usize) -> Result<bool> {
        if pair == 0 {
            return Ok(false);
        }
        let war = self.pointer(pair, STATUS_WAR)?;
        if war == 0 {
            return Ok(false);
        }
        self.check(war, WAR, "native movement war type mismatch")?;
        if self.field::<u32>(war, crelation::TYPE_ID)?
            != engine_sites::proven(FixedToken::WarRelation)?
        {
            return Err("native movement war relation mismatch");
        }
        Ok(self.field::<u8>(war, crelation::RETIRED)? == 0)
    }

    pub(in crate::native::game) fn movement_relation(
        &self,
        state: usize,
        links: Array,
        owner_raw: u32,
        target_raw: u32,
    ) -> Result<MovementRelation> {
        use MovementRelation::{Enemy, Friendly, Neither};
        let target = slot(self, links, target_raw)?;
        if slot(self, links, owner_raw)? == target {
            return Ok(Friendly);
        }
        let pair = self.movement_relation_pointer(state, links, owner_raw, target_raw)?;
        if pair == 0 {
            return Err("native movement friendly relation missing");
        }
        if self.movement_war(pair)? {
            return Ok(if (owner_raw as i32) > 0 {
                Enemy
            } else {
                Neither
            });
        }
        if self.pointer(pair, MILITARY_ACCESS)? != 0 {
            return Ok(Friendly);
        }
        let source = self.pointer(pair, STATUS_OWNER)?;
        let faction = self.pointer(source, COUNTRY_FACTION)?;
        if faction != 0 {
            let other = self.diplomacy(country(self, state, links, target_raw)?)?;
            if faction == self.pointer(other, COUNTRY_FACTION)? {
                return Ok(Friendly);
            }
        }
        let subject = self.pointer(pair, STATUS_SUBJECT)?;
        if subject != 0
            && self.field::<u32>(subject, crelation::TYPE_ID)?
                == engine_sites::proven(FixedToken::SubjectRelation)?
        {
            self.check(
                subject,
                SUBJECT,
                "native movement subject relation mismatch",
            )?;
            for offset in [FIRST_COUNTRY, SECOND_COUNTRY] {
                if slot(self, links, self.field(subject, offset)?)? == target {
                    return Ok(Friendly);
                }
            }
        }
        Ok(Neither)
    }

    pub(in crate::native::game::land) fn strategic_redeployment(
        &self,
        state: usize,
        links: Array,
        body: &Army,
    ) -> std::result::Result<Inputs, Failure> {
        let expeditionary = body
            .field::<i32>(cunit::EXPEDITIONARY_OWNER)
            .map_err(|_| Failure::Owner)?;
        let roster = body
            .field(cunit::ROSTER_OWNER)
            .map_err(|_| Failure::Owner)?;
        let owner_raw = if expeditionary > 0 {
            expeditionary as u32
        } else {
            roster
        };
        let owner = country(self, state, links, owner_raw).map_err(|_| Failure::Owner)?;
        let definitions = Modifiers::read(self).map_err(|_| Failure::CountryModifier)?;
        let effective = |root, key| {
            let value = modifier_accumulator::lookup_requested_at(self, root, key)?;
            let definition = definitions.registered_operands(self, key)?;
            Ok::<_, &'static str>(definition.effective(value.raw))
        };
        let country_modifier = effective(
            owner + COUNTRY_MODIFIERS,
            keys::DISABLE_STRATEGIC_REDEPLOYMENT,
        )
        .map_err(|_| Failure::CountryModifier)?;
        let mut inputs = Inputs {
            country_modifier,
            ..Inputs::default()
        };
        if inputs.blocked() {
            return Ok(inputs);
        }
        let province = body
            .pointer(cunit::LOCATION)
            .map_err(|_| Failure::CurrentState)?;
        self.check(province, PROVINCE, "invalid native movement location")
            .map_err(|_| Failure::CurrentState)?;
        let location = self
            .pointer(province, PROVINCE_STATE)
            .map_err(|_| Failure::CurrentState)?;
        if location == 0 {
            return Ok(inputs);
        }
        self.check(location, STATE, "invalid native movement state")
            .map_err(|_| Failure::StateModifier)?;
        let accumulator = self
            .state_modifiers(location, roster, links)
            .map_err(|_| Failure::StateModifier)?;
        inputs.state_modifier = Some(
            effective(accumulator, keys::DISABLE_STRATEGIC_REDEPLOYMENT)
                .map_err(|_| Failure::StateModifier)?,
        );
        if inputs.blocked() {
            return Ok(inputs);
        }
        let controller = self
            .field(location, cstate::CONTROLLER)
            .map_err(|_| Failure::Friendly)?;
        if self
            .movement_relation(state, links, owner_raw, controller)
            .map_err(|_| Failure::Friendly)?
            == MovementRelation::Friendly
        {
            inputs.friendly_state_modifier = Some(
                effective(
                    accumulator,
                    keys::DISABLE_STRATEGIC_REDEPLOYMENT_FOR_CONTROLLER,
                )
                .map_err(|_| Failure::FriendlyStateModifier)?,
            );
        }
        Ok(inputs)
    }
}
