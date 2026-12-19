use super::super::{NODES, ROUTES_SUBTYPE_ZERO};
use super::{
    BASE_MODIFIERS, Block, COUNTRY_MODIFIERS, Country, Game, MODIFIER_HEADER, Modifiers, Result,
    State, Supply, resources::Values, trade::Origin,
};
use crate::native::{
    factories,
    game::{
        COUNTRY_PRODUCTION, Infrastructure,
        cores::STATE_PROVINCES,
        equipment::{entries, visit_entries},
        modifiers,
    },
};
use engine_executable::modifier_keys as keys;
use engine_native::{ccountry_supply_system as supply, cproduction_status, cprovince, cstate};
use engine_native_parts::supply_node_layout as node;
use replay_data::rows::{Recorded, StateBuildingInputRow, StateResourceInputRow, TableRows};
use std::collections::{HashMap, HashSet};

const COUNTRY_MODIFIER_STRIDE: usize = 0xc0;
const BUCKET_ACCUMULATOR: usize = 0x20;
const EXTRA_SHARED_SLOTS: usize = 0x808;
const RECRUITMENT: [u32; 4] = [
    keys::LOCAL_MANPOWER,
    keys::LOCAL_NON_CORE_MANPOWER,
    keys::RECRUITABLE_POPULATION,
    keys::RECRUITABLE_POPULATION_FACTOR,
];
const INFRASTRUCTURE: u32 = keys::LOCAL_RESOURCE_GAIN_EFFICIENCY_PER_INFRASTRUCTURE;

pub(super) fn canonical(links: &[u32], raw: u32) -> Result<u32> {
    if raw == 0 {
        return Ok(0);
    }
    links
        .get(raw as usize)
        .copied()
        .filter(|&slot| slot != 0)
        .ok_or("native state country link missing")
}

impl Game {
    pub(in crate::native::game) fn state_modifier_accumulator(
        &self,
        state: usize,
        owner: u32,
        resolve: impl Fn(u32) -> Result<u32>,
    ) -> Result<usize> {
        self.check(state, super::STATE, "native state modifier type mismatch")?;
        let header = Block::read(self, state + COUNTRY_MODIFIERS)?;
        self.state_modifier_probe(state, header, owner, resolve)
    }

    fn state_modifier_probe(
        &self,
        state: usize,
        header: Block<MODIFIER_HEADER>,
        raw: u32,
        resolve: impl Fn(u32) -> Result<u32>,
    ) -> Result<usize> {
        let base = state + BASE_MODIFIERS;
        let count = header.field::<u32>(8)?;
        if count == 0 {
            return Ok(base);
        }
        let pointer = header.pointer(0)?;
        let mask = header.field::<u32>(12)?;
        let length = mask
            .checked_add(1)
            .filter(|length| length.is_power_of_two() && *length <= i32::MAX as u32)
            .ok_or("invalid native state modifier hash extent")?;
        let limit = length + u32::from(header.field::<u8>(16)?);
        if count > limit || pointer == 0 {
            return Err("invalid native state modifier hash population");
        }
        let target = if raw == 0 { 0 } else { resolve(raw)? };
        let first = target & mask;
        for (distance, index) in (first..limit).enumerate() {
            let address = pointer + index as usize * COUNTRY_MODIFIER_STRIDE;
            let bucket = Block::<12>::read(self, address)?;
            if usize::from(bucket.field::<u8>(4)?) <= distance {
                return Ok(base);
            }
            let id = bucket.field::<u32>(8)?;
            if id == raw || (id != 0 && raw != 0 && resolve(id)? == target) {
                return Ok(address + BUCKET_ACCUMULATOR);
            }
        }
        Err("native state modifier probe exceeded its allocation")
    }
}

impl State {
    pub(super) fn accumulator(&self, game: &Game, links: &[u32], raw: u32) -> Result<usize> {
        let header = Block(self.data.field(COUNTRY_MODIFIERS)?);
        game.state_modifier_probe(self.pointer, header, raw, |id| canonical(links, id))
    }

