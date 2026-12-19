use super::{
    Army, Array, CONTROLLER, CONTROLLER_AREA, COUNTRY_MODIFIERS, Context, Country, Game, HashMap,
    PROVINCE_STATE, Result, STATE, STATE_ID, STRATEGIC_REGION, carmy, ccountry::MovementRelation,
    cgame_state, cstate, entries, keys, modifier_accumulator, templates, transport::Transport,
    words,
};
use crate::native::game::{
    StateBody,
    air::SUBUNIT,
    land::{cunit, movement, template},
    modifiers::Modifiers,
};
use engine_native::{crelation, csub_unit_definition};
use engine_native_land::land_reinforcement_inputs::{
    AcclimatizationTerm, ContextRow, ModifierTerm, SupplyTerm, speed,
};
use engine_native_parts::{
    acclimatization_data as data, acclimatization_entry as entry,
    cdiplomacy_status_layout as diplomacy,
};
use engine_sites::{FixedToken, Rva};
use replay_data::rows::MovementDefines;

const SLOWEST_SPEED: (Rva, Rva) = (Rva(0x45b0ad8), Rva(0x445dfa8));
const NON_CORE_SUPPLY: (Rva, Rva) = (Rva(0x45b0e28), Rva(0x445eb40));
const NON_CORE_AIR_SUPPLY: (Rva, Rva) = (Rva(0x45b0e38), Rva(0x445eb78));
const SPECIAL_FORCES: usize = 0x5a7;
const AIR_DEFENSE: usize = 0x30;
const WEATHER_KEYS: [u32; 2] = [keys::ARMY_SPEED_FACTOR, keys::ARMY_ATTACK_SPEED_FACTOR];

pub(in crate::native::game::land) struct Reinforcement<'a> {
    world: Context<'a>,
    provinces: Array,
    definitions: Modifiers,
    flags: u32,
    defines: MovementDefines,
    slowest: i64,
    access: HashMap<(u32, usize), Result<bool>>,
    units: Option<Result<templates::Units<'a>>>,
    transport: Option<Result<Transport>>,
}

impl<'a> Reinforcement<'a> {
    pub(in crate::native::game::land) fn new(
        game: &'a Game,
        state: usize,
        provinces: Array,
        countries: &'a [Country],
        definitions: Modifiers,
        flags: u32,
    ) -> Result<Self> {
        let links = game.array(state, cgame_state::COUNTRY_LINKS, 4)?;
        Ok(Self {
            world: Context::new(game, state, countries, links)?,
            provinces,
            definitions,
            flags,
            defines: game.movement_defines(),
            slowest: game
                .scalar_define(SLOWEST_SPEED.0, SLOWEST_SPEED.1)
                .ok_or("native reserve speed define mismatch")?,
            access: HashMap::new(),
            units: None,
            transport: None,
        })
    }

