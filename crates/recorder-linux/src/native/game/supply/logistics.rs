mod equipment;
mod inputs;
mod resources;
mod trade;

use super::{Array, Block, Country, Game, Result, Snapshot, Supply};
use crate::native::game::{
    STATE, cores::words, modifiers::Modifiers, read_blocks, resources as database,
};
use engine_native::{cgame_state, cstate};
use engine_resources::ccountry_resources as country;
use replay_data::rows::{SliceReadRow, TableId, TableRows};

const STATE_ID: usize = 0x48;
const COUNTRY_MODIFIERS: usize = 0x898;
const BASE_MODIFIERS: usize = 0x538;
const MODIFIER_HEADER: usize = 17;
const TEMPORARY_RESOURCES: usize = 0x880;
type StateData = Block<{ COUNTRY_MODIFIERS + MODIFIER_HEADER }>;
type Systems<'a> = Result<&'a [(Country, Supply)]>;

struct State {
    pointer: usize,
    id: u32,
    data: StateData,
}

struct Nation {
    country: Country,
    resources: usize,
}

fn nations(game: &Game, countries: &[Country], links: &[u32]) -> Result<Vec<Nation>> {
    let mut roster = Vec::with_capacity(countries.len());
    for &country in countries {
        let resources = game.pointer(country.pointer, database::RESOURCES)?;
        game.check(
            resources,
            database::COUNTRY_RESOURCES,
            "native country resources type mismatch",
        )?;
        let owner = game.field::<u32>(resources, country::OWNER)?;
        if links.get(owner as usize) != Some(&country.canonical_slot) {
            return Err("native country resource owner mismatch");
        }
        roster.push(Nation { country, resources });
    }
    Ok(roster)
}

fn states(game: &Game, state: usize) -> Result<Vec<State>> {
    let roster = game.slots(state, cgame_state::STATES)?;
    let mut rows = Vec::with_capacity(roster.len());
    let expected = game.site(STATE)?;
    read_blocks(
        game.pid,
        roster.get(1..).unwrap_or_default(),
        |index, pointer, data: StateData| {
            let id = index as u32 + 1;
            if data.pointer(0)? != expected || data.field::<u32>(STATE_ID)? != id {
                return Err("native resource state identity mismatch");
            }
            rows.push(State { pointer, id, data });
            Ok(())
        },
    )?;
    Ok(rows)
}

impl State {
    fn controller(&self) -> Result<u32> {
        self.data.field(cstate::CONTROLLER)
    }

    fn header(&self, offset: usize, stride: usize) -> Result<Array> {
        Array::from_header(self.data.field(offset)?, stride)
            .ok_or("invalid array in native resource state")
    }
}

pub(in crate::native::game) fn state_accumulator(
    game: &Game,
    state: usize,
    controller: u32,
    links: &[u32],
) -> Result<usize> {
    game.state_modifier_accumulator(state, controller, |id| inputs::canonical(links, id))
}

pub(in crate::native::game) fn bunker(
    game: &Game,
    state: usize,
    controller: u32,
    links: &[u32],
) -> Result<i64> {
    use engine_executable::modifier_keys::LAND_BUNKER_EFFECTIVENESS_FACTOR as KEY;
    if state == 0 {
        return Ok(0);
    }
    let accumulator = state_accumulator(game, state, controller, links)?;
    let operands =
        Modifiers::read(game)?.operands(game, KEY, b"MODIFIER_LAND_BUNKER_EFFECTIVENESS_FACTOR")?;
    Ok(operands
        .effective(engine_native::modifier_accumulator::lookup_at(game, accumulator, KEY)?.raw))
}

fn record(
    snapshot: &mut Snapshot,
    table: TableId,
    rows: Result<TableRows>,
    owners: impl Iterator<Item = u32>,
    hour: i32,
) {
    if rows.is_ok() {
        snapshot.reads.extend(owners.map(|owner| SliceReadRow {
            table: table.index() as u32,
            owner,
            sample_hour: hour,
        }));
    }
    snapshot.record(table, rows);
}

pub(super) fn capture(
    game: &Game,
    state: usize,
    roster: (&[Country], Systems<'_>),
    links: Array,
    hour: i32,
    full: bool,
    snapshot: &mut Snapshot,
) {
    let (countries, systems) = roster;
    equipment::capture(game, state, countries, systems, hour, full, snapshot);
    let links = words(game, links);
    let links = links.as_deref().map_err(|&reason| reason);
    let nations = links.and_then(|links| nations(game, countries, links));
    let nations = nations.as_deref().map_err(|&reason| reason);
    let modifiers = Modifiers::read(game);
    let resources = resources::definitions(game);
    let descriptors = resources.as_deref().map_err(|&reason| reason);
    record(
        snapshot,
        TableId::CountryBuildingResources,
        nations.and_then(|nations| resources::building_resources(game, nations, descriptors?)),
        countries.iter().map(|country| country.id),
        hour,
    );
    snapshot.record(
        TableId::CountryOilFactors,
        modifiers.and_then(|registry| resources::oil_factors(game, countries, registry)),
    );
    let states = states(game, state);
    let states = states.as_deref().map_err(|&reason| reason);
    let primary = states.and_then(|states| trade::read(game, states, nations?, false));
    let primary = primary.as_deref().map_err(|&reason| reason);
    snapshot.record(
        TableId::ResourceRights,
        primary.and_then(|primary| trade::rights(game, primary, countries, links?)),
    );
    let rights = states.and_then(|states| trade::read(game, states, nations?, true));
    let sources =
        primary.and_then(|primary| Ok([primary, rights.as_deref().map_err(|&reason| reason)?]));
    let trade = trade::Trade {
        game,
        state,
        states,
        countries,
        nations,
        links,
    };
    trade.capture(sources, systems, descriptors, modifiers, hour, snapshot);
    snapshot.scheduled(TableId::StrategicRegionWeights, hour, full, || {
        trade::weights(game, state)
    });
    let owners = || states.unwrap_or_default().iter().map(|state| state.id);
    record(
        snapshot,
        TableId::StateDynamicModifiers,
        states.and_then(|states| resources::dynamic_modifiers(game, states)),
        owners(),
        hour,
    );
    let amounts =
        states.and_then(|states| resources::amounts(game, states, descriptors?, modifiers?));
    if amounts.is_ok() {
        snapshot.reads.extend(owners().map(|owner| SliceReadRow {
            table: TableId::StateResources.index() as u32,
            owner,
            sample_hour: hour,
        }));
    }
    snapshot.group(
        [TableId::StateResources, TableId::StateTemporaryResources],
        amounts,
    );
    record(
        snapshot,
        TableId::StateResourceInputs,
        states.and_then(|states| {
            inputs::resources(game, states, primary?, links?, systems?, modifiers?)
        }),
        owners(),
        hour,
    );
    snapshot.scheduled(TableId::StateBuildingInputs, hour, full, || {
        inputs::buildings(game, states?, countries, links?, modifiers?)
    });
}
