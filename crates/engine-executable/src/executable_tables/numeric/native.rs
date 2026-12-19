use super::{
    NumericIdentity, NumericProperty, NumericScope, NumericTables, PROPERTY_ROW_WIDTH, add,
    invalid, leak_string,
};
use crate::executable_tables::elf;
use iced_x86::{Decoder, DecoderOptions, Mnemonic, Register};
use std::{io, ops::Range};

struct Dispatch {
    lookup_call: u32,
    handler_call: u32,
    registrations: Range<usize>,
}

impl NumericScope {
    fn dispatch(self) -> Dispatch {
        match self {
            Self::Country => Dispatch {
                lookup_call: 0xe42710,
                handler_call: 0xe436d6,
                registrations: 0x57bf01..0x57f7fb,
            },
            Self::State => Dispatch {
                lookup_call: 0xe427b4,
                handler_call: 0xe4342c,
                registrations: 0x66810e..0x6683af,
            },
            Self::UnitLeader => Dispatch {
                lookup_call: 0xe42818,
                handler_call: 0xe435b8,
                registrations: 0x66b1dd..0x66bbd4,
            },
            Self::Character => Dispatch {
                lookup_call: 0xe42875,
                handler_call: 0xe4352d,
                registrations: 0x545465..0x545f23,
            },
        }
    }
}

const CALLBACK_NAMES: Range<u32> = 0x3703c60..0x3703cd3;
const CALLBACK_REGISTRATIONS: Range<usize> = 0x529110..0x52939c;
const MANAGER_TYPE_INFO: u32 = 13;

fn call(file: &[u8], at: u32) -> io::Result<u32> {
    if file.get(at as usize) != Some(&0xe8) {
        return Err(invalid("missing native numeric dispatch call"));
    }
    elf::relative(file, at + 1)
}

fn registrations(
    file: &[u8],
    range: Range<usize>,
    table: u32,
    count: u32,
) -> io::Result<Vec<(u32, u32)>> {
    let code = file
        .get(range.clone())
        .ok_or_else(|| invalid("missing native numeric initializer"))?;
    let mut rows = Vec::new();
    let mut destination = table;
    for (offset, row) in code.windows(24).enumerate() {
        if row[..3] != [0x48, 0x8d, 0x05]
            || row[7..10] != [0x48, 0x89, 0x05]
            || row[14..16] != [0xc7, 0x05]
        {
            continue;
        }
        let site = (range.start + offset) as u32;
        if elf::relative(file, site + 10)? != destination
            || add(elf::relative(file, site + 16)?, 4)? != add(destination, 8)?
        {
            return Err(invalid(
                "native numeric name and ordinal target different rows",
            ));
        }
        rows.push((elf::relative(file, site + 3)?, elf::word(file, site + 20)?));
        destination = add(destination, PROPERTY_ROW_WIDTH)?;
    }
    if rows.len() != count as usize || rows.is_empty() {
        return Err(invalid(
            "native numeric registration count differs from its lookup",
        ));
    }
    Ok(rows)
}

fn scoped(
    file: &[u8],
    layout: elf::CodeLayout,
    scope: NumericScope,
    properties: &mut Vec<NumericProperty>,
) -> io::Result<()> {
    let dispatch = scope.dispatch();
    let lookup = call(file, layout.rva(dispatch.lookup_call))?;
    let handler_rva = call(file, layout.rva(dispatch.handler_call))?;
    let code = file
        .get(lookup as usize..)
        .and_then(|bytes| bytes.first_chunk::<19>())
        .ok_or_else(|| invalid("truncated native numeric property lookup"))?;
    if code[4..6] != [0xc7, 0x07]
        || code[10..13] != [0x48, 0x8d, 0x05]
        || code[17..] != [0x5d, 0xc3]
    {
        return Err(invalid("unrecognised native numeric property lookup"));
    }
    let count = elf::word(file, lookup + 6)?;
    let table = elf::relative(file, lookup + 13)?;
    for (name, ordinal) in registrations(file, dispatch.registrations, table, count)? {
        properties.push(NumericProperty {
            name: leak_string(elf::string(file, name)?),
            identity: NumericIdentity::Scope {
                scope,
                ordinal,
                handler_rva,
            },
        });
    }
    Ok(())
}

fn callbacks(file: &[u8], properties: &mut Vec<NumericProperty>) -> io::Result<()> {
    let code = file
        .get(CALLBACK_REGISTRATIONS)
        .ok_or_else(|| invalid("missing native numeric callbacks"))?;
    let mut readers = Decoder::with_ip(
        64,
        code,
        CALLBACK_REGISTRATIONS.start as u64,
        DecoderOptions::NONE,
    )
    .into_iter()
    .filter(|instruction| {
        instruction.mnemonic() == Mnemonic::Lea
            && instruction.op0_register() == Register::RAX
            && instruction.is_ip_rel_memory_operand()
    })
    .map(|instruction| instruction.ip_rel_memory_address() as u32);
    let mut next = CALLBACK_NAMES.start;
    while next < CALLBACK_NAMES.end {
        let name = elf::string(file, next)?;
        next = add(next, name.len() as u32 + 1)?;
        let (Some(value_reader_rva), Some(input_reader_rva)) = (readers.next(), readers.next())
        else {
            return Err(invalid("native numeric callback has no invoker or manager"));
        };
        let type_info = add(input_reader_rva, MANAGER_TYPE_INFO)?;
        if file
            .get(type_info as usize..)
            .is_none_or(|code| !code.starts_with(&[0x48, 0x8d, 0x05]))
        {
            return Err(invalid(
                "native numeric callback manager has no type reference",
            ));
        }
        let registration_rva = elf::relative(file, add(type_info, 3)?)?;
        properties.push(NumericProperty {
            name: leak_string(name),
            identity: NumericIdentity::Callback {
                registration_rva,
                value_reader_rva,
                input_reader_rva,
            },
        });
    }
    if next != CALLBACK_NAMES.end || readers.next().is_some() {
        return Err(invalid(
            "native numeric callback names and handlers differ in count",
        ));
    }
    Ok(())
}

pub(in crate::executable_tables) fn decode(
    file: &[u8],
    layout: elf::CodeLayout,
) -> io::Result<NumericTables> {
    let mut properties = Vec::new();
    for scope in NumericScope::ALL {
        scoped(file, layout, scope, &mut properties)?;
    }
    callbacks(file, &mut properties)?;
    Ok(NumericTables { properties })
}

#[test]
fn native_numeric_dispatch_preserves_sparse_ordinals_and_rejects_split_rows() {
    let mut file = Vec::new();
    for (slot, ordinal) in [13_u32, 11].into_iter().enumerate() {
        let target = 0x300 + slot as i32 * 16;
        file.extend([0x48, 0x8d, 0x05]);
        file.extend((0x200 - file.len() as i32 - 4).to_le_bytes());
        file.extend([0x48, 0x89, 0x05]);
        file.extend((target - file.len() as i32 - 4).to_le_bytes());
        file.extend([0xc7, 0x05]);
        file.extend((target + 8 - file.len() as i32 - 8).to_le_bytes());
        file.extend(ordinal.to_le_bytes());
    }
    let read = |bytes: &[u8]| registrations(bytes, 0..bytes.len(), 0x300, 2);
    assert_eq!(read(&file).unwrap(), [(0x200, 13), (0x200, 11)]);
    assert!(read(&file[..file.len() - 1]).is_err());
    file[16] ^= 16;
    assert!(read(&file).is_err());
}
