
pub const FIXED: i64 = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SupplyThresholds {
    pub very_low: i64,
    pub low: i64,
    pub show: i64,
}

impl SupplyThresholds {
    pub fn read(defines: &content_reader_defines::defines::Defines) -> std::io::Result<Self> {
        let value = |name| defines.fixed5("NGraphics", name);
        Ok(Self {
            very_low: value("SUPPLY_UNIT_COUNTER_VERY_LOW_THRESHOLD")?,
            low: value("SUPPLY_UNIT_COUNTER_LOW_THRESHOLD")?,
            show: value("SUPPLY_UNIT_COUNTER_SHOW_THRESHOLD")?,
        })
    }

}

pub(crate) const MAXIMUM_FLOOR: i64 = 100;

pub fn effective_maximum(recorded: i64) -> i64 {
    recorded.max(MAXIMUM_FLOOR)
}

pub fn ratio(current: i64, maximum: i64) -> i64 {
    let maximum = effective_maximum(maximum);
    if (current as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd {
        FIXED
    } else {
        (current.wrapping_mul(FIXED) / maximum).clamp(0, FIXED)
    }
}

pub fn modified_strength(current: i64, maximum: i64, factor: i64) -> i64 {
    (ratio(current, maximum).wrapping_mul(factor) / FIXED).clamp(0, FIXED)
}

pub fn effective_supply(received: i64, maximum: i64, remaining: i64, grace: i32) -> i64 {
    if maximum < 1 {
        return 0;
    }
    let denominator = i64::from(grace) * FIXED;
    let fraction = if denominator == 0
        || (remaining as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd
    {
        super::counter_inputs::UNDEFINED
    } else {
        remaining.wrapping_mul(FIXED) / denominator
    };
    received.max(fraction).clamp(0, FIXED)
}

pub fn stack_fill(ratios: &[i64]) -> f32 {
    super::counter_inputs::member_mean(ratios.iter().copied())
        .map_or(0.0, super::counter_inputs::bar_fill)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupplyRatio {
    Exact(i64),
    Interval([i64; 2]),
    Missing,
}

impl Default for SupplyRatio {
    fn default() -> Self {
        Self::Exact(0)
    }
}

impl SupplyRatio {
    pub const fn exact(value: i64) -> Self {
        Self::Exact(value)
    }

    pub const fn from_bounds(bounds: [i64; 2]) -> Self {
        if bounds[0] == bounds[1] {
            Self::Exact(bounds[0])
        } else {
            Self::Interval(bounds)
        }
    }

    pub const fn bounds(self) -> Option<[i64; 2]> {
        match self {
            Self::Exact(value) => Some([value, value]),
            Self::Interval(bounds) => Some(bounds),
            Self::Missing => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SupplyFrame {
    #[default]
    Hidden,
    Frame(u32),
    Uncertain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Member {
    pub supply_ratio: SupplyRatio,
    pub naval_transfer: Option<bool>,
    pub entrenchment: i64,
    pub entrenchment_cap: i64,
    pub attrition: bool,
    pub exercising: Option<bool>,
    pub grouped: bool,
    pub own: bool,
    pub has_order: Option<bool>,
    pub invalid_orders: u8,
}

impl Default for Member {
    fn default() -> Self {
        Self {
            supply_ratio: SupplyRatio::default(),
            naval_transfer: Some(false),
            entrenchment: 0,
            entrenchment_cap: 0,
            attrition: false,
            exercising: None,
            grouped: false,
            own: false,
            has_order: None,
            invalid_orders: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Glyphs {
    pub supply: SupplyFrame,
    pub digin: Option<u32>,
    pub attrition: bool,
    pub training: Option<bool>,
    pub no_orders: Option<bool>,
    pub invalid_orders: Option<bool>,
}

pub fn supply_frame(supply_ratio: i64, thresholds: SupplyThresholds) -> Option<u32> {
    if supply_ratio < thresholds.very_low {
        Some(2)
    } else if supply_ratio < thresholds.low {
        Some(1)
    } else if supply_ratio < thresholds.show {
        Some(0)
    } else {
        None
    }
}

pub(crate) fn supply_frame_interval(bounds: [i64; 2], thresholds: SupplyThresholds) -> SupplyFrame {
    let [low, high] = bounds;
    let first = supply_frame(low, thresholds);
    for threshold in [thresholds.very_low, thresholds.low, thresholds.show] {
        if low < threshold && threshold <= high && supply_frame(threshold, thresholds) != first {
            return SupplyFrame::Uncertain;
        }
    }
    match first {
        Some(frame) => SupplyFrame::Frame(frame),
        None => SupplyFrame::Hidden,
    }
}

pub fn supply_frame_for(ratio: SupplyRatio, thresholds: SupplyThresholds) -> SupplyFrame {
    match ratio.bounds() {
        Some(bounds) => supply_frame_interval(bounds, thresholds),
        None => SupplyFrame::Uncertain,
    }
}


pub fn stack_supply_frame(members: &[Member], thresholds: SupplyThresholds) -> SupplyFrame {
    let mut decided: Option<SupplyFrame> = None;
    let mut observe = |candidate: SupplyFrame| -> bool {
        if candidate == SupplyFrame::Uncertain {
            return false;
        }
        match decided {
            None => {
                decided = Some(candidate);
                true
            }
            Some(existing) => existing == candidate,
        }
    };
    let mut guaranteed = false;
    for member in members.iter().rev() {
        match member.naval_transfer {
            Some(true) => continue,
            Some(false) => {
                if !observe(supply_frame_for(member.supply_ratio, thresholds)) {
                    return SupplyFrame::Uncertain;
                }
                guaranteed = true;
                break;
            }
            None => {
                if !observe(supply_frame_for(member.supply_ratio, thresholds)) {
                    return SupplyFrame::Uncertain;
                }
            }
        }
    }
    if !guaranteed && !observe(supply_frame_for(SupplyRatio::Exact(FIXED), thresholds)) {
        return SupplyFrame::Uncertain;
    }
    decided.unwrap_or(SupplyFrame::Hidden)
}

pub(crate) fn digin_frame(members: &[Member]) -> Option<u32> {
    let mut any = false;
    let mut at_cap = true;
    for member in members {
        if member.entrenchment > 0 {
            any = true;
            if member.entrenchment < member.entrenchment_cap {
                at_cap = false;
            }
        }
    }
    any.then(|| u32::from(at_cap))
}

pub(crate) fn order_glyphs(members: &[Member]) -> (Option<bool>, Option<bool>) {
    let mut possible = 0b0001_u8;
    for member in members {
        if !member.grouped {
            continue;
        }
        let mut next = 0_u8;
        for state in 0..4_u8 {
            if possible & (1 << state) == 0 {
                continue;
            }
            let red = state & 1 != 0;
            let yellow = state & 2 != 0;
            let yellow_state =
                u8::from(red) | (u8::from(yellow || member.invalid_orders != 0) << 1);
            if !member.own || red {
                next |= 1 << yellow_state;
            } else {
                match member.has_order {
                    Some(true) => next |= 1 << yellow_state,
                    Some(false) => next |= 1 << (state | 1),
                    None => {
                        next |= 1 << yellow_state;
                        next |= 1 << (state | 1);
                    }
                }
            }
        }
        possible = next;
    }
    let icon = |mask: u8| {
        let on = (0..4_u8).any(|state| possible & (1 << state) != 0 && state & mask != 0);
        let off = (0..4_u8).any(|state| possible & (1 << state) != 0 && state & mask == 0);
        match (on, off) {
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        }
    };
    (icon(1), icon(2))
}

pub fn stack_training(members: &[Member]) -> Option<bool> {
    if members.iter().any(|member| member.exercising == Some(true)) {
        Some(true)
    } else {
        members
            .iter()
            .all(|member| member.exercising.is_some())
            .then_some(false)
    }
}

pub fn glyphs(members: &[Member], thresholds: Option<SupplyThresholds>) -> Glyphs {
    let training = stack_training(members);
    let (no_orders, invalid_orders) = order_glyphs(members);
    Glyphs {
        supply: thresholds.map_or(SupplyFrame::Hidden, |limits| {
            stack_supply_frame(members, limits)
        }),
        digin: match training {
            Some(false) => digin_frame(members),
            _ => None,
        },
        attrition: members.iter().any(|member| member.attrition),
        training,
        no_orders,
        invalid_orders,
    }
}
