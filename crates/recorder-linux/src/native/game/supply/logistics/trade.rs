mod clients;
mod exchanges;
mod routes;

use super::{
    Array, Block, Country, Game, Modifiers, Nation, Result, Snapshot, State, Systems, country,
    inputs::canonical, read_blocks, record, resources,
};
use engine_native::{cgame_state, modifier_accumulator};
use engine_resources::resource_map as map;
use engine_sites::Rva;
use replay_data::rows::{
    ResourceOriginRow, ResourceRightRow, StrategicRegionWeightRow, TableId, TableRows,
};
use std::collections::HashMap;

const ORIGIN: Rva = Rva(0x43bccd8);
const ROUTE: Rva = Rva(0x43bcc78);
const RESERVATION: Rva = Rva(0x4429020);
const BAD_EFFICIENCY_THRESHOLD: Rva = Rva(0x45ab6a8);
const REGION_WEIGHT: usize = 0xe8;
const CLIENT_COUNTRY: usize = 0x14;
const CLIENT_RESERVATION: usize = 0x18;
const CLIENT_ASSIGNED: usize = 0x20;
const CLIENT_REQUIRED: usize = 0x24;
const CLIENT_EFFICIENCY_A: usize = 0x40;
const CLIENT_EFFICIENCY_B: usize = 0x48;
const CLIENT_CONVOYS_BASE: usize = 0x70;
const ORIGIN_STATE: usize = 0x78;
const ORIGIN_EFFICIENCY: usize = 0x340;
const ORIGIN_ROUTE: usize = 0x348;
const ORIGIN_ROUTE_FACTOR: usize = 0x3d0;
const ORIGIN_RIGHTS: usize = 0x3d8;
type OriginData = Block<{ ORIGIN_RIGHTS + 16 }>;

pub(super) struct Origin<'a> {
    pub(super) country: Country,
    pub(super) state: &'a State,
    ordinal: u32,
    route: usize,
    body: OriginData,
}

pub(super) struct Trade<'a> {
    pub(super) game: &'a Game,
    pub(super) state: usize,
    pub(super) states: Result<&'a [State]>,
    pub(super) countries: &'a [Country],
    pub(super) nations: Result<&'a [Nation]>,
    pub(super) links: Result<&'a [u32]>,
}

impl Trade<'_> {
    pub(super) fn capture(
        &self,
        sources: Result<[&[Origin<'_>]; 2]>,
        systems: Systems<'_>,
        descriptors: Result<&[resources::Descriptor]>,
        registry: Result<Modifiers>,
        hour: i32,
        snapshot: &mut Snapshot,
    ) {
        let imports = self.imports();
        let imports = imports.as_deref().map_err(|&reason| reason);
        snapshot.record(
            TableId::ResourceExchanges,
            imports.and_then(|imports| self.exchanges(imports, descriptors?)),
        );
        let threshold = self
            .game
            .site(BAD_EFFICIENCY_THRESHOLD)
            .and_then(|address| self.game.field::<i64>(address, 0));
        let origins = sources
            .and_then(|sources| origins(self.game, sources, self.links?, registry?, threshold?));
        let clients = imports.and_then(|imports| self.clients(imports, systems, threshold?));
        let routes = origins
            .as_deref()
            .map_err(|&reason| reason)
            .and_then(|origins| {
                self.routes(origins, clients.as_deref().map_err(|&reason| reason)?)
            });
        snapshot.record(
            TableId::ResourceOrigins,
            origins.map(|origins| {
                TableRows::ResourceOrigins(origins.into_iter().map(|(_, row)| row).collect())
            }),
        );
        snapshot.record(
            TableId::ConvoyClients,
            clients.map(|clients| {
                TableRows::ConvoyClients(clients.into_iter().map(|client| client.row).collect())
            }),
        );
        snapshot.record(
            TableId::RegionalConvoyEfficiency,
            routes
                .as_ref()
                .map_err(|&reason| reason)
                .and_then(|routes| self.regional(routes)),
        );
        record(
            snapshot,
            TableId::TradeRoutes,
            routes.map(|routes| TableRows::TradeRoutes(routes.rows)),
            self.countries.iter().map(|country| country.id),
            hour,
        );
    }
}

pub(super) fn read<'a>(
    game: &Game,
    states: &'a [State],
    nations: &[Nation],
    rights: bool,
) -> Result<Vec<Origin<'a>>> {
    let by_pointer: HashMap<_, _> = states.iter().map(|state| (state.pointer, state)).collect();
    let mut output = Vec::new();
    let expected = game.site(ORIGIN)?;
    for nation in nations {
        let pointers = if rights {
            let array = game.array(
                nation.resources,
                map::RIGHTS_ORIGINS,
                map::RIGHTS_ORIGIN_STRIDE,
            )?;
            let mut pointers = Vec::with_capacity(array.count as usize);
            for index in 0..array.count {
                let address = array
                    .element(index, map::RIGHTS_ORIGIN_STRIDE)
                    .ok_or("missing native rights origin")?;
                let pointer = game.pointer(address, 0)?;
                if pointer == 0 {
                    return Err("null native rights origin");
                }
                pointers.push(pointer);
            }
            pointers
        } else {
            game.pointers(nation.resources, country::RESOURCE_ORIGINS)?
        };
        read_blocks(game.pid, &pointers, |ordinal, pointer, body: OriginData| {
            if body.pointer(0)? != expected {
                return Err("native resource origin type mismatch");
            }
            let state = *by_pointer
                .get(&body.pointer(ORIGIN_STATE)?)
                .ok_or("unregistered native resource origin state")?;
            output.push(Origin {
                country: nation.country,
                state,
                ordinal: ordinal as u32,
                route: pointer + ORIGIN_ROUTE,
                body,
            });
            Ok(())
        })?;
    }
    Ok(output)
}

