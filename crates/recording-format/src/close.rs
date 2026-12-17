use crate::ids::{HOURS_A_YEAR, Hour};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    Hourly,
    Daily,
    Rare,
}

impl Class {
    pub(crate) fn tag(self) -> u8 {
        match self {
            Class::Hourly => 0,
            Class::Daily => 1,
            Class::Rare => 2,
        }
    }

    pub(crate) fn from_tag(tag: u8) -> Option<Class> {
        match tag {
            0 => Some(Class::Hourly),
            1 => Some(Class::Daily),
            2 => Some(Class::Rare),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CloseRule {
    pub r: u32,
    pub floor: Hour,
    pub ceiling: Hour,
}

impl CloseRule {
    pub const START: CloseRule = CloseRule { r: 8, floor: 24, ceiling: HOURS_A_YEAR };

    pub const LEAST_LIVE: u64 = crate::epoch::CHUNK as u64;

    pub const NUMBER_BYTES: u64 = 8;

    pub fn cost_of(cell: crate::cell::Cell<'_>) -> u64 {
        match cell {
            crate::cell::Cell::Value(crate::cell::Value::Bytes(bytes)) => (bytes.len() as u64).max(Self::NUMBER_BYTES),
            _ => Self::NUMBER_BYTES,
        }
    }

    pub fn held_for(held: u64) -> u64 {
        held.max(Self::LEAST_LIVE * Self::NUMBER_BYTES)
    }

    pub fn threshold(&self, live: u64) -> u64 {
        u64::from(self.r).saturating_mul(live.max(1))
    }

    pub fn next_close_hour(&self, first: Hour, changes: u64, live: u64) -> Hour {
        let floor = self.floor.max(1);
        let floor_hour = first.saturating_add(floor - 1).max(first.saturating_add(1));
        if changes >= self.threshold(live) {
            floor_hour
        } else if changes >= live.max(1) {
            let ceiling = self.ceiling.max(floor);
            first.saturating_add(ceiling - 1).max(floor_hour)
        } else {
            Hour::MAX
        }
    }

    pub fn closes(&self, first: Hour, hour: Hour, changes: u64, live: u64) -> bool {
        let span = hour - first + 1;
        span >= self.floor.max(1)
            && ((span >= self.ceiling && changes >= live.max(1))
                || changes >= self.threshold(live))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CloseRules {
    pub hourly: CloseRule,
    pub daily: CloseRule,
    pub rare: CloseRule,
}

impl CloseRules {
    pub const START: CloseRules = CloseRules { hourly: CloseRule::START, daily: CloseRule::START, rare: CloseRule::START };

    pub const LIVE: CloseRules = CloseRules {
        hourly: CloseRule { r: 32, floor: 720, ceiling: HOURS_A_YEAR },
        daily: CloseRule { r: 48, floor: 1440, ceiling: HOURS_A_YEAR * 4 },
        rare: CloseRule { r: 64, floor: 2160, ceiling: HOURS_A_YEAR * 20 },
    };

    pub fn of(&self, class: Class) -> CloseRule {
        match class {
            Class::Hourly => self.hourly,
            Class::Daily => self.daily,
            Class::Rare => self.rare,
        }
    }
}

impl Default for CloseRules {
    fn default() -> Self {
        CloseRules::START
    }
}
