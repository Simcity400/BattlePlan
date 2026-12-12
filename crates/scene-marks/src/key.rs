use std::hash::{BuildHasherDefault, Hash, Hasher};

const IV0: u64 = 0x736f_6d65_7073_6575;
const IV1: u64 = 0x646f_7261_6e64_6f6d;
const IV2: u64 = 0x6c79_6765_6e65_7261;
const IV3: u64 = 0x7465_6462_7974_6573;

const K0: u64 = 0x243f_6a88_85a3_08d3;
const K1: u64 = 0x1319_8a2e_0370_7344;
const CHILD_K0: u64 = 0xa409_3822_299f_31d0;
const CHILD_K1: u64 = 0x082e_fa98_ec4e_6c89;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Key(pub u64);

#[cfg(test)]
thread_local! {
    static KEY_REMAP: std::cell::Cell<Option<(Key, Key)>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn with_key_remap<R>(from: Key, to: Key, f: impl FnOnce() -> R) -> R {
    let prev = KEY_REMAP.with(|c| c.replace(Some((from, to))));
    struct Guard(Option<(Key, Key)>);
    impl Drop for Guard {
        fn drop(&mut self) {
            KEY_REMAP.with(|c| c.set(self.0));
        }
    }
    let _guard = Guard(prev);
    f()
}

fn finish_key(raw: u64) -> Key {
    let key = Key(raw);
    #[cfg(test)]
    if let Some((from, to)) = KEY_REMAP.with(std::cell::Cell::get)
        && key == from
    {
        return to;
    }
    key
}

impl Key {
    pub fn of(value: impl Hash) -> Self {
        let mut h = StableHasher::default();
        value.hash(&mut h);
        finish_key(h.finish())
    }

    pub fn child(self, value: impl Hash) -> Self {
        let mut h = StableHasher::with_keys(CHILD_K0, CHILD_K1);
        h.write_u64(self.0);
        value.hash(&mut h);
        finish_key(h.finish())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StableHasher {
    v0: u64,
    v1: u64,
    v2: u64,
    v3: u64,
    tail: u64,
    ntail: usize,
    length: usize,
}

impl Default for StableHasher {
    fn default() -> Self {
        Self::with_keys(K0, K1)
    }
}

impl StableHasher {
    pub(crate) fn with_keys(k0: u64, k1: u64) -> Self {
        Self {
            v0: IV0 ^ k0,
            v1: IV1 ^ k1,
            v2: IV2 ^ k0,
            v3: IV3 ^ k1,
            tail: 0,
            ntail: 0,
            length: 0,
        }
    }

    #[inline(always)]
    fn compress(&mut self, m: u64) {
        self.v3 ^= m;
        sip_round(&mut self.v0, &mut self.v1, &mut self.v2, &mut self.v3);
        sip_round(&mut self.v0, &mut self.v1, &mut self.v2, &mut self.v3);
        self.v0 ^= m;
    }
}

#[inline(always)]
fn sip_round(v0: &mut u64, v1: &mut u64, v2: &mut u64, v3: &mut u64) {
    *v0 = v0.wrapping_add(*v1);
    *v1 = v1.rotate_left(13);
    *v1 ^= *v0;
    *v0 = v0.rotate_left(32);
    *v2 = v2.wrapping_add(*v3);
    *v3 = v3.rotate_left(16);
    *v3 ^= *v2;
    *v0 = v0.wrapping_add(*v3);
    *v3 = v3.rotate_left(21);
    *v3 ^= *v0;
    *v2 = v2.wrapping_add(*v1);
    *v1 = v1.rotate_left(17);
    *v1 ^= *v2;
    *v2 = v2.rotate_left(32);
}

impl Hasher for StableHasher {
    fn write(&mut self, mut bytes: &[u8]) {
        self.length = self.length.wrapping_add(bytes.len());
        if self.ntail > 0 {
            let take = (8 - self.ntail).min(bytes.len());
            for &b in &bytes[..take] {
                self.tail |= u64::from(b) << (self.ntail * 8);
                self.ntail += 1;
            }
            bytes = &bytes[take..];
            if self.ntail == 8 {
                let m = self.tail;
                self.tail = 0;
                self.ntail = 0;
                self.compress(m);
            }
        }
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            let m = u64::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7]]);
            self.compress(m);
        }
        for &b in chunks.remainder() {
            self.tail |= u64::from(b) << (self.ntail * 8);
            self.ntail += 1;
        }
    }

    fn write_u8(&mut self, i: u8) {
        self.write(&i.to_le_bytes());
    }

    fn write_u16(&mut self, i: u16) {
        self.write(&i.to_le_bytes());
    }

    fn write_u32(&mut self, i: u32) {
        self.write(&i.to_le_bytes());
    }

    fn write_u64(&mut self, i: u64) {
        self.write(&i.to_le_bytes());
    }

    fn write_u128(&mut self, i: u128) {
        self.write(&i.to_le_bytes());
    }

    fn write_usize(&mut self, i: usize) {
        self.write(&(i as u64).to_le_bytes());
    }

    fn write_i8(&mut self, i: i8) {
        self.write(&i.to_le_bytes());
    }

    fn write_i16(&mut self, i: i16) {
        self.write(&i.to_le_bytes());
    }

    fn write_i32(&mut self, i: i32) {
        self.write(&i.to_le_bytes());
    }

    fn write_i64(&mut self, i: i64) {
        self.write(&i.to_le_bytes());
    }

    fn write_i128(&mut self, i: i128) {
        self.write(&i.to_le_bytes());
    }

    fn write_isize(&mut self, i: isize) {
        self.write(&(i as i64).to_le_bytes());
    }

    fn finish(&self) -> u64 {
        let b = self.tail | (((self.length & 0xff) as u64) << 56);
        let (mut v0, mut v1, mut v2, mut v3) = (self.v0, self.v1, self.v2, self.v3);
        v3 ^= b;
        sip_round(&mut v0, &mut v1, &mut v2, &mut v3);
        sip_round(&mut v0, &mut v1, &mut v2, &mut v3);
        v0 ^= b;
        v2 ^= 0xff;
        sip_round(&mut v0, &mut v1, &mut v2, &mut v3);
        sip_round(&mut v0, &mut v1, &mut v2, &mut v3);
        sip_round(&mut v0, &mut v1, &mut v2, &mut v3);
        sip_round(&mut v0, &mut v1, &mut v2, &mut v3);
        v0 ^ v1 ^ v2 ^ v3
    }
}

pub type KeyMap<V> = std::collections::HashMap<Key, V, BuildHasherDefault<StableHasher>>;
