mod access;
pub(super) mod reserve;
mod transport;
pub(super) use transport::transport_speeds;

use super::PROVINCE_CONTROLLER as CONTROLLER;
use super::{
    Army, Array, Block, Country, DivisionMovementRow, DivisionRow, Game, Land, PROVINCE_STATE,
    Recorded, Result, STATE_ID, Snapshot, TableId, TableRows, carmy, ccountry, cgame_state,
    templates,
};
use crate::native::game::{
    PROVINCE, STATE, cores::words, equipment::entries, modifiers::COUNTRY_MODIFIERS, read_blocks,
    supply::logistics,
};
use engine_executable::modifier_keys as keys;
use engine_native::{
    cprovince::{self, definition},
    crelation, cstate, modifier_accumulator,
};
use engine_native_parts::province_neighbour as edge;
use replay_data::rows::{
    CountryUnitSpeedEntryRow, MovementStateTermRow, RiverRelationRow, StateMovementTerms,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const DEFINITION: usize = 0xd8;
const STRATEGIC_REGION: usize = 0xe8;
const CONTROLLER_AREA: usize = 0xf0;

struct Context<'a> {
    game: &'a Game,
    state: usize,
    countries: &'a [Country],
    slots: Vec<u32>,
    links: Array,
}

struct Province {
    id: u32,
    flags: u8,
    controller: u32,
    state: usize,
    area: usize,
    region: usize,
    definition: usize,
}

#[derive(Default)]
struct Demand {
    states: BTreeMap<(u32, u32, u32), (usize, bool)>,
    areas: BTreeMap<(u32, u32), usize>,
    templates: BTreeSet<(u32, usize)>,
    land_edges: BTreeSet<(u32, u32, u32)>,
}

impl Land {
    pub(in crate::native::game) fn speed_terms(
        &mut self,
        game: &Game,
        state: usize,
        countries: &[Country],
        links: Array,
        provinces: Array,
        snapshot: &mut Snapshot,
    ) {
        game.railway_guns(state, links, countries, provinces, snapshot);
        let routes = Context::new(game, state, countries, links)
            .and_then(|world| Ok((world.locations(self, provinces)?, world)));
        let routes = routes.as_ref().map_err(|&reason| reason);
        snapshot.record(
            TableId::DivisionTransportSpeeds,
            routes.and_then(|(locations, world)| world.transport(locations, self)),
        );
        let inputs = routes
            .and_then(|(locations, world)| Ok((world.demand(self, locations)?, world, locations)));
        let inputs = inputs.as_ref().map_err(|&reason| reason);
        snapshot.record(
            TableId::MovementStateTerms,
            inputs.map(|(demand, world, _)| world.states(demand)),
        );
        snapshot.record(
            TableId::CoreSupplyAccess,
            inputs.map(|(demand, world, _)| world.access(demand, provinces)),
        );
        snapshot.record(
            TableId::CountryUnitSpeedEntries,
            inputs.and_then(|(demand, world, _)| world.entries(demand)),
        );
        snapshot.record(
            TableId::RiverRelations,
            inputs.and_then(|(demand, world, locations)| world.rivers(demand, locations)),
        );
    }
}

impl<'a> Context<'a> {
    fn new(game: &'a Game, state: usize, countries: &'a [Country], links: Array) -> Result<Self> {
        Ok(Self {
            game,
            state,
            countries,
            slots: words(game, links)?,
            links,
        })
    }

    fn country(&self, raw: u32) -> Result<Country> {
        let slot = self
            .slots
            .get(raw as usize)
            .ok_or("native movement owner outside country links")?;
        self.countries
            .iter()
            .find(|country| country.canonical_slot == *slot)
            .copied()
            .ok_or("native movement country absent")
    }