    pub(in crate::native::game::land) fn share(
        &mut self,
        body: &Army,
        stats: &movement::Stats,
        base_speed: i64,
        leader: Option<usize>,
    ) -> Result<i64> {
        let game = self.world.game;
        let location = body.pointer(cunit::LOCATION)?;
        let region = game.pointer(location, STRATEGIC_REGION)?;
        let regions = game.array(self.world.state, cgame_state::STRATEGIC_REGIONS, 8)?;
        let region_id = game.mission_region(region, regions)?;
        let logical_owner = body.field(cunit::LOGICAL_OWNER)?;
        if body.pointer(carmy::NAVAL_TRANSFER_MEMBERSHIP)? != 0 {
            let id = region_id.ok_or("native reserve transfer region missing")?;
            let transport = self
                .transport
                .get_or_insert_with(|| Transport::new(&self.world, self.definitions));
            let inputs = transport.as_mut().map_err(|reason| *reason)?.inputs(
                &self.world,
                logical_owner,
                id,
                base_speed,
            )?;
            return speed::speed_share(base_speed, inputs.factor(), self.slowest);
        }
        let mut row = ContextRow::default();
        row.ids[0] = game.province_id(location, self.provinces)?;
        row.ids[5] = self.flags;
        row.ids[6] = u32::from(self.definitions.eligibility);
        row.flags[0] = body.field(carmy::RETREAT)?;
        row.flags[1] = body.field(cunit::WITHDRAWAL)?;
        row.flags[2] = body.field(carmy::EXILED)?;
        row.flags[3] = carmy::linux_noncore_supply_bypass(&body.0)?;
        if row.flags[0] != 0 {
            row.scalar_values[11] = self
                .defines
                .retreat_speed
                .ok_or("native reserve retreat speed missing")?;
        } else if row.flags[1] != 0 {
            row.scalar_values[12] = self
                .defines
                .withdrawal_speed
                .ok_or("native reserve withdrawal speed missing")?;
        }
        let state = game.pointer(location, PROVINCE_STATE)?;
        let destination = self.route(body, state, logical_owner, &mut row)?;
        self.infrastructure(destination, &mut row)?;
        let roster = body.field(cunit::ROSTER_OWNER)?;
        let expeditionary = body.field::<i32>(cunit::EXPEDITIONARY_OWNER)?;
        let owner = if expeditionary > 0 {
            expeditionary as u32
        } else {
            roster
        };
        let template = body.pointer(carmy::STANDARD_TEMPLATE)?;
        let supply = self.supply(owner, template, location, body, &mut row)?;
        let acclimatization = self.acclimatization(body, &mut row)?;
        let mut modifiers = Vec::new();
        let mut scope = |accumulator, scope, keys: &[u32]| {
            for &key in keys {
                let operands = self.definitions.registered_operands(game, key)?;
                let value = modifier_accumulator::lookup_requested_at(game, accumulator, key)?;
                modifiers.push(ModifierTerm {
                    scope,
                    key,
                    raw: value.raw,
                    present: u8::from(value.present),
                    metadata_flags: operands.flags,
                    feature_selector: operands.selector,
                });
            }
            Ok::<_, &'static str>(())
        };
        let country = self.world.country(owner)?.pointer + COUNTRY_MODIFIERS;
        scope(
            country,
            0,
            &[
                keys::ARMY_SPEED_FACTOR,
                keys::ARMY_ATTACK_SPEED_FACTOR,
                keys::OUT_OF_SUPPLY_FACTOR,
                keys::SPECIAL_FORCES_OUT_OF_SUPPLY_FACTOR,
                keys::ARMY_RETREAT_SPEED_FACTOR,
            ],
        )?;
        if let Some(leader) = leader {
            scope(
                leader,
                1,
                &[
                    keys::ARMY_SPEED_FACTOR,
                    keys::OUT_OF_SUPPLY_FACTOR,
                    keys::SPECIAL_FORCES_OUT_OF_SUPPLY_FACTOR,
                ],
            )?;
        }
        if state != 0 {
            game.check(state, STATE, "native reserve state type mismatch")?;
            row.ids[2] = game.field(state, STATE_ID)?;
            let controller = game.field(state, cstate::CONTROLLER)?;
            row.flags[6] = match game.movement_relation(
                self.world.state,
                self.world.links,
                owner,
                controller,
            )? {
                MovementRelation::Friendly => 1,
                MovementRelation::Enemy => 2,
                MovementRelation::Neither => 0,
            };
            let accumulator = game.state_modifiers(state, roster, self.world.links)?;
            scope(
                accumulator,
                2,
                &[
                    keys::ARMY_SPEED_FACTOR,
                    keys::ARMY_ATTACK_SPEED_FACTOR,
                    keys::ARMY_SPEED_FACTOR_FOR_CONTROLLER,
                    keys::ENEMY_ARMY_SPEED_FACTOR,
                ],
            )?;
        }
        scope(
            game.province_weather_modifiers(self.world.state, row.ids[0])?,
            3,
            &WEATHER_KEYS,
        )?;
        if let Some(id) = region_id {
            let weather = game.weather_regions(self.world.state)?;
            scope(game.weather_modifiers(weather, id)?, 4, &WEATHER_KEYS)?;
            self.air(logical_owner, region, stats, &mut row)?;
        }
        let unit_keys = self
            .units
            .get_or_insert_with(|| templates::Units::new(game))
            .as_mut()
            .map_err(|reason| *reason)?
            .template_speed_keys(template)?;
        scope(country, 6, &unit_keys)?;
        let factor = speed::movement_factor(&speed::Terms {
            context: &row,
            modifiers: &modifiers,
            supply: &supply,
            acclimatization: &acclimatization,
            transport: &[],
        })?;
        speed::speed_share(base_speed, factor, self.slowest)
    }

