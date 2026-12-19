use super::{Context, HUMAN_AI, Origin, Result, Rva, Target, ccountry, cgame_state};
use crate::native::game::{
    BUILDING, BUILDING_DATABASE, BUILDING_DATABASE_TYPE, BUILDING_STATUS, BUILDING_TEMPLATE,
    COUNTRY, Country, HUMAN, PROVINCE, STATE, buildings, naval,
};
use engine_executable::executable_tables::commands::Object;
use engine_native::{cnaval_combatant, creference_registry};
use engine_native_air::command_inputs::{
    self, Building, OwnerAccess, OwnerLayout, OwnerReader, Resolution,
};
use engine_native_parts::cbuilding_database;

const COUNTRY_AIR: Rva = Rva(0x4486d90);
const RAID_STATUS: Rva = Rva(0x43b16f8);
const NAVAL_SIDE: Rva = Rva(0x4422d18);
const TEMPLATE_ACTIVE: usize = 0x18;

impl Context {
    pub(super) fn canonical(&self, raw: u32) -> Result<Country> {
        let links = self.game.array(self.state, cgame_state::COUNTRY_LINKS, 4)?;
        let countries = self.game.array(self.state, cgame_state::COUNTRIES, 8)?;
        let slot = |id| {
            self.game.field::<u32>(
                links
                    .element(id, 4)
                    .ok_or("command country outside roster")?,
                0,
            )
        };
        let canonical_slot = slot(raw)?;
        let at = countries
            .element(canonical_slot, 8)
            .ok_or("command owner slot missing")?;
        let pointer = self.game.pointer(at, 0)?;
        self.game
            .check(pointer, COUNTRY, "native command country mismatch")?;
        let id = self.game.field(pointer, ccountry::ID)?;
        if canonical_slot == 0
            || slot(id)? != canonical_slot
            || slot(canonical_slot)? != canonical_slot
        {
            return Err("native command country alias mismatch");
        }
        Ok(Country {
            pointer,
            canonical_slot,
            id,
        })
    }

    pub(super) fn origin(
        &self,
        command: usize,
        target: Target,
        actor: Option<u32>,
        player: i32,
    ) -> (Origin, Option<u32>) {
        let actor_country = actor.unwrap_or(0);
        let owner = OwnerReader::new(&self.game, self.state, self)
            .target(command, target, player, actor_country)
            .unwrap_or(Resolution::Unknown);
        Origin::classify(
            owner,
            |country| self.autonomous(country),
            |country| {
                command_inputs::manual_country_with(
                    &self.game,
                    self.game.image.at(HUMAN_AI),
                    country,
                    actor_country,
                    || {
                        Ok(self.canonical(country)?.canonical_slot
                            == self.canonical(actor_country)?.canonical_slot)
                    },
                )
            },
        )
    }

    pub(super) fn reference(&self, handle: u64, object: Object) -> Result<Option<usize>> {
        OwnerReader::new(&self.game, self.state, self).resolve_reference(handle, object)
    }
}

impl OwnerAccess for &Context {
    fn layout(&self) -> OwnerLayout {
        OwnerLayout {
            country: COUNTRY,
            raid_status: RAID_STATUS,
            strategic_air: COUNTRY_AIR,
            province: PROVINCE,
            state: STATE,
            building_status: BUILDING_STATUS,
            building: BUILDING,
            organisation_owner: 0x118,
            character_country: 0x60,
            country_reference: 0x14,
            country_token: 0x18,
            diplomatic_sender: 0x10,
            market_request_manual: 0x6c,
            fleet_country: naval::FLEET_OWNER,
            ace_owner: 0xd0,
            conveyor_template: 0x18,
            parent_conveyor: 0x30,
            ship_task_force: naval::SHIP_TASK_FORCE,
            wing_override: 0x99c,
            wing_pool: 0x30,
            state_id: 0x48,
            province_controller: 0x1a8,
            building_owner: buildings::OWNER,
            building_template: buildings::TEMPLATE,
            naval_attacker: 0x78,
            naval_defender: 0x80,
        }
    }

    fn site(&self, key: Rva) -> Option<usize> {
        self.game.image.at(key)
    }

    fn relative(&self, address: usize) -> Option<u32> {
        u32::try_from(self.game.image.which(address)?.0).ok()
    }

    fn resolve(&mut self, handle: u64) -> Result<Option<usize>> {
        creference_registry::resolve_linux(&self.game, &self.game.image, handle)
    }

    fn canonical_slot(&mut self, country: u32) -> Result<u32> {
        Ok(self.canonical(country)?.canonical_slot)
    }

    fn autonomous(&self, country: u32) -> Result<bool> {
        command_inputs::autonomous_with(
            &self.game,
            self.state,
            country,
            || self.game.image.at(HUMAN),
            |raw| Ok(self.canonical(raw)?.canonical_slot),
        )
    }

    fn check_side(&self, side: usize, combat: usize) -> Result<()> {
        self.game
            .check(side, NAVAL_SIDE, "native command combat side mismatch")?;
        if self.game.pointer(side, cnaval_combatant::COMBAT)? != combat {
            return Err("native command combat side identity mismatch");
        }
        Ok(())
    }

    fn definition(&self, definition: u32) -> Result<Building> {
        let game = &self.game;
        let database = game.pointer(game.site(BUILDING_DATABASE)?, 0)?;
        game.check(
            database,
            BUILDING_DATABASE_TYPE,
            "command building catalog mismatch",
        )?;
        let definitions = game.array(database, cbuilding_database::TEMPLATES, 8)?;
        let at = definitions
            .element(definition, 8)
            .ok_or("command building definition missing")?;
        let template = game.pointer(at, 0)?;
        game.check(
            template,
            BUILDING_TEMPLATE,
            "native command building template mismatch",
        )?;
        Ok(Building {
            index: definition,
            ordinal: game.field(template, buildings::TEMPLATE_ORDINAL)?,
            pointer: template,
            enabled: game.field::<u8>(template, TEMPLATE_ACTIVE)? != 0,
        })
    }
}
