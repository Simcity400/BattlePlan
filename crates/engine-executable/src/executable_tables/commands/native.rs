use super::{
    COMMAND_TYPE, CommandImage, CommandTables, Kind, Object, Source, Target, Token, class_hash,
    invalid, operand_offsets, owners, target_fields,
};
use crate::executable_tables::{elf, parse_digest};
use std::{collections::HashMap, io};

const RELA_DYN: std::ops::Range<u32> = 0xee38..0x511cc8;
const SINGLE_INHERITANCE: u32 = 42;
const MULTIPLE_INHERITANCE: u32 = 87;
const TYPE_SLOT: u32 = 12;
const PERMISSION_SLOT: u32 = 21;
const COMMAND_DIGEST: &str = "1a687c1c03ae5f8872a2bda7f85597b4cdfbb9a07960c689e8a2e3b13973abf5";

fn primary_bases(file: &[u8]) -> io::Result<HashMap<u32, u32>> {
    let mut bases = HashMap::new();
    for relocation in RELA_DYN.step_by(24) {
        if elf::word(file, relocation + 8)? != 1 || elf::word(file, relocation + 16)? != 16 {
            continue;
        }
        let info = elf::pointer(file, relocation)?;
        let base = match elf::word(file, relocation + 12)? {
            SINGLE_INHERITANCE => elf::pointer(file, info + 16)?,
            MULTIPLE_INHERITANCE if elf::pointer(file, info + 32).ok() == Some(2) => {
                elf::pointer(file, info + 24)?
            }
            _ => continue,
        };
        if base != 0 {
            bases.insert(info, base);
        }
    }
    Ok(bases)
}

fn class_name(raw: &str) -> Option<String> {
    let (parts, template) = elf::class_parts(raw)?;
    if template {
        return Some(format!("{}<>", parts.last()?));
    }
    Some(parts.join("::"))
}

fn token(file: &[u8], vtable: u32) -> io::Result<Token> {
    let at = elf::pointer(file, vtable + TYPE_SLOT * 8)? as usize;
    let Some([0x55, 0x48, 0x89, 0xe5, 0xb8, a, b, c, d, 0x5d, 0xc3]) = file.get(at..at + 11) else {
        return Err(invalid("native command type reader unsupported"));
    };
    Ok(Token::Constant(u32::from_le_bytes([*a, *b, *c, *d])))
}

const fn reference_field(field: u32, object: Object) -> u32 {
    match (field, object) {
        (0x28 | 0x2c | 0x30, _) | (0x38, Object::Unit) => field - 4,
        _ => field,
    }
}

const fn source_field(source: Source) -> Source {
    match source {
        Source::Country(field @ (0x28 | 0x2c | 0x30 | 0x34)) => Source::Country(field - 4),
        Source::Country(0x88) => Source::Country(0x7c),
        Source::Reference(field, kind) => Source::Reference(reference_field(field, kind), kind),
        Source::Building { definition, state } => Source::Building {
            definition: definition - 4,
            state: state - 4,
        },
        Source::Province(field) => Source::Province(field - 4),
        Source::NavalSide { combat, side } => Source::NavalSide {
            combat: combat - 4,
            side: side - 4,
        },
        _ => source,
    }
}

const fn source_count() -> usize {
    let mut count = 0;
    let mut index = 0;
    while index < owners::bindings().len() {
        if let Target::Sources(sources) = owners::bindings()[index].0 {
            count += sources.len();
        }
        index += 1;
    }
    count
}

static SOURCES: [Source; source_count()] = {
    let mut translated = [Source::Country(0); source_count()];
    let mut index = 0;
    let mut next = 0;
    while index < owners::bindings().len() {
        if let Target::Sources(sources) = owners::bindings()[index].0 {
            let mut field = 0;
            while field < sources.len() {
                translated[next] = source_field(sources[field]);
                field += 1;
                next += 1;
            }
        }
        index += 1;
    }
    translated
};

