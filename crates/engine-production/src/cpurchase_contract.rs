
use engine_native_memory::{Memory, read, walk::Outcome};
use engine_native::ccountry;
use crate::{cequipment_market_status, market_contract_manager::Contracts};
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x29e83d0);
pub const ID_TYPE: usize = 0x08;
pub const ID: usize = 0x0c;
pub const REGISTERED: usize = 0x10;
pub const TYPE: u32 = 81;
pub const SELLER: usize = 0x58;
pub const BUYER: usize = 0x5c;
pub const SPEED: usize = 0xc0;
pub const CONVOYS_ASSIGNED: usize = 0x118;
pub const EFFICIENCY: usize = 0x1c0;
pub const DAYS: usize = 0x1d0;
pub const FACTORY_PROGRESS: usize = 0x1e0;
pub const EQUIPMENT_PROGRESS: usize = 0x1e8;
pub const COMPLETED: usize = 0x25c;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub id: u64,
    pub seller: u32,
    pub buyer: u32,
    pub speed: i32,
    pub convoys_assigned: i32,
    pub convoys_total: i32,
    pub route_efficiency_sum_raw: i64,
    pub route_days: i32,
    pub factory_cic_progress_raw: i64,
    pub equipment_transfer_progress_raw: i64,
    pub collected_raw: i64,
    pub completed_deliveries: i32,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Membership {
    pointer: usize,
    seller_slot: u32,
    buyer_slot: u32,
    matches: u32,
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Outcome {
    walk_buffer(memory, base, game_state, engine_native_memory::walk::Buffer::Count, engine_native_memory::walk::Buffer::Count)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
    scratch: &mut Vec<Membership>,
) -> Outcome {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
        engine_native_memory::walk::Buffer::Growing(scratch),
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: engine_native_memory::walk::Buffer<'_, Row>,
    scratch: engine_native_memory::walk::Buffer<'_, Membership>,
) -> Outcome {
    match walk_inner(memory, base, game_state, output, scratch) {
        Ok(outcome) => outcome,
        Err(reason) => Outcome::Unavailable { reason },
    }
}

fn walk_inner(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
    mut scratch: engine_native_memory::walk::Buffer<'_, Membership>,
) -> Result<Outcome, &'static str> {
    let contracts = Contracts::read(memory, game_state)?;
    let countries = ccountry::Reader::new(memory, base, game_state)?;
    let mut corroborated = false;
    for slot in 1..countries
        .count()
        .min(contracts.sellers.count)
        .min(contracts.buyers.count)
    {
        if let Some(country) = countries.at(slot)? {
            cequipment_market_status::verify_manager(memory, country.pointer, contracts.pointer)?;
            corroborated = true;
            break;
        }
    }
    if !corroborated {
        return Err("market manager has no authenticated country backlink");
    }
    output.ensure(contracts.owned.count as usize)?;
    scratch.ensure(contracts.owned.count as usize)?;
    let len = (contracts.owned.count as usize)
        .min(output.len())
        .min(scratch.len());
    for (index, row) in output[..len].iter_mut().enumerate() {
        let pointer = contracts
            .owned
            .element(index as u32, 8)
            .and_then(|p| read::<u64>(memory, p))
            .and_then(|p| usize::try_from(p).ok())
            .filter(|&p| p != 0)
            .ok_or("owned market contract pointer unreadable or null")?;
        *row = read_row(memory, base, pointer)?;
        let seller = countries.resolve(row.seller)?;
        let buyer = countries.resolve(row.buyer)?;
        cequipment_market_status::verify_manager(memory, seller.pointer, contracts.pointer)?;
        cequipment_market_status::verify_manager(memory, buyer.pointer, contracts.pointer)?;
        scratch[index] = Membership {
            pointer,
            seller_slot: seller.canonical_slot,
            buyer_slot: buyer.canonical_slot,
            matches: 0,
        };
    }
    output[..len].sort_unstable_by_key(|row| row.id);
    if output[..len]
        .windows(2)
        .any(|pair| pair[0].id == pair[1].id)
    {
        return Err("duplicate owned market contract id");
    }
    verify_memberships(memory, contracts.sellers, &mut scratch[..len], true)?;
    verify_memberships(memory, contracts.buyers, &mut scratch[..len], false)?;
    let unread_rows = contracts.owned.count - len as u32;
    Ok(if unread_rows == 0 {
        Outcome::Rows { len }
    } else {
        Outcome::Truncated { len, unread_rows }
    })
}

