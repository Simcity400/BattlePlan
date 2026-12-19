use super::{
    Array, Block, CLIENT_ASSIGNED, CLIENT_CONVOYS_BASE, CLIENT_COUNTRY, CLIENT_EFFICIENCY_A,
    CLIENT_EFFICIENCY_B, CLIENT_REQUIRED, CLIENT_RESERVATION, Game, Nation, RESERVATION, ROUTE,
    Result, Rva, Systems, Trade, canonical, country, exchanges::Import, map,
};
use crate::native::game::market;
use engine_production::{cpurchase_contract as contract, market_contract_manager as manager};
use replay_data::rows::ConvoyClientRow;
use std::collections::HashMap;

const SUPPLY_CLIENT: Rva = Rva(0x43b9ef0);
const SUPPLY_TRANSFERS: usize = 0xc0;
const SUPPLY_ROUTE: usize = 0x98;
const LEND_LEASE_ROUTE: usize = 0xb8;
const CONTRACT_ROUTE: usize = 0xc0;

pub(super) struct Client {
    pub(super) route: usize,
    pub(super) row: ConvoyClientRow,
}

impl Client {
    fn read<const N: usize>(
        game: &Game,
        body: &Block<N>,
        route: usize,
        threshold: i64,
        category: u8,
        [owner, other]: [u32; 2],
        [owner_ordinal, other_ordinal]: [Option<u32>; 2],
    ) -> Result<Self> {
        game.check(route, ROUTE, "native convoy client route type mismatch")?;
        if body.pointer(CLIENT_RESERVATION)? != game.site(RESERVATION)? {
            return Err("native convoy reservation type mismatch");
        }
        let handle = body.field(map::CLIENT_HANDLE_ID)?;
        let (route_class, route_country, route_other) = match category {
            map::SUPPLY_TRANSFER => (map::SUPPLY_ROUTE_CLASS, owner, handle),
            map::IMPORT => (map::DELIVERY_ROUTE_CLASS, other, owner),
            map::LEND_LEASE | map::MARKET => (map::DELIVERY_ROUTE_CLASS, owner, other),
            _ => return Err("unknown native convoy category"),
        };
        let a = body.field(CLIENT_EFFICIENCY_A)?;
        let b = body.field(CLIENT_EFFICIENCY_B)?;
        Ok(Self {
            route,
            row: ConvoyClientRow {
                owner_ordinal,
                other_ordinal,
                handle,
                category,
                owner,
                other,
                route_class,
                route_country,
                route_other,
                bad: map::efficiency_product(a, b) < i128::from(threshold),
                convoys_assigned: body.field(CLIENT_ASSIGNED)?,
                convoys_required: body.field(CLIENT_REQUIRED)?,
                efficiency_a: a.into(),
                efficiency_b: b.into(),
                convoys_base: body.field::<i32>(CLIENT_CONVOYS_BASE)?.into(),
            },
        })
    }
}

fn ordinal(game: &Game, object: usize, offset: usize, target: usize) -> Result<u32> {
    let mut found = None;
    for (ordinal, pointer) in game.pointers(object, offset)?.into_iter().enumerate() {
        if pointer == target && found.replace(ordinal as u32).is_some() {
            return Err("duplicate native convoy counterpart");
        }
    }
    found.ok_or("native convoy missing from counterpart list")
}

