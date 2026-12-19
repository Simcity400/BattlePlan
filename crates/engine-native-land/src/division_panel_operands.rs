use engine_executable::modifier_keys as keys;
use engine_native_memory::{
    Memory, cpdx_array::Array,
    memory::{RecordField, RecordLayout, RecordSources},
    modifier_cache::Value,
    read, read_slice,
};
use engine_native::{
    carmy::{self, DivisionSeed},
    cequipment_variant::pool as cequipment_variant_pool,
    cgame_state,
    cprovince,
    cstate,
    equipment_entry,
    equipment_variant_identity,
    modifier_accumulator,
};
pub const ARMY_CATEGORY_MASK: u32 = 2;
pub const PANEL_CONTEXT_KEYS: [u32; 10] = [
    keys::ATTRITION,
    keys::UNIT_UPKEEP_ATTRITION_FACTOR,
    keys::HEAT_ATTRITION_FACTOR,
    keys::WINTER_ATTRITION_FACTOR,
    keys::ARMY_SPEED_FACTOR,
    keys::ARMY_ARMOR_SPEED_FACTOR,
    keys::ARMY_ATTACK_SPEED_FACTOR,
    keys::OUT_OF_SUPPLY_FACTOR,
    keys::SPECIAL_FORCES_OUT_OF_SUPPLY_FACTOR,
    keys::COMBAT_WIDTH_FACTOR,
];
pub const STATE_ATTRITION_KEYS: [u32; 3] = [
    keys::ATTRITION,
    keys::ATTRITION_FOR_CONTROLLER,
    keys::ENEMY_ATTRITION,
];
pub const VARIANT_TERRAIN_ATTRITION: usize = engine_native::cequipment_variant::TERRAIN_ATTRITION;
const VARIANT_HEADER_FIELDS: [RecordField; 1] = [RecordField {
    source_offset: 0,
    destination_offset: 0,
    len: 16,
}];
const VARIANT_HEADER_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&VARIANT_HEADER_FIELDS, 16).expect("valid record layout");

pub fn held_variants(
    memory: &impl Memory,
    base: usize,
    seed: &DivisionSeed,
    visit: impl FnMut(equipment_entry::Row) -> Result<(), &'static str>,
) -> Result<u32, &'static str> {
    let pool = seed
        .pointer
        .checked_add(carmy::EQUIPMENT_POOL)
        .ok_or("attrition membership pool overflow")?;
    let entries = cequipment_variant_pool::entries(memory, base, pool)?;
    let expected = engine_sites::at(base, equipment_variant_identity::VTABLE_RVA)
        .ok_or("variant module address overflow");
    held_variants_in(memory, entries, expected, visit)
}

fn read_variant_handle(
    memory: &impl Memory,
    expected: usize,
    pointer: usize,
) -> Result<u64, &'static str> {
    let header = read(memory, pointer).ok_or("variant identity unreadable")?;
    equipment_variant_identity::identity_header(expected, header)
}

