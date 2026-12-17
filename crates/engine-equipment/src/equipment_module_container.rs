
use engine_sites::Rva;
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    memory::{RecordField, RecordLayout, RecordSources},
    read_slice,
    walk::Outcome,
};
use engine_native_parts::cequipment_module;
use engine_native::cequipment_variant;
use engine_native_politics::equipment_module_entry;

pub const IDENTITY_WORD_RVA_CANDIDATE: Rva = Rva(0x030f_d000);
pub const ENTRIES_CANDIDATE: usize = 0x08;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub variant: u64,
    pub source_ordinal: u32,
    pub slot: u32,
    pub definition_token: u32,
    pub definition_active: u8,
    pub definition_pointer: usize,
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    variants: &[cequipment_variant::RegistryRow],
    output: &mut Vec<Row>,
) -> Outcome {
    let result = (|| {
        let expected = engine_sites::at(base, cequipment_module::VTABLE_RVA)
            .ok_or("module definition address overflow")?;
        let mut len = 0_usize;
        const BATCH: usize = 32;
        const HEADERS: [RecordField; 1] = [RecordField {
            source_offset: cequipment_variant::MODULES + ENTRIES_CANDIDATE,
            destination_offset: 0,
            len: 16,
        }];
        const DEFINITIONS: [RecordField; 2] = [
            RecordField {
                source_offset: 0,
                destination_offset: 0,
                len: 12,
            },
            RecordField {
                source_offset: cequipment_module::ACTIVE,
                destination_offset: 12,
                len: 1,
            },
        ];
        const DEFINITION_SIZE: usize = 13;
        const HEADERS_LAYOUT: RecordLayout<'static> =
            RecordLayout::new(&HEADERS, 16).expect("valid record layout");
        const DEFINITIONS_LAYOUT: RecordLayout<'static> =
            RecordLayout::new(&DEFINITIONS, DEFINITION_SIZE).expect("valid record layout");
        let mut pointers = [0; BATCH];
        let mut headers = [0; BATCH * 16];
        let mut entries = [0; BATCH * equipment_module_entry::STRIDE];
        let mut definitions = [0; BATCH];
        let mut definition_fields = [0; BATCH * DEFINITION_SIZE];
        for sources in variants.chunks(BATCH) {
            for (pointer, source) in pointers.iter_mut().zip(sources) {
                *pointer = source.pointer();
            }
            let copied = memory.copy_records(
                RecordSources::Pointers(&pointers[..sources.len()]),
                &HEADERS_LAYOUT,
                &mut headers,
            );
            for (index, source) in sources.iter().enumerate() {
                if index >= copied {
                    return Err("variant module array unreadable or invalid");
                }
                let variant = source.id;
                let array = Array::from_header(
                    headers[index * 16..(index + 1) * 16].try_into().unwrap(),
                    equipment_module_entry::STRIDE,
                )
                .ok_or("variant module array unreadable or invalid")?;
                for first in (0..array.count).step_by(BATCH) {
                    let count = ((array.count - first) as usize).min(BATCH);
                    let address = array
                        .element(first, equipment_module_entry::STRIDE)
                        .ok_or("module entry address overflow")?;
                    if !read_slice(
                        memory,
                        address,
                        &mut entries[..count * equipment_module_entry::STRIDE],
                    ) {
                        return Err("module entry unreadable");
                    }
                    let required = len.checked_add(count).ok_or("module row count overflow")?;
                    if required > output.len() {
                        let additional = required - output.len();
                        crate::allocation::reserve(output, additional)
                            .map_err(|_| "module row allocation failed")?;
                        output.resize(required, Row::default());
                    }
                    for (pointer, entry) in definitions
                        .iter_mut()
                        .zip(entries.chunks_exact(equipment_module_entry::STRIDE))
                        .take(count)
                    {
                        *pointer =
                            usize::try_from(u64::from_le_bytes(entry[8..].try_into().unwrap()))
                                .unwrap_or(0);
                    }
                    let definition_copied = memory.copy_records(
                        RecordSources::Pointers(&definitions[..count]),
                        &DEFINITIONS_LAYOUT,
                        &mut definition_fields,
                    );
                    for (slot, entry) in entries[..count * equipment_module_entry::STRIDE]
                        .chunks_exact(equipment_module_entry::STRIDE)
                        .enumerate()
                    {
                        if definitions[slot] == 0 {
                            return Err("module definition pointer null or invalid");
                        }
                        if definition_copied < (slot + 1) * DEFINITIONS.len() {
                            return Err("module definition identity or active byte unreadable");
                        }
                        let field = &definition_fields
                            [slot * DEFINITION_SIZE..(slot + 1) * DEFINITION_SIZE];
                        if u64::from_le_bytes(field[..8].try_into().unwrap()) != expected as u64 {
                            return Err("module definition vtable mismatch");
                        }
                        output[len] = Row {
                            variant,
                            source_ordinal: first + slot as u32,
                            slot: u32::from_le_bytes(entry[..4].try_into().unwrap()),
                            definition_token: u32::from_le_bytes(field[8..12].try_into().unwrap()),
                            definition_active: field[12],
                            definition_pointer: definitions[slot],
                        };
                        len += 1;
                    }
                }
            }
        }
        Ok(Outcome::Rows { len })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}
