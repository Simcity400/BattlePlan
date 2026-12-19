
pub const KIND: usize = 0x00;
pub const KIND_PRESENT: usize = 0x04;
pub const PROVINCE: usize = 0x08;
pub const SHIP_REFERENCE_TYPE: usize = 0x10;
pub const SHIP_REFERENCE_ID: usize = 0x14;
pub const COUNTRY: usize = 0x18;
pub const BUILDING: usize = 0x20;
pub const BUILDING_LOCATION: usize = 0x28;
pub const BUILDING_TYPE: usize = 0x2c;
pub const BUILDING_COUNTRY: usize = 0x30;
pub use game_base::raids::source::{KIND_BUILDING, KIND_CARRIER, KIND_NAVAL_BASE, KIND_SUBMARINE};

use engine_native_memory::{Memory, read};
use engine_native::{ccountry, cprovince};
use crate::ccountry_raid_status;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub kind: Option<u32>,
    pub kind_present: u8,
    pub province: u32,
    pub ship_reference_type: u32,
    pub ship_reference_id: u32,
    pub country: i32,
    pub building_type: u32,
    pub building_location: i32,
    pub building_country: i32,
}

pub(crate) fn read_row(
    memory: &impl Memory,
    base: usize,
    address: usize,
    countries: &ccountry::Reader<'_, impl Memory>,
) -> Result<Row, &'static str> {
    let mut presence = [0_u8; 1];
    let mut location = [0_u8; BUILDING_COUNTRY + 4 - PROVINCE];
    if memory.copy_scattered(
        [
            address
                .checked_add(KIND_PRESENT)
                .ok_or("raid source address overflow")?,
            address
                .checked_add(PROVINCE)
                .ok_or("raid source address overflow")?,
        ],
        &mut [&mut presence, &mut location],
    ) != 2
    {
        return Err("raid source unreadable");
    }
    decode(
        presence[0],
        location,
        || read(memory, address),
        |country| ccountry_raid_status::authenticate_country(countries, country).map(|_| ()),
        |pointer| {
            let expected = engine_sites::at(base, cprovince::VTABLE_RVA)
                .ok_or("module address overflow")?;
            if read::<u64>(memory, pointer) != Some(expected as u64) {
                return Err("raid source province vtable mismatch");
            }
            pointer
                .checked_add(cprovince::ID)
                .and_then(|p| read(memory, p))
                .ok_or("raid source province id unreadable or zero")
        },
    )
}

pub fn decode(
    kind_present: u8,
    location: [u8; BUILDING_COUNTRY + 4 - PROVINCE],
    read_kind: impl FnOnce() -> Option<u32>,
    authenticate: impl FnOnce(i32) -> Result<(), &'static str>,
    province_id: impl FnOnce(usize) -> Result<u32, &'static str>,
) -> Result<Row, &'static str> {
    let word = |offset: usize| {
        i32::from_le_bytes(
            location[offset - PROVINCE..offset - PROVINCE + 4]
                .try_into()
                .unwrap(),
        )
    };
    if kind_present > 1 {
        return Err("raid source presence is invalid");
    }
    let kind = if kind_present == 0 {
        None
    } else {
        Some(
            read_kind()
                .filter(|&kind| kind <= KIND_BUILDING)
                .ok_or("raid source kind unreadable or invalid")?,
        )
    };
    let country = word(COUNTRY);
    authenticate(country)?;
    let province_pointer = usize::try_from(u64::from_le_bytes(location[..8].try_into().unwrap()))
        .map_err(|_| "raid source province address overflow")?;
    let province = if province_pointer == 0 {
        0
    } else {
        let id = province_id(province_pointer)?;
        if id == 0 {
            return Err("raid source province id unreadable or zero");
        }
        id
    };
    Ok(Row {
        kind,
        kind_present,
        province,
        ship_reference_type: word(SHIP_REFERENCE_TYPE) as u32,
        ship_reference_id: word(SHIP_REFERENCE_ID) as u32,
        country,
        building_type: word(BUILDING_TYPE) as u32,
        building_location: word(BUILDING_LOCATION),
        building_country: word(BUILDING_COUNTRY),
    })
}
