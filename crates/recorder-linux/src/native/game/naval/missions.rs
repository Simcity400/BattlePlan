use super::{
    Array, Country, FLEET, Game, Navy, Result, Rva, TableId, TableRows, TaskForceRow, cfleet,
    commanders::{MODIFIER, NAVY_LEADER},
    cunit,
    management::StrategicNavy,
    movement::{self, Task},
    task,
};
use crate::native::game::{
    CONVOYS,
    air::SUBUNIT,
    cores::words,
    diplomacy::{RELATION_STATUS, STATUS_OWNER},
    equipment::EQUIPMENT_POOL,
    modifiers::COUNTRY_MODIFIERS,
};
use engine_executable::modifier_keys;
use engine_native::{
    cequipment_variant::pool::ITEMS, cgame_state, creference_registry, crelation::status,
    ctask_force::mission_layout as layout, equipment_entry as entry, modifier_accumulator,
};
use engine_native_memory::modifier_cache::Value;
use engine_native_naval::{naval_mission_inputs as inputs, naval_patrol_inputs as patrol};
use engine_native_parts::{cconvoys, cdiplomacy_status_layout as diplomacy};
use replay_data::rows::{
    NavalMissionCommanderRow, NavalMissionCountryRow, NavalMissionLedgerRow,
    NavalMissionTaskForceRow, NavalPatrolMissionInputRow, Recorded,
};
use std::collections::{BTreeSet, HashMap, HashSet};

pub(super) const LOCAL: usize = 0x678;
const VALUES: usize = 0x10;
pub(super) const LEADER_MODIFIER: usize = 0x3d8;
const ATTACHMENT: Rva = Rva(0x435e778);
const HQ_COMMANDER: Rva = Rva(0x435eee8);
const HUBS: usize = 0x168;
const STRATEGIC_REGION: usize = 0xe8;
const CONTROLLER: usize = 0x1a8;
pub(super) const RANGE: usize = 0x1a8;
const RAIDING_FACTOR: usize = 0x1f0;
const SURFACE_DETECTION: usize = 0x130;
const CONVOY_STATUS: usize = 0x11c8;

pub(super) const TABLES: [TableId; 5] = [
    TableId::NavalMissionTaskForces,
    TableId::NavalDominanceTaskForceRanges,
    TableId::NavalPatrolMissionInputs,
    TableId::NavalMissionCountries,
    TableId::NavalMissionCommanders,
];

type Values = [Option<i64>; 9];

fn values<const N: usize>(
    game: &Game,
    address: usize,
    keys: &[u32; N],
) -> Result<[Option<i64>; N]> {
    let mut output = [Value::default(); N];
    modifier_accumulator::lookup_many_at(game, address, keys, &mut output)?;
    Ok(output.map(|value| value.present.then_some(value.raw)))
}

struct World<'a> {
    game: &'a Game,
    state: usize,
    designs: inputs::ConvoyDesigns,
    links: Vec<u32>,
    countries: HashMap<u32, Country>,
    regions: Array,
    weather: Array,
}

#[derive(Default)]
struct Demand {
    registered: HashSet<u64>,
    escort_first: HashSet<u64>,
    dominance_fleets: HashSet<u64>,
    countries: HashSet<u32>,
    escorts: HashSet<u32>,
    commanders: BTreeSet<(u32, u64, bool)>,
}

impl Demand {
    fn new(forces: &[TaskForceRow], ledgers: &[NavalMissionLedgerRow]) -> Self {
        let escorts: HashSet<_> = forces
            .iter()
            .filter(|row| row.mission == inputs::ESCORT)
            .map(|row| row.id)
            .collect();
        let mut demand = Self::default();
        for row in ledgers {
            demand.registered.extend(&row.task_forces);
            if row.task_forces.iter().any(|id| escorts.contains(id)) {
                demand.escort_first.extend(row.task_forces.first());
            }
        }
        for force in forces {
            if force.mission == 2 && demand.registered.contains(&force.id) {
                demand.dominance_fleets.insert(force.fleet);
            }
        }
        demand
    }
}

