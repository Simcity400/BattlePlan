use std::{
    collections::{BTreeMap, HashMap},
    io,
    ops::Range,
};

use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind, Register};

use super::{
    KeywordTables, RegistryTables, TriggerReader, invalid, keyword, leak_string, name_hash, pinned,
    project_class_name,
};
use crate::{
    build::ExecutableIdentity,
    executable_tables::{elf, parse_digest},
};

mod identities;

const REGISTRATIONS: Range<usize> = 0x5171c0..0x543aff;
const REGISTER_TRIGGER: u32 = 0x1354840;
const REGISTER_EFFECT: u32 = 0xb59520;
const REGISTER_LOGIC: [u32; 3] = [0x135c610, 0x135c770, 0x135c8d0];
const CONTEXT_EFFECTS: [u32; 2] = [0x437c308, 0x437c3e8];
const LOGIC_ENTRY_LOAD: u32 = 0xcd;
const TRIGGER_VALUE_SLOT: u32 = 6;
const TRIGGER_KEY_SLOT: u32 = 7;
const TRIGGER_SCOPE_SLOT: u32 = 15;
const EFFECT_VALUE_SLOT: u32 = 4;
const EFFECT_KEY_SLOT: u32 = 5;
const ASSIGN_READER: u32 = 0x1360c60;
const COMPARE_READER: u32 = 0x1360a40;
const BODY_READER: u32 = 0x13577f0;
const REGISTRY_DIGEST: &str = "1a77725830facead86c15ba834ecc2da928c3469a53303bfd7f085de408ca4b3";

#[derive(Default)]
struct Registrations {
    triggers: BTreeMap<u32, u32>,
    effects: BTreeMap<u32, u32>,
}

fn registrations(file: &[u8], layout: elf::CodeLayout) -> io::Result<Registrations> {
    let logic = REGISTER_LOGIC.map(|site| layout.rva(site));
    let code = file
        .get(REGISTRATIONS)
        .ok_or_else(|| invalid("missing native script initializers"))?;
    let mut result = Registrations::default();
    let mut addresses = HashMap::new();
    let mut entry = None;
    let mut token = None;
    for instruction in Decoder::with_ip(64, code, REGISTRATIONS.start as u64, DecoderOptions::NONE)
    {
        match instruction.mnemonic() {
            Mnemonic::Lea if instruction.is_ip_rel_memory_operand() => {
                addresses.insert(
                    instruction.op0_register(),
                    instruction.ip_rel_memory_address() as u32,
                );
            }
            Mnemonic::Mov
                if instruction.op0_kind() == OpKind::Memory
                    && instruction.memory_base() == Register::RAX
                    && instruction.memory_index() == Register::None
                    && instruction.memory_displacement64() == 0 =>
            {
                entry = addresses.get(&instruction.op1_register()).copied();
            }
            Mnemonic::Mov
                if instruction.op0_register() == Register::ESI
                    && instruction.op1_kind() == OpKind::Immediate32 =>
            {
                token = Some(instruction.immediate32());
            }
            Mnemonic::Call | Mnemonic::Jmp if instruction.op0_kind() == OpKind::NearBranch64 => {
                let target = instruction.near_branch_target() as u32;
                let table = match target {
                    _ if target == layout.rva(REGISTER_TRIGGER) => &mut result.triggers,
                    _ if target == layout.rva(REGISTER_EFFECT) => &mut result.effects,
                    _ if logic.contains(&target) => {
                        let load = target + LOGIC_ENTRY_LOAD;
                        if elf::bytes::<3>(file, load)? != [0x48, 0x8d, 0x05] {
                            return Err(invalid("missing native logical trigger initializer"));
                        }
                        entry = Some(elf::relative(file, load + 3)?);
                        &mut result.triggers
                    }
                    _ => continue,
                };
                let token = token
                    .take()
                    .ok_or_else(|| invalid("missing native script keyword"))?;
                let entry = entry
                    .take()
                    .ok_or_else(|| invalid("missing native script class"))?;
                if table.insert(token, entry).is_some() {
                    return Err(invalid("repeated native script registration"));
                }
            }
            _ => {}
        }
    }
    Ok(result)
}

struct Classes<'a> {
    by_name: HashMap<&'a str, u32>,
    by_address: HashMap<u32, &'a str>,
}

impl<'a> Classes<'a> {
    fn from_file(file: &'a [u8]) -> io::Result<Self> {
        let mut by_name = HashMap::new();
        let mut by_address = HashMap::new();
        for (vtable, name) in elf::vtables(file) {
            if by_name.insert(name, vtable).is_some() {
                return Err(invalid("ambiguous native script class"));
            }
            by_address.insert(vtable, name);
        }
        Ok(Self {
            by_name,
            by_address,
        })
    }

    fn registered(&self, entry: u32, prefix: &str) -> io::Result<(u32, &'a str)> {
        let name = self
            .by_address
            .get(&entry)
            .and_then(|entry| entry.strip_prefix(prefix))
            .and_then(|argument| argument.strip_suffix('E'))
            .ok_or_else(|| invalid("invalid native script registration type"))?;
        let name = name.replace("INS0_", "INS_");
        let (&name, &vtable) = self
            .by_name
            .get_key_value(name.as_str())
            .ok_or_else(|| invalid("native script registration names an unknown class"))?;
        Ok((vtable, name))
    }
}