    fn level(&self, game: &Game, infrastructure: &Infrastructure) -> Result<Option<i32>> {
        let building = infrastructure
            .movement
            .building(game, self.pointer, &self.data)?;
        Ok(building.map(|value| i32::from(value.level)))
    }
}

fn supplied(
    game: &Game,
    systems: &[(Country, Supply)],
    origins: &HashSet<(u32, usize)>,
) -> Result<HashSet<(u32, u32)>> {
    let controllers: HashSet<_> = origins.iter().map(|&(slot, _)| slot).collect();
    let mut supplied = HashSet::new();
    for (country, system) in systems {
        if !controllers.contains(&country.canonical_slot) {
            continue;
        }
        let companion = system.pointer(supply::COMPANION)?;
        let routes = game.array(companion, ROUTES_SUBTYPE_ZERO, 8)?;
        let nodes = game.array(companion, NODES, node::STRIDE)?;
        let nodes = entries::<{ node::STRIDE }, _>(game, nodes, |body| {
            Ok((
                body.field::<u32>(node::INDEX)?,
                body.field::<u32>(node::PROVINCE)?,
                body.field::<i64>(node::ROUTE_VALUE)?,
            ))
        })?;
        visit_entries::<8>(game, routes, |_, pair| {
            let index = pair.field::<u32>(4)?;
            if index == u32::MAX {
                return Ok(());
            }
            let province = pair.field::<u32>(0)?;
            let &(node_index, node_province, value) = nodes
                .get(index as usize)
                .ok_or("native resource route node missing")?;
            if node_index != index || node_province != province {
                return Err("native resource route node identity mismatch");
            }
            if value > 0 {
                supplied.insert((country.canonical_slot, province));
            }
            Ok(())
        })?;
    }
    Ok(supplied)
}

fn has_supply(
    game: &Game,
    state: &State,
    slot: u32,
    supplied: &HashSet<(u32, u32)>,
) -> Result<bool> {
    let mut found = false;
    let addresses = game.read_slots(state.header(STATE_PROVINCES, 8)?)?;
    if addresses.contains(&0) {
        return Err("native resource state has a missing province");
    }
    let expected = game.site(crate::native::game::PROVINCE)?;
    crate::native::game::read_blocks::<{ cprovince::ID + 4 }>(
        game.pid,
        &addresses,
        |_, _, province| {
            if province.pointer(0)? != expected {
                return Err("native resource province type mismatch");
            }
            found |= supplied.contains(&(slot, province.field(cprovince::ID)?));
            Ok(())
        },
    )?;
    Ok(found)
}

