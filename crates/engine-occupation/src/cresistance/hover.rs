use super::*;
use engine_native::ccountry;
use engine_native_memory::{msvc_string, read};
use engine_allocation as allocation;
use engine_native_parts::modifier_accumulator;

pub const TARGET: u32 = 0x1de;
pub const OCCUPIED_TARGET: u32 = 0x1df;
pub const DECAY: u32 = 0x1e0;
pub const GROWTH: u32 = 0x1e1;
pub const OCCUPIED_DECAY: u32 = 0x1e2;
pub const OCCUPIED_GROWTH: u32 = 0x1e3;
pub const COMPLIANCE_GROWTH: u32 = 0x1e5;
pub const OCCUPIED_COMPLIANCE_GROWTH: u32 = 0x1e6;
pub const COMPLIANCE_GAIN: u32 = 500;
pub const NO_COMPLIANCE_GAIN: u32 = 501;
pub const KEYS: [(u32, u32); 6] = [
    (TARGET, OCCUPIED_TARGET),
    (GROWTH, OCCUPIED_GROWTH),
    (DECAY, OCCUPIED_DECAY),
    (COMPLIANCE_GROWTH, OCCUPIED_COMPLIANCE_GROWTH),
    (COMPLIANCE_GAIN, 0),
    (NO_COMPLIANCE_GAIN, 0),
];
pub const FLOW_FROM: usize = 0x30;
pub const FLOW: usize = 0x38;
pub const ADDED_TARGETS: usize = 0x258;
pub const ADDED_TARGET_STRIDE: usize = 0x48;
pub const ADDED_VALUE: usize = 0x10;
pub const ADDED_CONTROLLER: usize = 0x1c;
pub const ADDED_OCCUPIED: usize = 0x20;
pub const ADDED_LOCALISATION: usize = 0x28;
pub const GAIN_RATIO: usize = 0x2d0;
pub const EXILE_HOST: usize = 0x1f0;
pub const LEGITIMACY: usize = 0x1f8;
pub const RELATION_MODIFIERS: usize = 0x140;
pub const MODIFIER_ACCUMULATOR: usize = 0x10;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Added {
    pub value: i64,
    pub controller: i32,
    pub occupied: i32,
    pub localisation: Vec<u8>,
}

pub use game_base::occupation_effect::EffectExtra;

const EFFECT_CHILD_COUNT: usize = 0x24;
const EFFECT_CUSTOM_TOOLTIP_COUNT: usize = 0x78;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Inputs {
    pub resistance: Row,
    pub controller: u32,
    pub exile_host: i32,
    pub legitimacy: i64,
    pub flow_from: u32,
    pub flow: i64,
    pub gain_ratio: i64,
    pub added: Vec<Added>,
    pub sources: [usize; 4],
    pub receivers: [usize; 7],
    pub effects: [Vec<(u32, i64)>; 2],
    pub effect_extras: [EffectExtra; 2],
}

fn at(pointer: usize, offset: usize) -> Result<usize, &'static str> {
    pointer
        .checked_add(offset)
        .filter(|_| pointer != 0)
        .ok_or("occupation hover pointer invalid or overflow")
}
fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    pointer: usize,
    offset: usize,
) -> Result<T, &'static str> {
    read(memory, at(pointer, offset)?).ok_or("occupation hover field unreadable")
}

