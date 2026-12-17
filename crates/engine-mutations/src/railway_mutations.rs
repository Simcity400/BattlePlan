
use engine_native_memory::{Memory, cpdx_array::Array, read};
use crate::{cprovince_railway_info, crailway_manager};
use engine_native::cprovince::definition as province_definition;

pub use crate::advisor_mutations::MutationSite;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Receiver {
    Province,
    Info,
    CooldownList,
    Every,
}

pub const MUTATIONS: [(MutationSite, Receiver); 9] = [
    (
        MutationSite {
            name: "set_province_on_cooldown",
            rva: crailway_manager::SET_PROVINCE_ON_COOLDOWN_RVA,
        },
        Receiver::Province,
    ),
    (
        MutationSite {
            name: "update_cooldowns",
            rva: crailway_manager::UPDATE_COOLDOWNS_RVA,
        },
        Receiver::CooldownList,
    ),
    (
        MutationSite {
            name: "set_railway",
            rva: crate::cprovince_railway_info::SET_RAILWAY_RVA,
        },
        Receiver::Info,
    ),
    (
        MutationSite {
            name: "construct_info",
            rva: crate::cprovince_railway_info::CONSTRUCTOR_RVA,
        },
        Receiver::Province,
    ),
    (
        MutationSite {
            name: "destroy_info",
            rva: crate::cprovince_railway_info::DESTRUCTOR_RVA,
        },
        Receiver::Info,
    ),
    (
        MutationSite {
            name: "read_info",
            rva: crate::cprovince_railway_info::LOAD_TOKEN_RVA,
        },
        Receiver::Every,
    ),
    (
        MutationSite {
            name: "construct_manager",
            rva: crailway_manager::CONSTRUCTOR_RVA,
        },
        Receiver::Every,
    ),
    (
        MutationSite {
            name: "destroy_manager",
            rva: crailway_manager::DESTRUCTOR_RVA,
        },
        Receiver::Every,
    ),
    (
        MutationSite {
            name: "read_manager",
            rva: crailway_manager::LOAD_TOKEN_RVA,
        },
        Receiver::Every,
    ),
];

pub fn province(memory: &impl Memory, info: usize) -> Option<u32> {
    let definition = info
        .checked_add(cprovince_railway_info::PROVINCE_RECORD)
        .and_then(|at| read::<u64>(memory, at))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .filter(|&pointer| pointer != 0)?;
    definition
        .checked_add(province_definition::ID)
        .and_then(|at| read::<u32>(memory, at))
        .filter(|&id| id != 0)
}

pub fn info(memory: &impl Memory, manager: usize, province: i32) -> Option<usize> {
    let province = u32::try_from(province).ok()?;
    let slots = manager
        .checked_add(crailway_manager::PROVINCE_INFO_TABLE)
        .and_then(|at| Array::read(memory, at, crailway_manager::PROVINCE_INFO_STRIDE))?;
    let slot = slots.element(province, crailway_manager::PROVINCE_INFO_STRIDE)?;
    usize::try_from(read::<u64>(memory, slot)?).ok()
}