pub(super) fn resources(
    game: &Game,
    states: &[State],
    primary: &[Origin<'_>],
    links: &[u32],
    systems: &[(Country, Supply)],
    registry: Modifiers,
) -> Result<TableRows> {
    let origins = primary
        .iter()
        .map(|origin| (origin.country.canonical_slot, origin.state.pointer))
        .collect();
    let supplied = supplied(game, systems, &origins)?;
    let infrastructure = game.infrastructure()?;
    let mut keys = RECRUITMENT.to_vec();
    keys.extend([keys::STATE_RESOURCES_FACTOR, INFRASTRUCTURE]);
    let mut values = Values::new(game, registry, keys)?;
    let mut rows = Vec::with_capacity(states.len());
    for state in states {
        let controller = state.controller()?;
        let slot = if controller as i32 > 0 {
            canonical(links, controller)?
        } else {
            0
        };
        let origin = origins.contains(&(slot, state.pointer));
        let level = if origin {
            state.level(game, &infrastructure)?
        } else {
            None
        };
        let base = state.pointer + BASE_MODIFIERS;
        values.read(game, base)?;
        let global_factor = values.get(keys::STATE_RESOURCES_FACTOR)?;
        let mut recruitment = [None; 4];
        if slot != 0 {
            let selected = state.accumulator(game, links, controller)?;
            if selected != base {
                values.read(game, selected)?;
            }
            for (item, key) in recruitment.iter_mut().zip(RECRUITMENT) {
                *item = Some(values.get(key)?);
            }
        }
        rows.push(StateResourceInputRow {
            state: state.id,
            gate: state.data.field(cstate::RESOURCE_MODIFIER_GATE)?,
            global_factor,
            origin: u8::from(origin),
            infrastructure_level: level,
            infrastructure_modifier: if level.is_some() {
                values.get(INFRASTRUCTURE)?
            } else {
                0
            },
            supply_route: u8::from(origin && has_supply(game, state, slot, &supplied)?),
            local_manpower: Recorded::Value(recruitment[0]),
            local_noncore_manpower: Recorded::Value(recruitment[1]),
            recruitment_add: Recorded::Value(recruitment[2]),
            recruitment_factor: Recorded::Value(recruitment[3]),
        });
    }
    Ok(TableRows::StateResourceInputs(rows))
}

fn building_keys() -> Result<[u32; 8]> {
    let names = keys::names().map_err(|_| "native building modifier names unavailable")?;
    let mut keys = [0; 8];
    for (key, expected) in keys.iter_mut().zip(cstate::building_inputs::NAMES) {
        let index = names
            .iter()
            .position(|name| name.as_bytes() == expected)
            .ok_or("native building modifier missing from executable table")?;
        *key = index as u32;
    }
    Ok(keys)
}

pub(super) fn buildings(
    game: &Game,
    states: &[State],
    countries: &[Country],
    links: &[u32],
    registry: Modifiers,
) -> Result<TableRows> {
    let keys = building_keys()?;
    let [
        slots,
        slot_factor,
        global,
        global_factor,
        factories,
        energy,
        infrastructure,
        consumption,
    ] = keys;
    let mut values = Values::new(game, registry, keys.to_vec())?;
    let mut modifiers = HashMap::with_capacity(countries.len());
    let expected = factories::vtables(game)?[0];
    for country in countries {
        let production = game.pointer(country.pointer, COUNTRY_PRODUCTION)?;
        if game.pointer(production, 0)? != expected
            || game.pointer(production, cproduction_status::COUNTRY)? != country.pointer
        {
            return Err("native state building production owner mismatch");
        }
        values.read(game, country.pointer + modifiers::COUNTRY_MODIFIERS)?;
        modifiers.insert(
            country.canonical_slot,
            (
                values.get(global)?,
                values.get(global_factor)?,
                values.get(consumption)?,
                game.field::<i64>(production, cproduction_status::FACTORY_ENERGY_FACTOR)?,
            ),
        );
    }
    let mut rows = Vec::with_capacity(states.len());
    for state in states {
        let owner = state.data.field::<u32>(cstate::OWNER)?;
        let controller = state.controller()?;
        let owner_country = modifiers.get(&canonical(links, owner)?);
        let controller_country = modifiers.get(&canonical(links, controller)?);
        let owner_values = state.accumulator(game, links, owner)?;
        let controller_values = if controller == owner {
            owner_values
        } else {
            state.accumulator(game, links, controller)?
        };
        values.read(game, owner_values)?;
        let local_building_slots = Some(values.get(slots)?);
        let local_building_slots_factor = Some(values.get(slot_factor)?);
        if controller_values != owner_values {
            values.read(game, controller_values)?;
        }
        rows.push(StateBuildingInputRow {
            state: state.id,
            owner,
            controller,
            extra_shared_slots: state.data.field(EXTRA_SHARED_SLOTS)?,
            local_building_slots,
            local_building_slots_factor,
            global_building_slots: owner_country.map(|values| values.0),
            global_building_slots_factor: owner_country.map(|values| values.1),
            local_factories: Some(values.get(factories)?),
            local_factory_energy_consumption: Some(values.get(energy)?),
            local_factory_energy_consumption_per_infrastructure: Some(values.get(infrastructure)?),
            factory_energy_consumption: controller_country.map(|values| values.2),
            factory_energy_factor: controller_country.map(|values| values.3),
        });
    }
    Ok(TableRows::StateBuildingInputs(rows))
}
