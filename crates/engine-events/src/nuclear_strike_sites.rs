
use engine_native_memory::{Memory, cpdx_array::Array, read};
use engine_native::{carmy, ccountry, cprovince, cstate, cunit};
use crate::{
    cnuke,
    equipment_destruction,
    event_feed_sites::{CountryIdentity, identity},
    manpower_value_entry,
};
use engine_native_parts::crailway_gun;
use engine_sites::Rva;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Site {
    pub name: &'static str,
    pub rva: Rva,
}

pub const IMPACT: Site = Site {
    name: "impact",
    rva: Rva(0x0111_fdf0),
};
pub const NOTIFY: Site = Site {
    name: "notify",
    rva: Rva(0x0112_19b0),
};
pub const UNIT_DAMAGE: Site = Site {
    name: "unit_damage",
    rva: Rva(0x0111_f4d0),
};
pub const SITES: [Site; 3] = [IMPACT, NOTIFY, UNIT_DAMAGE];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Strike {
    pub launcher: CountryIdentity,
    pub nuke_type: u32,
    pub province: u32,
    pub state: u32,
    pub owner: CountryIdentity,
    pub controller: u32,
}

fn at(object: usize, offset: usize) -> Result<usize, &'static str> {
    object
        .checked_add(offset)
        .ok_or("nuclear strike address overflow")
}

fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    object: usize,
    offset: usize,
    reason: &'static str,
) -> Result<T, &'static str> {
    read(memory, at(object, offset)?).ok_or(reason)
}

fn pointer(
    memory: &impl Memory,
    object: usize,
    offset: usize,
    reason: &'static str,
) -> Result<usize, &'static str> {
    usize::try_from(field::<u64>(memory, object, offset, reason)?).map_err(|_| reason)
}

fn authenticate(
    memory: &impl Memory,
    base: usize,
    object: usize,
    vtable: Rva,
    reason: &'static str,
) -> Result<(), &'static str> {
    let expected = engine_sites::at(base, vtable).ok_or(reason)? as u64;
    if object == 0 || read::<u64>(memory, object) != Some(expected) {
        return Err(reason);
    }
    Ok(())
}

pub fn strike(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    nuke: usize,
    province: usize,
) -> Result<Strike, &'static str> {
    authenticate(
        memory,
        base,
        nuke,
        cnuke::VTABLE_RVA,
        "nuclear strike nuke vtable mismatch",
    )?;
    authenticate(
        memory,
        base,
        province,
        cprovince::VTABLE_RVA,
        "nuclear strike province vtable mismatch",
    )?;
    let country = pointer(
        memory,
        nuke,
        cnuke::COUNTRY,
        "nuclear strike launcher unreadable",
    )?;
    let countries = ccountry::Reader::new(memory, base, game_state)?;
    let reference = field(
        memory,
        country,
        ccountry::ID,
        "nuclear strike launcher tag unreadable",
    )?;
    let (resolved, launcher) = identity(memory, base, &countries, reference)?;
    if resolved.pointer != country {
        return Err("nuclear strike launcher is not its own reference's country");
    }
    let state = pointer(
        memory,
        province,
        cprovince::STATE,
        "nuclear strike state unreadable",
    )?;
    let (state_id, owner) = if state == 0 {
        (0, 0)
    } else {
        authenticate(
            memory,
            base,
            state,
            cstate::VTABLE_RVA,
            "nuclear strike state vtable mismatch",
        )?;
        (
            field(
                memory,
                state,
                cstate::ID,
                "nuclear strike state id unreadable",
            )?,
            field(
                memory,
                state,
                cstate::OWNER,
                "nuclear strike state owner unreadable",
            )?,
        )
    };
    Ok(Strike {
        launcher,
        nuke_type: field(memory, nuke, cnuke::TYPE, "nuclear strike type unreadable")?,
        province: field(
            memory,
            province,
            cprovince::ID,
            "nuclear strike province id unreadable",
        )?,
        state: state_id,
        owner: identity(memory, base, &countries, owner)?.1,
        controller: field(
            memory,
            province,
            cprovince::CONTROLLER,
            "nuclear strike controller unreadable",
        )?,
    })
}

