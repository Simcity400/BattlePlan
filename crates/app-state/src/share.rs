use std::cmp::Ordering;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy)]
pub struct Share {
    n: u32,
    d: u32,
}

const fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Share {
    pub const ZERO: Share = Share { n: 0, d: 1 };
    pub const WHOLE: Share = Share { n: 1, d: 1 };

    pub fn new(n: u32, d: u32) -> Share {
        Share::reduced(u128::from(n), u128::from(d.max(1)))
    }

    fn reduced(n: u128, d: u128) -> Share {
        let g = gcd(n, d).max(1);
        let (mut n, mut d) = (n / g, d / g);
        if d > u128::from(u32::MAX) || n > u128::from(u32::MAX) {
            let most = u128::from(u32::MAX);
            let scale = d.max(n).div_ceil(most);
            (n, d) = ((n + scale / 2) / scale, (d / scale).max(1));
            let g = gcd(n, d).max(1);
            (n, d) = (n / g, d / g);
        }
        Share { n: n as u32, d: d as u32 }
    }

    pub fn numerator(self) -> u32 {
        self.n
    }

    pub fn denominator(self) -> u32 {
        self.d
    }

    pub fn of(self, span: f32) -> f32 {
        span * self.n as f32 / self.d as f32
    }

    pub(crate) fn to_f32(self) -> f32 {
        self.n as f32 / self.d as f32
    }

    pub fn is_zero(self) -> bool {
        self.n == 0
    }

    pub fn plus(self, other: Share) -> Share {
        Share::reduced(u128::from(self.n) * u128::from(other.d) + u128::from(other.n) * u128::from(self.d), u128::from(self.d) * u128::from(other.d))
    }

    pub fn minus(self, other: Share) -> Share {
        let (a, b) = (u128::from(self.n) * u128::from(other.d), u128::from(other.n) * u128::from(self.d));
        Share::reduced(a.saturating_sub(b), u128::from(self.d) * u128::from(other.d))
    }

    pub fn times(self, k: u32) -> Share {
        Share::reduced(u128::from(self.n) * u128::from(k), u128::from(self.d))
    }

    pub(crate) fn ceil_times(self, k: u32) -> u32 {
        (u64::from(self.n) * u64::from(k)).div_ceil(u64::from(self.d)).try_into().unwrap_or(u32::MAX)
    }
}

impl PartialEq for Share {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Share {}

impl PartialOrd for Share {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Share {
    fn cmp(&self, other: &Self) -> Ordering {
        (u64::from(self.n) * u64::from(other.d)).cmp(&(u64::from(other.n) * u64::from(self.d)))
    }
}

impl std::hash::Hash for Share {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (self.n, self.d).hash(state);
    }
}

impl fmt::Display for Share {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.d == 1 { write!(f, "{}", self.n) } else { write!(f, "{}/{}", self.n, self.d) }
    }
}

impl fmt::Debug for Share {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::str::FromStr for Share {
    type Err = String;

    fn from_str(text: &str) -> Result<Share, String> {
        let bad = || format!("“{text}” is not a share of the page, written as a whole number or a fraction such as 1/3");
        let (n, d) = text.split_once('/').map_or((text, "1"), |(n, d)| (n, d));
        let (n, d): (u32, u32) = (n.trim().parse().map_err(|_| bad())?, d.trim().parse().map_err(|_| bad())?);
        if d == 0 {
            return Err(bad());
        }
        Ok(Share::new(n, d))
    }
}

impl Serialize for Share {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Share {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Share, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}
