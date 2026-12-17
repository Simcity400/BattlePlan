use engine_native_memory::{Memory, cpdx_array::Array, read, read_slice};
use crate::{
    allocation,
    ncombat_log_cequipment_loss as loss,
    ncombat_log_corders_group_logs as group,
};
use engine_native::cequipment_variant::pool as pool;
use engine_native_parts::equipment_entry;
use engine_sites::Rva;

pub const ENEMY_KIND: u8 = 5;
pub const MANPOWER: usize = 0x98;
pub const TEMPLATES: usize = 0xb0;
pub const REFERENCES: usize = 0xc8;
pub const MANPOWER_VTABLE_RVA: Rva = Rva(0x029d_9f40);
pub const TEMPLATE_VTABLE_RVA: Rva = Rva(0x029d_a1c0);
pub const MANPOWER_SIZE: usize = 0x38;
pub const TEMPLATE_SIZE: usize = 0x38;
pub const TEMPLATE_REFERENCE: usize = 0x08;
pub const TEMPLATE_WINS: usize = 0x18;
pub const TEMPLATE_TOTAL: usize = 0x1c;
pub const TEMPLATE_DATE: usize = 0x28;
pub const MANPOWER_LOSSES: usize = 0x28;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Equipment {
    pub variant: u64,
    pub amount_raw: i64,
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EquipmentMonth {
    pub kind: u8,
    pub reason: i32,
    pub date: i32,
    pub allow_zero: bool,
    pub enemy: Vec<Equipment>,
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ManpowerMonth {
    pub reason: i32,
    pub date: i32,
    pub losses: [i32; 3],
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TemplateMonth {
    pub template: u64,
    pub date: i32,
    pub wins: i32,
    pub total: i32,
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BattleReference {
    pub id: i32,
    pub attacker: bool,
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct History {
    pub months: Vec<EquipmentMonth>,
    pub manpower: Vec<ManpowerMonth>,
    pub templates: Vec<TemplateMonth>,
    pub battles: Vec<BattleReference>,
}

fn push<T>(values: &mut Vec<T>, value: T) -> Result<(), &'static str> {
    allocation::reserve_push_batch(values, 1)
        .map_err(|_| "combat log history allocation failed")?;
    values.push(value);
    Ok(())
}
fn at(pointer: usize, offset: usize) -> Result<usize, &'static str> {
    pointer
        .checked_add(offset)
        .ok_or("combat log history address overflow")
}
fn module(base: usize, key: Rva) -> Result<usize, &'static str> {
    engine_sites::at(base, key).ok_or("combat log history address overflow")
}
fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    pointer: usize,
    offset: usize,
) -> Result<T, &'static str> {
    read(memory, at(pointer, offset)?).ok_or("combat log history field unreadable")
}
fn header<const N: usize>(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    vtable: Rva,
) -> Result<[u8; N], &'static str> {
    if pointer == 0 {
        return Err("combat log history object null");
    }
    let mut bytes = [0; N];
    if !read_slice(memory, pointer, &mut bytes) {
        return Err("combat log history object unreadable");
    }
    if word(&bytes, 0) != module(base, vtable)? as u64 {
        return Err("combat log history vtable mismatch");
    }
    Ok(bytes)
}
fn word(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}
fn int(bytes: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}
fn array(bytes: &[u8], offset: usize, stride: usize) -> Result<Array, &'static str> {
    Array::from_header(bytes[offset..offset + 16].try_into().unwrap(), stride)
        .ok_or("combat log history array invalid")
}
fn pointers(
    memory: &impl Memory,
    bytes: &[u8],
    offset: usize,
    mut visit: impl FnMut(usize) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    engine_native_memory::cpdx_array::pointers(
        memory,
        array(bytes, offset, 8)?,
        "combat log history pointer unreadable",
        |_, pointer| visit(pointer),
    )
}

