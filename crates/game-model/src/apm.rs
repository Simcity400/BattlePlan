pub const MINUTES_OVERFLOW: &str = "The exact unpaused time for this window exceeds the supported range.";

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

const fn pow10(scale: u8) -> u128 {
    let mut value = 1_u128;
    let mut at = 0;
    while at < scale {
        value *= 10;
        at += 1;
    }
    value
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Minutes {
    pub num: u128,
    pub den: u128,
}

impl Default for Minutes {
    fn default() -> Self {
        Self { num: 0, den: 1 }
    }
}

impl Minutes {
    pub fn add_ticks(&mut self, ticks: u128, frequency: u64) -> Result<(), &'static str> {
        if ticks == 0 || frequency == 0 {
            return Ok(());
        }
        let den = u128::from(frequency) * 60;
        let divisor = gcd(ticks, den);
        let other = Self { num: ticks / divisor, den: den / divisor };
        *self = self.combine(other, u128::checked_add).ok_or(MINUTES_OVERFLOW)?;
        Ok(())
    }

    pub fn combine(self, other: Self, operation: fn(u128, u128) -> Option<u128>) -> Option<Self> {
        if other.num == 0 {
            return Some(self);
        }
        let divisor = gcd(self.den, other.den);
        let left = self.num.checked_mul(other.den / divisor)?;
        let right = other.num.checked_mul(self.den / divisor)?;
        let num = operation(left, right)?;
        let den = (self.den / divisor).checked_mul(other.den)?;
        let reduce = gcd(num, den);
        Some(Self { num: num / reduce, den: den / reduce })
    }

    pub fn is_positive(&self) -> bool {
        self.num > 0
    }

    pub fn as_f64(&self) -> f64 {
        self.num as f64 / self.den as f64
    }

    pub fn rate_units(&self, orders: u64, scale: u8) -> Option<u128> {
        if self.num == 0 {
            return None;
        }
        u128::from(orders).checked_mul(self.den)?.checked_mul(pow10(scale)).map(|n| n / self.num)
    }

    pub fn seconds_units(&self, scale: u8) -> Option<u128> {
        self.num.checked_mul(60)?.checked_mul(pow10(scale)).map(|n| n / self.den)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutes_stay_exact_across_frequencies_and_cut_rates_and_seconds_down() {
        let mut minutes = Minutes::default();
        minutes.add_ticks(70, 10).unwrap();
        minutes.add_ticks(5, 3).unwrap();
        assert_eq!(minutes, Minutes { num: 13, den: 90 });
        assert_eq!(minutes.seconds_units(3), Some(8_666));
        assert_eq!(minutes.rate_units(2, 3), Some(13_846));
        assert_eq!(Minutes::default().rate_units(5, 3), None);
        let mut huge = Minutes { num: u128::MAX / 2, den: 1 };
        assert_eq!(huge.add_ticks(u128::MAX, 1), Err(MINUTES_OVERFLOW));
        assert_eq!(Minutes { num: 1, den: u128::MAX }.rate_units(u64::MAX, 6), None);
    }
}