fn reader(layout: elf::CodeLayout, address: u32) -> io::Result<u64> {
    let readers = identities::READER_IDENTITIES;
    readers
        .binary_search_by_key(&address, |&(rva, _)| layout.rva(rva))
        .map(|index| readers[index].1)
        .map_err(|_| invalid("unrecognised native script reader"))
}

fn scope_mask(file: &[u8], function: u32) -> io::Result<u32> {
    let code = elf::bytes::<11>(file, function)?;
    match code {
        [0x55, 0x48, 0x89, 0xe5, 0x31, 0xc0, 0x5d, 0xc3, ..] => Ok(0),
        [0x55, 0x48, 0x89, 0xe5, 0xb8, a, b, c, d, 0x5d, 0xc3] => {
            Ok(u32::from_le_bytes([a, b, c, d]))
        }
        _ => Err(invalid("native trigger scope is not a constant")),
    }
}

fn effect(mangled: &str) -> io::Result<(String, u64)> {
    let (mut names, specialized) =
        elf::class_parts(mangled).ok_or_else(|| invalid("invalid native effect name"))?;
    let (name, hash) = if specialized {
        let template = names
            .last()
            .ok_or_else(|| invalid("unnamed native effect template"))?;
        let templates = identities::TEMPLATE_IDENTITIES;
        let index = templates
            .binary_search_by_key(&name_hash(mangled), |&(hash, _)| hash)
            .map_err(|_| invalid("unknown native effect template"))?;
        (format!("{template}<>"), templates[index].1)
    } else {
        names.reverse();
        for name in &mut names {
            if *name == "_GLOBAL__N_1" {
                *name = "?A";
            }
        }
        let decorated = format!(".?AV{}@@", names.join("@"));
        (project_class_name(&decorated)?, name_hash(&decorated))
    };
    let index = pinned::CLASSES
        .binary_search_by_key(&hash, |&(hash, _)| hash)
        .map_err(|_| invalid("unknown native effect class"))?;
    Ok((name, pinned::CLASSES[index].1))
}

pub(in crate::executable_tables) fn decode(
    file: &[u8],
    keywords: &KeywordTables,
    identity: &ExecutableIdentity,
) -> io::Result<RegistryTables> {
    let layout = elf::CodeLayout::for_build(identity)
        .ok_or_else(|| invalid("unverified native script registry layout"))?;
    keywords.verify_registry_ids(true)?;
    let classes = Classes::from_file(file)?;
    let entries = registrations(file, layout)?;
    let mut result = RegistryTables::default();
    for (token, entry) in entries.triggers {
        let (vtable, _) = classes.registered(entry, "13CTriggerEntryI")?;
        let mask = scope_mask(file, elf::pointer(file, vtable + TRIGGER_SCOPE_SLOT * 8)?)?;
        let value = match elf::pointer(file, vtable + TRIGGER_VALUE_SLOT * 8)? {
            address if address == layout.rva(ASSIGN_READER) => TriggerReader::Assign,
            address if address == layout.rva(COMPARE_READER) => TriggerReader::Comparison,
            address if address == layout.rva(BODY_READER) => TriggerReader::Body,
            address => TriggerReader::Own(reader(layout, address)?),
        };
        let key = reader(layout, elf::pointer(file, vtable + TRIGGER_KEY_SLOT * 8)?)?;
        result
            .triggers
            .push((token, keyword(keywords, token, "triggers")?));
        result.trigger_classes.push((token, mask, value));
        result.trigger_key_readers.push((token, key));
    }
    for (token, entry) in entries.effects {
        let (vtable, class) = classes.registered(entry, "12CEffectEntryI")?;
        let (name, id) = effect(class)?;
        let value = reader(layout, elf::pointer(file, vtable + EFFECT_VALUE_SLOT * 8)?)?;
        let key = reader(layout, elf::pointer(file, vtable + EFFECT_KEY_SLOT * 8)?)?;
        result
            .effects
            .push((token, keyword(keywords, token, "effects")?));
        result.effect_classes.push((token, value, key));
        result
            .effect_identities
            .push((token, leak_string(name), id));
    }
    for context in CONTEXT_EFFECTS {
        let name = classes
            .by_address
            .get(&context)
            .ok_or_else(|| invalid("missing native context effect"))?;
        let (name, id) = effect(name)?;
        result.context_effect_names.insert(id, leak_string(name));
    }
    if Some(result.content_digest()) != parse_digest(REGISTRY_DIGEST) {
        return Err(invalid(
            "native script registry differs from the reference build",
        ));
    }
    Ok(result)
}

#[test]
fn native_trigger_scope_is_a_checked_constant_including_zero() {
    let mut body = [0x55, 0x48, 0x89, 0xe5, 0xb8, 0x24, 0x01, 0, 0, 0x5d, 0xc3];
    assert_eq!(scope_mask(&body, 0).unwrap(), 0x124);
    body[4..8].copy_from_slice(&[0x31, 0xc0, 0x5d, 0xc3]);
    assert_eq!(scope_mask(&body, 0).unwrap(), 0);
    body[5] = 0xc9;
    assert!(scope_mask(&body, 0).is_err());
}