pub(super) fn rights(
    game: &Game,
    origins: &[Origin<'_>],
    countries: &[Country],
    links: &[u32],
) -> Result<TableRows> {
    let ids: HashMap<_, _> = countries
        .iter()
        .map(|country| (country.canonical_slot, country.id))
        .collect();
    let mut rows = Vec::new();
    for origin in origins {
        let entries = Array::from_header(origin.body.field(ORIGIN_RIGHTS)?, map::RIGHTS_STRIDE)
            .ok_or("invalid native resource rights array")?;
        for ordinal in 0..entries.count {
            let address = entries
                .element(ordinal, map::RIGHTS_STRIDE)
                .ok_or("missing native resource right")?;
            let entry = Block::<{ map::RIGHTS_STRIDE }>::read(game, address)?;
            let holder = canonical(links, entry.field(4)?)?;
            rows.push(ResourceRightRow {
                ordinal,
                state: origin.state.id,
                resource: entry.field(0)?,
                holder: *ids
                    .get(&holder)
                    .ok_or("native resource rights holder outside roster")?,
            });
        }
    }
    rows.sort_unstable_by_key(|row| (row.state, row.resource));
    if rows
        .windows(2)
        .any(|pair| pair[0].state == pair[1].state && pair[0].resource == pair[1].resource)
    {
        return Err("duplicate native resource right");
    }
    Ok(TableRows::ResourceRights(rows))
}

fn origins(
    game: &Game,
    sources: [&[Origin<'_>]; 2],
    links: &[u32],
    registry: Modifiers,
    threshold: i64,
) -> Result<Vec<(usize, ResourceOriginRow)>> {
    let key = map::LOCAL_RESOURCES_FACTOR;
    let operands = registry.operands(game, key, b"MODIFIER_LOCAL_RESOURCES")?;
    let mut rows = Vec::new();
    for (list, origins) in sources.into_iter().enumerate() {
        for origin in origins {
            let body = &origin.body;
            if body.pointer(ORIGIN_ROUTE)? != game.site(ROUTE)?
                || body.pointer(CLIENT_RESERVATION)? != game.site(RESERVATION)?
                || canonical(links, body.field(CLIENT_COUNTRY)?)? != origin.country.canonical_slot
            {
                return Err("native resource route or convoy owner mismatch");
            }
            let accumulator = origin.state.accumulator(game, links, origin.country.id)?;
            let value = modifier_accumulator::lookup_at(game, accumulator, key)?;
            let efficiency = map::efficiency_product(
                body.field(CLIENT_EFFICIENCY_A)?,
                body.field(CLIENT_EFFICIENCY_B)?,
            );
            rows.push((
                origin.route,
                ResourceOriginRow {
                    ordinal: origin.ordinal,
                    state: origin.state.id,
                    country: origin.country.id,
                    list: list as u8,
                    efficiency: body.field(ORIGIN_EFFICIENCY)?,
                    route_factor: body.field(ORIGIN_ROUTE_FACTOR)?,
                    local_resources_factor: operands.effective(value.raw),
                    bad: efficiency < i128::from(threshold),
                    convoys_assigned: body.field(CLIENT_ASSIGNED)?,
                    convoys_required: body.field(CLIENT_REQUIRED)?,
                    convoys_base: body.field::<i32>(CLIENT_CONVOYS_BASE)?.into(),
                },
            ));
        }
    }
    rows.sort_unstable_by_key(|(_, row)| (row.state, row.country));
    if rows
        .windows(2)
        .any(|pair| pair[0].1.state == pair[1].1.state && pair[0].1.country == pair[1].1.country)
    {
        return Err("duplicate native resource origin");
    }
    Ok(rows)
}

pub(super) fn weights(game: &Game, state: usize) -> Result<TableRows> {
    let regions = game.array(state, cgame_state::STRATEGIC_REGIONS, 8)?;
    let mut rows = Vec::new();
    for pointer in game.read_slots(regions)? {
        if let Some(region) = game.mission_region(pointer, regions)? {
            rows.push(StrategicRegionWeightRow {
                region,
                weight: game.field(pointer, REGION_WEIGHT)?,
            });
        }
    }
    Ok(TableRows::StrategicRegionWeights(rows))
}