fn translated_target(class: u64, reads: &[i64]) -> Target {
    let mut offset = 0;
    for &(target, classes) in owners::bindings() {
        if !classes.contains(&class) {
            if let Target::Sources(sources) = target {
                offset += sources.len();
            }
            continue;
        }
        return match target {
            Target::Country(0x28) => Target::Country(0x24),
            Target::Group(field) => Target::Group(reference_field(field, Object::Group)),
            Target::Unit(field) => Target::Unit(reference_field(field, Object::Unit)),
            Target::Sources([Source::Country(0x30)]) if reads.contains(&0x30) => target,
            Target::Sources([Source::Reference(0x48, Object::Theatre), ..]) => Target::Sources(&[
                Source::Reference(0x40, Object::Theatre),
                Source::Reference(0x48, Object::TheatreGroup),
                Source::Reference(0x50, Object::Group),
                Source::References(0x28, Object::Unit),
            ]),
            Target::Sources(sources) => Target::Sources(&SOURCES[offset..offset + sources.len()]),
            other => other,
        };
    }
    Target::Unknown
}

fn target(file: &[u8], vtable: u32, name: &str) -> io::Result<Target> {
    let permission = elf::pointer(file, vtable + PERMISSION_SLOT * 8)?;
    let reads = operand_offsets(CommandImage::Native(file), permission);
    let target = translated_target(class_hash(name), &reads);
    if target_fields(target)
        .iter()
        .any(|&field| !reads.contains(&i64::from(field)))
    {
        return Err(invalid(format!(
            "native command ownership operands unconfirmed: {name}"
        )));
    }
    Ok(target)
}

pub(in crate::executable_tables) fn decode(file: &[u8]) -> io::Result<CommandTables> {
    let bases = primary_bases(file)?;
    let mut families = HashMap::new();
    let mut command = None;
    let mut classes = Vec::new();
    for (vtable, raw) in elf::vtables(file) {
        let info = elf::pointer(file, vtable - 8)?;
        let name = class_name(raw);
        if let Some(name) = &name {
            let qualified = name.rsplit("::").collect::<Vec<_>>().join("@");
            let hash = class_hash(&format!(".?AV{qualified}@@"));
            if hash == COMMAND_TYPE && command.replace(info).is_some() {
                return Err(invalid("native command base class repeated"));
            }
            if let Some(object) = owners::family(hash) {
                families.insert(info, object.mask());
            }
        }
        classes.push((vtable, info, name));
    }
    let command = command.ok_or_else(|| invalid("native command base class missing"))?;
    let mut kinds = Vec::new();
    let mut objects = Vec::new();
    for (vtable, info, name) in classes {
        let mut current = info;
        let mut mask = 0;
        loop {
            if let Some(&family) = families.get(&current) {
                mask |= family;
            }
            if current == command && info != command {
                let name = name.ok_or_else(|| invalid("native command class name unsupported"))?;
                kinds.push(Kind {
                    vtable,
                    token: token(file, vtable)?,
                    target: target(file, vtable, &name)?,
                    name,
                });
                break;
            }
            let Some(&base) = bases.get(&current) else {
                break;
            };
            current = base;
        }
        if mask != 0 {
            objects.push((vtable, mask));
        }
    }
    let tables = CommandTables::recorded(kinds, objects);
    if Some(tables.content_digest()) != parse_digest(COMMAND_DIGEST) {
        return Err(invalid(
            "native command catalog differs from the verified layout",
        ));
    }
    Ok(tables)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consolidation_without_a_lead_division_uses_the_selected_units() {
        let class = class_hash("CMergeArmiesCommand");
        for (target, lead) in [
            (owners::target(class), 0x28),
            (translated_target(class, &[0x24, 0x30, 0x3c]), 0x24),
        ] {
            assert!(matches!(
                target,
                Target::Sources([
                    Source::Reference(field, Object::Unit),
                    Source::References(0x30, Object::Unit),
                ]) if *field == lead
            ));
        }
    }

    #[test]
    fn move_orders_start_at_the_first_word_of_the_unit_handle() {
        let permission = [
            0x48, 0x83, 0xc7, 0x28, 0xe8, 0x01, 0x00, 0x00, 0x00, 0xc3, 0x8b, 0x47, 0x0c, 0x0b,
            0x47, 0x10, 0xc3,
        ];
        let reads = operand_offsets(CommandImage::Native(&permission), 0);
        assert_eq!(reads, [0x28, 0x34, 0x38]);
        for name in [
            "CMoveCommand",
            "CStrategicRedeploymentCommand",
            "CTransportUnitCommand",
        ] {
            let owner = translated_target(class_hash(name), &reads);
            assert!(
                matches!(
                    owner.sources().next(),
                    Some(Source::Reference(0x34, Object::Unit))
                ),
                "{name}: {owner:?}"
            );
        }
    }
}
