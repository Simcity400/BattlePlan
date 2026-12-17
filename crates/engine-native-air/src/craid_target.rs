
use engine_native_memory::{Memory, read};
use engine_native_parts::cbuilding;
use engine_native::{cprovince::{buildings as cbuilding_status, self}, cstate};
use crate::raid_location_scope_layout as scope;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub province: u32,
    pub leader_province: u32,
    pub state: u32,
    pub building_type: u32,
    pub building_location: u32,
    pub building_flags: u32,
    pub building_country: i32,
    pub leader_reference: u64,
    pub leader_country: Option<i32>,
    pub leader_refused: bool,
}

pub const BUILDING: usize = 0x00;
pub const PROVINCE_ARM: usize = scope::SECOND_POINTER;
pub const STATE_ARM: usize = scope::THIRD_POINTER;
pub const LEADER_REFERENCE: usize = 0x18;
pub const LEADER_PROVINCE_ARM: usize = scope::FIFTH_POINTER;

const CAPTOR_VTABLE: engine_sites::Rva = engine_native::carmy_leader::VTABLE_RVA;

pub fn reads_leader(building: bool, province: u32, state: u32) -> bool {
    !building && province == 0 && state == 0
}

#[expect(
    clippy::result_unit_err,
    reason = "both callers only tell a refused leader read from a captor, so the error carries no detail"
)]
pub fn leader_captor(memory: &impl Memory, base: usize, handle: u64) -> Result<Option<i32>, ()> {
    let Some(leader) = engine_native_parts::creference_registry::resolve(memory, base, handle).map_err(|_| ())?
    else {
        return Ok(None);
    };
    let vtable = read::<u64>(memory, leader).ok_or(())?;
    if engine_sites::at(base, CAPTOR_VTABLE).map(|address| address as u64) != Some(vtable) {
        return Err(());
    }
    leader
        .checked_add(engine_native::carmy_leader::CAPTOR_COUNTRY)
        .and_then(|at| read::<i32>(memory, at))
        .map(Some)
        .ok_or(())
}

pub(crate) const ARMS_BYTES: usize = LEADER_PROVINCE_ARM + 8;

pub(crate) fn read_row(
    memory: &impl Memory,
    base: usize,
    address: usize,
) -> Result<Row, &'static str> {
    let mut arms = [0_u8; ARMS_BYTES];
    if !engine_native_memory::memory::read_slice(memory, address, &mut arms) {
        return Err("raid target scope unreadable");
    }
    row_from_arms(memory, base, &arms)
}

pub(crate) fn row_from_arms(
    memory: &impl Memory,
    base: usize,
    arms: &[u8; ARMS_BYTES],
) -> Result<Row, &'static str> {
    let arm = |at: usize| -> [u8; 8] { arms[at..at + 8].try_into().unwrap() };
    let (building, province, state, secondary, leader) = (
        arm(BUILDING),
        arm(PROVINCE_ARM),
        arm(STATE_ARM),
        arm(LEADER_PROVINCE_ARM),
        arm(LEADER_REFERENCE),
    );
    let pointer = |bytes: [u8; 8]| {
        usize::try_from(u64::from_le_bytes(bytes))
            .map_err(|_| "raid target scope arm address overflow")
    };
    let identified = |pointer: usize, vtable: engine_sites::Rva, id: usize, what: &'static str| {
        if pointer == 0 {
            return Ok(0);
        }
        let expected = engine_sites::at(base, vtable).ok_or("module address overflow")?;
        let (mut identity, mut value) = ([0_u8; 8], [0_u8; 4]);
        let at = pointer.checked_add(id).ok_or(what)?;
        if memory.copy_scattered([pointer, at], &mut [&mut identity, &mut value]) != 2 {
            return Err(what);
        }
        if u64::from_le_bytes(identity) != expected as u64 {
            return Err(what);
        }
        Ok(u32::from_le_bytes(value))
    };
    let building = pointer(building)?;
    let mut building_type = 0;
    let (building_location, building_flags, building_country) = if building == 0 {
        (0, 0, 0)
    } else {
        let what = "raid target building unreadable or not a building";
        let (mut identity, mut kind, mut status) = ([0_u8; 8], [0_u8; 4], [0_u8; 8]);
        let at = |offset: usize| building.checked_add(offset).ok_or(what);
        if memory.copy_scattered(
            [
                at(0)?,
                at(cbuilding::TYPE_ID)?,
                at(cbuilding::BUILDING_STATUS)?,
            ],
            &mut [&mut identity, &mut kind, &mut status],
        ) != 3
        {
            return Err(what);
        }
        let expected =
            engine_sites::at(base, cbuilding::VTABLE_RVA).ok_or("module address overflow")?;
        if u64::from_le_bytes(identity) != expected as u64 {
            return Err(what);
        }
        building_type = u32::from_le_bytes(kind);
        let status = usize::try_from(u64::from_le_bytes(status))
            .ok()
            .filter(|&pointer| pointer != 0)
            .ok_or("raid target building status unreadable or null")?;
        let unreadable = "raid target building location unreadable";
        let at = |offset: usize| status.checked_add(offset).ok_or(unreadable);
        let (mut identity, mut id, mut flags, mut country) =
            ([0_u8; 8], [0_u8; 4], [0_u8; 4], [0_u8; 4]);
        let copied = memory.copy_scattered(
            [
                status,
                at(cbuilding_status::ID)?,
                at(cbuilding_status::FLAGS)?,
                at(cbuilding_status::COUNTRY)?,
            ],
            &mut [&mut identity, &mut id, &mut flags, &mut country],
        );
        if copied == 0 {
            return Err("raid target building status vtable mismatch");
        }
        let expected = engine_sites::at(base, cbuilding_status::VTABLE_RVA)
            .ok_or("module address overflow")?;
        if u64::from_le_bytes(identity) != expected as u64 {
            return Err("raid target building status vtable mismatch");
        }
        if copied != 4 {
            return Err(unreadable);
        }
        (
            u32::from_le_bytes(id),
            u32::from_le_bytes(flags),
            i32::from_le_bytes(country),
        )
    };
    let leader_reference = u64::from_le_bytes(leader);
    let province = identified(
        pointer(province)?,
        cprovince::VTABLE_RVA,
        cprovince::ID,
        "raid target province unreadable or not a province",
    )?;
    let state = identified(
        pointer(state)?,
        cstate::VTABLE_RVA,
        cstate::ID,
        "raid target state unreadable or not a state",
    )?;
    let (leader_country, leader_refused) = if reads_leader(building != 0, province, state) {
        match leader_captor(memory, base, leader_reference) {
            Ok(captor) => (captor, false),
            Err(()) => (None, true),
        }
    } else {
        (None, false)
    };
    Ok(Row {
        building_location,
        building_flags,
        building_country,
        leader_reference,
        leader_country,
        leader_refused,
        province,
        leader_province: identified(
            pointer(secondary)?,
            cprovince::VTABLE_RVA,
            cprovince::ID,
            "raid target leader province unreadable or not a province",
        )?,
        state,
        building_type,
    })
}
