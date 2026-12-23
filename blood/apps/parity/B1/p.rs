//! Drawn inputs, and one way of writing every value. p.blood is its twin.
pub struct Draws {
    state: u64,
    pub log: Vec<u64>,
}

impl Draws {
    pub fn new(name: &str) -> Self {
        Self { state: name.bytes().fold(0x9e37_79b9_7f4a_7c15, |sum, byte| (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)), log: Vec::new() }
    }
    pub fn next(&mut self) -> u64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        let value = self.state.wrapping_mul(0x2545_f491_4f6c_dd1d);
        self.log.push(value);
        value
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    pub fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
    /// Edges, small numbers, game amounts and any bits at all.
    pub fn long(&mut self) -> i64 {
        match self.below(9) {
            0 => 0,
            1 => i64::MAX - self.below(3) as i64,
            2 => i64::MIN + self.below(3) as i64,
            3 => self.next() as i64,
            4 => self.below(201) as i64 - 100,
            5 => self.below(2001) as i64 * 100_000 - 100_000_000,
            _ => {
                let places = self.below(64);
                let value = (self.next() >> places) as i64;
                if self.one_in(2) { value } else { value.wrapping_neg() }
            }
        }
    }
    /// A size that no sum of a few takes out of 64 bits.
    pub fn amount(&mut self) -> i64 {
        match self.below(4) {
            0 => 0,
            1 => self.below(21) as i64 - 10,
            2 => self.below(2_000_001) as i64 - 1_000_000,
            _ => self.below(1 << 50) as i64 - (1 << 49),
        }
    }
    pub fn int(&mut self) -> i32 {
        match self.below(6) {
            0 => i32::MAX - self.below(3) as i32,
            1 => i32::MIN + self.below(3) as i32,
            2 => self.below(41) as i32 - 20,
            3 => self.next() as i32,
            _ => self.hour(),
        }
    }
    /// An hour from 1936 to 1950.
    pub fn hour(&mut self) -> i32 {
        60_759_360 + self.below(131_400) as i32
    }
    pub fn maybe<T>(&mut self, make: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if self.one_in(3) { None } else { Some(make(self)) }
    }
    pub fn many<T>(&mut self, most: u64, mut make: impl FnMut(&mut Self) -> T) -> Vec<T> {
        let count = self.below(most + 1);
        (0..count).map(|_| make(self)).collect()
    }
    pub fn word(&mut self) -> &'static str {
        words()[self.below(words().len() as u64) as usize]
    }
}

pub fn words() -> &'static [&'static str] {
    &["", "GER", "SOV", "ENG", "USA", "a b", "x|y;z", "100%", "back\\slash", "\\p", "two\nlines", " ", "Bismarck", "1", "land:1:2", "0", "A,B:C"]
}

pub trait P {
    fn put(&self, out: &mut String);
}
pub fn p<T: P + ?Sized>(x: &T) -> String {
    let mut out = String::new();
    x.put(&mut out);
    out
}
macro_rules! numbers { ($($t:ty)*) => { $(impl P for $t { fn put(&self, out: &mut String) { out.push_str(&self.to_string()) } })* } }
numbers!(u8 u16 u32 u64 usize i8 i16 i32 i64 i128 u128);
impl P for bool {
    fn put(&self, out: &mut String) { out.push(if *self { 'y' } else { 'n' }) }
}
impl P for f64 {
    fn put(&self, out: &mut String) { out.push_str(&format!("{:x}", self.to_bits())) }
}
impl P for f32 {
    fn put(&self, out: &mut String) { out.push_str(&format!("{:x}", self.to_bits())) }
}
impl P for str {
    fn put(&self, out: &mut String) { out.push('"'); out.push_str(&self.replace('\n', "\\n")); out.push('"') }
}
impl P for String {
    fn put(&self, out: &mut String) { self.as_str().put(out) }
}
impl<T: P + ?Sized> P for &T {
    fn put(&self, out: &mut String) { (**self).put(out) }
}
impl<T: P> P for Option<T> {
    fn put(&self, out: &mut String) { match self { Some(x) => { out.push('+'); x.put(out) } None => out.push('-') } }
}
impl<T: P, E: P> P for Result<T, E> {
    fn put(&self, out: &mut String) { match self { Ok(x) => x.put(out), Err(e) => { out.push('!'); e.put(out) } } }
}
impl<T: P> P for [T] {
    fn put(&self, out: &mut String) { out.push('['); for x in self { x.put(out); out.push(' ') } out.push(']') }
}
impl<T: P> P for Vec<T> {
    fn put(&self, out: &mut String) { self.as_slice().put(out) }
}
impl<T: P, const N: usize> P for [T; N] {
    fn put(&self, out: &mut String) { self.as_slice().put(out) }
}
impl P for () {
    fn put(&self, out: &mut String) { out.push('.') }
}
impl<A: P, B: P> P for (A, B) {
    fn put(&self, out: &mut String) { out.push('('); self.0.put(out); out.push(' '); self.1.put(out); out.push(')') }
}
impl<A: P, B: P, C: P> P for (A, B, C) {
    fn put(&self, out: &mut String) { out.push('('); self.0.put(out); out.push(' '); self.1.put(out); out.push(' '); self.2.put(out); out.push(')') }
}
