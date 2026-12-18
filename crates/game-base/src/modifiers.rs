#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[derive(replay_spool_derive::Spooled)]
pub struct RequestedOperand {
    pub raw: Option<i64>,
    pub present: bool,
    pub effective: i64,
}

pub const PERCENT_TIMES_HUNDRED: u32 = 1 << 0;
pub const POSITIVE_IS_GOOD: u32 = 1 << 1;
pub const NEUTRAL: u32 = 1 << 2;
pub const NO_PLUS: u32 = 1 << 3;
pub const CLAMP_MAXIMUM: u32 = 1 << 4;
pub const BOOLEAN: u32 = 1 << 5;
pub const PERCENT: u32 = 1 << 7;
pub const LISTED_AT_ZERO: u32 = 1 << 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Good,
    Bad,
    Neutral,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    Number { text: String, tone: Tone },
    YesNo { yes: bool, tone: Tone },
}

pub fn clamped(flags: u32, raw: i64) -> i64 {
    if flags & CLAMP_MAXIMUM != 0 { raw.clamp(0, crate::fixed5::SCALE) } else { raw }
}

pub fn applied(flags: Option<u32>, raw: i64) -> i64 {
    flags.map_or(0, |flags| clamped(flags, raw))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Operands {
    pub flags: u32,
    pub selector: u32,
    pub eligibility_flags: u32,
}

impl Operands {
    pub fn enabled(self) -> bool {
        self.selector == 0 || self.selector & self.eligibility_flags != 0
    }

    pub fn effective(self, raw: i64) -> i64 {
        applied(self.enabled().then_some(self.flags), raw)
    }
}

pub fn listed(flags: u32, raw: i64) -> Option<i64> {
    let value = clamped(flags, raw);
    (value != 0 || flags & LISTED_AT_ZERO != 0).then_some(value)
}

pub fn shown(flags: u32, definition_precision: i32, precision: i32, value: i64, plus: bool, invert: bool) -> Shown {
    let tone = if flags & NEUTRAL != 0 || value == 0 {
        Tone::Neutral
    } else if (flags & POSITIVE_IS_GOOD != 0) != invert {
        if value > 0 { Tone::Good } else { Tone::Bad }
    } else if value > 0 {
        Tone::Bad
    } else {
        Tone::Good
    };
    if flags & BOOLEAN != 0 {
        return Shown::YesNo { yes: value != 0, tone };
    }
    let mut text = String::new();
    if value > 0 && (plus || flags & NO_PLUS == 0) {
        text.push('+');
    }
    let precision = precision.min(definition_precision);
    text.push_str(&if flags & PERCENT_TIMES_HUNDRED != 0 {
        crate::fixed5::fixed5_percent(value, precision, true)
    } else if flags & PERCENT != 0 {
        crate::fixed5::fixed5_percent(value, precision, false)
    } else {
        crate::fixed5::fixed5_to_string(value, precision)
    });
    Shown::Number { text, tone }
}
