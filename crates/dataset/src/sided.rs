pub const REGION_BITS: u32 = 29;
pub const REGION_LIMIT: u32 = 1 << REGION_BITS;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sided_key_holds_its_holder_region_and_measure_and_the_main_key_is_the_plain_pair() {
        for measure in [Measure::Main, Measure::Friendly, Measure::Enemy] {
            let packed = key(u32::MAX, REGION_LIMIT - 1, measure).expect("a region below the limit has a key");
            assert_eq!(split(packed), (u32::MAX, REGION_LIMIT - 1, Some(measure)));
            assert_ne!(packed, crate::level::RECORDED, "no sided key is the coverage key");
        }
        assert_eq!(key(4, 7, Measure::Main), Some((4 << 32) | 7), "the main reading keeps the holder and region pair");
        assert_eq!(key(4, REGION_LIMIT, Measure::Main), None, "a region id past the limit has no key");
        assert_eq!(split((4 << 32) | (3 << REGION_BITS) | 7).2, None, "an unused measure code names no measure");
    }
}
