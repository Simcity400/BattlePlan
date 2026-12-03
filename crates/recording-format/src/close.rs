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

    pub fn live_for(kind: crate::cell::ColumnKind, live: u64) -> u64 {
        match kind {
            crate::cell::ColumnKind::Number => live.max(Self::LEAST_LIVE),
            crate::cell::ColumnKind::Bytes => live,
        }
    }

    pub fn closes(&self, first: Hour, hour: Hour, changes: u64, live: u64) -> bool {
        let span = hour - first + 1;
        span >= self.floor.max(1) && (span >= self.ceiling.min(HOURS_A_YEAR) || changes >= u64::from(self.r) * live.max(1))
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
