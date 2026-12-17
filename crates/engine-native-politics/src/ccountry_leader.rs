use engine_native_parts::ccountry_leader_layout::{CHARACTER, VTABLE_RVA};

use engine_sites::Rva;
pub const LEADER_ID: usize = 0x148;
pub const TRAITS: usize = 0x50;
pub const TRAIT_VTABLE_RVA: Rva = Rva(0x0286_78c8);
pub const TRAIT_TOKEN: usize = 0x08;
pub const TRAIT_ORDINAL: usize = 0x1a0;

pub const CURRENT_IDEOLOGY: usize = 0x140;
pub const IDEOLOGY_VTABLE_RVA: Rva = Rva(0x029b_a2d8);
pub const NULL_IDEOLOGY_VTABLE_RVA: Rva = Rva(0x029b_a558);

pub fn current_ideology(
    memory: &impl engine_native_memory::Memory,
    base: usize,
    role: usize,
) -> Result<Option<u32>, &'static str> {
    let pointer = engine_native_memory::read::<u64>(memory, engine_native::ccharacter::at(role, CURRENT_IDEOLOGY)?)
        .ok_or("country leader current ideology pointer unreadable")?;
    let pointer =
        usize::try_from(pointer).map_err(|_| "country leader current ideology pointer overflow")?;
    if pointer == 0 {
        return Ok(None);
    }
    let header = engine_native_memory::read::<[u8; 12]>(memory, pointer)
        .ok_or("country leader current ideology unreadable")?;
    let expected = engine_sites::at(base, IDEOLOGY_VTABLE_RVA).ok_or("module address overflow")?;
    let null_expected =
        engine_sites::at(base, NULL_IDEOLOGY_VTABLE_RVA).ok_or("module address overflow")?;
    let vtable = u64::from_le_bytes(header[..8].try_into().unwrap());
    if vtable != expected as u64 && vtable != null_expected as u64 {
        return Err("country leader current ideology vtable mismatch");
    }
    Ok(Some(u32::from_le_bytes(header[8..].try_into().unwrap())))
}

pub(crate) fn role_key(
    memory: &impl engine_native_memory::Memory,
    character: usize,
    leader: usize,
) -> Result<i32, &'static str> {
    use engine_native::ccharacter;
    use crate::character_leader_node;
    use engine_native_memory::{msvc_tree_node::Cursor, read};
    let mut tree = Cursor::read(memory, character, ccharacter::LEADER_MAP_HEAD)?;
    let mut previous = None;
    let mut found = None;
    while let Some(node) = tree.next(memory)? {
        let value = read::<[u8; 16]>(
            memory,
            ccharacter::at(node, character_leader_node::IDEOLOGY)?,
        )
        .ok_or("country leader role node unreadable")?;
        let key = i32::from_le_bytes(value[..4].try_into().unwrap());
        if previous.is_some_and(|previous| previous >= key) {
            return Err("country leader ideology map order invalid");
        }
        previous = Some(key);
        let pointer = u64::from_le_bytes(value[8..].try_into().unwrap());
        if pointer == 0 {
            return Err("country leader role pointer null");
        }
        if pointer == leader as u64 && found.replace(key).is_some() {
            return Err("country leader occurs in multiple role nodes");
        }
    }
    found.ok_or("party leader missing from character role map")
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub character: u32,
    pub country: u32,
    pub ideology: i32,
    pub current_ideology: Option<Option<u32>>,
    pub current_ideology_failure: Option<&'static str>,
}

pub fn walk(
    memory: &impl engine_native_memory::Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
) -> engine_native_memory::walk::Outcome {
    use engine_native::ccharacter::manager as ccharacter_manager;
    use engine_native_memory::walk::Outcome;
    let result = (|| {
        let mut len = 0;
        let mut unread_rows = 0_u32;
        ccharacter_manager::visit(memory, base, game_state, |entry| {
            match walk_entry(memory, base, entry, output.suffix(len)) {
                Outcome::Rows { len: added } => len += added,
                Outcome::Truncated {
                    len: added,
                    unread_rows: unread,
                } => {
                    len += added;
                    unread_rows = unread_rows
                        .checked_add(unread)
                        .ok_or("country leader row count overflow")?;
                }
                Outcome::Unavailable { reason } => return Err(reason),
            }
            Ok(())
        })?;
        Ok(if unread_rows == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated { len, unread_rows }
        })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}

pub fn walk_entry(
    memory: &impl engine_native_memory::Memory,
    base: usize,
    entry: engine_native::ccharacter::manager::Entry,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
) -> engine_native_memory::walk::Outcome {
    use engine_native::ccharacter::{self, at};
    use crate::character_leader_node;
    use engine_native_memory::{msvc_tree_node::Cursor as RoleTree, read, walk::Outcome};
    let result = (|| {
        let expected = engine_sites::at(base, VTABLE_RVA).ok_or("module address overflow")?;
        let mut len = 0;
        let mut unread_rows = 0_u32;
        {
            let (character_pointer, character, country) = (entry.pointer, entry.id, entry.country);
            let mut tree = RoleTree::read(memory, character_pointer, ccharacter::LEADER_MAP_HEAD)?;
            output.ensure(tree.count() as usize)?;
            if len == output.len() {
                return Ok(if tree.count() == 0 {
                    Outcome::Rows { len: 0 }
                } else {
                    Outcome::Truncated {
                        len: 0,
                        unread_rows: tree.count(),
                    }
                });
            }
            let mut previous = None;
            let mut ordinal = 0;
            while let Some(node) = tree.next(memory)? {
                if len == output.len() {
                    unread_rows = unread_rows
                        .checked_add(tree.count() - ordinal)
                        .ok_or("country leader row count overflow")?;
                    break;
                }
                let value = read::<[u8; 16]>(memory, at(node, character_leader_node::IDEOLOGY)?)
                    .ok_or("country leader ideology unreadable")?;
                let ideology = i32::from_le_bytes(value[..4].try_into().unwrap());
                if previous.is_some_and(|key| key >= ideology) {
                    return Err("country leader ideology map order invalid");
                }
                previous = Some(ideology);
                let role = usize::try_from(u64::from_le_bytes(value[8..].try_into().unwrap()))
                    .ok()
                    .filter(|&p| p != 0)
                    .ok_or("country leader role unreadable or null")?;
                let header = read::<[u8; 16]>(memory, role)
                    .ok_or("country leader role header unreadable")?;
                if u64::from_le_bytes(header[..8].try_into().unwrap()) != expected as u64
                    || u64::from_le_bytes(header[CHARACTER..CHARACTER + 8].try_into().unwrap())
                        != character_pointer as u64
                {
                    return Err("country leader role vtable or character parent mismatch");
                }
                let current = current_ideology(memory, base, role);
                output[len] = Row {
                    character,
                    country,
                    ideology,
                    current_ideology: current.as_ref().ok().copied(),
                    current_ideology_failure: current.err(),
                };
                len += 1;
                ordinal += 1;
            }
        }
        Ok(if unread_rows == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated { len, unread_rows }
        })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}