pub fn held_variants_in(
    memory: &impl Memory,
    entries: Array,
    expected: Result<usize, &'static str>,
    mut visit: impl FnMut(equipment_entry::Row) -> Result<(), &'static str>,
) -> Result<u32, &'static str> {
    const BATCH: usize = 64;
    let mut raw = [0u8; BATCH * 16];
    let mut pointers = [0usize; BATCH];
    let mut ordinals = [0u32; BATCH];
    let mut amounts = [0i64; BATCH];
    let mut headers = [0u8; BATCH * 16];
    let mut first = 0u32;
    while first < entries.count {
        let count = ((entries.count - first) as usize).min(BATCH);
        let chunk_ok = entries
            .slice(first, count as u32, equipment_entry::STRIDE)
            .ok()
            .is_some_and(|span| read_slice(memory, span.data, &mut raw[..count * 16]));
        if !chunk_ok {
            for ordinal in first..first + count as u32 {
                let address = entries
                    .element(ordinal, equipment_entry::STRIDE)
                    .ok_or("attrition membership slot overflow")?;
                let entry = read::<[u8; 16]>(memory, address)
                    .ok_or("attrition membership entry unreadable")?;
                let amount_raw = i64::from_le_bytes(entry[8..].try_into().unwrap());
                if amount_raw != 0 {
                    let variant_pointer = u64::from_le_bytes(entry[..8].try_into().unwrap()) as usize;
                    let variant_handle = read_variant_handle(memory, expected?, variant_pointer)?;
                    visit(equipment_entry::Row {
                        source_ordinal: ordinal,
                        variant_handle,
                        variant_pointer,
                        amount_raw,
                    })?;
                }
            }
            first += count as u32;
            continue;
        }
        let mut live = 0usize;
        for (offset, entry) in raw[..count * 16].chunks_exact(16).enumerate() {
            let amount_raw = i64::from_le_bytes(entry[8..].try_into().unwrap());
            if amount_raw != 0 {
                pointers[live] = u64::from_le_bytes(entry[..8].try_into().unwrap()) as usize;
                ordinals[live] = first + offset as u32;
                amounts[live] = amount_raw;
                live += 1;
            }
        }
        if live != 0 {
            let expected = expected?;
            let copied = memory.copy_records(
                RecordSources::Pointers(&pointers[..live]),
                &VARIANT_HEADER_LAYOUT,
                &mut headers[..live * 16],
            );
            for slot in 0..live {
                let variant_handle = if slot < copied {
                    equipment_variant_identity::identity_from_header(
                        expected,
                        headers[slot * 16..slot * 16 + 16].try_into().unwrap(),
                    )?
                } else {
                    read_variant_handle(memory, expected, pointers[slot])?
                };
                visit(equipment_entry::Row {
                    source_ordinal: ordinals[slot],
                    variant_handle,
                    variant_pointer: pointers[slot],
                    amount_raw: amounts[slot],
                })?;
            }
        }
        first += count as u32;
    }
    Ok(entries.count)
}
pub fn terrain(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    handle: u64,
    visit: impl FnMut(u32, i64) -> Result<(), &'static str>,
) -> Result<u32, &'static str> {
    let expected = engine_sites::at(base, equipment_variant_identity::VTABLE_RVA)
        .ok_or("variant module address overflow")?;
    terrain_at(memory, expected, pointer, handle, visit)
}

pub fn terrain_at(
    memory: &impl Memory,
    expected: usize,
    pointer: usize,
    handle: u64,
    mut visit: impl FnMut(u32, i64) -> Result<(), &'static str>,
) -> Result<u32, &'static str> {
    if read_variant_handle(memory, expected, pointer)? != handle {
        return Err("attrition variant identity changed");
    }
    let array = Array::read(
        memory,
        pointer
            .checked_add(engine_sites::after_strength(VARIANT_TERRAIN_ATTRITION))
            .ok_or("attrition variant terrain overflow")?,
        8,
    )
    .ok_or("attrition variant terrain vector unreadable")?;
    const BATCH: usize = 64;
    let mut raw = [0u8; BATCH * 8];
    let mut first = 0u32;
    while first < array.count {
        let count = ((array.count - first) as usize).min(BATCH);
        let chunk_ok = array
            .slice(first, count as u32, 8)
            .ok()
            .is_some_and(|span| read_slice(memory, span.data, &mut raw[..count * 8]));
        if chunk_ok {
            for (offset, bytes) in raw[..count * 8].chunks_exact(8).enumerate() {
                visit(first + offset as u32, i64::from_le_bytes(bytes.try_into().unwrap()))?;
            }
        } else {
            for ordinal in first..first + count as u32 {
                visit(
                    ordinal,
                    read(
                        memory,
                        array
                            .element(ordinal, 8)
                            .ok_or("attrition variant terrain slot overflow")?,
                    )
                    .ok_or("attrition variant terrain value unreadable")?,
                )?;
            }
        }
        first += count as u32;
    }
    Ok(array.count)
}