impl Navy {
    pub(super) fn missions(
        &self,
        game: &Game,
        state: usize,
        navies: &[(Country, StrategicNavy)],
        ledgers: &[NavalMissionLedgerRow],
    ) -> Result<[TableRows; 5]> {
        let mut world = World {
            game,
            state,
            designs: inputs::ConvoyDesigns::default(),
            links: words(game, game.array(state, cgame_state::COUNTRY_LINKS, 4)?)?,
            countries: navies
                .iter()
                .map(|(country, _)| (country.canonical_slot, *country))
                .collect(),
            regions: game.array(state, cgame_state::STRATEGIC_REGIONS, 8)?,
            weather: game.weather_regions(state)?,
        };
        let mut demand = Demand::new(&self.forces, ledgers);
        let mut tasks = Vec::new();
        let mut ranges = Vec::new();
        let mut patrols = Vec::new();
        for (fleet, roster) in self.fleets.iter().zip(&self.fleet_rosters) {
            let leader = game.field::<u64>(roster.pointer, super::FLEET_LEADER)?;
            for force in &self.forces[roster.entries.clone()] {
                let primary = inputs::MISSION_KINDS.contains(&force.mission);
                let include_range = primary || demand.dominance_fleets.contains(&force.fleet);
                let registered = demand.registered.contains(&force.id);
                if !include_range && !registered {
                    continue;
                }
                let index = self
                    .tasks
                    .binary_search_by_key(&force.id, |pair| pair.0)
                    .map_err(|_| "native naval mission missing from task force census")?;
                let pointer = self.tasks[index].1;
                let body = Task::read(game, pointer)?;
                if body.field::<u64>(cunit::HANDLE)? != force.id
                    || body.pointer(task::NAVAL_MISSION)? != game.site(movement::MISSION)?
                    || body.pointer(super::MISSION_TASK_FORCE)? != pointer
                    || body.field::<u32>(task::MISSION)? != force.mission
                {
                    return Err("native naval mission changed during capture");
                }
                let stats = body.pointer(cunit::STAT_BLOCK).and_then(|stats| {
                    game.check(
                        stats,
                        SUBUNIT,
                        "native naval mission statistics type mismatch",
                    )?;
                    Ok(stats)
                });
                let owner = body.field(task::NAVAL_MISSION + inputs::MISSION_OWNER)?;
                let (local, weather) = world.environment(pointer, &body)?;
                let headquarters = game.mission_headquarters(&body)?;
                demand.countries.insert(fleet.owner);
                if leader != 0 {
                    demand.commanders.insert((fleet.owner, leader, false));
                }
                for &hq in &headquarters {
                    if hq != 0 {
                        demand.commanders.insert((fleet.owner, hq, true));
                    }
                }
                let escort = demand.escort_first.contains(&force.id);
                if (include_range || escort)
                    && let Some(country) = world.country(owner)
                {
                    demand.countries.insert(country.id);
                    if escort {
                        demand.escorts.insert(country.id);
                    }
                }
                let mut convoy = false;
                if include_range {
                    let stats = stats?;
                    if (force.expeditionary_owner as i32) > 0
                        && let Some(country) = world.country(force.expeditionary_owner)
                    {
                        demand.countries.insert(country.id);
                    }
                    let mut row = game.mission_task(&body, stats, local, weather)?;
                    row.leader = leader;
                    row.headquarters = headquarters.into();
                    if force.mission == inputs::RAIDING {
                        convoy = world.raid(pointer, stats, &mut row);
                    }
                    if primary {
                        tasks.push(row);
                    } else {
                        ranges.push(row);
                    }
                } else {
                    let mut row = game.patrol_member(pointer, &body, stats, false)?;
                    row.local_detection_known = true;
                    row.local_detection = local[2];
                    row.weather_detection_known = true;
                    row.weather_detection = weather[2];
                    row.leader = leader;
                    row.headquarters_known = true;
                    row.headquarters = headquarters.into();
                    row.mission_owner = escort.then_some(owner);
                    patrols.push(row);
                    continue;
                }
                if registered {
                    let mut row = game.patrol_member(pointer, &body, stats, convoy)?;
                    row.mission_owner = Some(owner);
                    if convoy
                        && let Ok(spotting) =
                            world.spotting(fleet.owner, body.pointer(cunit::LOCATION)?)
                    {
                        row.targeted_spotting_known = true;
                        row.targeted_spotting = spotting;
                    }
                    patrols.push(row);
                }
            }
        }
        tasks.sort_unstable_by_key(|row| row.task_force);
        ranges.sort_unstable_by_key(|row| row.task_force);
        patrols.sort_unstable_by_key(|row| row.task_force);
        let mut countries = Vec::new();
        for (country, navy) in navies {
            if demand.countries.contains(&country.id) {
                countries.push(game.mission_country(
                    *country,
                    navy,
                    demand.escorts.contains(&country.id),
                )?);
            }
        }
        countries.sort_unstable_by_key(|row| row.country);
        let mut commanders = Vec::new();
        for (country, reference, hq) in demand.commanders {
            game.mission_commanders(country, reference, hq, &mut commanders)?;
        }
        Ok([
            TableRows::NavalMissionTaskForces(tasks),
            TableRows::NavalDominanceTaskForceRanges(ranges),
            TableRows::NavalPatrolMissionInputs(patrols),
            TableRows::NavalMissionCountries(countries),
            TableRows::NavalMissionCommanders(commanders),
        ])
    }
}