pub fn read_inputs(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    source: cstate::Source,
) -> Result<Inputs, &'static str> {
    let resistance = super::read_state(memory, base, source.pointer, source.id)?;
    let mut result = Inputs {
        resistance,
        receivers: [source.pointer, 0, 0, 0, 0, 0, 0],
        ..Default::default()
    };
    if resistance.active == 0 && resistance.country as i32 <= 0 {
        return Ok(result);
    }
    let object = at(source.pointer, cstate::RESISTANCE)?;
    let controller_raw = field::<u32>(memory, source.pointer, cstate::CONTROLLER)?;
    let countries = ccountry::Reader::new(memory, base, game_state)?;
    let resolve = |raw| {
        if raw == 0 || countries.link(raw)?.is_none() {
            countries.reserved()
        } else {
            countries.resolve(raw)
        }
    };
    result.controller = controller_raw;
    let controller = resolve(controller_raw)?;
    let occupied = resolve(resistance.country)?;
    let diplomacy = field::<u64>(memory, controller.pointer, ccountry::DIPLOMACY_STATUS)? as usize;
    let occupied_diplomacy =
        field::<u64>(memory, occupied.pointer, ccountry::DIPLOMACY_STATUS)? as usize;
    let diplomacy_vtable = engine_sites::at(base, engine_native_parts::cdiplomacy_status_layout::VTABLE_RVA)
        .ok_or("occupation hover diplomacy identity mismatch")? as u64;
    for (diplomacy, country) in [
        (diplomacy, controller.pointer),
        (occupied_diplomacy, occupied.pointer),
    ] {
        if read::<u64>(memory, diplomacy) != Some(diplomacy_vtable)
            || field::<u64>(memory, diplomacy, engine_native_parts::cdiplomacy_status_layout::COUNTRY)? != country as u64
        {
            return Err("occupation hover diplomacy identity mismatch");
        }
    }
    result.exile_host = field(memory, occupied_diplomacy, EXILE_HOST)?;
    result.legitimacy = field(memory, occupied_diplomacy, LEGITIMACY)?;
    let host_diplomacy = if result.exile_host > 0 {
        let host = resolve(result.exile_host as u32)?;
        let diplomacy = field::<u64>(memory, host.pointer, ccountry::DIPLOMACY_STATUS)? as usize;
        if read::<u64>(memory, diplomacy) != Some(diplomacy_vtable)
            || field::<u64>(memory, diplomacy, engine_native_parts::cdiplomacy_status_layout::COUNTRY)? != host.pointer as u64
        {
            return Err("occupation exile host diplomacy identity mismatch");
        }
        diplomacy
    } else {
        0
    };
    result.flow = field(memory, object, FLOW)?;
    result.gain_ratio = field(memory, object, GAIN_RATIO)?;
    if result.flow > 0 {
        let state = field::<u64>(memory, object, FLOW_FROM)? as usize;
        if state != 0 {
            let expected = engine_sites::at(base, cstate::VTABLE_RVA)
                .ok_or("occupation resistance flow state identity mismatch")?;
            if read::<u64>(memory, state) != Some(expected as u64) {
                return Err("occupation resistance flow state identity mismatch");
            }
            result.flow_from = field(memory, state, cstate::ID)?;
        }
    }
    let targets = Array::read(memory, at(object, ADDED_TARGETS)?, ADDED_TARGET_STRIDE)
        .ok_or("added resistance targets header unreadable")?;
    allocation::reserve(&mut result.added, targets.count as usize)
        .map_err(|_| "occupation hover allocation failed")?;
    for index in 0..targets.count {
        let target = targets
            .element(index, ADDED_TARGET_STRIDE)
            .ok_or("added resistance target address overflow")?;
        let mut value = Added {
            value: field(memory, target, ADDED_VALUE)?,
            controller: field(memory, target, ADDED_CONTROLLER)?,
            occupied: field(memory, target, ADDED_OCCUPIED)?,
            ..Default::default()
        };
        let mut len = 0;
        msvc_string::append(
            memory,
            at(target, ADDED_LOCALISATION)?,
            &mut value.localisation,
            &mut len,
        )?;
        value.localisation.truncate(len);
        result.added.push(value);
    }
    let relations = Array::read(memory, at(diplomacy, engine_native_parts::cdiplomacy_status_layout::RELATIONS)?, 8)
        .ok_or("occupation hover relation matrix unreadable")?;
    let slot = countries.link(resistance.country)?.unwrap_or(0);
    let relation = relations
        .element(slot, 8)
        .and_then(|p| read::<u64>(memory, p))
        .ok_or("occupation hover relation slot unreadable")? as usize;
    if relation != 0 {
        let expected = engine_sites::at(base, engine_native::crelation::status::VTABLE_RVA)
            .ok_or("occupation relation identity mismatch")?;
        if read::<u64>(memory, relation) != Some(expected as u64)
            || field::<u64>(
                memory,
                relation,
                engine_native::crelation::status::DIPLOMACY_STATUS,
            )? != diplomacy as u64
        {
            return Err("occupation relation identity mismatch");
        }
        let target = field::<u32>(
            memory,
            relation,
            engine_native::crelation::status::TARGET_COUNTRY,
        )?;
        if countries.link(target)?.unwrap_or(0) != slot {
            return Err("occupation relation target mismatch");
        }
    }
    result.receivers = [
        source.pointer,
        controller.pointer,
        occupied.pointer,
        occupied_diplomacy,
        relation,
        at(source.pointer, cstate::COUNTRY_MODIFIERS)?,
        host_diplomacy,
    ];
    result.sources = [
        at(controller.pointer, engine_native_memory::country_identity::MODIFIER_ACCUMULATOR)?,
        cstate::country_modifier_accumulator(memory, game_state, source.pointer, controller_raw)?,
        if relation == 0 {
            0
        } else {
            at(relation, RELATION_MODIFIERS)?
        },
        at(occupied.pointer, engine_native_memory::country_identity::MODIFIER_ACCUMULATOR)?,
    ];
    for ((entries, extra), offset) in result
        .effects
        .iter_mut()
        .zip(result.effect_extras.iter_mut())
        .zip([RESISTANCE_MODIFIER, COMPLIANCE_MODIFIER])
    {
        let root = at(object, offset + MODIFIER_ACCUMULATOR)?;
        extra.child_sources = u32::try_from(field::<i32>(memory, root, EFFECT_CHILD_COUNT)?)
            .map_err(|_| "occupation effect child count invalid")?;
        extra.custom_tooltips =
            u32::try_from(field::<i32>(memory, root, EFFECT_CUSTOM_TOOLTIP_COUNT)?)
                .map_err(|_| "occupation effect custom tooltip count invalid")?;
        let mut failed = false;
        modifier_accumulator::entries_at(memory, root, &mut |key, value| {
            if allocation::reserve(entries, 1).is_err() {
                failed = true;
            } else {
                entries.push((key, value));
            }
        })?;
        if failed {
            return Err("occupation effect allocation failed");
        }
        let definitions = engine_native_parts::modifier_definition::DefinitionMemo::default();
        let mut used = 0;
        for index in 0..entries.len() {
            let (key, raw) = entries[index];
            let (value, flags) = engine_native_parts::modifier_definition::effective_observed_memo(
                memory,
                base,
                key,
                raw,
                &definitions,
            )?;
            if flags.is_some() {
                entries[used] = (key, value);
                used += 1;
            }
        }
        entries.truncate(used);
    }
    Ok(result)
}
