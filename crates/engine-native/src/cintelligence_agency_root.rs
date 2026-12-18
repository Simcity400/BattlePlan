use engine_native_parts::cintelligence_agency_layout::{OWNER_COUNTRY, VTABLE_RVA};
use engine_native_memory::{
    Memory,
    batch_fallback::{Batch, Link},
    memory::{Raw, RecordField, RecordLayout, RecordSources, packed_fields},
    read,
};
use crate::ccountry;

pub fn agency_link(
    memory: &impl Memory,
    country: engine_native_memory::country_identity::Country,
    link: Link,
) -> Result<usize, &'static str> {
    let link = link
        .resolve(
            memory,
            country,
            ccountry::INTELLIGENCE_AGENCY,
            Batch::IntelligenceAgencies,
        )
        .ok_or("agency field unreadable")?;
    usize::try_from(link).map_err(|_| "agency pointer overflow")
}

pub fn root(
    memory: &impl Memory,
    base: usize,
    country: engine_native_memory::country_identity::Country,
) -> Result<Option<usize>, &'static str> {
    let pointer = agency_link(memory, country, Link::Unread)?;
    if pointer == 0 {
        return Ok(None);
    }
    authenticate(memory, base, country, pointer)
}

pub fn authenticate(
    memory: &impl Memory,
    base: usize,
    country: engine_native_memory::country_identity::Country,
    pointer: usize,
) -> Result<Option<usize>, &'static str> {
    let expected = engine_sites::at(base, VTABLE_RVA)
        .ok_or("agency vtable address overflow")?;
    const FIELDS: [RecordField; 2] = packed_fields([(0, 8), (OWNER_COUNTRY, 8)]);
    const LAYOUT: RecordLayout<'static> = RecordLayout::new(&FIELDS, 16).unwrap();
    if pointer.checked_add(OWNER_COUNTRY + 8).is_none() {
        if read::<u64>(memory, pointer) != Some(expected as u64) {
            return Err("agency vtable mismatch");
        }
        if field::<u64>(memory, pointer, OWNER_COUNTRY)? != country.pointer as u64 {
            return Err("agency owner pointer mismatch");
        }
        return Ok(Some(pointer));
    }
    let mut bytes = [0_u8; 16];
    let copied = memory.copy_records(RecordSources::Pointers(&[pointer]), &LAYOUT, &mut bytes);
    if copied < 1 {
        return Err("agency vtable mismatch");
    }
    if u64::from_le_bytes(bytes[..8].try_into().unwrap()) != expected as u64 {
        return Err("agency vtable mismatch");
    }
    if copied < 2 {
        return Err("agency field unreadable");
    }
    if u64::from_le_bytes(bytes[8..].try_into().unwrap()) != country.pointer as u64 {
        return Err("agency owner pointer mismatch");
    }
    Ok(Some(pointer))
}

pub fn at(pointer: usize, offset: usize) -> Result<usize, &'static str> {
    pointer.checked_add(offset).ok_or("agency address overflow")
}

pub fn field<T: Raw>(memory: &impl Memory, pointer: usize, offset: usize) -> Result<T, &'static str> {
    read(memory, at(pointer, offset)?).ok_or("agency field unreadable")
}