    fn route(&self, body: &Army, state: usize, owner: u32, row: &mut ContextRow) -> Result<usize> {
        let game = self.world.game;
        let path = Array::from_header(body.field(cunit::ORDINARY_ROUTE_DATA)?, 4)
            .ok_or("native reserve route invalid")?;
        let path = words(game, path)?;
        let Some(&first) = path.first() else {
            return Ok(state);
        };
        let province = |id| {
            let slot = self
                .provinces
                .element(id, 8)
                .ok_or("native reserve route point outside provinces")?;
            let pointer = game.pointer(slot, 0)?;
            if game.province_id(pointer, self.provinces)? != id {
                return Err("native reserve route province mismatch");
            }
            Ok(pointer)
        };
        row.ids[1] = first;
        let destination = province(path[path.len() - 1])?;
        let controller = game.field::<i32>(destination, CONTROLLER)?;
        if controller > 0
            && self.world.country(controller as u32)?.canonical_slot
                != self.world.country(owner)?.canonical_slot
        {
            let relation = game.movement_relation_pointer(
                self.world.state,
                self.world.links,
                controller as u32,
                owner,
            )?;
            row.flags[5] = u8::from(game.movement_war(relation)?);
        }
        game.pointer(province(first)?, PROVINCE_STATE)
    }

    fn infrastructure(&self, state: usize, row: &mut ContextRow) -> Result<()> {
        if state == 0 {
            return Ok(());
        }
        let game = self.world.game;
        game.check(
            state,
            STATE,
            "native reserve infrastructure state type mismatch",
        )?;
        let body = StateBody::read(game, state)?;
        let infrastructure = game.infrastructure()?;
        let building = infrastructure.movement.building(game, state, &body)?;
        row.flags[9] = 1;
        row.ids[3] = body.field(STATE_ID)?;
        row.scalar_values[22] = i64::from(infrastructure.movement.maximum);
        row.scalar_values[23] = infrastructure.per_level;
        if let Some(building) = building {
            row.flags[10] = 1;
            row.scalar_values[24] = i64::from(building.healthy);
        }
        Ok(())
    }

    fn air(
        &self,
        owner: u32,
        region: usize,
        stats: &movement::Stats,
        row: &mut ContextRow,
    ) -> Result<()> {
        let game = self.world.game;
        let owner = self.world.country(owner)?;
        let diplomacy = game.diplomacy(owner.pointer)?;
        if game.array(diplomacy, diplomacy::ENEMY_COUNTRIES, 4)?.count == 0 {
            let war = engine_sites::proven(FixedToken::WarRelation)?;
            let mut active = false;
            for relation in game.pointers(diplomacy, diplomacy::OWNED_RELATIONS)? {
                if game.field::<u32>(relation, crelation::TYPE_ID)? == war {
                    active = true;
                    break;
                }
            }
            if !active {
                return Ok(());
            }
        }
        row.flags[7] = 1;
        let power = game.reserve_air_power(self.world.state, owner, region)?;
        row.scalar_values[13..16].copy_from_slice(&power);
        if power[1] > 0 {
            let s = &mut row.scalar_values;
            s[16] = stats.field(movement::subunit_stat(AIR_DEFENSE))?;
            s[17] = self
                .defines
                .air_speed
                .ok_or("native reinforcement air speed missing")?;
            if s[16] != 0 {
                s[18] = self
                    .defines
                    .air_defense_denominator
                    .ok_or("native reinforcement air denominator missing")?;
                s[19] = self
                    .defines
                    .air_defense_reduction
                    .ok_or("native reinforcement air reduction missing")?;
            }
        }
        Ok(())
    }

