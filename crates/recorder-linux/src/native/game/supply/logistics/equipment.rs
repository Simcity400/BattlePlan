use super::super::{ALLOCATED_TRUCKS, REQUIRED_TRAINS, REQUIRED_TRUCKS};
use super::{Array, Block, Country, Game, Result, Snapshot, Supply};
use crate::native::game::{CONVOYS, equipment::EQUIPMENT_TYPE};
use engine_air_history::cloop_history as history;
use engine_land_inputs::clogistics_status::{self as status, availability};
use engine_native::{ccountry_supply_system, cequipment_type, cgame_state};
use engine_native_memory::Memory;
use engine_native_parts::{
    cconvoys, loop_history_record_fields as record, loop_history_window as window,
};
use engine_sites::Rva;
use replay_data::{
    cadence,
    rows::{EquipmentAvailabilityRow, LogisticsEquipmentRow, Recorded, TableId, TableRows},
};

const EQUIPMENT_DATABASE: Rva = Rva(0x454d3a0);
const EQUIPMENT_DATABASE_TYPE: Rva = Rva(0x43a1ff8);
const LOGISTICS: Rva = Rva(0x43b0d68);
const HISTORY: Rva = Rva(0x4478410);
const WINDOW: Rva = Rva(0x4478350);
const LOGISTICS_STATUS: usize = 0xf70;
const ARCHETYPES: usize = 0x78;
const STOCKPILE_INDEX: usize = 0x590;
const PRIMARY_FLAGS: usize = 0x598;
const SECONDARY_FLAGS: usize = 0x5a0;
const IS_ARCHETYPE: usize = 0x5ad;
const CONVOY_STATE: usize = 0x11c8;
const BALANCE_SERIES: u32 = 16;

pub(super) fn capture(
    game: &Game,
    state: usize,
    countries: &[Country],
    systems: Result<&[(Country, Supply)]>,
    hour: i32,
    full: bool,
    snapshot: &mut Snapshot,
) {
    if !cadence::should_walk(TableId::LogisticsEquipment, hour, full) {
        snapshot.unavailable.extend([
            (TableId::LogisticsEquipment, cadence::SKIPPED_REASON),
            (TableId::EquipmentAvailability, cadence::SKIPPED_REASON),
        ]);
        return;
    }
    let kinds = archetypes(game);
    snapshot.record(
        TableId::LogisticsEquipment,
        kinds
            .as_deref()
            .map_err(|&reason| reason)
            .and_then(|kinds| logistics(game, state, countries, kinds)),
    );
    snapshot.record(
        TableId::EquipmentAvailability,
        kinds.and_then(|kinds| availability(game, state, systems?, &kinds)),
    );
}

fn archetypes(game: &Game) -> Result<Vec<availability::Kind>> {
    let database = game.pointer(game.site(EQUIPMENT_DATABASE)?, 0)?;
    game.check(
        database,
        EQUIPMENT_DATABASE_TYPE,
        "native equipment database type mismatch",
    )?;
    let mut kinds = Vec::new();
    for (ordinal, address) in game.pointers(database, ARCHETYPES)?.into_iter().enumerate() {
        let body = Block::<{ IS_ARCHETYPE + 1 }>::read(game, address)?;
        if body.pointer(0)? != game.site(EQUIPMENT_TYPE)?
            || body.field::<u8>(IS_ARCHETYPE)? != 1
            || body.field::<u32>(STOCKPILE_INDEX)? != ordinal as u32
        {
            return Err("native logistics archetype identity mismatch");
        }
        let mut primary = body.field::<u64>(PRIMARY_FLAGS)?;
        if primary == 0 {
            let archetype = body.pointer(cequipment_type::ARCHETYPE)?;
            game.check(
                archetype,
                EQUIPMENT_TYPE,
                "native equipment category owner mismatch",
            )?;
            primary = game.field(archetype, PRIMARY_FLAGS)?;
        }
        let category =
            availability::normalized_category(primary | body.field::<u64>(SECONDARY_FLAGS)?);
        let truck = match body.field::<u8>(cequipment_type::SUPPLY_TRUCK)? {
            0 => false,
            1 => true,
            _ => return Err("native supply truck flag is not boolean"),
        };
        kinds.push(availability::Kind {
            token: body.field(cequipment_type::TOKEN)?,
            convoy: category & cequipment_type::SPECIAL_POOL_MASK != 0,
            train: category & cequipment_type::TRAIN_MASK != 0,
            truck,
        });
    }
    Ok(kinds)
}

fn series(game: &Game, country: Country) -> Result<Array> {
    let status = game.pointer(country.pointer, LOGISTICS_STATUS)?;
    let body = Block::<{ status::COUNTRY + 8 }>::read(game, status)?;
    if body.pointer(0)? != game.site(LOGISTICS)?
        || body.pointer(status::COUNTRY)? != country.pointer
    {
        return Err("native logistics status type or country mismatch");
    }
    Array::from_header(body.field(status::SERIES)?, 8)
        .filter(|series| series.count == status::SERIES_COUNT)
        .ok_or("native logistics history series count mismatch")
}