pub fn state_attrition(
    memory: &impl Memory,
    root: Result<usize, &'static str>,
    effective: impl Fn(u32, i64) -> Result<i64, &'static str>,
) -> [Result<i64, &'static str>; STATE_ATTRITION_KEYS.len()] {
    let mut snapshot = None;
    let mut values = [Err("state attrition unavailable"); STATE_ATTRITION_KEYS.len()];
    for (index, &key) in STATE_ATTRITION_KEYS.iter().enumerate() {
        values[index] = root.and_then(|root| {
            let value = match memory.modifier_accumulator_value(root, key) {
                Some(value) => value?,
                None => {
                    let values = *snapshot.get_or_insert_with(|| {
                        let mut raw = [Value::default(); STATE_ATTRITION_KEYS.len()];
                        modifier_accumulator::lookup_many_at(
                            memory,
                            root,
                            &STATE_ATTRITION_KEYS,
                            &mut raw,
                        )
                        .map(|()| raw)
                    });
                    values?[index]
                }
            };
            if value.present {
                effective(key, value.raw)
            } else {
                Ok(0)
            }
        });
        if values[index].is_err() {
            break;
        }
    }
    values
}

pub fn selected_province(
    memory: &impl Memory,
    game_state: usize,
    seed: &DivisionSeed,
) -> Result<usize, &'static str> {
    selected_province_in(memory, &mut None, game_state, seed)
}

pub fn selected_province_in(
    memory: &impl Memory,
    roster: &mut Option<Array>,
    game_state: usize,
    seed: &DivisionSeed,
) -> Result<usize, &'static str> {
    selected_province_cached(memory, roster, game_state, seed, |_, read| read())
}

