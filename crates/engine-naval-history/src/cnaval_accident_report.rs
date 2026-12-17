use engine_sites::Rva;
use engine_native_memory::{Memory, cpdx_array::Array, read, walk::Buffer};
use engine_native_parts::cstrategic_region;

pub const VTABLE_RVA: Rva = Rva(0x029d_a718);
pub const REPORTS: usize = 0xe0;
pub const MINE_REPORTS: usize = 0xf8;
pub const MINE_VTABLE_RVA: Rva = Rva(0x029d_a768);
pub const MINE_OWNER: usize = 0x48;
pub const REGION: usize = 0x08;
pub const EQUIPMENT: usize = 0x10;
pub const DAMAGE: usize = 0x18;
pub const SUNK: usize = 0x20;
pub const SHIP: usize = 0x24;
pub const OWNER: usize = 0x2c;
pub const EXPIRE_HOUR: usize = 0x38;
pub const RECORD_ACCIDENT_RVA: Rva = Rva(0x00f1_e5f0);
pub const CLEAR_ACCIDENTS_RVA: Rva = Rva(0x00f1_60a0);
pub const EXPIRE_REPORTS_RVA: Rva = Rva(0x00f1_7510);
pub const RECORD_MINE_INCIDENT_RVA: Rva = Rva(0x00f1_e6e0);
pub const WRITERS: [Rva; 4] = [
    RECORD_ACCIDENT_RVA,
    CLEAR_ACCIDENTS_RVA,
    EXPIRE_REPORTS_RVA,
    RECORD_MINE_INCIDENT_RVA,
];

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Record {
    pub kind: u8,
    pub ordinal: u32,
    pub mine_owner: u32,
    pub region: u32,
    pub equipment: u64,
    pub damage: i64,
    pub sunk: u8,
    pub ship: u64,
    pub owner: u32,
    pub expire_hour: i32,
}

pub fn capture(
    memory: &impl Memory,
    base: usize,
    navy: usize,
    output: &mut Vec<Record>,
) -> Result<usize, &'static str> {
    let mut len = 0_usize;
    for (kind, offset, vtable) in [(0, REPORTS, VTABLE_RVA), (1, MINE_REPORTS, MINE_VTABLE_RVA)] {
        let root = navy
            .checked_add(offset)
            .ok_or("naval accident vector address overflow")?;
        let reports =
            Array::read(memory, root, 8).ok_or("naval accident vector unreadable or invalid")?;
        let demand = len
            .checked_add(reports.count as usize)
            .ok_or("naval accident count overflow")?;
        Buffer::Growing(output).ensure(demand)?;
        let expected = engine_sites::at(base, vtable)
            .ok_or("naval accident identity overflow")? as u64;
        for ordinal in 0..reports.count {
            let at = reports
                .element(ordinal, 8)
                .ok_or("naval accident occurrence address overflow")?;
            let pointer = read::<u64>(memory, at)
                .and_then(|pointer| usize::try_from(pointer).ok())
                .filter(|&p| p != 0)
                .ok_or("naval accident occurrence null or unreadable")?;
            pointer
                .checked_add(EXPIRE_HOUR + 4)
                .ok_or("naval accident record address overflow")?;
            let bytes = read::<[u8; EXPIRE_HOUR + 4]>(memory, pointer)
                .ok_or("naval accident record unreadable")?;
            let word = |at| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
            if word(0) != expected {
                return Err("naval accident report identity mismatch");
            }
            let region = cstrategic_region::id(memory, base, word(REGION) as usize)?
                .ok_or("naval accident region null")?;
            let mine_owner = if kind == 1 {
                pointer
                    .checked_add(MINE_OWNER)
                    .and_then(|at| read(memory, at))
                    .ok_or("naval mine report owner unreadable")?
            } else {
                0
            };
            output[len] = Record {
                kind,
                ordinal,
                mine_owner,
                region,
                equipment: word(EQUIPMENT),
                damage: word(DAMAGE) as i64,
                sunk: bytes[SUNK],
                ship: word(SHIP),
                owner: u32::from_le_bytes(bytes[OWNER..OWNER + 4].try_into().unwrap()),
                expire_hour: i32::from_le_bytes(
                    bytes[EXPIRE_HOUR..EXPIRE_HOUR + 4].try_into().unwrap(),
                ),
            };
            len += 1;
        }
    }
    Ok(len)
}