impl World<'_> {
    fn country(&self, raw: u32) -> Option<Country> {
        self.countries.get(self.links.get(raw as usize)?).copied()
    }

    fn environment(&self, pointer: usize, body: &Task) -> Result<(Values, Values)> {
        let location = body.pointer(cunit::LOCATION)?;
        if location == 0 {
            return Ok((Values::default(), Values::default()));
        }
        self.game.check(
            pointer + LOCAL,
            MODIFIER,
            "native task force modifier type mismatch",
        )?;
        let region = self
            .game
            .mission_region(self.game.pointer(location, STRATEGIC_REGION)?, self.regions)?
            .ok_or("native naval mission province missing strategic region")?;
        let weather = self.game.weather_modifiers(self.weather, region)?;
        Ok((
            values(
                self.game,
                pointer + LOCAL + VALUES,
                &inputs::TASK_FORCE_KEYS,
            )?,
            values(self.game, weather, &inputs::TASK_FORCE_KEYS)?,
        ))
    }

    fn spotting(&self, owner: u32, location: usize) -> Result<Option<i64>> {
        let game = self.game;
        let country = self
            .country(owner)
            .ok_or("native naval spotting country missing")?;
        let slot = |id: u32| {
            self.links
                .get(id as usize)
                .copied()
                .ok_or("native naval spotting country outside roster")
        };
        let selected = slot(game.field(location, CONTROLLER)?)?;
        let diplomacy = game.diplomacy(country.pointer)?;
        let matrix = game.array(diplomacy, diplomacy::RELATIONS, 8)?;
        let cell = matrix
            .element(selected, 8)
            .ok_or("native naval spotting relation outside matrix")?;
        let relation = game.pointer(cell, 0)?;
        game.check(
            relation,
            RELATION_STATUS,
            "native naval spotting relation type mismatch",
        )?;
        if game.pointer(relation, STATUS_OWNER)? != diplomacy
            || slot(game.field(relation, status::TARGET_COUNTRY)?)? != selected
        {
            return Err("native naval spotting relation ownership mismatch");
        }
        game.check(
            relation + status::MODIFIER,
            MODIFIER,
            "native naval spotting modifier type mismatch",
        )?;
        let [value] = values(
            game,
            relation + status::MODIFIER_ACCUMULATOR,
            &[modifier_keys::SPOTTING_CHANCE_AGAINST],
        )?;
        Ok(value)
    }

    fn convoy_country(&self, raw: u32) -> Option<Country> {
        if raw != 0 && *self.links.get(raw as usize)? != 0 {
            return self.country(raw);
        }
        Some(Country {
            pointer: self.game.naval_country(self.state, 0).ok()?,
            id: 0,
            canonical_slot: 0,
        })
    }

    fn raid(&mut self, pointer: usize, stats: usize, row: &mut NavalMissionTaskForceRow) -> bool {
        let game = self.game;
        let Some(mut grid) = inputs::read_raiding_grid_with(
            game,
            pointer,
            |region| game.mission_region(region, self.regions).ok().flatten(),
            |reference| creference_registry::resolve_linux(game, &game.image, reference),
        ) else {
            return false;
        };
        grid.read_convoy(
            |owner| {
                let Some(country) = self.convoy_country(owner) else {
                    return inputs::ConvoyDesign::default();
                };
                self.designs
                    .get_or_read(country, || game.convoy_design(country))
            },
            || inputs::read_source_speed_at(game, Some(stats), movement::BASE_SPEED),
        );
        row.raiding_region = grid.region;
        row.raiding_spotting = grid.spotting;
        row.raiding_targets = grid.targets;
        row.raiding_target_country = grid.target.country;
        row.raiding_target_convoys = grid.target.convoys;
        row.raiding_transport_invasion = grid.target.invasion;
        row.raiding_convoy_variant = grid.design.variant;
        row.raiding_convoy_surface_detection = grid.design.surface_detection;
        row.raiding_convoy_sub_detection = grid.design.sub_detection;
        row.raiding_convoy_visibility = grid.design.visibility;
        row.raiding_convoy_maximum_speed = grid.design.maximum_speed;
        row.raiding_source_speed = grid.source_speed.base;
        row.raiding_source_terrain_class = grid.source_speed.terrain_class;
        grid.has_live_target()
    }
}