pub fn selected_province_cached(
    memory: &impl Memory,
    roster: &mut Option<Array>,
    game_state: usize,
    seed: &DivisionSeed,
    mut resolve: impl FnMut(u32, &mut dyn FnMut() -> Result<usize, &'static str>) -> Result<usize, &'static str>,
) -> Result<usize, &'static str> {
    let route = seed
        .ordinary_route
        .ok_or("attrition ordinary route unavailable")?;
    let array = Array::from_header(route, 4).ok_or("attrition ordinary route invalid")?;
    let first = if array.count > 0 {
        let id = match seed.route_head {
            Some(head) => head,
            None => read::<u32>(memory, array.data),
        }
        .ok_or("attrition first route id unreadable")?;
        let mut read_route = || {
            let provinces = match *roster {
                Some(provinces) => provinces,
                None => {
                    let provinces = Array::read(
                        memory,
                        game_state
                            .checked_add(cgame_state::PROVINCES)
                            .ok_or("attrition province roster overflow")?,
                        8,
                    )
                    .ok_or("attrition province roster invalid")?;
                    *roster = Some(provinces);
                    provinces
                }
            };
            let province = read::<u64>(
                memory,
                provinces
                    .element(id, 8)
                    .ok_or("attrition route province outside roster")?,
            )
            .ok_or("attrition route province unreadable")? as usize;
            if province != 0 && read::<u32>(memory, province + cprovince::ID) != Some(id) {
                return Err("attrition route province identity mismatch");
            }
            Ok(province)
        };
        resolve(id, &mut read_route)?
    } else {
        0
    };
    let province = if first != 0 {
        first
    } else {
        seed.location.ok_or("attrition location unavailable")?
    };
    Ok(province)
}
pub fn province_state(
    memory: &impl Memory,
    base: usize,
    province: usize,
) -> Result<Option<(u32, usize)>, &'static str> {
    if province == 0 {
        return Ok(None);
    }
    if engine_sites::at(base, cprovince::VTABLE_RVA)
        .is_none_or(|vtable| read::<u64>(memory, province) != Some(vtable as u64))
    {
        return Err("attrition province identity mismatch");
    }
    let state = read::<u64>(memory, province + cprovince::STATE)
        .ok_or("attrition state pointer unreadable")? as usize;
    if state == 0 {
        return Ok(None);
    }
    if engine_sites::at(base, cstate::VTABLE_RVA)
        .is_none_or(|vtable| read::<u64>(memory, state) != Some(vtable as u64))
    {
        return Err("attrition state identity mismatch");
    }
    let id = read(memory, state + cstate::ID).ok_or("attrition state identity unreadable")?;
    Ok(Some((id, state)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_native::cequipment_variant;
    use engine_native_memory::memory::SliceMemory;
    #[test]
    fn zero_quantity_does_not_touch_a_variant_and_negative_quantity_is_held() {
        let mut bytes = vec![0u8; 0x2000];
        let army = 0x100;
        let pool = army + carmy::EQUIPMENT_POOL;
        let entries = 0x900;
        let variant = 0x1000;
        let put = |bytes: &mut [u8], at: usize, value: u64| {
            bytes[at..at + 8].copy_from_slice(&value.to_le_bytes())
        };
        put(
            &mut bytes,
            pool,
            cequipment_variant_pool::VTABLE_RVA.0 as u64,
        );
        put(
            &mut bytes,
            pool + cequipment_variant_pool::ITEMS,
            entries as u64,
        );
        bytes[pool + cequipment_variant_pool::COUNT..pool + cequipment_variant_pool::COUNT + 4]
            .copy_from_slice(&2u32.to_le_bytes());
        bytes[pool + cequipment_variant_pool::CAPACITY
            ..pool + cequipment_variant_pool::CAPACITY + 4]
            .copy_from_slice(&2u32.to_le_bytes());
        put(&mut bytes, entries, u64::MAX);
        put(&mut bytes, entries + 16, variant as u64);
        put(&mut bytes, entries + 24, (-2i64) as u64);
        put(&mut bytes, variant, engine_native::equipment_variant_identity::VTABLE_RVA.0 as u64);
        put(
            &mut bytes,
            variant + 8,
            (19u64 << 32) | cequipment_variant::REFERENCE_TYPE as u64,
        );
        let seed = DivisionSeed {
            pointer: army,
            ..Default::default()
        };
        let mut seen = Vec::new();
        assert_eq!(
            held_variants(
                &SliceMemory {
                    base: 0,
                    bytes: &bytes
                },
                0,
                &seed,
                |row| {
                    seen.push(row);
                    Ok(())
                }
            ),
            Ok(2)
        );
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].source_ordinal, 1);
        assert_eq!(seen[0].amount_raw, -2);
        put(&mut bytes, variant + 0x3a8, 0x1800);
        put(&mut bytes, variant + 0x3b0, (1_u64 << 32) | 1);
        put(&mut bytes, 0x1800, 42);
        engine_sites::with_postern_1_20_2(|| {
            let memory = SliceMemory { base: 0, bytes: &bytes };
            let count = terrain(&memory, 0, variant, seen[0].variant_handle, |index, value| {
                assert_eq!((index, value), (0, 42));
                Ok(())
            });
            assert_eq!(count, Ok(1));
        });
    }

    #[test]
    fn route_ids_resolve_through_the_province_roster() {
        let mut bytes = vec![0u8; 0x2000];
        let (state, roster, ids, province) = (0x100, 0x800, 0x900, 0x1000);
        let header = |data: usize, count: u32| {
            let mut header = [0u8; 16];
            header[..8].copy_from_slice(&(data as u64).to_le_bytes());
            header[8..12].copy_from_slice(&count.to_le_bytes());
            header[12..].copy_from_slice(&count.to_le_bytes());
            header
        };
        let at = state + cgame_state::PROVINCES;
        bytes[at..at + 16].copy_from_slice(&header(roster, 8));
        bytes[roster + 7 * 8..roster + 8 * 8].copy_from_slice(&(province as u64).to_le_bytes());
        bytes[ids..ids + 8].copy_from_slice(&(7u64 | (3 << 32)).to_le_bytes());
        bytes[province + cprovince::ID..province + cprovince::ID + 4]
            .copy_from_slice(&7u32.to_le_bytes());
        let memory = SliceMemory {
            base: 0,
            bytes: &bytes,
        };
        let mut seed = DivisionSeed {
            ordinary_route: Some(header(ids, 2)),
            location: Some(0x1800),
            ..Default::default()
        };
        assert_eq!(selected_province(&memory, state, &seed), Ok(province));
        bytes[province + cprovince::ID] = 8;
        let memory = SliceMemory {
            base: 0,
            bytes: &bytes,
        };
        assert_eq!(
            selected_province(&memory, state, &seed),
            Err("attrition route province identity mismatch")
        );
        seed.ordinary_route = Some(header(ids, 0));
        assert_eq!(selected_province(&memory, state, &seed), Ok(0x1800));
    }

}