pub const ARMY_CLASS: u32 = 0;
pub const SKIPPED_CLASS: u32 = 1;
pub const RAILWAY_GUN_CLASS: u32 = 13;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unit {
    pub handle: u64,
    pub class: u32,
    pub owner: u32,
    pub strength: i64,
    pub organisation: Option<i64>,
    pub manpower: i64,
}

pub fn units(
    memory: &impl Memory,
    base: usize,
    province: usize,
    mut visit: impl FnMut(Result<Unit, &'static str>),
) -> Result<(), &'static str> {
    let occupants = Array::read(memory, at(province, cprovince::OCCUPANTS)?, 8)
        .ok_or("nuclear strike occupants unreadable")?;
    for index in 0..occupants.count {
        let unit = occupants
            .element(index, 8)
            .ok_or("nuclear strike occupant address overflow")
            .and_then(|slot| pointer(memory, slot, 0, "nuclear strike occupant unreadable"))?;
        let class = field::<u32>(
            memory,
            unit,
            cunit::CLASS,
            "nuclear strike unit class unreadable",
        )?;
        match class {
            SKIPPED_CLASS => {}
            ARMY_CLASS => visit(army(memory, base, unit)),
            RAILWAY_GUN_CLASS => visit(railway_gun(memory, base, unit)),
            _ => visit(Err("nuclear strike unit class unsupported")),
        }
    }
    Ok(())
}

fn army(memory: &impl Memory, base: usize, army: usize) -> Result<Unit, &'static str> {
    authenticate(
        memory,
        base,
        army,
        carmy::VTABLE_RVA,
        "nuclear strike division vtable mismatch",
    )?;
    let entries = Array::read(memory, at(army, carmy::MANPOWER_DATA)?, 8)
        .ok_or("nuclear strike division manpower unreadable")?;
    let mut manpower = 0_i64;
    for index in 0..entries.count {
        let entry = entries
            .element(index, manpower_value_entry::STRIDE)
            .ok_or("nuclear strike division manpower overflow")?;
        manpower += i64::from(field::<i32>(
            memory,
            entry,
            manpower_value_entry::COUNT,
            "nuclear strike division manpower unreadable",
        )?);
    }
    Ok(Unit {
        handle: field(
            memory,
            army,
            cunit::HANDLE,
            "nuclear strike division handle unreadable",
        )?,
        class: ARMY_CLASS,
        owner: equipment_destruction::army_owner(memory, army)?,
        strength: field(
            memory,
            army,
            carmy::STRENGTH,
            "nuclear strike division strength unreadable",
        )?,
        organisation: Some(field(
            memory,
            army,
            carmy::ORGANISATION,
            "nuclear strike division organisation unreadable",
        )?),
        manpower,
    })
}

fn railway_gun(memory: &impl Memory, base: usize, gun: usize) -> Result<Unit, &'static str> {
    authenticate(
        memory,
        base,
        gun,
        crailway_gun::VTABLE_RVA,
        "nuclear strike railway gun vtable mismatch",
    )?;
    Ok(Unit {
        handle: field(
            memory,
            gun,
            cunit::HANDLE,
            "nuclear strike railway gun handle unreadable",
        )?,
        class: RAILWAY_GUN_CLASS,
        owner: field(
            memory,
            gun,
            cunit::ROSTER_OWNER,
            "nuclear strike railway gun owner unreadable",
        )?,
        strength: field(
            memory,
            gun,
            crailway_gun::CURRENT_STRENGTH,
            "nuclear strike railway gun strength unreadable",
        )?,
        organisation: None,
        manpower: i64::from(field::<i32>(
            memory,
            gun,
            crailway_gun::MANPOWER,
            "nuclear strike railway gun manpower unreadable",
        )?),
    })
}
