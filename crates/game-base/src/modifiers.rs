#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[derive(replay_spool::Spooled)]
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

pub fn listed(flags: u32, raw: i64) -> Option<i64> {
    let value = if flags & CLAMP_MAXIMUM != 0 { raw.clamp(0, crate::fixed5::SCALE) } else { raw };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_modifier_value_reads_as_the_game_lists_it() {
        let number = |flags, precision, value| match shown(flags, precision, i32::MAX, value, false, false) {
            Shown::Number { text, tone } => (text, tone),
            Shown::YesNo { .. } => panic!("a number"),
        };
        assert_eq!(number(PERCENT_TIMES_HUNDRED | POSITIVE_IS_GOOD, 1, 5_000), ("+5.0%".to_owned(), Tone::Good));
        assert_eq!(number(PERCENT_TIMES_HUNDRED | POSITIVE_IS_GOOD, 1, -5_000), ("-5.0%".to_owned(), Tone::Bad));
        assert_eq!(number(PERCENT_TIMES_HUNDRED, 0, 5_000), ("+5%".to_owned(), Tone::Bad));
        assert_eq!(number(NO_PLUS | NEUTRAL, 2, 150_000), ("1.50".to_owned(), Tone::Neutral));
        assert_eq!(number(PERCENT, 1, 12_345), ("+0.1%".to_owned(), Tone::Bad));
        assert_eq!(shown(BOOLEAN | POSITIVE_IS_GOOD, 0, 2, 100_000, false, false), Shown::YesNo { yes: true, tone: Tone::Good });
        assert_eq!(shown(POSITIVE_IS_GOOD, 2, 2, 5_000, false, true), Shown::Number { text: "+0.05".to_owned(), tone: Tone::Bad });
    }

    #[test]
    fn a_zero_is_listed_only_when_its_definition_says_so_and_a_capped_value_is_clamped() {
        assert_eq!(listed(0, 0), None);
        assert_eq!(listed(LISTED_AT_ZERO, 0), Some(0));
        assert_eq!(listed(CLAMP_MAXIMUM, 250_000), Some(100_000));
        assert_eq!(listed(CLAMP_MAXIMUM, -5), None);
        assert_eq!(listed(0, -5), Some(-5));
    }
}