fn verify_memberships(
    memory: &impl Memory,
    outer: engine_native_memory::cpdx_array::Array,
    scratch: &mut [Membership],
    sellers: bool,
) -> Result<(), &'static str> {
    let slot = |entry: &Membership| {
        if sellers {
            entry.seller_slot
        } else {
            entry.buyer_slot
        }
    };
    scratch.sort_unstable_by_key(|entry| (slot(entry), entry.pointer));
    let mut start = 0;
    while start < scratch.len() {
        let country = slot(&scratch[start]);
        let count = scratch[start..].partition_point(|entry| slot(entry) == country);
        let group = &mut scratch[start..start + count];
        for entry in group.iter_mut() {
            entry.matches = 0;
        }
        let rows = Contracts::country_rows(memory, outer, country)?;
        for index in 0..rows.count {
            let pointer = rows
                .element(index, 8)
                .and_then(|p| read::<u64>(memory, p))
                .and_then(|p| usize::try_from(p).ok())
                .ok_or("market country contract pointer unreadable")?;
            if let Ok(index) = group.binary_search_by_key(&pointer, |entry| entry.pointer) {
                group[index].matches += 1;
            }
        }
        if group.iter().any(|entry| entry.matches != 1) {
            return Err("market contract directional membership missing or duplicated");
        }
        start += count;
    }
    Ok(())
}

fn read_row(memory: &impl Memory, base: usize, pointer: usize) -> Result<Row, &'static str> {
    let header = read::<[u8; 16]>(memory, pointer).ok_or("market contract identity unreadable")?;
    let vtable = u64::from_le_bytes(header[..8].try_into().unwrap());
    if engine_sites::at(base, VTABLE_RVA).map(|p| p as u64) != Some(vtable) {
        return Err("market contract vtable mismatch");
    }
    let id = u64::from_le_bytes(header[8..].try_into().unwrap());
    if id as u32 != TYPE || (id >> 32) == 0 {
        return Err("market contract handle invalid");
    }
    let mut countries = [0; 8];
    let mut speed = [0; 4];
    let mut convoys = [0; 8];
    let mut efficiency = [0; 8];
    let mut days = [0; 4];
    let mut progress = [0; 24];
    let mut completed = [0; 4];
    let offsets = [
        SELLER,
        SPEED,
        CONVOYS_ASSIGNED,
        EFFICIENCY,
        DAYS,
        FACTORY_PROGRESS,
        COMPLETED,
    ];
    let addresses = offsets.map(|offset| pointer.checked_add(offset).unwrap_or(0));
    if memory.copy_scattered(
        addresses,
        &mut [
            &mut countries,
            &mut speed,
            &mut convoys,
            &mut efficiency,
            &mut days,
            &mut progress,
            &mut completed,
        ],
    ) != offsets.len()
    {
        return Err("market contract scalar unreadable");
    }
    Ok(Row {
        id,
        seller: u32::from_le_bytes(countries[..4].try_into().unwrap()),
        buyer: u32::from_le_bytes(countries[4..].try_into().unwrap()),
        speed: i32::from_le_bytes(speed),
        convoys_assigned: i32::from_le_bytes(convoys[..4].try_into().unwrap()),
        convoys_total: i32::from_le_bytes(convoys[4..].try_into().unwrap()),
        route_efficiency_sum_raw: i64::from_le_bytes(efficiency),
        route_days: i32::from_le_bytes(days),
        factory_cic_progress_raw: i64::from_le_bytes(progress[..8].try_into().unwrap()),
        equipment_transfer_progress_raw: i64::from_le_bytes(progress[8..16].try_into().unwrap()),
        collected_raw: i64::from_le_bytes(progress[16..].try_into().unwrap()),
        completed_deliveries: i32::from_le_bytes(completed),
    })
}
