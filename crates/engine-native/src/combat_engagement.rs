use crate::{cland_combat, cnaval_combat};
use engine_native_memory::{Memory, read};

pub const CHANGE_CONTROLLER_TARGET: usize = 0x28;
pub const COMBAT_MANAGER_CACHED_VIEWER: usize = 0x20;

pub fn controller_target(memory: &impl Memory, command: usize) -> Result<u32, &'static str> {
    if command == 0 {
        return Err("combat engagement refresh controller command null");
    }
    command
        .checked_add(CHANGE_CONTROLLER_TARGET)
        .and_then(|at| read(memory, at))
        .ok_or("combat engagement refresh controller target unreadable")
}

pub fn check_manager(
    memory: &impl Memory,
    manager: usize,
    expected: Option<usize>,
) -> Result<(), &'static str> {
    if manager == 0 {
        return Err("combat engagement refresh combat manager null");
    }
    let expected = expected.ok_or("combat engagement refresh combat manager vtable withheld")?;
    let vtable = read::<u64>(memory, manager)
        .ok_or("combat engagement refresh combat manager unreadable")?;
    if vtable != expected as u64 {
        return Err("combat engagement refresh combat manager unauthenticated");
    }
    Ok(())
}

pub fn cached_viewer(
    memory: &impl Memory,
    manager: usize,
    expected: Option<usize>,
) -> Result<u32, &'static str> {
    check_manager(memory, manager, expected)?;
    manager
        .checked_add(COMBAT_MANAGER_CACHED_VIEWER)
        .and_then(|at| read(memory, at))
        .ok_or("combat engagement refresh combat manager viewer unreadable")
}

pub fn side_index(
    memory: &impl Memory,
    combat: usize,
    combatant: usize,
    naval: bool,
) -> Result<u8, &'static str> {
    let (attacker, defender) = if naval {
        (cnaval_combat::ATTACKER, cnaval_combat::DEFENDER)
    } else {
        (cland_combat::ATTACKER, cland_combat::DEFENDER)
    };
    let attacker = combat
        .checked_add(attacker)
        .and_then(|at| read::<u64>(memory, at))
        .ok_or("combat engagement refresh combat attacker unreadable")?;
    let defender = combat
        .checked_add(defender)
        .and_then(|at| read::<u64>(memory, at))
        .ok_or("combat engagement refresh combat defender unreadable")?;
    match (attacker == combatant as u64, defender == combatant as u64) {
        (true, false) => Ok(0),
        (false, true) => Ok(1),
        (true, true) => Err("combat engagement refresh combat sides identical"),
        (false, false) => Err("combat engagement refresh side backlink mismatch"),
    }
}