    fn locations(&self, land: &Land, provinces: Array) -> Result<HashMap<u32, Province>> {
        let mut ids = BTreeSet::new();
        for (division, movement) in land.divisions.iter().zip(&land.movement) {
            let movement = movement.as_ref().map_err(|&reason| reason)?;
            if !movement.path.is_empty() || movement.naval_transfer != 0 {
                ids.insert(division.province);
                ids.extend(movement.path.iter().copied());
            }
        }
        let ids: Vec<_> = ids.into_iter().collect();
        let roster = self.game.read_slots(provinces)?;
        let pointers = ids
            .iter()
            .map(|&id| {
                roster
                    .get(id as usize)
                    .copied()
                    .filter(|&p| p != 0)
                    .ok_or("native route outside province roster")
            })
            .collect::<Result<Vec<_>>>()?;
        let mut rows = HashMap::new();
        let mut definitions = Vec::new();
        read_blocks(
            self.game.pid,
            &pointers,
            |index, _, body: Block<{ CONTROLLER + 4 }>| {
                let id = ids[index];
                if body.pointer(0)? != self.game.site(PROVINCE)?
                    || body.field::<u32>(cprovince::ID)? != id
                {
                    return Err("native movement province identity mismatch");
                }
                let definition = body.pointer(DEFINITION)?;
                if definition == 0 {
                    return Err("native movement province definition absent");
                }
                definitions.push(definition);
                rows.insert(
                    id,
                    Province {
                        id,
                        definition,
                        flags: 0,
                        controller: body.field(CONTROLLER)?,
                        state: body.pointer(PROVINCE_STATE)?,
                        area: body.pointer(CONTROLLER_AREA)?,
                        region: body.pointer(STRATEGIC_REGION)?,
                    },
                );
                Ok(())
            },
        )?;
        read_blocks(
            self.game.pid,
            &definitions,
            |index, _, body: Block<{ definition::SIZE }>| {
                let id = ids[index];
                if body.field::<u32>(definition::ID)? != id {
                    return Err("native movement province definition mismatch");
                }
                rows.get_mut(&id)
                    .ok_or("missing native movement province")?
                    .flags = body.0[definition::TERRAIN_FLAGS];
                Ok(())
            },
        )?;
        Ok(rows)
    }

    fn demand(&self, land: &Land, locations: &HashMap<u32, Province>) -> Result<Demand> {
        let mut demand = Demand::default();
        for ((division, movement), source) in land
            .divisions
            .iter()
            .zip(&land.movement)
            .zip(&land.equipment)
        {
            let movement = movement.as_ref().map_err(|&reason| reason)?;
            if movement.naval_transfer != 0 {
                continue;
            }
            let Some(&destination) = movement.path.last() else {
                continue;
            };
            let location = &locations[&division.province];
            let terrain = |id| Ok((id, locations[&id].flags));
            let (ordinary, _) = carmy::organisation_movement::land_speed_demand(
                terrain(division.province),
                movement.path.iter().copied().map(terrain),
            );
            let owner = if division.expeditionary_owner as i32 > 0 {
                division.expeditionary_owner
            } else {
                division.roster_owner
            };
            if !ordinary?
                || !self.land_speed(
                    &mut demand,
                    division,
                    owner,
                    source.pointer,
                    (location, &locations[&destination]),
                    movement,
                )?
            {
                continue;
            }
            let mut from = location;
            for (index, &to) in movement.path.iter().enumerate() {
                let to = &locations[&to];
                if index != 0 && from.id == to.id {
                    continue;
                }
                if from.flags & to.flags & definition::LAND_FLAG != 0 {
                    demand.land_edges.insert((owner, from.id, to.id));
                }
                from = to;
            }
        }
        Ok(demand)
    }

    fn land_speed(
        &self,
        demand: &mut Demand,
        division: &DivisionRow,
        owner: u32,
        army: usize,
        (location, destination): (&Province, &Province),
        movement: &DivisionMovementRow,
    ) -> Result<bool> {
        let game = self.game;
        let strategic_check = match (movement.strategic_redeployment, movement.strategic_action) {
            (0, _) => false,
            (_, Recorded::Value(carmy::StrategicAction::Available(inputs))) => {
                if !inputs.blocked() {
                    return Ok(false);
                }
                false
            }
            (_, Recorded::Value(carmy::StrategicAction::Withheld(reason))) => {
                return Err(reason.reason());
            }
            _ => true,
        };
        let body = Army::read(game, army)?;
        if strategic_check
            && !game
                .strategic_redeployment(self.state, self.links, &body)
                .map_err(|failure| failure.reason())?
                .blocked()
        {
            return Ok(false);
        }
        if location.state != 0 {
            game.check(location.state, STATE, "native movement state type mismatch")?;
            let id = game.field(location.state, STATE_ID)?;
            let attacking = destination.controller as i32 > 0
                && self.slots.get(destination.controller as usize)
                    != self.slots.get(division.logical_owner as usize)
                && game
                    .movement_relation_pointer(
                        self.state,
                        self.links,
                        destination.controller,
                        division.logical_owner,
                    )
                    .and_then(|pair| game.movement_war(pair))
                    != Ok(false);
            demand
                .states
                .entry((id, division.roster_owner, owner))
                .and_modify(|(_, attack)| *attack |= attacking)
                .or_insert((location.state, attacking));
        }
        if body.0[carmy::EXILED] == 0 && carmy::linux_noncore_supply_bypass(&body.0)? == 0 {
            demand.areas.insert((owner, location.id), location.area);
        }
        demand
            .templates
            .insert((owner, body.pointer(carmy::STANDARD_TEMPLATE)?));
        Ok(true)
    }