fn values(game: &Game, series: Array, output: &mut [[u8; 8]], index: u32) -> Result<u32> {
    let roll_up = if index == BALANCE_SERIES {
        status::BALANCE_ROLL_UP
    } else {
        status::STOCK_ROLL_UP
    };
    let history = game.pointer(
        series
            .element(index, 8)
            .ok_or("missing native logistics series")?,
        0,
    )?;
    let series = Block::<{ history::FIELD_COUNT + 4 }>::read(game, history)?;
    if series.pointer(0)? != game.site(HISTORY)?
        || series.pointer(history::SELF_REFERENCE)? != history
        || series.field::<i32>(history::ROLL_UP)? != roll_up
        || series.field::<u32>(history::FIELD_COUNT)? as usize != output.len()
    {
        return Err("native logistics history identity, roll-up or archetype count mismatch");
    }
    let window =
        Block::<{ window::HISTORY + 8 }>::read(game, series.pointer(history::DAILY_WINDOW)?)?;
    let records = Array::from_header(window.field(window::RECORDS)?, 8)
        .ok_or("invalid native logistics window")?;
    let slot = window.field(window::CURRENT_SLOT)?;
    let current = window.pointer(window::RECORD_FIELDS)?;
    if window.pointer(0)? != game.site(WINDOW)?
        || window.pointer(window::HISTORY)? != history
        || window.field::<u8>(window::WRAPPED)? > 1
        || window.field::<u32>(window::CAPACITY)? != history::DAILY_WINDOW_CAPACITY
        || records.count != history::DAILY_WINDOW_CAPACITY
        || game.pointer(
            records
                .element(slot, 8)
                .ok_or("invalid native logistics slot")?,
            0,
        )? != current
    {
        return Err("native logistics daily window or current record mismatch");
    }
    let row = Block::<{ record::HISTORY + 8 }>::read(game, current)?;
    let fields = Array::from_header(row.field(record::VALUES)?, record::VALUE_STRIDE)
        .ok_or("invalid native logistics record")?;
    if row.pointer(record::HISTORY)? != history || fields.count as usize != output.len() {
        return Err("native logistics record owner or length mismatch");
    }
    if !output.is_empty() && !game.copy(fields.data, output.as_flattened_mut()) {
        return Err("native logistics record values unreadable");
    }
    Ok(slot)
}

fn logistics(
    game: &Game,
    state: usize,
    countries: &[Country],
    kinds: &[availability::Kind],
) -> Result<TableRows> {
    let humans = game.array(state, cgame_state::HUMAN_STATUS, 1)?;
    let flags = game.array(state, cgame_state::AUTONOMOUS_STATUS, 1)?;
    let mut stock = vec![[0; 8]; kinds.len()];
    let mut balance = vec![[0; 8]; kinds.len()];
    let mut rows = Vec::new();
    for &country in countries {
        let slot = country.canonical_slot;
        let human = humans
            .element(slot, 1)
            .ok_or("missing native logistics controller count")?;
        let flag = flags
            .element(slot, 1)
            .ok_or("missing native logistics AI flag")?;
        let count = game.field::<i8>(human, 0)?;
        if count < 0 {
            return Err("negative native logistics controller count");
        }
        if count == 0 && game.field::<u8>(flag, 0)? != 0 {
            continue;
        }
        let histories = series(game, country)?;
        let stock_slot = values(game, histories, &mut stock, status::STOCK_SERIES)?;
        let balance_slot = values(game, histories, &mut balance, BALANCE_SERIES)?;
        if stock_slot != balance_slot {
            return Err("native equipment stock and balance daily slots disagree");
        }
        for (index, kind) in kinds.iter().enumerate() {
            rows.push(LogisticsEquipmentRow {
                country: country.id,
                archetype: index as u32,
                token: kind.token,
                stock_raw: i64::from_le_bytes(stock[index]),
                balance_raw: i64::from_le_bytes(balance[index]),
                available_raw: Recorded::Value(None),
            });
        }
    }
    Ok(TableRows::LogisticsEquipment(rows))
}

fn availability(
    game: &Game,
    state: usize,
    systems: &[(Country, Supply)],
    kinds: &[availability::Kind],
) -> Result<TableRows> {
    let links = game.array(state, cgame_state::COUNTRY_LINKS, 4)?;
    let mut stock = vec![[0; 8]; kinds.len()];
    let mut rows = Vec::new();
    for (country, system) in systems {
        let series = series(game, *country)?;
        values(game, series, &mut stock, status::STOCK_SERIES)?;
        let supply = availability::Supply {
            allocated_trucks: system.field(ALLOCATED_TRUCKS)?,
            required_trucks: system.field(REQUIRED_TRUCKS)?,
            required_trains: game.field(
                system.pointer(ccountry_supply_system::COMPANION)?,
                REQUIRED_TRAINS,
            )?,
        };
        let body =
            Block::<{ cconvoys::CACHE_RAW + 8 }>::read(game, country.pointer + CONVOY_STATE)?;
        let owner = links
            .element(body.field(cconvoys::COUNTRY)?, 4)
            .ok_or("missing native convoy owner")?;
        if body.pointer(0)? != game.site(CONVOYS)?
            || game.field::<u32>(owner, 0)? != country.canonical_slot
        {
            return Err("native equipment availability convoy owner mismatch");
        }
        let convoys = availability::Convoys {
            cache: match body.field::<u8>(cconvoys::CACHE_VALID)? {
                0 => None,
                1 => Some(body.field(cconvoys::CACHE_RAW)?),
                _ => return Err("invalid native convoy cache flag"),
            },
            assigned: body.field(cconvoys::ASSIGNED)?,
        };
        for (index, &kind) in kinds.iter().enumerate() {
            let state = match availability::available(
                kind,
                i64::from_le_bytes(stock[index]),
                supply,
                convoys,
            ) {
                Some(total) if total > 0 => EquipmentAvailabilityRow::AVAILABLE,
                Some(_) => continue,
                None => EquipmentAvailabilityRow::UNDECIDED,
            };
            rows.push(EquipmentAvailabilityRow {
                country: country.id,
                archetype: index as u32,
                token: kind.token,
                state,
            });
        }
    }
    Ok(TableRows::EquipmentAvailability(rows))
}
