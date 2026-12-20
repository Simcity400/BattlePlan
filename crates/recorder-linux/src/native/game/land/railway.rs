mod eta;

use super::{
    Array, Block, Country, Game, Recorded::Value, Result, Rva, Snapshot, THEATRE, TableId,
    TableRows, carmy, ccountry, cgame_state, ctheatre, cunit, movement::strategic, speed,
};
use crate::native::game::{
    BUILDING, air::SUBUNIT, buildings::OWNER, cores::words, naval::combat::TRANSFER, supply::rail,
};
use engine_native::{
    cbuilding, cnaval_unit_transfer as transfer, cprovince::definition, creference_registry,
    csub_unit_definition as stats,
};
use engine_native_parts::crailway_gun as gun;
use engine_railways::{cprovince_railway_info as info, crailway_manager};
use replay_data::rows::{OwnerTransportSpeedRow, RailwayGunCounterInputRow as Row, Retired};
use std::collections::BTreeSet;

const GROUP_ASSIGNEE: Rva = Rva(0x4484308);
const ARMY_GROUP_ASSIGNEE: Rva = Rva(0x44843d0);
const STRATEGIC_REGION: usize = 0xe8;
const NAME: usize = 0x258;
type Gun = Block<{ gun::ASSIGNEE + 8 }>;

struct Observation {
    row: Row,
    numerator: i64,
    rail: usize,
    building: usize,
}

struct World<'a> {
    game: &'a Game,
    state: usize,
    links: Array,
    provinces: Array,
    countries: &'a [Country],
}

impl Game {
    pub(super) fn railway_guns(
        &self,
        state: usize,
        links: Array,
        countries: &[Country],
        provinces: Array,
        snapshot: &mut Snapshot,
    ) {
        let world = World {
            game: self,
            state,
            links,
            countries,
            provinces,
        };
        let guns = world.roster();
        let speeds = guns
            .as_deref()
            .map_err(|&reason| reason)
            .and_then(|guns| world.speeds(guns));
        let rows = guns.map(|guns| {
            let speeds = speeds.as_deref().unwrap_or_default();
            guns.into_iter()
                .map(|gun| world.finish(gun, speeds))
                .collect()
        });
        snapshot.record(
            TableId::OwnerTransportSpeeds,
            speeds.map(TableRows::OwnerTransportSpeeds),
        );
        snapshot.record(
            TableId::RailwayGunCounterInputs,
            rows.map(TableRows::RailwayGunCounterInputs),
        );
    }
}

