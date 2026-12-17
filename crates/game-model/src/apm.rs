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
