
use crate::codec::invalid_static as invalid;
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rounding {
    TowardZero,
    TowardZeroNonzero,
    HalfAwayFromZero,
    HalfAwayFromZeroNonzero,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    raw: i64,
    scale: i64,
    rounding: Rounding,
    elements: u64,
}

const SENTINELS: [i64; 3] = [i64::MIN, i64::MIN + 1, i64::MAX];

const fn sentinel(value: i64) -> bool {
    value == SENTINELS[0] || value == SENTINELS[1] || value == SENTINELS[2]
}

pub const fn is_sentinel(value: i64) -> bool {
    sentinel(value)
}

impl Step {
    pub const fn fixed5(raw: i64, rounding: Rounding) -> Self {
        assert!(raw > 1 && (100_000 % raw == 0 || raw % 100_000 == 0));
        Self {
            raw,
            scale: 100_000,
            rounding,
            elements: u64::MAX,
        }
    }

    pub const fn only(self, elements: &[usize]) -> Self {
        let mut mask = 0;
        let mut index = 0;
        while index < elements.len() {
            assert!(elements[index] < 64);
            mask |= 1 << elements[index];
            index += 1;
        }
        Self {
            elements: mask,
            ..self
        }
    }

    pub const fn applies(self, index: usize) -> bool {
        index < 64 && self.elements & (1 << index) != 0
    }

    pub const fn whole(self) -> Self {
        Self {
            elements: u64::MAX,
            ..self
        }
    }

    pub const fn raw(self) -> i64 {
        self.raw
    }

    pub const fn rounding(self) -> Rounding {
        self.rounding
    }

    #[inline]
    pub const fn round(self, value: i64) -> i64 {
        if sentinel(value) {
            value
        } else {
            self.units(value) * self.raw
        }
    }

    pub const fn toward_zero_bounds(self, value: i64) -> [i64; 2] {
        if sentinel(value) || value % self.raw != 0 {
            return [value, value];
        }
        let span = self.raw - 1;
        if value > 0 {
            let high = value.saturating_add(span);
            [value, if high == i64::MAX { i64::MAX - 1 } else { high }]
        } else if value < 0 {
            let low = value.saturating_sub(span);
            [if low <= i64::MIN + 1 { i64::MIN + 2 } else { low }, value]
        } else {
            [-span, span]
        }
    }

    #[inline]
    pub const fn units(self, value: i64) -> i64 {
        if sentinel(value) {
            return value;
        }
        let raw = self.raw as u64;
        let magnitude = value.unsigned_abs();
        let truncated = magnitude / raw;
        let mut quotient = match self.rounding {
            Rounding::TowardZero => truncated,
            Rounding::TowardZeroNonzero => {
                if magnitude != 0 && magnitude < raw {
                    1
                } else {
                    truncated
                }
            }
            Rounding::HalfAwayFromZero => truncated + (2 * (magnitude % raw) >= raw) as u64,
            Rounding::HalfAwayFromZeroNonzero => {
                let rounded = truncated + (2 * (magnitude % raw) >= raw) as u64;
                if magnitude != 0 && rounded == 0 {
                    1
                } else {
                    rounded
                }
            }
        };
        if quotient * raw > i64::MAX as u64 {
            quotient -= 1;
        }
        let quotient = quotient as i64;
        if value < 0 { -quotient } else { quotient }
    }

    pub fn value(self, units: i64) -> io::Result<i64> {
        if sentinel(units) {
            return Ok(units);
        }
        units
            .checked_mul(self.raw)
            .filter(|value| !sentinel(*value))
            .ok_or_else(|| invalid("display step value exceeds native range"))
    }

    pub fn describe(self) -> String {
        let unit = match self.scale {
            100_000 => "fixed5",
            32_768 => "Q15",
            _ => "integer",
        };
        let rounding = match self.rounding {
            Rounding::TowardZero => "toward zero",
            Rounding::TowardZeroNonzero => "toward zero, nonzero kept",
            Rounding::HalfAwayFromZero => "half away from zero",
            Rounding::HalfAwayFromZeroNonzero => "half away from zero, nonzero kept",
        };
        let whole = self.raw / self.scale;
        let mut digits = String::new();
        let mut rest = self.raw % self.scale;
        if rest != 0 {
            digits.push('.');
            while rest != 0 {
                rest *= 10;
                digits.push(char::from(b'0' + (rest / self.scale) as u8));
                rest %= self.scale;
            }
        }
        let mut text = format!("{whole}{digits} ({unit}, {rounding})");
        if self.elements != u64::MAX {
            let elements: Vec<String> = (0..64)
                .filter(|&index| self.applies(index))
                .map(|index| index.to_string())
                .collect();
            text.push_str(&format!(" for elements {}", elements.join(", ")));
        }
        text
    }
}
