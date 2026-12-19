use super::super::{MANAGER, STRATEGIC_MANAGER, STRATEGIC_OPERATIVE, networks};
use super::{Country, Game, MissionContext, Modifiers, Result, Rva, country_slot};
use crate::native::game::{self, cores, diplomacy, modifiers, naval, resources};
use engine_intelligence::{
    cstrategic_operative as strategic, cstrategic_operative_manager as manager,
    strategic_operatives as mission,
};
use engine_native::{ccountry, modifier_accumulator};
use engine_resources::{
    ccountry_resources,
    trade_opinion::{self, Source},
};
use engine_sites::FixedToken;

const OPINION_DATABASE_TYPE: Rva = Rva(0x447fea0);
const MAP_TYPE: Rva = Rva(0x44785b8);

struct Trade<'a> {
    game: &'a Game,
    context: &'a MissionContext,
    modifiers: Modifiers,
}

impl Source for Trade<'_> {
    const BASE: Rva = Rva(0x45a8c50);
    const DISTANCE_FACTOR: Rva = Rva(0x45a8be0);
    const SUBJECT: Rva = Rva(0x45a8c00);
    const SUBJECT_OTHER: Rva = Rva(0x45a8c10);
    const IDEOLOGY_FACTOR: Rva = Rva(0x45a8c70);
    const OPINION_FACTOR: Rva = Rva(0x45a8bf0);
    const BORDER_FACTOR: Rva = Rva(0x45a6c50);
    const NAVY_FACTOR: Rva = Rva(0x45a6c60);
    const MONOPOLY_THRESHOLD: Rva = Rva(0x45a8c80);
    const MONOPOLY_VALUE: Rva = Rva(0x45a8c90);
    const OPINION_MIN: Rva = Rva(0x45a67c0);
    const OPINION_MAX: Rva = Rva(0x45a67b0);
    const OPINION_DATABASE: Rva = Rva(0x454e360);
    const MAP: Rva = Rva(0x45b7418);
    const DLC_MASK: Rva = modifiers::FEATURE_FLAGS;
    const COUNTRY_POLITICS: usize = game::COUNTRY_POLITICS;
    const COUNTRY_BORDERS: usize = 0x540;
    const PROVINCE_UNITS: usize = 0x130;
    const FLEET_FORCES: usize = naval::TASK_FORCES;
    const DEFINITION_TRADE: usize = 0x71;
    const DEFINITION_OPINION: usize = 0x68;
    const DIPLOMACY: usize = 0xf60;
    const COUNTRY_MODIFIERS: usize = modifiers::COUNTRY_MODIFIERS;
    const SUBJECT_RELATION: usize = 0x278;
    const WAR_RELATION: usize = diplomacy::STATUS_WAR;
    const FACTION: usize = 0x2c8;
    const SUBJECT_OVERLORD: usize = 0xc;
    const SUBJECT_COUNTRY: usize = 0x10;
    const CAPITAL: usize = super::CAPITAL;
    const STATE_PROVINCES: usize = cores::STATE_PROVINCES;
    const PROVINCE_DEFINITION: usize = 0xd8;
    const PROVINCE_STATE: usize = super::PROVINCE_STATE;
    const CURRENT_AUTONOMY_STATUS: usize = 0x3a0;
    const IMPORTER: usize = 0x80;
    const REQUIRED_FACTORIES: usize = 0xd8;
    const EXPORTER_RESOURCES: usize = 0x78;
    const SECOND_COUNTRY: usize = 0x10;
    const OPINION: usize = 0x2f0;

    fn resolve(&self, id: u32) -> Result<Country> {
        let canonical_slot = country_slot(self.game, self.context.links, id)?;
        let pointer = self.context.country(self.game, id)?;
        let id = self.game.field(pointer, ccountry::ID)?;
        if country_slot(self.game, self.context.links, id)? != canonical_slot {
            return Err("native trade opinion country identity mismatch");
        }
        Ok(Country {
            canonical_slot,
            pointer,
            id,
        })
    }

    fn site(&self, key: Rva) -> Result<usize> {
        self.game.site(key)
    }

    fn subject_type(&self) -> Result<u32> {
        engine_sites::proven(FixedToken::SubjectRelation)
    }

    fn modifier(&self, root: usize, key: u32) -> Result<i64> {
        let operands = self.modifiers.registered_operands(self.game, key)?;
        Ok(operands.effective(modifier_accumulator::lookup_at(self.game, root, key)?.raw))
    }

    fn resources(&self, owner: Country) -> Result<usize> {
        let pointer = self.game.pointer(owner.pointer, resources::RESOURCES)?;
        self.game.check(
            pointer,
            resources::COUNTRY_RESOURCES,
            "native trade resources type mismatch",
        )?;
        let id = self.game.field(pointer, ccountry_resources::OWNER)?;
        if country_slot(self.game, self.context.links, id)? != owner.canonical_slot {
            return Err("native trade resources owner mismatch");
        }
        Ok(pointer)
    }

    fn resource_costs(&self) -> Result<impl Iterator<Item = Result<(u32, i64)>>> {
        Ok(self
            .game
            .resource_definitions()?
            .into_iter()
            .map(|row| Ok((row.id, row.factory_cost))))
    }
}

impl MissionContext {
    fn trade_influence(&self, game: &Game, target: u32, owner: u32) -> Result<i64> {
        let target = country_slot(game, self.links, target)?;
        let owner = country_slot(game, self.links, owner)?;
        let manager = game.pointer(self.state, STRATEGIC_MANAGER)?;
        if manager == 0 {
            return Ok(0);
        }
        game.check(manager, MANAGER, "native trade influence manager mismatch")?;
        let objects = game.array(manager, manager::OPERATIVES_DATA, 8)?;
        let slot = objects
            .element(target, 8)
            .ok_or("native trade influence target outside roster")?;
        let object = game.pointer(slot, 0)?;
        if object == 0 {
            return Ok(0);
        }
        game.check(
            object,
            STRATEGIC_OPERATIVE,
            "native trade influence type mismatch",
        )?;
        let country = game.field(object, strategic::OWNER)?;
        if country_slot(game, self.links, country)? != target {
            return Err("native trade influence target mismatch");
        }
        let header = game.field::<[u8; 17]>(object, networks::TRADE)?;
        let mut value = None;
        game.intel_map::<{ mission::TRADE_STRIDE }>(
            object + networks::TRADE,
            self.links,
            |raw, entry| {
                if raw != 0 && country_slot(game, self.links, raw)? == owner {
                    if value.is_some() {
                        return Err("duplicate native trade influence owner");
                    }
                    value = Some(entry.field(mission::TRADE_VALUE)?);
                }
                Ok(())
            },
        )?;
        if header != game.field::<[u8; 17]>(object, networks::TRADE)? {
            return Err("native operative trade influence changed during capture");
        }
        Ok(value.unwrap_or(0))
    }

    pub(super) fn trade_opinion(&self, game: &Game, target: u32, owner: u32) -> Result<i64> {
        let reader = Trade {
            game,
            context: self,
            modifiers: Modifiers::read(game)?,
        };
        let database = game.pointer(game.site(Trade::OPINION_DATABASE)?, 0)?;
        game.check(
            database,
            OPINION_DATABASE_TYPE,
            "native opinion database type mismatch",
        )?;
        let map = game.pointer(game.site(Trade::MAP)?, 0)?;
        game.check(map, MAP_TYPE, "native trade opinion map type mismatch")?;
        let influence = self.trade_influence(game, target, owner)?;
        trade_opinion::read_with(game, self.state, &reader, target, owner, influence)
    }
}