impl Trade<'_> {
    pub(super) fn clients(
        &self,
        imports: &[Import<'_>],
        systems: Systems<'_>,
        threshold: i64,
    ) -> Result<Vec<Client>> {
        let game = self.game;
        let links = self.links?;
        let nations = self.nations?;
        let by_slot: HashMap<_, _> = nations
            .iter()
            .map(|nation| (nation.country.canonical_slot, nation))
            .collect();
        let resolve = |id| -> Result<&Nation> {
            by_slot
                .get(&canonical(links, id)?)
                .copied()
                .ok_or("native convoy country is missing")
        };
        let mut clients = Vec::new();
        for import in imports {
            let deliveries = game.array(import.exporter.resources, country::DELIVERY_ROUTES, 8)?;
            let slot = deliveries
                .element(import.importer.country.canonical_slot, 8)
                .ok_or("native import delivery missing")?;
            clients.push(Client::read(
                game,
                &import.body,
                game.pointer(slot, 0)?,
                threshold,
                map::IMPORT,
                [import.importer.country.id, import.exporter.country.id],
                [None, None],
            )?);
        }
        for nation in nations {
            for (index, pointer) in game
                .pointers(nation.resources, map::LEND_LEASE_GIVEN)?
                .into_iter()
                .enumerate()
            {
                let body = Block::<{ LEND_LEASE_ROUTE + 8 }>::read(game, pointer)?;
                if body.pointer(0)? != game.site(market::LEND_LEASE)?
                    || body.pointer(market::GIVER_RESOURCES)? != nation.resources
                {
                    return Err("native lend-lease type or owner mismatch");
                }
                let receiver = resolve(body.field(market::RECEIVER)?)?;
                let received =
                    ordinal(game, receiver.resources, map::LEND_LEASE_RECEIVED, pointer)?;
                clients.push(Client::read(
                    game,
                    &body,
                    body.pointer(LEND_LEASE_ROUTE)?,
                    threshold,
                    map::LEND_LEASE,
                    [nation.country.id, receiver.country.id],
                    [Some(index as u32), Some(received)],
                )?);
            }
        }
        for (country, system) in systems? {
            let transfers =
                Array::from_header(system.field(SUPPLY_TRANSFERS)?, map::SUPPLY_TRANSFER_STRIDE)
                    .ok_or("invalid native supply transfers")?;
            for ordinal in 0..transfers.count {
                let address = transfers
                    .element(ordinal, map::SUPPLY_TRANSFER_STRIDE)
                    .ok_or("missing native supply transfer")?;
                let pointer = game.pointer(address, map::SUPPLY_TRANSFER_CLIENT)?;
                let body = Block::<{ SUPPLY_ROUTE }>::read(game, pointer)?;
                if body.pointer(0)? != game.site(SUPPLY_CLIENT)?
                    || canonical(links, body.field(CLIENT_COUNTRY)?)? != country.canonical_slot
                {
                    return Err("native supply convoy type or owner mismatch");
                }
                clients.push(Client::read(
                    game,
                    &body,
                    pointer + SUPPLY_ROUTE,
                    threshold,
                    map::SUPPLY_TRANSFER,
                    [country.id, 0],
                    [Some(ordinal), None],
                )?);
            }
        }
        let manager = game.pointer(self.state, market::MANAGER)?;
        if manager != 0 {
            for pointer in game.pointers(manager, manager::OWNED_CONTRACTS)? {
                game.check(
                    pointer,
                    market::CONTRACT,
                    "native market contract type mismatch",
                )?;
                let seller = resolve(game.field(pointer, contract::SELLER)?)?;
                let buyer = resolve(game.field(pointer, contract::BUYER)?)?;
                let order = |nation: &Nation, offset: usize| {
                    let status = game.pointer(nation.country.pointer, market::STATUS)?;
                    if game.pointer(status, market::MANAGER_LINK)? != manager {
                        return Err("native convoy market owner mismatch");
                    }
                    let table = game.array(manager, offset, manager::COUNTRY_VECTOR_STRIDE)?;
                    let header = table
                        .element(
                            nation.country.canonical_slot,
                            manager::COUNTRY_VECTOR_STRIDE,
                        )
                        .ok_or("native market country order missing")?;
                    ordinal(game, header, 0, pointer)
                };
                let sold = order(seller, manager::CONTRACT_TABLE_A)?;
                let bought = order(buyer, manager::CONTRACT_TABLE_B)?;
                let body = Block::<{ CONTRACT_ROUTE + 8 }>::read(game, pointer + market::CLIENT)?;
                if body.pointer(0)? != game.site(market::CLIENT_TYPE)? {
                    return Err("native market convoy type mismatch");
                }
                clients.push(Client::read(
                    game,
                    &body,
                    body.pointer(CONTRACT_ROUTE)?,
                    threshold,
                    map::MARKET,
                    [seller.country.id, buyer.country.id],
                    [Some(sold), Some(bought)],
                )?);
            }
        }
        clients.sort_unstable_by_key(|client| client.row.handle);
        if clients
            .windows(2)
            .any(|pair| pair[0].row.handle == pair[1].row.handle)
        {
            return Err("duplicate native convoy client handle");
        }
        Ok(clients)
    }
}
