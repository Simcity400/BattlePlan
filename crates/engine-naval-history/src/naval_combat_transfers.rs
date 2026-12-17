
use engine_sites::Rva;
use engine_native_memory::{Memory, cpdx_array::Array, read, walk::Outcome};
use engine_native::{cgame_state, cland_combat, cnaval_combat};
use engine_native_parts::{cland_border_war_combat, creference_registry::HeaderResolver};
use crate::cnaval_unit_transfer;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CombatTransfers {
    pub combat: u64,
    pub transfers: [usize; 2],
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TransferUnits {
    pub transfer: u64,
    pub units: [usize; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Walk {
    pub combats: Outcome,
    pub transfers: Outcome,
    pub transfer_handles_required: usize,
    pub unit_handles_required: usize,
}

const UNIT_REFERENCE_BASE: usize = 0x10;

fn handles(memory: &impl Memory, pointer: usize, offset: usize) -> Result<Array, &'static str> {
    pointer
        .checked_add(offset)
        .and_then(|address| Array::read(memory, address, 8))
        .ok_or("naval transfer handle vector invalid")
}

fn for_each_handle(
    memory: &impl Memory,
    array: Array,
    mut visit: impl FnMut(u32, u64) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    const CHUNK: u32 = 64;
    let mut bytes = [0u8; CHUNK as usize * 8];
    let mut first = 0;
    while first < array.count {
        let n = (array.count - first).min(CHUNK);
        let address = array
            .element(first, 8)
            .ok_or("naval transfer slot unreadable")?;
        if !engine_native_memory::read_slice(memory, address, &mut bytes[..n as usize * 8]) {
            return Err("naval transfer slot unreadable");
        }
        for (index, word) in bytes[..n as usize * 8].chunks_exact(8).enumerate() {
            visit(
                first + index as u32,
                u64::from_le_bytes(word.try_into().expect("eight bytes")),
            )?;
        }
        first += n;
    }
    Ok(())
}

fn outcome(len: usize, missing: usize) -> Outcome {
    if missing == 0 {
        Outcome::Rows { len }
    } else {
        Outcome::Truncated {
            len,
            unread_rows: u32::try_from(missing).unwrap_or(u32::MAX),
        }
    }
}

pub struct Buffers<'a> {
    pub combats: &'a mut Vec<CombatTransfers>,
    pub transfer_handles: &'a mut Vec<u64>,
    pub transfers: &'a mut Vec<TransferUnits>,
    pub unit_handles: &'a mut Vec<u64>,
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    state: usize,
    buffers: Buffers<'_>,
) -> Walk {
    walk_buffer(
        memory,
        base,
        state,
        engine_native_memory::walk::Buffer::Growing(buffers.combats),
        engine_native_memory::walk::Buffer::Growing(buffers.transfer_handles),
        engine_native_memory::walk::Buffer::Growing(buffers.transfers),
        engine_native_memory::walk::Buffer::Growing(buffers.unit_handles),
    )
}

fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    state: usize,
    mut combats: engine_native_memory::walk::Buffer<'_, CombatTransfers>,
    mut transfer_handles: engine_native_memory::walk::Buffer<'_, u64>,
    mut transfers: engine_native_memory::walk::Buffer<'_, TransferUnits>,
    mut unit_handles: engine_native_memory::walk::Buffer<'_, u64>,
) -> Walk {
    let (mut combat_len, mut combat_missing, mut transfer_used) = (0usize, 0usize, 0usize);
    let (mut transfer_len, mut transfer_missing, mut unit_used) = (0usize, 0usize, 0usize);
    let (mut transfer_required, mut unit_required) = (0usize, 0usize);
    let result = (|| {
        let registry = handles(memory, state, cgame_state::COMBATS + 8)?;
        let expected = |key: Rva| engine_sites::at(base, key).map(|address| address as u64);
        let naval = expected(cnaval_combat::VTABLE_RVA).ok_or("module address overflow")?;
        let land = [
            expected(cland_combat::VTABLE_RVA),
            expected(cland_border_war_combat::VTABLE_RVA),
        ];
        let transfer_vtable =
            expected(cnaval_unit_transfer::VTABLE_RVA).ok_or("module address overflow")?;
        for_each_handle(memory, registry, |_, combat| {
            let combat = usize::try_from(combat)
                .ok()
                .filter(|&pointer| pointer != 0)
                .ok_or("naval transfer combat pointer null")?;
            let header =
                read::<[u8; 0x20]>(memory, combat).ok_or("naval transfer combat unreadable")?;
            let class = u64::from_le_bytes(header[..8].try_into().expect("eight bytes"));
            if class != naval {
                if land.contains(&Some(class)) {
                    return Ok(());
                }
                return Err("naval transfer combat class unknown");
            }
            let handle = u64::from_le_bytes(
                header[cnaval_combat::HANDLE..][..8]
                    .try_into()
                    .expect("eight bytes"),
            );
            if handle == 0 {
                return Err("naval transfer combat handle absent");
            }
            let vector = handles(memory, combat, cnaval_combat::PARTICIPANTS)?;
            if vector.count == 0 {
                return Ok(());
            }
            let count = vector.count as usize;
            transfer_required = transfer_required
                .checked_add(count)
                .ok_or("naval transfer demand overflow")?;
            let start = transfer_used;
            combats.ensure(
                combat_len
                    .checked_add(1)
                    .ok_or("naval transfer combat demand overflow")?,
            )?;
            transfer_handles.ensure(
                start
                    .checked_add(count)
                    .ok_or("naval transfer demand overflow")?,
            )?;
            if combat_len < combats.len() && start + count <= transfer_handles.len() {
                for_each_handle(memory, vector, |entry, transfer| {
                    transfer_handles[start + entry as usize] = transfer;
                    Ok(())
                })?;
                transfer_used += count;
                combats[combat_len] = CombatTransfers {
                    combat: handle,
                    transfers: [start, count],
                };
                combat_len += 1;
            } else {
                combat_missing += 1;
            }
            Ok(())
        })?;
        if combat_missing > 0 {
            transfer_missing = transfer_required.max(1);
            return Ok(());
        }
        let named = transfer_handles[..transfer_used]
            .iter()
            .filter(|&&handle| handle != 0)
            .count();
        transfers.ensure(named)?;
        if named > transfers.len() {
            transfer_missing = named;
            return Ok(());
        }
        let mut distinct = 0;
        for &handle in transfer_handles[..transfer_used]
            .iter()
            .filter(|&&handle| handle != 0)
        {
            transfers[distinct] = TransferUnits {
                transfer: handle,
                units: [0; 2],
            };
            distinct += 1;
        }
        transfers[..distinct].sort_unstable_by_key(|row| row.transfer);
        let mut kept = 0;
        for index in 0..distinct {
            if kept == 0 || transfers[kept - 1].transfer != transfers[index].transfer {
                transfers[kept] = transfers[index];
                kept += 1;
            }
        }
        let mut resolver = HeaderResolver::default();
        for index in 0..kept {
            let transfer = transfers[index].transfer;
            let Some(pointer) = resolver.resolve(memory, base, transfer)? else {
                continue;
            };
            let identity =
                read::<[u8; 0x10]>(memory, pointer).ok_or("naval transfer identity unreadable")?;
            if u64::from_le_bytes(identity[..8].try_into().expect("eight bytes")) != transfer_vtable
                || u64::from_le_bytes(
                    identity[cnaval_unit_transfer::HANDLE..][..8]
                        .try_into()
                        .expect("eight bytes"),
                ) != transfer
            {
                return Err("naval transfer identity mismatch");
            }
            let units = handles(memory, pointer, cnaval_unit_transfer::UNITS)?;
            let start = unit_used;
            unit_handles.ensure(
                start
                    .checked_add(units.count as usize)
                    .ok_or("naval transfer unit demand overflow")?,
            )?;
            let mut live = 0usize;
            for_each_handle(memory, units, |_, unit| {
                let resolved = resolver.resolve(memory, base, unit)?;
                if unit == 0 || resolved.is_none_or(|object| object == UNIT_REFERENCE_BASE) {
                    return Ok(());
                }
                if start + live < unit_handles.len() {
                    unit_handles[start + live] = unit;
                }
                live += 1;
                Ok(())
            })?;
            unit_required = unit_required
                .checked_add(live)
                .ok_or("naval transfer unit demand overflow")?;
            if start + live <= unit_handles.len() {
                unit_used += live;
                transfers[transfer_len] = TransferUnits {
                    transfer,
                    units: [start, live],
                };
                transfer_len += 1;
            } else {
                transfer_missing += 1;
            }
        }
        Ok(())
    })();
    let (combats, transfers) = match result {
        Ok(()) => (
            outcome(combat_len, combat_missing),
            outcome(transfer_len, transfer_missing),
        ),
        Err(reason) => (
            Outcome::Unavailable { reason },
            Outcome::Unavailable { reason },
        ),
    };
    Walk {
        combats,
        transfers,
        transfer_handles_required: transfer_required,
        unit_handles_required: unit_required,
    }
}
