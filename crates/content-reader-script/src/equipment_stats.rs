use engine_executable::executable_tables::auxiliary_part;

fn categories() -> Result<&'static [(&'static str, u64)], String> {
    auxiliary_part(|tables| &tables.category_names).map(Vec::as_slice).map_err(ToString::to_string)
}

pub fn category_mask(name: impl AsRef<[u8]>) -> Result<Option<u64>, String> {
    let name = name.as_ref();
    Ok(categories()?
        .iter()
        .find(|(key, _)| name.eq_ignore_ascii_case(key.as_bytes()))
        .map(|(_, mask)| *mask))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unnamed {
    Withheld(String),
    Bits(u64),
}

pub fn category_names(mask: u64) -> Result<Vec<&'static str>, Unnamed> {
    let mut unknown = mask;
    let mut names = Vec::new();
    for &(name, bit) in categories().map_err(Unnamed::Withheld)? {
        if bit != 0 && mask & bit != 0 {
            names.push(name);
            unknown &= !bit;
        }
    }
    if unknown == 0 {
        Ok(names)
    } else {
        Err(Unnamed::Bits(unknown))
    }
}

pub use engine_executable::native_values::equipment_variant::{MAX_STAT_COUNT, STAT_COUNT};

pub fn stat_metadata() -> Result<&'static [(&'static str, &'static str, bool)], String> {
    auxiliary_part(|tables| &tables.stat_metadata).map(Vec::as_slice).map_err(ToString::to_string)
}

pub fn verified() -> Result<(), String> {
    categories()?;
    stat_metadata()?;
    Ok(())
}

pub fn stat_index(keyword: &[u8]) -> Result<Option<usize>, String> {
    Ok(unit_bonus_stat_index(keyword)?.filter(|&index| index < STAT_COUNT))
}

pub fn unit_bonus_stat_index(keyword: &[u8]) -> Result<Option<usize>, String> {
    Ok(stat_metadata()?
        .iter()
        .position(|(name, _, _)| name.as_bytes() == keyword))
}


pub const RELIABILITY_STAT: usize = 65;
pub(crate) const RELIABILITY_FACTOR_STAT: usize = 66;
pub const CARRIER_SIZE_STAT: usize = 72;
pub const BUILD_COST_IC_STAT: usize = 77;
pub const FORBIDDEN_RELIABILITY_SCALED_STATS: [usize; 4] = [
    RELIABILITY_STAT,
    RELIABILITY_FACTOR_STAT,
    BUILD_COST_IC_STAT,
    CARRIER_SIZE_STAT,
];