pub fn read_group(
    memory: &impl Memory,
    base: usize,
    bytes: &[u8],
) -> Result<History, &'static str> {
    if bytes.len() != group::SIZE || word(bytes, 0) != module(base, group::VTABLE_RVA)? as u64 {
        return Err("combat log history group header invalid");
    }
    let mut output = History::default();
    for kind in 0..=ENEMY_KIND {
        let offset = match kind {
            0..=3 => group::REASONS + kind as usize * group::REASON_STRIDE,
            4 => group::RECOVERED,
            _ => group::ENEMY_LOSSES,
        };
        pointers(memory, bytes, offset, |pointer| {
            let entry = header::<{ loss::SIZE }>(memory, base, pointer, loss::VTABLE_RVA)?;
            if word(&entry, loss::POOL) != module(base, pool::VTABLE_RVA)? as u64 {
                return Err("combat log history equipment pool vtable mismatch");
            }
            let mut month = EquipmentMonth {
                kind,
                reason: int(&entry, loss::REASON),
                date: int(&entry, loss::DATE),
                allow_zero: entry[loss::POOL + pool::ALLOW_ZERO] != 0,
                enemy: Vec::new(),
            };
            if kind == ENEMY_KIND {
                let entries = array(&entry, loss::POOL + pool::ITEMS, equipment_entry::STRIDE)?;
                for ordinal in 0..entries.count {
                    let item = equipment_entry::read(
                        memory,
                        base,
                        entries
                            .element(ordinal, equipment_entry::STRIDE)
                            .ok_or("combat log enemy equipment address overflow")?,
                        ordinal,
                    )?;
                    push(
                        &mut month.enemy,
                        Equipment {
                            variant: item.variant_handle,
                            amount_raw: item.amount_raw,
                        },
                    )?;
                }
            }
            push(&mut output.months, month)
        })?;
    }
    pointers(memory, bytes, MANPOWER, |pointer| {
        let entry = header::<MANPOWER_SIZE>(memory, base, pointer, MANPOWER_VTABLE_RVA)?;
        push(
            &mut output.manpower,
            ManpowerMonth {
                reason: int(&entry, loss::REASON),
                date: int(&entry, loss::DATE),
                losses: std::array::from_fn(|i| int(&entry, MANPOWER_LOSSES + i * 4)),
            },
        )
    })?;
    pointers(memory, bytes, TEMPLATES, |pointer| {
        let entry = header::<TEMPLATE_SIZE>(memory, base, pointer, TEMPLATE_VTABLE_RVA)?;
        push(
            &mut output.templates,
            TemplateMonth {
                template: word(&entry, TEMPLATE_REFERENCE),
                date: int(&entry, TEMPLATE_DATE),
                wins: int(&entry, TEMPLATE_WINS),
                total: int(&entry, TEMPLATE_TOTAL),
            },
        )
    })?;
    let references = array(bytes, REFERENCES, 8)?;
    for ordinal in 0..references.count {
        let pointer = references
            .element(ordinal, 8)
            .ok_or("combat log battle reference address overflow")?;
        let value: [u8; 8] = field(memory, pointer, 0)?;
        push(
            &mut output.battles,
            BattleReference {
                id: int(&value, 0),
                attacker: value[4] != 0,
            },
        )?;
    }
    Ok(output)
}

