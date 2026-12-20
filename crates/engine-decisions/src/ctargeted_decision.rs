
use engine_sites::Rva;
use engine_native_memory::{Memory, read};

pub const VTABLE_RVA: Rva = Rva(0x0286_86a8);
pub const DEFINITION: usize = 0x10;
pub const COUNTRY_TARGET: usize = 0x20;
pub const NUMERIC_TARGET: usize = 0x24;
pub const SELECTOR_VIEW: usize = 0x18;
pub const TARGET_VTABLE_RVA: Rva = Rva(0x027e_3640);
pub const SELECTOR_COUNTRY: usize = 0x08;
pub const SELECTOR_NUMERIC: usize = 0x0c;
pub const STATE: usize = 0x28;
pub const IGNORE: usize = 0x2c;
pub const DAYS: usize = 0x30;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TargetKind {
    #[default]
    None = 0,
    Country = 1,
    Numeric = 2,
}

impl TargetKind {
    pub fn from_country_reference(country: u32) -> Self {
        if (country as i32) > 0 {
            Self::Country
        } else {
            Self::Numeric
        }
    }
}

pub struct SelectorLayout {
    pub instance: Rva,
    pub target: Rva,
}

pub struct Selector {
    address: usize,
    pub instance: Option<usize>,
}

impl Selector {
    pub fn read(
        memory: &impl Memory,
        address: usize,
        definition: usize,
        layout: SelectorLayout,
        locate: impl Fn(Rva) -> Option<usize>,
    ) -> Result<Self, &'static str> {
        let vtable = |key| locate(key).ok_or("targeted decision vtable withheld");
        if let Some(pointer) = address.checked_sub(SELECTOR_VIEW)
            && read::<u64>(memory, pointer) == Some(vtable(layout.instance)? as u64)
        {
            if field::<u64>(memory, pointer, DEFINITION)? as usize != definition {
                return Err("targeted decision selector instance definition differs");
            }
            return Ok(Self {
                address,
                instance: Some(pointer),
            });
        }
        if read::<u64>(memory, address) != Some(vtable(layout.target)? as u64) {
            return Err("targeted decision selector is neither an instance view nor a target");
        }
        Ok(Self {
            address,
            instance: None,
        })
    }

    pub fn is_completion(&self, memory: &impl Memory) -> Result<bool, &'static str> {
        let Some(instance) = self.instance else {
            return Ok(false);
        };
        match field::<i32>(memory, instance, STATE)? {
            0 => Ok(false),
            1 | 3 => Ok(true),
            _ => Err("targeted execution lifecycle result is unsupported"),
        }
    }

    pub fn target(&self, memory: &impl Memory) -> Result<(u32, Option<i32>), &'static str> {
        let country = field(memory, self.address, SELECTOR_COUNTRY)?;
        let numeric = if TargetKind::from_country_reference(country) == TargetKind::Numeric {
            Some(field(memory, self.address, SELECTOR_NUMERIC)?)
        } else {
            None
        };
        Ok((country, numeric))
    }
}

fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    object: usize,
    offset: usize,
) -> Result<T, &'static str> {
    object
        .checked_add(offset)
        .and_then(|at| read(memory, at))
        .ok_or("script event field unreadable or overflowed")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Record {
    pub definition: usize,
    pub country_target: u32,
    pub numeric_target: u32,
    pub lifecycle: i32,
    pub ignore: u8,
    pub days: i32,
}

pub(crate) fn record(
    memory: &impl Memory,
    expected: usize,
    pointer: usize,
) -> Result<Record, &'static str> {
    let at = |offset| {
        pointer
            .checked_add(offset)
            .ok_or("targeted decision address overflow")
    };
    let mut vtable = [0; 8];
    let mut definition = [0; 8];
    let mut target_and_state = [0; 13];
    let mut days = [0; 4];
    if memory.copy_scattered(
        [pointer, at(DEFINITION)?, at(COUNTRY_TARGET)?, at(DAYS)?],
        &mut [
            &mut vtable,
            &mut definition,
            &mut target_and_state,
            &mut days,
        ],
    ) != 4
    {
        return Err("targeted decision unreadable");
    }
    if u64::from_le_bytes(vtable) != expected as u64 {
        return Err("targeted decision vtable mismatch");
    }
    let ignore = target_and_state[12];
    if ignore > 1 {
        return Err("targeted decision ignore flag invalid");
    }
    Ok(Record {
        definition: usize::try_from(u64::from_le_bytes(definition))
            .map_err(|_| "decision definition pointer overflow")?,
        country_target: u32::from_le_bytes(target_and_state[..4].try_into().unwrap()),
        numeric_target: u32::from_le_bytes(target_and_state[4..8].try_into().unwrap()),
        lifecycle: i32::from_le_bytes(target_and_state[8..12].try_into().unwrap()),
        ignore,
        days: i32::from_le_bytes(days),
    })
}