impl Game {
    fn convoy_design(&self, country: Country) -> Result<inputs::ConvoyDesign> {
        let convoy = country.pointer + CONVOY_STATUS;
        self.check(convoy, CONVOYS, "native naval mission convoy type mismatch")?;
        if self.field::<u32>(convoy, cconvoys::COUNTRY)? != country.id {
            return Err("native naval mission convoy owner mismatch");
        }
        let pool = convoy + cconvoys::EQUIPMENT_POOL;
        self.check(
            pool,
            EQUIPMENT_POOL,
            "native convoy equipment pool type mismatch",
        )?;
        let list = self.array(pool, ITEMS, entry::STRIDE)?;
        inputs::first_in_pool(self, list, |pointer| self.variant(pointer))
    }

    pub(super) fn mission_headquarters(&self, body: &Task) -> Result<Vec<u64>> {
        let entries = Array::from_header(body.field(movement::HEADQUARTERS)?, 8)
            .ok_or("invalid native naval mission headquarters")?;
        self.naval_headquarters(entries)
    }

    pub(super) fn naval_headquarters(&self, entries: Array) -> Result<Vec<u64>> {
        let mut headquarters = Vec::new();
        for item in self.read_slots(entries)? {
            self.check(
                item,
                ATTACHMENT,
                "native naval mission headquarters type mismatch",
            )?;
            let commander = self.pointer(item, layout::HEADQUARTERS_COMMANDER)?;
            headquarters.push(if commander == 0 {
                0
            } else {
                self.check(
                    commander,
                    HQ_COMMANDER,
                    "native naval headquarters commander type mismatch",
                )?;
                self.field(commander, layout::COMMANDER_CHARACTER)?
            });
        }
        Ok(headquarters)
    }

    fn mission_task(
        &self,
        body: &Task,
        stats: usize,
        local: Values,
        weather: Values,
    ) -> Result<NavalMissionTaskForceRow> {
        let [
            local_coordination,
            local_speed,
            local_detection,
            local_spotting,
            local_range,
            local_range_factor,
            local_raiding,
            local_night_spotting,
            local_visibility,
        ] = local;
        let [
            weather_coordination,
            weather_speed,
            weather_detection,
            weather_spotting,
            weather_range,
            weather_range_factor,
            weather_raiding,
            weather_night_spotting,
            weather_visibility,
        ] = weather;
        let mission = task::NAVAL_MISSION;
        Ok(NavalMissionTaskForceRow {
            task_force: body.field(cunit::HANDLE)?,
            mission_owner: body.field(mission + inputs::MISSION_OWNER)?,
            raiding_factor: self.field(stats, RAIDING_FACTOR)?,
            range_base: self.field(stats, RANGE)?,
            fuel: body.field(layout::FUEL)?,
            fuel_requested: body.field(layout::FUEL + 8)?,
            underway: body.field(layout::UNDERWAY)?,
            replenishment: body.field(layout::REPLENISHMENT)?,
            replenishment_limit: body.field(layout::REPLENISHMENT + 4)?,
            range_fleet: self.reference(
                body.pointer(mission + inputs::MISSION_RANGE_FLEET)?,
                FLEET,
                cfleet::HANDLE_TYPE,
            )?,
            range_begin: body.field(mission + inputs::MISSION_RANGE)?,
            range_end: body.field(mission + inputs::MISSION_RANGE + 4)?,
            convoys: body.field(mission + inputs::MISSION_CONVOYS)?,
            local_coordination,
            local_speed,
            local_detection,
            local_spotting,
            local_range,
            local_range_factor,
            local_raiding,
            local_night_spotting,
            local_visibility,
            weather_coordination,
            weather_speed,
            weather_detection,
            weather_spotting,
            weather_range,
            weather_range_factor,
            weather_raiding,
            weather_night_spotting,
            weather_visibility,
            ..Default::default()
        })
    }