pub const BATTLE_POOL_RVA: Rva = Rva(0x033e_a870);
pub const BATTLE_COUNTS_RVA: Rva = Rva(0x033e_a888);
pub const BATTLE_USED_RVA: Rva = Rva(0x033e_a8a0);
pub const BATTLE_SIZE: usize = 0x448;
pub const BATTLE_VTABLE_RVA: Rva = Rva(0x029d_a120);
pub const SIDE_VTABLE_RVA: Rva = Rva(0x029d_9fe0);
pub const SIDE_SIZE: usize = 0x210;
pub const BATTLE_ATTACKER: usize = 0x08;
pub const BATTLE_DEFENDER: usize = 0x218;
pub const BATTLE_DATE: usize = 0x430;
pub const BATTLE_PROVINCE: usize = 0x440;
pub const BATTLE_FLAGS: usize = 0x444;
pub const SIDE_MANPOWER: usize = 0x08;
pub const SIDE_AIR_FACTOR: usize = 0x10;
pub const SIDE_EQUIPMENT: usize = 0x18;
pub const SIDE_CAPTURED_BY_ENEMY: usize = 0x158;
pub const SIDE_RECOVERED: usize = 0x198;
pub const SIDE_MODIFIERS: usize = 0x1d8;
pub const SIDE_COUNTRIES: usize = 0x1f0;
pub const SIDE_LEADER: usize = 0x208;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Pool {
    pub serialized: bool,
    pub allow_zero: bool,
    pub equipment: Vec<Equipment>,
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ModifierHours {
    pub modifier: i32,
    pub hours: i32,
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SideData {
    pub manpower: i32,
    pub air_factor_raw: i64,
    pub equipment: Pool,
    pub captured_by_enemy: Pool,
    pub recovered: Pool,
    pub modifiers: Vec<ModifierHours>,
    pub countries: Vec<u32>,
    pub leader: u64,
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Battle {
    pub ref_count: i32,
    pub date: i32,
    pub province: u32,
    pub flags: [u8; 4],
    pub attacker: SideData,
    pub defender: SideData,
}

fn read_pool(
    memory: &impl Memory,
    base: usize,
    bytes: &[u8],
    offset: usize,
) -> Result<Pool, &'static str> {
    if word(bytes, offset) != module(base, pool::VTABLE_RVA)? as u64 {
        return Err("combat log battle pool vtable mismatch");
    }
    let mut output = Pool {
        serialized: false,
        allow_zero: bytes[offset + pool::ALLOW_ZERO] != 0,
        equipment: Vec::new(),
    };
    let allocations = array(bytes, offset + pool::ALLOCATIONS, 24)?;
    for ordinal in 0..allocations.count {
        let pointer = allocations
            .element(ordinal, 24)
            .ok_or("combat log allocation address overflow")?;
        if field::<i64>(memory, pointer, 16)? != 0 {
            output.serialized = true;
            break;
        }
    }
    if !output.serialized {
        return Ok(output);
    }
    let entries = array(bytes, offset + pool::ITEMS, equipment_entry::STRIDE)?;
    for ordinal in 0..entries.count {
        let entry = equipment_entry::read(
            memory,
            base,
            entries
                .element(ordinal, equipment_entry::STRIDE)
                .ok_or("combat log battle equipment address overflow")?,
            ordinal,
        )?;
        push(
            &mut output.equipment,
            Equipment {
                variant: entry.variant_handle,
                amount_raw: entry.amount_raw,
            },
        )?;
    }
    Ok(output)
}

fn read_side(memory: &impl Memory, base: usize, bytes: &[u8]) -> Result<SideData, &'static str> {
    if bytes.len() != SIDE_SIZE || word(bytes, 0) != module(base, SIDE_VTABLE_RVA)? as u64 {
        return Err("combat log battle side vtable mismatch");
    }
    let mut output = SideData {
        manpower: int(bytes, SIDE_MANPOWER),
        air_factor_raw: word(bytes, SIDE_AIR_FACTOR) as i64,
        equipment: read_pool(memory, base, bytes, SIDE_EQUIPMENT)?,
        captured_by_enemy: read_pool(memory, base, bytes, SIDE_CAPTURED_BY_ENEMY)?,
        recovered: read_pool(memory, base, bytes, SIDE_RECOVERED)?,
        leader: word(bytes, SIDE_LEADER),
        ..Default::default()
    };
    let modifiers = array(bytes, SIDE_MODIFIERS, 16)?;
    for ordinal in 0..modifiers.count {
        let pointer = modifiers
            .element(ordinal, 16)
            .ok_or("combat log modifier address overflow")?;
        let entry = header::<16>(memory, base, pointer, MODIFIER_HOURS_VTABLE_RVA)?;
        push(
            &mut output.modifiers,
            ModifierHours {
                modifier: int(&entry, 8),
                hours: int(&entry, 12),
            },
        )?;
    }
    let countries = array(bytes, SIDE_COUNTRIES, 4)?;
    for ordinal in 0..countries.count {
        let pointer = countries
            .element(ordinal, 4)
            .ok_or("combat log country address overflow")?;
        push(&mut output.countries, field(memory, pointer, 0)?)?;
    }
    Ok(output)
}

pub struct BattlePool {
    records: Array,
    counts: Array,
    used: Array,
}
impl BattlePool {
    pub fn read(memory: &impl Memory, base: usize) -> Result<Self, &'static str> {
        let records = Array::read(memory, module(base, BATTLE_POOL_RVA)?, BATTLE_SIZE)
            .ok_or("combat log battle array invalid")?;
        let counts = Array::read(memory, module(base, BATTLE_COUNTS_RVA)?, 2)
            .ok_or("combat log battle reference-count array invalid")?;
        let used = Array::read(memory, module(base, BATTLE_USED_RVA)?, 1)
            .ok_or("combat log battle occupancy array invalid")?;
        if records.count != counts.count || records.count != used.count {
            return Err("combat log battle arrays have different lengths");
        }
        Ok(Self {
            records,
            counts,
            used,
        })
    }
    pub fn read_record(
        &self,
        memory: &impl Memory,
        base: usize,
        id: i32,
    ) -> Result<Option<Battle>, &'static str> {
        let id = u32::try_from(id).map_err(|_| "combat log battle index negative")?;
        let pointer = self
            .records
            .element(id, BATTLE_SIZE)
            .ok_or("combat log battle index out of range")?;
        let count = field::<i16>(
            memory,
            self.counts
                .element(id, 2)
                .ok_or("combat log count index invalid")?,
            0,
        )?;
        let used = field::<u8>(
            memory,
            self.used
                .element(id, 1)
                .ok_or("combat log occupancy index invalid")?,
            0,
        )?;
        if (count > 0) != (used != 0) || count < 0 {
            return Err("combat log battle occupancy differs from reference count");
        }
        if count == 0 {
            return Ok(None);
        }
        let bytes = header::<BATTLE_SIZE>(memory, base, pointer, BATTLE_VTABLE_RVA)?;
        Ok(Some(Battle {
            ref_count: i32::from(count),
            date: int(&bytes, BATTLE_DATE),
            province: int(&bytes, BATTLE_PROVINCE) as u32,
            flags: bytes[BATTLE_FLAGS..BATTLE_FLAGS + 4].try_into().unwrap(),
            attacker: read_side(
                memory,
                base,
                &bytes[BATTLE_ATTACKER..BATTLE_ATTACKER + SIDE_SIZE],
            )?,
            defender: read_side(
                memory,
                base,
                &bytes[BATTLE_DEFENDER..BATTLE_DEFENDER + SIDE_SIZE],
            )?,
        }))
    }
}

pub const MODIFIER_HOURS_VTABLE_RVA: Rva = Rva(0x029d_9f90);