    fn states(&self, demand: &Demand) -> TableRows {
        let mut rows = Vec::with_capacity(demand.states.len());
        for (&(state, roster, owner), &(pointer, attack)) in &demand.states {
            let terms = self.terms(pointer, roster, owner, attack).ok();
            rows.push(MovementStateTermRow {
                state,
                roster,
                owner,
                terms,
            });
        }
        TableRows::MovementStateTerms(rows)
    }

    fn terms(
        &self,
        state: usize,
        roster: u32,
        owner: u32,
        attack: bool,
    ) -> Result<StateMovementTerms> {
        let game = self.game;
        let controller = game.field(state, cstate::CONTROLLER)?;
        let accumulator = logistics::state_accumulator(game, state, roster, &self.slots)?;
        let relation = game.movement_relation(self.state, self.links, owner, controller)?;
        let (branch, relation_speed) = match relation {
            ccountry::MovementRelation::Friendly => (
                StateMovementTerms::FRIENDLY,
                entry(game, accumulator, keys::ARMY_SPEED_FACTOR_FOR_CONTROLLER)?,
            ),
            ccountry::MovementRelation::Enemy => (
                StateMovementTerms::ENEMY,
                entry(game, accumulator, keys::ENEMY_ARMY_SPEED_FACTOR)?,
            ),
            ccountry::MovementRelation::Neither => (StateMovementTerms::NEITHER, None),
        };
        let attack = if attack {
            entry(game, accumulator, keys::ARMY_ATTACK_SPEED_FACTOR)
        } else {
            Ok(None)
        };
        Ok(StateMovementTerms {
            army_speed: entry(game, accumulator, keys::ARMY_SPEED_FACTOR)?,
            attack_speed: attack.ok().flatten(),
            relation_speed,
            branch: if attack.is_err() {
                branch | StateMovementTerms::ATTACK_REFUSED
            } else {
                branch
            },
        })
    }

    fn entries(&self, demand: &Demand) -> Result<TableRows> {
        if demand.templates.is_empty() {
            return Ok(TableRows::CountryUnitSpeedEntries(Vec::new()));
        }
        let mut keys = BTreeSet::new();
        let mut units = templates::Units::new(self.game)?;
        for &(owner, template) in &demand.templates {
            keys.extend(
                units
                    .template_speed_keys(template)?
                    .into_iter()
                    .map(|key| (owner, key)),
            );
        }
        let rows = keys
            .into_iter()
            .map(|(country, key)| CountryUnitSpeedEntryRow {
                country,
                key,
                entry: self
                    .country(country)
                    .and_then(|owner| entry(self.game, owner.pointer + COUNTRY_MODIFIERS, key))
                    .ok(),
            })
            .collect();
        Ok(TableRows::CountryUnitSpeedEntries(rows))
    }

    fn rivers(&self, demand: &Demand, locations: &HashMap<u32, Province>) -> Result<TableRows> {
        let mut crossings = HashMap::new();
        let mut rivers = BTreeSet::new();
        for &(owner, from, to) in &demand.land_edges {
            let crossing = crossings
                .entry((from, to))
                .or_insert_with(|| locations[&from].crossing(self.game, to));
            if matches!((*crossing)?, Some(1..=3)) {
                rivers.insert((owner, locations[&to].controller));
            }
        }
        let mut rows = Vec::with_capacity(rivers.len());
        for (owner, controller) in rivers {
            let entry = self
                .game
                .movement_relation_pointer(self.state, self.links, owner, controller)
                .and_then(|relation| {
                    if relation == 0 {
                        return Ok(None);
                    }
                    entry(
                        self.game,
                        relation + crelation::status::MODIFIER_ACCUMULATOR,
                        keys::RIVER_CROSSING_FACTOR_AGAINST,
                    )
                });
            rows.push(RiverRelationRow {
                owner,
                controller,
                entry: entry.ok(),
            });
        }
        Ok(TableRows::RiverRelations(rows))
    }
}

impl Province {
    fn crossing(&self, game: &Game, target: u32) -> Result<Option<u8>> {
        let list = game.array(self.definition, definition::NEIGHBOURS, edge::STRIDE)?;
        let neighbours = entries::<{ edge::STRIDE }, _>(game, list, |body| {
            Ok((
                body.field::<u32>(edge::PROVINCE_ID)?,
                body.0[edge::CROSSING_KIND],
            ))
        })?;
        Ok(neighbours
            .into_iter()
            .find(|&(id, _)| id == target)
            .map(|(_, kind)| kind))
    }
}

fn entry(game: &Game, accumulator: usize, key: u32) -> Result<Option<i64>> {
    let value = modifier_accumulator::lookup_requested_at(game, accumulator, key)?;
    Ok(value.present.then_some(value.raw))
}
