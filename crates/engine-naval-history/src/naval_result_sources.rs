
use engine_sites::Rva;
use engine_native_memory::{Memory, cpdx_array::Array, read};
use engine_native::{cgame_state, cnaval_combat};
use crate::cnaval_combat_results;
use engine_native_parts::creference_registry;

pub struct Site {
    pub name: &'static str,
    pub rva: Rva,
    pub span: usize,
}

pub const NEW: Site = Site {
    name: "naval_result_new",
    rva: Rva(0x0166_1510),
    span: 16,
};

pub const MERGE: Site = Site {
    name: "naval_result_merge",
    rva: Rva(0x0166_1613),
    span: 13,
};

pub const TARGETS: [Rva; 2] = [
    cnaval_combat_results::FILL_FROM_COMBAT_RVA,
    cnaval_combat_results::MERGE_RVA,
];

pub const CONSTRUCTOR: Site = Site {
    name: "naval_combat_constructor",
    rva: Rva(0x0165_e980),
    span: 16,
};

pub const SITES: [&Site; 3] = [&NEW, &MERGE, &CONSTRUCTOR];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BirthKind {
    #[default]
    Unknown,
    Persistent,
    Transient,
    Loaded,
}

pub const CONSTRUCTOR_CALLERS: [Rva; 8] = [
    Rva(0x00c0_b22d),
    Rva(0x00c0_b3ad),
    Rva(0x00c0_b91f),
    Rva(0x00c0_d813),
    Rva(0x00c0_bbb3),
    Rva(0x00c0_bdb9),
    Rva(0x00c0_bf4c),
    Rva(0x00c0_dc19),
];

pub fn constructor_caller(base: usize, return_address: usize) -> BirthKind {
    match engine_sites::which(base, return_address, &CONSTRUCTOR_CALLERS) {
        Some(Rva(0x00c0_b22d) | Rva(0x00c0_b3ad) | Rva(0x00c0_b91f) | Rva(0x00c0_d813)) => {
            BirthKind::Persistent
        }
        Some(Rva(0x00c0_bbb3) | Rva(0x00c0_bdb9) | Rva(0x00c0_bf4c)) => BirthKind::Transient,
        Some(Rva(0x00c0_dc19)) => BirthKind::Loaded,
        _ => BirthKind::Unknown,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Inputs {
    pub game_hour: i32,
    pub result: u64,
    pub combat: u64,
    pub registered: bool,
    pub port_strike: bool,
    pub naval_strike: bool,
}

pub fn creation_hour(memory: &impl Memory, base: usize) -> Result<i32, &'static str> {
    let state = global::<u64>(memory, base, cgame_state::SINGLETON_RVA)? as usize;
    if state == 0 {
        return Err("naval source game state is null");
    }
    field(memory, state, cgame_state::CURRENT_HOUR)
}

pub fn population(memory: &impl Memory, base: usize) -> Result<usize, &'static str> {
    let state = global::<u64>(memory, base, cgame_state::SINGLETON_RVA)? as usize;
    if state == 0 {
        return Err("naval source game state is null");
    }
    let combat_array = state
        .checked_add(cgame_state::COMBATS + 8)
        .ok_or("naval source combat registry address overflow")?;
    let combats = Array::read(memory, combat_array, 8)
        .ok_or("naval source combat registry unreadable or invalid")?;
    (combats.count as usize)
        .checked_add(creference_registry::entry_count(
            memory,
            base,
            engine_native_parts::cair_wing_layout::TYPE,
        )?)
        .ok_or("naval source emitter population overflow")
}

pub fn read_inputs(
    memory: &impl Memory,
    base: usize,
    result: usize,
    combat: usize,
) -> Result<Inputs, &'static str> {
    for (object, vtable) in [
        (result, cnaval_combat_results::VTABLE_RVA),
        (combat, cnaval_combat::VTABLE_RVA),
    ] {
        if object == 0
            || field::<u64>(memory, object, 0)?
                != engine_sites::at(base, vtable).ok_or("naval source vtable address overflow")?
                    as u64
        {
            return Err("naval source object identity mismatch");
        }
    }
    let invalid = global::<u64>(memory, base, creference_registry::INVALID_REFERENCE_RVA)?;
    let result_reference = field::<u64>(memory, result, cnaval_combat_results::HANDLE)?;
    if !boolean(memory, result, 0x10)? || result_reference == invalid {
        return Err("naval source result reference is unregistered");
    }
    let combat_reference = field::<u64>(memory, combat, cnaval_combat::HANDLE)?;
    let registered = boolean(memory, combat, 0x20)?;
    if registered == (combat_reference == invalid) {
        return Err("naval source combat reference registration mismatch");
    }
    let port_strike = boolean(memory, combat, cnaval_combat::RESULT_FLAG_A)?;
    let naval_strike = boolean(memory, combat, cnaval_combat::RESULT_FLAG_B)?;
    if !registered && !port_strike && !naval_strike {
        return Err("naval source unregistered non-strike combat");
    }
    let game_hour = creation_hour(memory, base)?;
    if field::<i32>(memory, result, cnaval_combat_results::RESULT_HOUR)? != game_hour {
        return Err("naval source result hour differs from native hour");
    }
    Ok(Inputs {
        game_hour,
        result: result_reference,
        combat: combat_reference,
        registered,
        port_strike,
        naval_strike,
    })
}

fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    object: usize,
    offset: usize,
) -> Result<T, &'static str> {
    let at = object
        .checked_add(offset)
        .ok_or("naval source operand address overflow")?;
    read(memory, at).ok_or("naval source operand unreadable")
}

fn global<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    base: usize,
    key: Rva,
) -> Result<T, &'static str> {
    let at = engine_sites::at(base, key).ok_or("naval source operand address overflow")?;
    read(memory, at).ok_or("naval source operand unreadable")
}

fn boolean(memory: &impl Memory, object: usize, offset: usize) -> Result<bool, &'static str> {
    match field::<u8>(memory, object, offset)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err("naval source boolean is invalid"),
    }
}