impl World<'_> {
    fn roster(&self) -> Result<Vec<Observation>> {
        let mut guns = Vec::new();
        for &country in self.countries {
            for gun in self
                .game
                .pointers(country.pointer, ccountry::RAILWAY_UNITS)?
            {
                guns.push(self.gun(country, gun)?);
            }
        }
        guns.sort_unstable_by_key(|gun| gun.row.gun);
        if guns
            .windows(2)
            .any(|pair| pair[0].row.gun == pair[1].row.gun)
        {
            return Err("native railway gun appears in multiple rosters");
        }
        Ok(guns)
    }

    fn speeds(&self, guns: &[Observation]) -> Result<Vec<OwnerTransportSpeedRow>> {
        if guns.is_empty() {
            return Ok(Vec::new());
        }
        let game = self.game;
        let regions = game.array(self.state, cgame_state::STRATEGIC_REGIONS, 8)?;
        let mut owners = BTreeSet::new();
        for row in guns
            .iter()
            .map(|gun| &gun.row)
            .filter(|row| (row.logical_owner as i32) > 0)
        {
            for &id in std::iter::once(&row.province)
                .chain(&row.ordinary_path)
                .chain(&row.alternate_path)
            {
                if id == 0 {
                    continue;
                }
                let pointer = self.province(id)?;
                if let Some(region) =
                    game.mission_region(game.pointer(pointer, STRATEGIC_REGION)?, regions)?
                {
                    owners.insert((row.logical_owner, region));
                }
            }
        }
        speed::transport_speeds(game, self.state, self.links, self.countries, &owners)
    }

    fn province(&self, id: u32) -> Result<usize> {
        let slot = self
            .provinces
            .element(id, 8)
            .ok_or("native railway gun province missing")?;
        let pointer = self.game.pointer(slot, 0)?;
        if self.game.province_id(pointer, self.provinces)? != id {
            return Err("native railway gun province identity mismatch");
        }
        Ok(pointer)
    }

    fn gun(&self, country: Country, pointer: usize) -> Result<Observation> {
        let game = self.game;
        let body = Gun::read(game, pointer)?;
        let (gun, class) = game.unit(pointer)?;
        if class != 13
            || body.field::<u64>(cunit::HANDLE)? != gun
            || creference_registry::resolve_linux(game, &game.image, gun)?
                != Some(pointer + carmy::SECONDARY_BASE)
        {
            return Err("native railway gun identity mismatch");
        }
        let roster_owner = body.field(cunit::ROSTER_OWNER)?;
        if strategic::slot(game, self.links, roster_owner)? != country.canonical_slot {
            return Err("native railway gun country mismatch");
        }
        let logical_owner = body.field(cunit::LOGICAL_OWNER)?;
        let province_id = |offset| match body.pointer(offset)? {
            0 => Ok(0),
            location => game.province_id(location, self.provinces),
        };
        let province = province_id(cunit::LOCATION)?;
        let route = |offset| {
            let list = Array::from_header(body.field(offset)?, 4)
                .ok_or("native railway gun path invalid")?;
            words(game, list)
        };
        let list = Array::from_header(body.field(cunit::COMBAT_REFERENCE_DATA)?, 8)
            .ok_or("native railway gun combat list invalid")?;
        let motion = game.unit_combat_motion(list, logical_owner, self.links, self.provinces)?;
        let transfer = body.pointer(cunit::NAVAL_TRANSFER_MEMBERSHIP)?;
        let action = if transfer != 0 {
            game.check(
                transfer,
                TRANSFER,
                "native railway gun transfer type mismatch",
            )?;
            let handle = game.field::<u64>(transfer, transfer::HANDLE)?;
            if handle >> 32 == 0
                || creference_registry::resolve_linux(game, &game.image, handle)? != Some(transfer)
            {
                return Err("native railway gun transfer registry mismatch");
            }
            game.field::<i32>(transfer, transfer::ACTION_STATUS)? != 0
        } else {
            false
        };
        let stats = body.pointer(cunit::STAT_BLOCK)?;
        game.check(
            stats,
            SUBUNIT,
            "native railway gun stat block type mismatch",
        )?;
        let rail = self.rail(province)?;
        let building = if rail == 0 {
            0
        } else {
            game.pointer(rail, info::BUILDING)?
        };
        let railway_building_level = if building == 0 {
            None
        } else {
            game.check(
                building,
                BUILDING,
                "native railway gun building type mismatch",
            )?;
            if game.pointer(building, OWNER)?
                != body.pointer(cunit::LOCATION)? + rail::PROVINCE_BUILDINGS
            {
                return Err("native railway gun building backlink mismatch");
            }
            Some(game.field(building, cbuilding::LEVEL)?)
        };
        let flag = |offset| body.field::<u8>(offset).map(|value| u8::from(value != 0));
        let theatre = body.pointer(cunit::THEATRE)?;
        let theatre = if theatre == 0
            || game
                .pointers(country.pointer, ccountry::THEATRES)?
                .contains(&theatre)
        {
            game.reference(theatre, THEATRE, ctheatre::REFERENCE_TYPE)
                .ok()
        } else {
            None
        };
        let assignee = body.pointer(gun::ASSIGNEE)?;
        let assignee_group = if assignee == 0 {
            0
        } else {
            let class = game.pointer(assignee, 0)?;
            if class != game.site(GROUP_ASSIGNEE)? && class != game.site(ARMY_GROUP_ASSIGNEE)? {
                return Err("native railway gun assignee type mismatch");
            }
            self.group(
                assignee
                    .checked_sub(gun::ASSIGNEE_BASE)
                    .ok_or("invalid native railway assignee")?,
            )?
        };
        let row = Row {
            gun,
            roster_owner,
            expeditionary_owner: body.field(cunit::EXPEDITIONARY_OWNER)?,
            logical_owner,
            province,
            naval_transfer: u8::from(transfer != 0),
            transfer_action_status: u8::from(action),
            exiled: flag(cunit::EXILED)?,
            retreat: flag(cunit::RETREAT)?,
            strategic_redeployment: flag(cunit::STRATEGIC_REDEPLOYMENT)?,
            reference_entry_count: body.field(gun::REFERENCE_ENTRY_COUNT)?,
            assignee_group,
            subunit_token: game.field(stats, stats::TOKEN)?,
            current_strength: body.field(gun::CURRENT_STRENGTH)?,
            maximum_strength: game.field(
                stats,
                super::subunit_stat(stats::PANEL_CACHE_FIELDS[0].0 as usize),
            )?,
            received_supply_ratio: body.field(cunit::RECEIVED_SUPPLY_RATIO)?,
            railway_building_level,
            target: province_id(cunit::MOVEMENT_TARGET)?,
            combat_role: motion.role,
            combat_province: motion.location,
            combat_count: list.count,
            attacking: u8::from(motion.attacking),
            ordinary_path: route(cunit::ORDINARY_ROUTE_DATA)?,
            alternate_path: route(cunit::ALTERNATE_ROUTE_DATA)?,
            name: Value(body.text(game, pointer, NAME).ok()),
            eta: Value(None),
            supply: Value(game.unit_supply_inputs(pointer).ok()),
            withdrawal: Value(body.field(cunit::WITHDRAWAL).ok()),
            fresh: Value(Some(self.fresh(&body, transfer != 0))),
            combat_references: Value(Some(motion.references)),
            transport: Value(Retired),
            theatre: Value(theatre),
            queued_actions: Value(body.field(cunit::QUEUED_ACTION_COUNT).ok()),
        };
        Ok(Observation {
            row,
            numerator: body.field(carmy::MOVEMENT_NUMERATOR)?,
            rail,
            building,
        })
    }

    fn group(&self, pointer: usize) -> Result<u64> {
        if pointer == 0 {
            return Ok(0);
        }
        let game = self.game;
        let group = game.orders_group(pointer)?;
        if creference_registry::resolve_linux(game, &game.image, group)? != Some(pointer) {
            return Err("native railway gun group registry mismatch");
        }
        Ok(group)
    }

    fn rail(&self, id: u32) -> Result<usize> {
        if id == 0 {
            return Ok(0);
        }
        let game = self.game;
        let manager = game.pointer(self.state, rail::RAIL_MANAGER)?;
        game.check(
            manager,
            rail::MANAGER,
            "native railway manager type mismatch",
        )?;
        let list = game.array(manager, crailway_manager::PROVINCE_INFO_TABLE, 8)?;
        if list.count != self.provinces.count {
            return Err("native railway gun rail roster mismatch");
        }
        let pointer = game.pointer(
            list.element(id, 8)
                .ok_or("missing native railway gun rail slot")?,
            0,
        )?;
        if pointer == 0 {
            return Ok(0);
        }
        game.check(
            pointer,
            rail::RAIL_INFO,
            "native railway gun rail info type mismatch",
        )?;
        let province = self.province(id)?;
        let definition = game.pointer(province, rail::DEFINITION)?;
        if game.field::<u32>(definition, definition::ID)? != id
            || game.pointer(pointer, info::PROVINCE_RECORD)? != definition
            || game.pointer(pointer, info::BUILDING_STATUS)? != province + rail::PROVINCE_BUILDINGS
        {
            return Err("native railway gun rail info backlink mismatch");
        }
        Ok(pointer)
    }
}