    fn patrol_member(
        &self,
        pointer: usize,
        body: &Task,
        stats: Result<usize>,
        convoy: bool,
    ) -> Result<NavalPatrolMissionInputRow> {
        let row = patrol::read_member_with(
            self,
            patrol::MemberLayout {
                mission_vtable: Some(self.site(movement::MISSION)?),
                surface_detection: SURFACE_DETECTION,
            },
            pointer,
            Some(body.field(task::NAVAL_MISSION)),
            Some(stats),
            convoy,
            |reference| creference_registry::resolve_linux(self, &self.image, reference),
        );
        Ok(NavalPatrolMissionInputRow {
            task_force: body.field(cunit::HANDLE)?,
            target: row.target,
            target_live: row.target_live,
            progress: row.progress,
            chance: row.chance,
            surface_detection: row.surface_detection,
            submarine_detection: row.submarine_detection,
            carrier_submarine_detection: row.carrier_submarine_detection,
            carrier_detection: row.carrier_detection,
            surface_visibility: row.surface_visibility,
            submarine_visibility: row.submarine_visibility,
            formation_class: row.formation_class,
            radar_cache: row.radar_cache,
            air_cache: row.air_cache,
            ..Default::default()
        })
    }

    fn mission_country(
        &self,
        country: Country,
        navy: &StrategicNavy,
        escort_needed: bool,
    ) -> Result<NavalMissionCountryRow> {
        let root = country.pointer + COUNTRY_MODIFIERS;
        let [
            coordination,
            speed,
            detection,
            spotting,
            range,
            range_factor,
            raiding,
            night_spotting,
            escort,
            visibility,
            weather_reduction,
            underway,
        ] = values(self, root, &inputs::COUNTRY_KEYS)?;
        let hubs =
            Array::from_header(navy.field(HUBS)?, 4).ok_or("invalid native naval mission hubs")?;
        let escort_tree = if escort_needed {
            self.modifier_trees(root, [modifier_keys::CONVOY_ESCORT_EFFICIENCY])
                .and_then(|[tree]| super::details::visible_tree(tree))
                .ok()
        } else {
            None
        };
        Ok(NavalMissionCountryRow {
            country: country.id,
            coordination,
            speed: speed.into(),
            detection: detection.into(),
            spotting: spotting.into(),
            range,
            range_factor,
            raiding,
            night_spotting: night_spotting.into(),
            escort,
            visibility: visibility.into(),
            weather_reduction,
            underway,
            hubs: words(self, hubs)?,
            escort_tree: Recorded::Value(escort_tree),
        })
    }

    fn mission_commanders(
        &self,
        country: u32,
        reference: u64,
        hq: bool,
        rows: &mut Vec<NavalMissionCommanderRow>,
    ) -> Result<()> {
        let mut push = |source: u8, values: Values| {
            let [
                coordination,
                speed,
                detection,
                spotting,
                range,
                range_factor,
                raiding,
                night_spotting,
                visibility,
            ] = values;
            rows.push(NavalMissionCommanderRow {
                country,
                reference,
                source,
                coordination,
                range,
                range_factor,
                raiding,
                speed: speed.into(),
                detection: detection.into(),
                spotting: spotting.into(),
                night_spotting: night_spotting.into(),
                visibility: visibility.into(),
            });
        };
        let read = |modifier: usize| {
            self.check(
                modifier,
                MODIFIER,
                "native mission commander modifier type mismatch",
            )?;
            values(self, modifier + VALUES, &inputs::TASK_FORCE_KEYS)
        };
        if !hq {
            let mut source = Values::default();
            if let Some(leader) = creference_registry::resolve_linux(self, &self.image, reference)?
            {
                self.check(leader, NAVY_LEADER, "native mission admiral type mismatch")?;
                if self.commander_handle(leader)? != reference {
                    return Err("native mission admiral identity mismatch");
                }
                source = read(leader + LEADER_MODIFIER)?;
            }
            push(0, source);
            return Ok(());
        }
        let mut sources = [Values::default(); 4];
        if let Some(modifiers) = self.naval_influence(reference)? {
            for (source, modifier) in sources.iter_mut().zip(modifiers) {
                *source = read(modifier)?;
            }
        }
        for (source, values) in (1..).zip(sources) {
            push(source, values);
        }
        Ok(())
    }
}
