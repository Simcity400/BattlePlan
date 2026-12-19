use super::{
    Context, HUMAN_AI, Origin, Result, Rva, Target, ccountry, cgame_state, executable_tables,
};
use crate::native::game::{
    BUILDING, BUILDING_DATABASE, BUILDING_DATABASE_TYPE, BUILDING_STATUS, BUILDING_TEMPLATE,
    COUNTRY, Country, PROVINCE, STATE, STATE_BUILDINGS, buildings, naval,
};
use engine_executable::executable_tables::commands::{Object, Source};
use engine_native::{
    cnaval_combatant, corders_group, cproduction_status, cprovince, creference_registry,
    creferenced_division_template, cstate, ctheatre, cunit, cunit_leader,
};
use engine_native_air::{command_inputs::Resolution, craid_instance, cstrategic_air};
use engine_native_parts::{
    cair_group, cair_wing_pool, cbuilding_database, cproduction_line, naval_side_layout,
};

const COUNTRY_AIR: Rva = Rva(0x4486d90);
const RAID_STATUS: Rva = Rva(0x43b16f8);
const NAVAL_SIDE: Rva = Rva(0x4422d18);
const CHARACTER_COUNTRY: usize = 0x60;
const ORGANISATION_OWNER: usize = 0x118;
const COUNTRY_REFERENCE_ID: usize = 0x14;
const COUNTRY_TOKEN_ID: usize = 0x18;
const DIPLOMATIC_SENDER: usize = 0x10;
const MARKET_REQUEST_MANUAL: usize = 0x6c;
const PARENT_THEATRE: usize = 0x18;
const NAVAL_GROUP_COUNTRY: usize = 0x18;
const CONVEYOR_TEMPLATE: usize = 0x18;
const PARENT_CONVEYOR: usize = 0x30;
const FLEET_COUNTRY: usize = 0xa0;
const ACE_OWNER: usize = 0xd0;
const WING_OVERRIDE: usize = 0x99c;
const WING_POOL: usize = 0x30;
const POOL_SHIP: usize = 0x60;
const POOL_LAND_BASE: usize = 0x68;
const PROVINCE_CONTROLLER: usize = 0x1a8;
const STATE_ID: usize = 0x48;
const TEMPLATE_ACTIVE: usize = 0x18;
const TEMPLATE_ORDINAL: usize = 0x2b8;
const NAVAL_ATTACKER: usize = 0x78;
const NAVAL_DEFENDER: usize = 0x80;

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

    fn autonomous(&self, slot: u32) -> Result<bool> {
        let humans = self.game.array(self.state, cgame_state::HUMAN_STATUS, 1)?;
        if slot >= humans.count {
            for player in self.game.players(self.state)? {
                if player.country != 0 && self.canonical(player.country)?.canonical_slot == slot {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        let flags = self
            .game
            .array(self.state, cgame_state::AUTONOMOUS_STATUS, 1)?;
        let count: i8 = self.game.field(
            humans
                .element(slot, 1)
                .ok_or("command controller count absent")?,
            0,
        )?;
        if count < 0 {
            return Err("negative command controller count");
        }
        let flag = flags
            .element(slot, 1)
            .ok_or("command controller mode absent")?;
        Ok(count == 0 && self.game.field::<u8>(flag, 0)? != 0)
    }

    pub(super) fn origin(
        &self,
        command: usize,
        target: Target,
        actor: Option<u32>,
        player: i32,
    ) -> Result<(Origin, Option<u32>)> {
        for source in target.sources() {
            match self.source(command, source, actor, player)? {
                Resolution::Unknown => continue,
                Resolution::Automatic => return Ok((Origin::AutonomousCountry, None)),
                Resolution::Country(raw) => {
                    let slot = self.canonical(raw)?.canonical_slot;
                    let origin = if self.autonomous(slot)? {
                        Origin::AutonomousCountry
                    } else if let Some(country) = actor.filter(|&id| id != 0)
                        && self.canonical(country)?.canonical_slot == slot
                        && self.game.field::<u8>(self.game.site(HUMAN_AI)?, 0)? == 0
                    {
                        Origin::PlayerOrder
                    } else {
                        Origin::Unresolved
                    };
                    return Ok((origin, Some(raw)));
                }
            }
        }
        Ok((Origin::Unresolved, None))
    }

    fn object(&self, pointer: usize, object: Object) -> Result<u32> {
        let vtable = self.game.pointer(pointer, 0)?;
        let identity = self
            .game
            .image
            .which(vtable)
            .ok_or("command type outside native image")?
            .0 as u32;
        if !executable_tables::commands().is_ok_and(|tables| tables.object(identity, object)) {
            return Err("native command owner type mismatch");
        }
        Ok(identity)
    }

    fn reference(&self, handle: u64, object: Object) -> Result<Option<usize>> {
        let Some(reference) =
            creference_registry::resolve_linux(&self.game, &self.game.image, handle)?
        else {
            return Ok(None);
        };
        let pointer = reference
            .checked_sub(object.secondary())
            .ok_or("native command reference underflow")?;
        self.object(pointer, object)?;
        if self.game.field::<u64>(reference, 8)? != handle {
            return Err("native command reference identity mismatch");
        }
        Ok(Some(pointer))
    }

    fn referenced(&self, handle: u64, object: Object) -> Result<u32> {
        match self.reference(handle, object)? {
            Some(pointer) => self.owner(pointer, object),
            None => Ok(0),
        }
    }

    fn owner(&self, pointer: usize, object: Object) -> Result<u32> {
        use Object::*;
        let game = &self.game;
        let country_at = |address, offset| {
            let country = game.pointer(address, offset)?;
            game.check(country, COUNTRY, "command country link mismatch")?;
            game.field(country, ccountry::ID)
        };
        match object {
            Unit => game.field(pointer, cunit::ROSTER_OWNER),
            Group => game.field(pointer, corders_group::COUNTRY),
            Theatre => game.field(pointer, ctheatre::OWNER),
            Leader => game.field(pointer, cunit_leader::OWNER),
            IndustrialOrganisation => game.field(pointer, ORGANISATION_OWNER),
            Character => game.field(pointer, CHARACTER_COUNTRY),
            CountryReference => game.field(pointer, COUNTRY_REFERENCE_ID),
            CountryToken => game.field(pointer, COUNTRY_TOKEN_ID),
            DiplomaticAction | MarketAccessRequest => game.field(pointer, DIPLOMATIC_SENDER),
            Front | TheatreGroup => {
                let theatre = game.pointer(pointer, PARENT_THEATRE)?;
                self.object(theatre, Theatre)?;
                game.field(theatre, ctheatre::OWNER)
            }
            Fleet => country_at(pointer, FLEET_COUNTRY),
            Ace => country_at(pointer, ACE_OWNER),
            NavalTheatreGroup => country_at(pointer, NAVAL_GROUP_COUNTRY),
            Raid => {
                let owner = game.pointer(pointer, craid_instance::OWNER_OBJECT)?;
                game.check(owner, RAID_STATUS, "native command raid owner mismatch")?;
                let country = game.field::<i32>(owner, 8)?;
                Ok(country.max(0) as u32)
            }
            ProductionLine => {
                let status = game.pointer(pointer, cproduction_line::PRODUCTION_STATUS)?;
                country_at(status, cproduction_status::COUNTRY)
            }
            DivisionTemplate => {
                game.field(pointer, creferenced_division_template::COUNTRY_OPERAND_289A)
            }
            Conveyor => {
                let template = game.pointer(pointer, CONVEYOR_TEMPLATE)?;
                self.object(template, DivisionTemplate)?;
                self.owner(template, DivisionTemplate)
            }
            ConveyorLine => {
                let conveyor = game.pointer(pointer, PARENT_CONVEYOR)?;
                self.object(conveyor, Conveyor)?;
                self.owner(conveyor, Conveyor)
            }
            Ship => {
                let unit = game.pointer(pointer, naval::SHIP_TASK_FORCE)?;
                self.object(unit, Unit)?;
                game.field(unit, cunit::ROSTER_OWNER)
            }
            Wing => {
                let direct: i32 = game.field(pointer, WING_OVERRIDE)?;
                if direct > 0 {
                    return Ok(direct as u32);
                }
                let pool = game.pointer(pointer, WING_POOL)?;
                self.object(pool, WingPool)?;
                let air = game.pointer(pool, cair_wing_pool::OWNER)?;
                game.check(air, COUNTRY_AIR, "command wing owner mismatch")?;
                game.field(air, cstrategic_air::COUNTRY)
            }
            WingPool => {
                if game.field::<u64>(pointer, POOL_LAND_BASE)? != 0 {
                    return Ok(0);
                }
                self.referenced(game.field(pointer, POOL_SHIP)?, Ship)
            }
            AirGroup => self.referenced(
                game.field(pointer, cair_group::THEATRE_HANDLE)?,
                CountryReference,
            ),
            NavalCombat => Err("native naval command has no acting side"),
        }
    }

    fn owners(&self, command: usize, field: u32, object: Object) -> Result<u32> {
        let handles = self.game.array(command, field as usize, 8)?;
        let mut owner = 0;
        for ordinal in 0..handles.count {
            let address = handles
                .element(ordinal, 8)
                .ok_or("native command owner list incomplete")?;
            let Some(pointer) = self.reference(self.game.field(address, 0)?, object)? else {
                continue;
            };
            let country = self.owner(pointer, object)?;
            if country == 0 || country == owner {
                continue;
            }
            if owner != 0
                && self.canonical(country)?.canonical_slot != self.canonical(owner)?.canonical_slot
            {
                return Err("native command has different acting countries");
            }
            owner = country;
        }
        Ok(owner)
    }

    fn building(&self, definition: u32, id: u32) -> Result<u32> {
        use cprovince::buildings as status;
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
        if game.field::<u8>(template, TEMPLATE_ACTIVE)? == 0 {
            return Ok(0);
        }
        let states = game.array(self.state, cgame_state::STATES, 8)?;
        let state = game.pointer(states.element(id, 8).ok_or("command state missing")?, 0)?;
        game.check(state, STATE, "command state type mismatch")?;
        let status = state + STATE_BUILDINGS;
        game.check(status, BUILDING_STATUS, "command building status mismatch")?;
        if game.field::<u32>(state, STATE_ID)? != id || game.field::<u32>(status, status::ID)? != id
        {
            return Err("native command state identity mismatch");
        }
        let indices = game.array(status, status::BUILDING_INDICES, 4)?;
        let ordinal = game.field(template, TEMPLATE_ORDINAL)?;
        let index = game.field::<i32>(
            indices
                .element(ordinal, 4)
                .ok_or("building ordinal absent")?,
            0,
        )?;
        if index < 0 {
            return Ok(0);
        }
        let list = game.array(status, status::BUILDINGS, 8)?;
        let instance = game.pointer(
            list.element(index as u32, 8)
                .ok_or("building instance missing")?,
            0,
        )?;
        game.check(instance, BUILDING, "native command building mismatch")?;
        if game.pointer(instance, buildings::OWNER)? != status
            || game.pointer(instance, buildings::TEMPLATE)? != template
        {
            return Err("native command building identity mismatch");
        }
        let owner = game.field::<i32>(status, status::COUNTRY)?;
        if owner > 0 {
            Ok(owner as u32)
        } else {
            game.field(state, cstate::CONTROLLER)
        }
    }

    fn naval_side(
        &self,
        handle: u64,
        attacker: bool,
        actor: Option<u32>,
        player: i32,
    ) -> Result<Resolution> {
        let Some(country) = actor.filter(|&id| id != 0) else {
            return Ok(Resolution::Unknown);
        };
        let Some(combat) = self.reference(handle, Object::NavalCombat)? else {
            return Ok(Resolution::Unknown);
        };
        let game = &self.game;
        let side = game.pointer(
            combat,
            if attacker {
                NAVAL_ATTACKER
            } else {
                NAVAL_DEFENDER
            },
        )?;
        game.check(side, NAVAL_SIDE, "native command combat side mismatch")?;
        let count = game.field::<u32>(side, naval_side_layout::COUNTRY_COUNT)?;
        if count > game.field(self.state, cgame_state::COUNTRIES_COUNT)?
            || game.pointer(side, cnaval_combatant::COMBAT)? != combat
        {
            return Err("native command combat side identity mismatch");
        }
        let actor_slot = self.canonical(country)?.canonical_slot;
        let mut node = game.pointer(side, naval_side_layout::COUNTRIES)?;
        let mut belongs = false;
        let mut automatic = false;
        for _ in 0..count {
            let slot = self.canonical(game.field(node, 0)?)?.canonical_slot;
            belongs |= actor_slot == slot;
            automatic |= self.autonomous(slot)?;
            node = game.pointer(node, 16)?;
        }
        if node != 0 {
            return Err("native command combat side list mismatch");
        }
        Ok(if !belongs {
            Resolution::Automatic
        } else if player == 1 && automatic {
            Resolution::Unknown
        } else {
            Resolution::Country(country)
        })
    }

    fn source(
        &self,
        command: usize,
        source: Source,
        actor: Option<u32>,
        player: i32,
    ) -> Result<Resolution> {
        let game = &self.game;
        let country = match source {
            Source::Country(field) => game.field(command, field as usize)?,
            Source::Reference(field, object) => {
                self.referenced(game.field(command, field as usize)?, object)?
            }
            Source::References(field, object) => self.owners(command, field, object)?,
            Source::Pointer(field, object) => {
                let pointer = game.pointer(command, field as usize)?;
                if pointer == 0 {
                    return Ok(Resolution::Unknown);
                }
                let identity = self.object(pointer, object)?;
                if object == Object::DiplomaticAction
                    && executable_tables::commands()
                        .is_ok_and(|tables| tables.object(identity, Object::MarketAccessRequest))
                    && game.field::<u8>(pointer, MARKET_REQUEST_MANUAL)? == 0
                {
                    return Ok(Resolution::Automatic);
                }
                self.owner(pointer, object)?
            }
            Source::Province(field) => {
                let id = game.field(command, field as usize)?;
                let provinces = game.array(self.state, cgame_state::PROVINCES, 8)?;
                let province = game.pointer(
                    provinces.element(id, 8).ok_or("command province absent")?,
                    0,
                )?;
                game.check(province, PROVINCE, "command province type mismatch")?;
                if game.field::<u32>(province, cprovince::ID)? != id {
                    return Err("command province identity mismatch");
                }
                game.field(province, PROVINCE_CONTROLLER)?
            }
            Source::Building { definition, state } => self.building(
                game.field(command, definition as usize)?,
                game.field(command, state as usize)?,
            )?,
            Source::NavalSide { combat, side } => {
                return self.naval_side(
                    game.field(command, combat as usize)?,
                    game.field::<u8>(command, side as usize)? != 0,
                    actor,
                    player,
                );
            }
            Source::ScriptCountry { pointer, length } => {
                let count = game.field::<i32>(command, length as usize)?;
                if count < 0 {
                    return Err("invalid command script country count");
                }
                let raw = if count == 0 {
                    0
                } else {
                    game.field(game.pointer(command, pointer as usize)?, 0)?
                };
                if raw != 0 { raw } else { actor.unwrap_or(0) }
            }
        };
        Ok(if country == 0 {
            Resolution::Unknown
        } else {
            Resolution::Country(country)
        })
    }
}