    fn acclimatization(
        &self,
        body: &Army,
        row: &mut ContextRow,
    ) -> Result<Vec<AcclimatizationTerm>> {
        let base = carmy::ACCLIMATIZATION;
        let active = body.pointer(base + data::ACTIVE)?;
        if active == 0 {
            return Ok(Vec::new());
        }
        row.flags[4] = 1;
        row.scalar_values[0] = body.field(base + data::MAXIMUM)?;
        row.scalar_values[1] = self.world.game.field(active, data::CATEGORY_FACTOR)?;
        let list = Array::from_header(body.field(base + data::DATA)?, entry::STRIDE)
            .ok_or("native reserve acclimatization list invalid")?;
        entries::<{ entry::STRIDE }, _>(self.world.game, list, |item| {
            Ok(AcclimatizationTerm {
                active: u8::from(item.pointer(entry::CATEGORY)? == active),
                weight: item.field(entry::WEIGHT)?,
            })
        })
    }

    fn supply(
        &mut self,
        owner: u32,
        template: usize,
        location: usize,
        body: &Army,
        row: &mut ContextRow,
    ) -> Result<Vec<SupplyTerm>> {
        if row.flags[2] != 0 {
            return Ok(Vec::new());
        }
        let world = &self.world;
        let game = world.game;
        row.flags[11] = 1;
        let s = &mut row.scalar_values;
        s[2] = body.field(carmy::MAXIMUM_SUPPLY_GRACE)?;
        s[3] = body.field(carmy::REMAINING_SUPPLY_GRACE)?;
        s[4] = body.field(carmy::COUNTER_SUPPLY_STATUS)?;
        s[5] = i64::from(body.field::<i32>(carmy::OUT_OF_SUPPLY_DAYS)?);
        s[6] = self
            .defines
            .supply_grace
            .ok_or("native reinforcement supply grace missing")?;
        s[7] = self
            .defines
            .supply_days
            .ok_or("native reinforcement supply duration missing")?;
        s[8] = self
            .defines
            .out_of_supply_speed
            .ok_or("native reinforcement supply speed missing")?;
        if row.flags[3] == 0 {
            let area = game.pointer(location, CONTROLLER_AREA)?;
            let access = *self.access.entry((owner, area)).or_insert_with(|| {
                let country = world.country(owner)?;
                let capital = world.capital_area(country, self.provinces)?;
                world.supply_access(country, area, capital, self.provinces)
            });
            if !access? {
                row.flags[8] = 1;
                let (value, registration) = if body.field::<i64>(carmy::AIR_SUPPLY)? > 0 {
                    NON_CORE_AIR_SUPPLY
                } else {
                    NON_CORE_SUPPLY
                };
                s[9] = game
                    .scalar_define(value, registration)
                    .ok_or("native reinforcement supply scale missing")?;
            }
        }
        let counts = game.array(
            template,
            template::SUBUNIT_COUNTS,
            template::SUBUNIT_COUNT_STRIDE,
        )?;
        entries::<{ template::SUBUNIT_COUNT_STRIDE }, _>(game, counts, |item| {
            let unit = item.pointer(0)?;
            game.check(unit, SUBUNIT, "native reserve subunit mismatch")?;
            Ok(SupplyTerm {
                subunit: game.field(unit, csub_unit_definition::TOKEN)?,
                count: item.field(8)?,
                special: game.field(unit, SPECIAL_FORCES)?,
            })
        })
    }
}
