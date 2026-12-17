use std::io;

use super::{
    Decimal, block, boolean, bytes, decimal, field, integer, invalid, object_id, required_block,
    required_bytes, scalar, typed_handle,
};
use content_reader_parser::parser::{Item, Value};

pub const STATISTIC_CHANNELS: [usize; 24] = [
    0, 1, 2, 3, 10, 17, 24, 36, 37, 38, 39, 40, 41, 42, 43, 44, 51, 58, 65, 77, 78, 79, 80, 81,
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pack {
    pub bases: Vec<AirBase>,
    pub aces: Vec<Ace>,
    pub wings: Vec<Wing>,
    pub regions: Vec<Region>,
    pub statistics: Vec<Statistics>,
    pub daily_statistics: Vec<DailyStatistics>,
    pub daily_errors: Vec<String>,
    pub ground_crews: Vec<GroundCrews>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroundCrews {
    pub country: Vec<u8>,
    pub region: u32,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirBase {
    pub id: u64,
    pub state: Option<u32>,
    pub host: Option<u64>,
    pub capacity: i32,
    pub kind: i32,
    pub containers: Vec<AirBaseCountry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirBaseCountry {
    pub country: Vec<u8>,
    pub fuel_demand: Decimal,
    pub fuel_allocated: Decimal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ace {
    pub id: u64,
    pub country: Vec<u8>,
    pub ordinal: u32,
    pub modifier: Option<Vec<u8>>,
    pub female: bool,
    pub portrait: i32,
    pub alive: bool,
    pub handled: bool,
    pub kill_type: u32,
    pub killer_ace: u64,
    pub killer_country: Option<Vec<u8>>,
    pub name: Vec<u8>,
    pub surname: Vec<u8>,
    pub callsign: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Equipment {
    pub variant: u64,
    pub amount: Decimal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EquipmentPool {
    pub entries: Vec<Equipment>,
    pub allow_zero: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wing {
    pub id: u64,
    pub pool_type: Vec<u8>,
    pub name: Option<Vec<u8>>,
    pub accidents: Option<i32>,
    pub experience: Decimal,
    pub equipment: EquipmentPool,
    pub ace: Option<u64>,
    pub raid: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub country: Vec<u8>,
    pub region: u32,
    pub owner: Vec<u8>,
    pub entries: Vec<CombatRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CombatRecord {
    pub side: u8,
    pub date: i32,
    pub wing_id: u32,
    pub classification: bool,
    pub planes: i32,
    pub mission_mask: u32,
    pub selection: bool,
    pub attributed_country: Vec<u8>,
    pub equipment: EquipmentPool,
    pub damage: [Vec<Damage>; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Damage {
    pub cause: u32,
    pub amount: Decimal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statistics {
    pub country: Vec<u8>,
    pub region: u32,
    pub year_slot: u32,
    pub year_window_wrapped: bool,
    pub channels: [i64; 24],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DailyStatistics {
    pub country: Vec<u8>,
    pub region: u32,
    pub current_slot: u32,
    pub wrapped: bool,
    pub previous_fields: [i64; 89],
    pub current_fields: [i64; 89],
}

fn number<T: std::str::FromStr>(items: &[Item], name: &[u8]) -> io::Result<T> {
    integer(&required_bytes(items, name)?)
}

fn flag(items: &[Item], name: &[u8]) -> io::Result<bool> {
    boolean(field(items, name)?.ok_or_else(|| invalid("missing serialized air boolean"))?)
}

fn optional_flag(items: &[Item], name: &[u8], default: bool) -> io::Result<bool> {
    Ok(field(items, name)?
        .map(boolean)
        .transpose()?
        .unwrap_or(default))
}

fn exact_bytes(items: &[Item], name: &[u8]) -> io::Result<Vec<u8>> {
    bytes(items, name)?.ok_or_else(|| {
        invalid(format!(
            "missing serialized air string {}",
            String::from_utf8_lossy(name)
        ))
    })
}

fn word(items: &[Item], name: &[u8]) -> io::Result<u32> {
    let value: i64 = number(items, name)?;
    if !(i64::from(i32::MIN)..=i64::from(u32::MAX)).contains(&value) {
        return Err(invalid("air word exceeds native 32 bits"));
    }
    Ok(value as u32)
}

fn nullable_handle(value: &Value) -> io::Result<u64> {
    let fields = block(value)?;
    Ok((u64::from(number::<u32>(fields, b"id")?) << 32)
        | u64::from(number::<u32>(fields, b"type")?))
}

fn repeated<'a>(items: &'a [Item], name: &'a [u8]) -> impl Iterator<Item = &'a Value> {
    items
        .iter()
        .filter(move |item| item.key.as_deref() == Some(name))
        .map(|item| &item.value)
}

fn parse_base(fields: &[Item]) -> io::Result<AirBase> {
    let state = field(fields, b"state")?
        .map(|v| integer(scalar(v)?))
        .transpose()?;
    let host = field(fields, b"carrier")?
        .map(nullable_handle)
        .transpose()?;
    if state.is_some() == host.is_some() {
        return Err(invalid(
            "air base must serialize exactly one state or carrier anchor",
        ));
    }
    Ok(AirBase {
        id: object_id(fields)?,
        state,
        host,
        capacity: number(fields, b"capacity")?,
        kind: number(fields, b"base")?,
        containers: repeated(fields, b"countries")
            .map(|value| {
                let fields = block(value)?;
                let value = |key, default| -> io::Result<Decimal> {
                    field(fields, key)?
                        .map(|value| Decimal::parse(scalar(value)?))
                        .transpose()
                        .map(|value| {
                            value.unwrap_or(Decimal {
                                raw: default,
                                fractional_digits: 0,
                                lexeme: default.to_string().into_bytes(),
                            })
                        })
                };
                Ok(AirBaseCountry {
                    country: required_bytes(fields, b"country")?,
                    fuel_demand: value(b"fuel_consumption", 0)?,
                    fuel_allocated: value(b"received", 0)?,
                })
            })
            .collect::<io::Result<Vec<_>>>()?,
    })
}

fn parse_ace(country: &[u8], ordinal: u32, fields: &[Item]) -> io::Result<Ace> {
    Ok(Ace {
        id: object_id(fields)?,
        country: country.to_vec(),
        ordinal,
        modifier: bytes(fields, b"modifier")?,
        female: optional_flag(fields, b"is_female", false)?,
        portrait: number(fields, b"portrait")?,
        alive: optional_flag(fields, b"alive", true)?,
        handled: optional_flag(fields, b"handled", false)?,
        kill_type: if field(fields, b"kill_type")?.is_some() {
            word(fields, b"kill_type")?
        } else {
            0
        },
        killer_ace: field(fields, b"killer_name")?
            .map(nullable_handle)
            .transpose()?
            .unwrap_or(0),
        killer_country: bytes(fields, b"killer_country")?,
        name: exact_bytes(fields, b"name")?,
        surname: exact_bytes(fields, b"surname")?,
        callsign: bytes(fields, b"callsign")?,
    })
}

fn parse_equipment(fields: &[Item]) -> io::Result<EquipmentPool> {
    let entries = repeated(fields, b"equipment")
        .map(|value| {
            let entry = block(value)?;
            Ok(Equipment {
                variant: typed_handle(
                    field(entry, b"id")?.ok_or_else(|| invalid("air equipment lacks typed id"))?,
                )?,
                amount: decimal(entry, b"amount")?
                    .ok_or_else(|| invalid("air equipment lacks amount"))?,
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    let allow_zero = flag(fields, b"allow_zero_entries")?;
    if !allow_zero && entries.iter().any(|entry| entry.amount.raw == 0) {
        return Err(invalid(
            "zero air equipment entry contradicts native save omission rule",
        ));
    }
    Ok(EquipmentPool {
        entries,
        allow_zero,
    })
}

fn parse_wing(pool_type: &[u8], fields: &[Item]) -> io::Result<Wing> {
    Ok(Wing {
        id: object_id(fields)?,
        pool_type: pool_type.to_vec(),
        name: bytes(fields, b"name")?,
        accidents: field(fields, b"air_accidents")?
            .map(|v| integer(scalar(v)?))
            .transpose()?,
        experience: decimal(fields, b"experience")?
            .ok_or_else(|| invalid("air wing lacks experience"))?,
        equipment: parse_equipment(required_block(fields, b"equipment")?)?,
        ace: field(fields, b"ace")?.map(typed_handle).transpose()?,
        raid: field(fields, b"raid_instance")?
            .map(typed_handle)
            .transpose()?,
    })
}

fn parse_record(side: u8, fields: &[Item]) -> io::Result<CombatRecord> {
    let mut damage = [Vec::new(), Vec::new()];
    for (channel, name) in [b"sender".as_slice(), b"receiver"].into_iter().enumerate() {
        for value in repeated(fields, name) {
            let entry = block(value)?;
            damage[channel].push(Damage {
                cause: word(entry, b"type")?,
                amount: decimal(entry, b"value")?
                    .ok_or_else(|| invalid("air damage lacks value"))?,
            });
        }
    }
    Ok(CombatRecord {
        side,
        date: number(fields, b"time")?,
        wing_id: number(fields, b"id")?,
        classification: flag(fields, b"ground_attack")?,
        planes: number(fields, b"count")?,
        mission_mask: word(fields, b"mission")?,
        selection: flag(fields, b"destination")?,
        attributed_country: exact_bytes(fields, b"tag")?,
        equipment: parse_equipment(required_block(fields, b"equipment")?)?,
        damage,
    })
}

fn parse_region(country: &[u8], region: u32, fields: &[Item]) -> io::Result<Region> {
    let mut entries = Vec::new();
    for (side, name) in [b"friend".as_slice(), b"enemy"].into_iter().enumerate() {
        for value in repeated(fields, name) {
            entries.push(parse_record(side as u8, block(value)?)?);
        }
    }
    Ok(Region {
        country: country.to_vec(),
        region,
        owner: exact_bytes(fields, b"tag")?,
        entries,
    })
}

fn parse_statistics(country: &[u8], region: u32, fields: &[Item]) -> io::Result<Statistics> {
    let annual = required_block(required_block(fields, b"history_queue")?, b"2")?;
    let capacity: u32 = number(annual, b"max_elements")?;
    let year_slot: u32 = number(annual, b"offset")?;
    if capacity != 5 || year_slot >= capacity {
        return Err(invalid(
            "air annual history has invalid native capacity or cursor",
        ));
    }
    let year_window_wrapped = flag(annual, b"is_full")?;
    let mut channels = [0; 24];
    if let Some(data) = field(annual, b"data")? {
        let data = block(data)?;
        if data.len() != 5 * 89 {
            return Err(invalid(
                "air annual history data does not contain five 89-field rows",
            ));
        }
        for (index, item) in data.iter().enumerate() {
            if item.key.is_some() {
                return Err(invalid("air history data must be an ordered scalar array"));
            }
            let value = Decimal::parse(scalar(&item.value)?)?;
            if index / 89 == year_slot as usize
                && let Some(channel) = STATISTIC_CHANNELS
                    .iter()
                    .position(|&channel| channel == index % 89)
            {
                channels[channel] = value.raw;
            }
        }
    }
    Ok(Statistics {
        country: country.to_vec(),
        region,
        year_slot,
        year_window_wrapped,
        channels,
    })
}

fn parse_daily_statistics(
    country: &[u8],
    region: u32,
    fields: &[Item],
) -> io::Result<Option<DailyStatistics>> {
    let queue = required_block(fields, b"history_queue")?;
    let Some(daily) = field(queue, b"0")? else {
        return Ok(None);
    };
    let daily = block(daily)?;
    let capacity: u32 = number(daily, b"max_elements")?;
    let current_slot: u32 = number(daily, b"offset")?;
    if capacity != 30 || current_slot >= capacity {
        return Err(invalid(
            "air daily history has invalid native capacity or cursor",
        ));
    }
    let wrapped = flag(daily, b"is_full")?;
    let previous_slot = (current_slot + capacity - 1) % capacity;
    let mut previous_fields = [0; 89];
    let mut current_fields = [0; 89];
    if let Some(data) = field(daily, b"data")? {
        let data = block(data)?;
        if data.len() != 30 * 89 {
            return Err(invalid(
                "air daily history data does not contain thirty 89-field rows",
            ));
        }
        for (index, item) in data.iter().enumerate() {
            if item.key.is_some() {
                return Err(invalid("air history data must be an ordered scalar array"));
            }
            let value = Decimal::parse(scalar(&item.value)?)?;
            if index / 89 == current_slot as usize {
                current_fields[index % 89] = value.raw;
            }
            if index / 89 == previous_slot as usize {
                previous_fields[index % 89] = value.raw;
            }
        }
    }
    Ok(Some(DailyStatistics {
        country: country.to_vec(),
        region,
        current_slot,
        wrapped,
        previous_fields,
        current_fields,
    }))
}

pub fn parse(items: &[Item]) -> io::Result<Pack> {
    parse_with_countries(items, super::CountriesView::from_root(items)?)
}

pub(super) fn parse_with_countries(
    items: &[Item],
    countries: super::CountriesView<'_>,
) -> io::Result<Pack> {
    let mut pack = Pack::default();
    for country in countries.iter() {
        let tag = country
            .key
            .as_deref()
            .ok_or_else(|| invalid("air ace country lacks tag"))?;
        for region in repeated(block(&country.value)?, b"strategic_region_data") {
            let fields = block(region)?;
            pack.ground_crews.push(GroundCrews {
                country: tag.to_vec(),
                region: number(fields, b"strategic_region")?,
                enabled: optional_flag(fields, b"more_ground_crews_enabled", false)?,
            });
        }
        for (ordinal, ace) in repeated(block(&country.value)?, b"ace").enumerate() {
            pack.aces.push(parse_ace(
                tag,
                u32::try_from(ordinal).map_err(|_| invalid("air ace ordinal exceeds u32"))?,
                block(ace)?,
            )?);
        }
    }
    let Some(air) = field(items, b"strategic_air")? else {
        return Ok(pack);
    };
    for item in block(air)? {
        let tag = item
            .key
            .as_deref()
            .ok_or_else(|| invalid("strategic air entry lacks key"))?;
        let fields = block(&item.value)?;
        if matches!(tag, b"air_base" | b"rocket_site" | b"gun_emplacement") {
            pack.bases.push(parse_base(fields)?);
            continue;
        }
        for pool in repeated(fields, b"air_wing_pool") {
            let pool = block(pool)?;
            let pool_type = exact_bytes(pool, b"definition")?;
            for wing in repeated(pool, b"air_wings") {
                pack.wings.push(parse_wing(&pool_type, block(wing)?)?);
            }
        }
        if let Some(history) = field(fields, b"combat_history")? {
            for region in block(history)? {
                let id = integer(
                    region
                        .key
                        .as_deref()
                        .ok_or_else(|| invalid("air combat region lacks id"))?,
                )?;
                pack.regions
                    .push(parse_region(tag, id, block(&region.value)?)?);
            }
        }
        if let Some(history) = field(fields, b"history")? {
            for region in block(history)? {
                let id = integer(
                    region
                        .key
                        .as_deref()
                        .ok_or_else(|| invalid("air statistics region lacks id"))?,
                )?;
                pack.statistics
                    .push(parse_statistics(tag, id, block(&region.value)?)?);
                match parse_daily_statistics(tag, id, block(&region.value)?) {
                    Ok(Some(daily)) => pack.daily_statistics.push(daily),
                    Ok(None) => {}
                    Err(error) => pack.daily_errors.push(format!(
                        "{} region {id}: {error}",
                        String::from_utf8_lossy(tag)
                    )),
                }
            }
        }
    }
    Ok(pack)
}
