pub(crate) const REGION_BITS: u32 = 29;
pub(crate) const REGION_LIMIT: u32 = 1 << REGION_BITS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Measure {
    Main,
    Friendly,
    Enemy,
}

impl Measure {
    const fn code(self) -> u64 {
        match self {
            Measure::Main => 0,
            Measure::Friendly => 1,
            Measure::Enemy => 2,
        }
    }

    const fn of(code: u32) -> Option<Measure> {
        match code {
            0 => Some(Measure::Main),
            1 => Some(Measure::Friendly),
            2 => Some(Measure::Enemy),
            _ => None,
        }
    }
}

pub const fn key(holder: u32, region: u32, measure: Measure) -> Option<u64> {
    if region >= REGION_LIMIT {
        return None;
    }
    Some(((holder as u64) << 32) | (measure.code() << REGION_BITS) | region as u64)
}

pub const fn split(key: u64) -> (u32, u32, Option<Measure>) {
    let low = key as u32;
    ((key >> 32) as u32, low & (REGION_LIMIT - 1), Measure::of(low >> REGION_BITS))
}
