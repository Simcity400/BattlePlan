use super::*;
use engine_native::ccountry;
use crate::{ccountry_occupation_data, ccountry_occupation_status, pdx_robin_hood_table};
use engine_native_memory::{msvc_string, read};
use engine_allocation as allocation;
use engine_sites::Rva;

pub const STORED_TARGET: usize = 0x28;
pub const STATE_RESISTANCE_DEFINITIONS: usize = 0x210;
pub const STATE_COMPLIANCE_DEFINITIONS: usize = 0x228;
pub const CORE_RESISTANCE_DEFINITIONS: usize = 0x58;
pub const CORE_COMPLIANCE_DEFINITIONS: usize = 0x70;
pub const DEFINITION_VTABLE_RVA: Rva = Rva(0x02a3_5550);
pub const DEFINITION_NAME: usize = 0x10;

pub use game_base::occupation_map::Markers;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Inputs {
    pub markers: Option<Markers>,
    pub controller: u32,
    pub receivers: [usize; 4],
}

fn at(pointer: usize, offset: usize) -> Result<usize, &'static str> {
    pointer
        .checked_add(offset)
        .filter(|_| pointer != 0)
        .ok_or("occupation map pointer invalid or overflow")
}

fn append_definitions(
    memory: &impl Memory,
    base: usize,
    object: usize,
    offset: usize,
    output: &mut Vec<Vec<u8>>,
) -> Result<(), &'static str> {
    let list = Array::read(memory, at(object, offset)?, 8)
        .ok_or("occupation map active-definition list unreadable or invalid")?;
    allocation::reserve(output, list.count as usize)
        .map_err(|_| "occupation map definitions allocation failed")?;
    for index in 0..list.count {
        let definition = list
            .element(index, 8)
            .and_then(|p| read::<u64>(memory, p))
            .and_then(|p| usize::try_from(p).ok())
            .ok_or("occupation map definition pointer unreadable")?;
        let expected = engine_sites::at(base, DEFINITION_VTABLE_RVA)
            .ok_or("occupation map definition identity mismatch")?;
        if definition == 0 || read::<u64>(memory, definition) != Some(expected as u64) {
            return Err("occupation map definition identity mismatch");
        }
        let mut token = Vec::new();
        let mut len = 0;
        msvc_string::append(
            memory,
            at(definition, DEFINITION_NAME)?,
            &mut token,
            &mut len,
        )?;
        token.truncate(len);
        output.push(token);
    }
    Ok(())
}

fn target(memory: &impl Memory, object: usize, row: Row) -> Result<Option<i64>, &'static str> {
    if row.level == 0 && row.compliance <= 0 {
        Ok(Some(
            read(memory, at(object, STORED_TARGET)?)
                .ok_or("occupation map stored target unreadable")?,
        ))
    } else {
        Ok(None)
    }
}

pub fn read_inputs(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    source: cstate::Source,
    row: Row,
) -> Result<Inputs, &'static str> {
    if row.country as i32 <= 0 {
        return Ok(Inputs::default());
    }
    let object = at(source.pointer, cstate::RESISTANCE)?;
    let controller = read::<u32>(memory, at(source.pointer, cstate::CONTROLLER)?)
        .ok_or("occupation map controller unreadable")?;
    let countries = ccountry::Reader::new(memory, base, game_state)?;
    let resolve = |raw| {
        if raw == 0 || countries.link(raw)?.is_none() {
            countries.reserved()
        } else {
            countries.resolve(raw)
        }
    };
    let controlling = resolve(controller)?;
    let occupied = resolve(row.country)?;
    let holder = ccountry_occupation_status::status(memory, base, controlling.pointer)?;
    let entry = pdx_robin_hood_table::find(
        memory,
        at(holder, ccountry_occupation_status::OCCUPATION_DATA_TABLE)?,
        countries.link(row.country)?.unwrap_or(0),
    )?;
    let data = if let Some(entry) = entry {
        ccountry_occupation_data::identity(memory, base, holder, entry, &countries)?;
        entry.value
    } else {
        0
    };
    let mut markers = Markers {
        stored_target: target(memory, object, row)?,
        ..Default::default()
    };
    for (list, state_offset, core_offset) in [
        (
            &mut markers.resistance,
            STATE_RESISTANCE_DEFINITIONS,
            CORE_RESISTANCE_DEFINITIONS,
        ),
        (
            &mut markers.compliance,
            STATE_COMPLIANCE_DEFINITIONS,
            CORE_COMPLIANCE_DEFINITIONS,
        ),
    ] {
        append_definitions(memory, base, object, state_offset, list)?;
        if data != 0 {
            append_definitions(memory, base, data, core_offset, list)?;
        }
    }
    let retained_country = if data != 0 {
        let pointer = read::<u64>(
            memory,
            at(data, ccountry_occupation_data::OCCUPIED_COUNTRY_POINTER)?,
        )
        .and_then(|p| usize::try_from(p).ok())
        .ok_or("occupation map core scope pointer unreadable")?;
        let expected = engine_sites::at(base, ccountry::VTABLE_RVA)
            .ok_or("occupation map core scope country identity mismatch")?;
        if pointer == 0 || read::<u64>(memory, pointer) != Some(expected as u64) {
            return Err("occupation map core scope country identity mismatch");
        }
        markers.core_country = Some(
            read(memory, at(pointer, ccountry::ID)?)
                .ok_or("occupation map core scope country id unreadable")?,
        );
        pointer
    } else {
        0
    };
    Ok(Inputs {
        markers: Some(markers),
        controller,
        receivers: [
            controlling.pointer,
            occupied.pointer,
            holder,
            retained_country,
        ],
    })
}
