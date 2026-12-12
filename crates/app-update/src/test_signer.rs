use base64::{Engine, engine::general_purpose::STANDARD};

const SHA512_IV: [u64; 8] = [
    0x6a09e667f3bcc908,
    0xbb67ae8584caa73b,
    0x3c6ef372fe94f82b,
    0xa54ff53a5f1d36f1,
    0x510e527fade682d1,
    0x9b05688c2b3e6c1f,
    0x1f83d9abfb41bd6b,
    0x5be0cd19137e2179,
];

const SHA512_K: [u64; 80] = [
    0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc,
    0x3956c25bf348b538, 0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118,
    0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2,
    0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694,
    0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65,
    0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
    0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4,
    0xc6e00bf33da88fc2, 0xd5a79147930aa725, 0x06ca6351e003826f, 0x142929670a0e6e70,
    0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df,
    0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
    0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30,
    0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
    0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8,
    0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3,
    0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
    0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b,
    0xca273eceea26619c, 0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178,
    0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
    0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c,
    0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
];

fn sha512(parts: &[&[u8]]) -> [u8; 64] {
    let mut data = Vec::new();
    for part in parts {
        data.extend_from_slice(part);
    }
    let bit_len = (data.len() as u128) * 8;
    data.push(0x80);
    while data.len() % 128 != 112 {
        data.push(0);
    }
    data.extend_from_slice(&bit_len.to_be_bytes());
    let mut h = SHA512_IV;
    for block in data.chunks_exact(128) {
        let mut w = [0_u64; 80];
        for (i, word) in block.chunks_exact(8).enumerate() {
            w[i] = u64::from_be_bytes(word.try_into().unwrap());
        }
        for i in 16..80 {
            let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
            let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..80 {
            let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(SHA512_K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = [0_u8; 64];
    for (i, word) in h.iter().enumerate() {
        out[i * 8..(i + 1) * 8].copy_from_slice(&word.to_be_bytes());
    }
    out
}

const BLAKE2B_SIGMA: [[usize; 16]; 12] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
];

fn blake2b_compress(h: &mut [u64; 8], block: &[u8; 128], t: u128, last: bool) {
    let mut m = [0_u64; 16];
    for (i, chunk) in block.chunks_exact(8).enumerate() {
        m[i] = u64::from_le_bytes(chunk.try_into().unwrap());
    }
    let mut v = [0_u64; 16];
    v[..8].copy_from_slice(h);
    v[8..16].copy_from_slice(&SHA512_IV);
    v[12] ^= t as u64;
    v[13] ^= (t >> 64) as u64;
    if last {
        v[14] = !v[14];
    }
    let g = |v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64| {
        v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
        v[d] = (v[d] ^ v[a]).rotate_right(32);
        v[c] = v[c].wrapping_add(v[d]);
        v[b] = (v[b] ^ v[c]).rotate_right(24);
        v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
        v[d] = (v[d] ^ v[a]).rotate_right(16);
        v[c] = v[c].wrapping_add(v[d]);
        v[b] = (v[b] ^ v[c]).rotate_right(63);
    };
    for s in BLAKE2B_SIGMA {
        g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
        g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
        g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
        g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
        g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
        g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
        g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
        g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
    }
    for i in 0..8 {
        h[i] ^= v[i] ^ v[i + 8];
    }
}

fn blake2b_512(data: &[u8]) -> [u8; 64] {
    let mut h = SHA512_IV;
    h[0] ^= 0x0101_0000 ^ 64;
    if data.is_empty() {
        blake2b_compress(&mut h, &[0_u8; 128], 0, true);
    } else {
        let mut offset = 0_usize;
        while offset + 128 < data.len() {
            let block: &[u8; 128] = data[offset..offset + 128].try_into().unwrap();
            offset += 128;
            blake2b_compress(&mut h, block, offset as u128, false);
        }
        let mut last = [0_u8; 128];
        let rem = &data[offset..];
        last[..rem.len()].copy_from_slice(rem);
        blake2b_compress(&mut h, &last, data.len() as u128, true);
    }
    let mut out = [0_u8; 64];
    for (i, word) in h.iter().enumerate() {
        out[i * 8..(i + 1) * 8].copy_from_slice(&word.to_le_bytes());
    }
    out
}

const MASK51: u64 = (1 << 51) - 1;

#[derive(Clone, Copy)]
struct Fe([u64; 5]);

impl Fe {
    const ZERO: Self = Self([0, 0, 0, 0, 0]);
    const ONE: Self = Self([1, 0, 0, 0, 0]);

    fn from_bytes(bytes: &[u8; 32]) -> Self {
        let load8 = |offset: usize| u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
        let l0 = load8(0) & MASK51;
        let l1 = (load8(6) >> 3) & MASK51;
        let l2 = (load8(12) >> 6) & MASK51;
        let l3 = (load8(19) >> 1) & MASK51;
        let l4 = (load8(24) >> 12) & MASK51;
        Self([l0, l1, l2, l3, l4])
    }

    fn reduce(mut self) -> Self {
        for _ in 0..2 {
            let c0 = self.0[0] >> 51;
            self.0[0] &= MASK51;
            self.0[1] += c0;
            let c1 = self.0[1] >> 51;
            self.0[1] &= MASK51;
            self.0[2] += c1;
            let c2 = self.0[2] >> 51;
            self.0[2] &= MASK51;
            self.0[3] += c2;
            let c3 = self.0[3] >> 51;
            self.0[3] &= MASK51;
            self.0[4] += c3;
            let c4 = self.0[4] >> 51;
            self.0[4] &= MASK51;
            self.0[0] += c4 * 19;
        }
        self
    }

    fn add(self, rhs: Self) -> Self {
        Self([
            self.0[0] + rhs.0[0],
            self.0[1] + rhs.0[1],
            self.0[2] + rhs.0[2],
            self.0[3] + rhs.0[3],
            self.0[4] + rhs.0[4],
        ])
        .reduce()
    }

    fn sub(self, rhs: Self) -> Self {
        let r = rhs.reduce();
        let two_p0 = (MASK51 - 18) * 2;
        let two_p = MASK51 * 2;
        Self([
            self.0[0] + two_p0 - r.0[0],
            self.0[1] + two_p - r.0[1],
            self.0[2] + two_p - r.0[2],
            self.0[3] + two_p - r.0[3],
            self.0[4] + two_p - r.0[4],
        ])
        .reduce()
    }

    fn mul(self, rhs: Self) -> Self {
        let a = self.0.map(u128::from);
        let b = rhs.0.map(u128::from);
        let b19 = [0, b[1] * 19, b[2] * 19, b[3] * 19, b[4] * 19];
        let mut t = [
            a[0] * b[0] + a[1] * b19[4] + a[2] * b19[3] + a[3] * b19[2] + a[4] * b19[1],
            a[0] * b[1] + a[1] * b[0] + a[2] * b19[4] + a[3] * b19[3] + a[4] * b19[2],
            a[0] * b[2] + a[1] * b[1] + a[2] * b[0] + a[3] * b19[4] + a[4] * b19[3],
            a[0] * b[3] + a[1] * b[2] + a[2] * b[1] + a[3] * b[0] + a[4] * b19[4],
            a[0] * b[4] + a[1] * b[3] + a[2] * b[2] + a[3] * b[1] + a[4] * b[0],
        ];
        let mask = u128::from(MASK51);
        for _ in 0..2 {
            let c0 = t[0] >> 51;
            t[0] &= mask;
            t[1] += c0;
            let c1 = t[1] >> 51;
            t[1] &= mask;
            t[2] += c1;
            let c2 = t[2] >> 51;
            t[2] &= mask;
            t[3] += c2;
            let c3 = t[3] >> 51;
            t[3] &= mask;
            t[4] += c3;
            let c4 = t[4] >> 51;
            t[4] &= mask;
            t[0] += c4 * 19;
        }
        Self(t.map(|v| v as u64)).reduce()
    }

    fn sq(self) -> Self {
        self.mul(self)
    }

    fn invert(self) -> Self {
        let mut exp = [0xff_u8; 32];
        exp[0] = 0xeb;
        exp[31] = 0x7f;
        let mut acc = Self::ONE;
        let mut base = self;
        for byte in exp {
            for bit in 0..8 {
                if (byte >> bit) & 1 != 0 {
                    acc = acc.mul(base);
                }
                base = base.sq();
            }
        }
        acc
    }

    fn to_bytes(self) -> [u8; 32] {
        let mut l = self.reduce().0;
        let mut q = (l[0] + 19) >> 51;
        q = (l[1] + q) >> 51;
        q = (l[2] + q) >> 51;
        q = (l[3] + q) >> 51;
        q = (l[4] + q) >> 51;
        l[0] += 19 * q;
        let c0 = l[0] >> 51;
        l[0] &= MASK51;
        l[1] += c0;
        let c1 = l[1] >> 51;
        l[1] &= MASK51;
        l[2] += c1;
        let c2 = l[2] >> 51;
        l[2] &= MASK51;
        l[3] += c2;
        let c3 = l[3] >> 51;
        l[3] &= MASK51;
        l[4] += c3;
        l[4] &= MASK51;
        let mut out = [0_u8; 32];
        for i in 0..255 {
            let limb = i / 51;
            let bit = i % 51;
            if (l[limb] >> bit) & 1 != 0 {
                out[i / 8] |= 1 << (i % 8);
            }
        }
        out
    }
}

const ED_D: [u8; 32] = [
    0xa3, 0x78, 0x59, 0x13, 0xca, 0x4d, 0xeb, 0x75, 0xab, 0xd8, 0x41, 0x41, 0x4d, 0x0a, 0x70, 0x00,
    0x98, 0xe8, 0x79, 0x77, 0x79, 0x40, 0xc7, 0x8c, 0x73, 0xfe, 0x6f, 0x2b, 0xee, 0x6c, 0x03, 0x52,
];

const ED_BX: [u8; 32] = [
    0x1a, 0xd5, 0x25, 0x8f, 0x60, 0x2d, 0x56, 0xc9, 0xb2, 0xa7, 0x25, 0x95, 0x60, 0xc7, 0x2c, 0x69,
    0x5c, 0xdc, 0xd6, 0xfd, 0x31, 0xe2, 0xa4, 0xc0, 0xfe, 0x53, 0x6e, 0xcd, 0xd3, 0x36, 0x69, 0x21,
];

const ED_BY: [u8; 32] = [
    0x58, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
    0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
];

#[derive(Clone, Copy)]
struct Point {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

impl Point {
    const IDENTITY: Self = Self { x: Fe::ZERO, y: Fe::ONE, z: Fe::ONE, t: Fe::ZERO };

    fn base() -> Self {
        let x = Fe::from_bytes(&ED_BX);
        let y = Fe::from_bytes(&ED_BY);
        Self { x, y, z: Fe::ONE, t: x.mul(y) }
    }

    fn add(self, other: Self) -> Self {
        let d2 = Fe::from_bytes(&ED_D);
        let d2 = d2.add(d2);
        let a = self.y.sub(self.x).mul(other.y.sub(other.x));
        let b = self.y.add(self.x).mul(other.y.add(other.x));
        let c = self.t.mul(d2).mul(other.t);
        let d = self.z.mul(other.z);
        let d = d.add(d);
        let e = b.sub(a);
        let f = d.sub(c);
        let g = d.add(c);
        let h = b.add(a);
        Self { x: e.mul(f), y: g.mul(h), z: f.mul(g), t: e.mul(h) }
    }

    fn scalar_mul(self, scalar: &[u8; 32]) -> Self {
        let mut acc = Self::IDENTITY;
        let mut base = self;
        for byte in scalar {
            for bit in 0..8 {
                if (byte >> bit) & 1 != 0 {
                    acc = acc.add(base);
                }
                base = base.add(base);
            }
        }
        acc
    }

    fn encode(self) -> [u8; 32] {
        let z_inv = self.z.invert();
        let x = self.x.mul(z_inv).to_bytes();
        let mut y = self.y.mul(z_inv).to_bytes();
        y[31] |= (x[0] & 1) << 7;
        y
    }
}

const ORDER_L: [u8; 32] = [
    0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10,
];

fn ge_le(a: &[u8; 33], b: &[u8; 33]) -> bool {
    for i in (0..33).rev() {
        if a[i] != b[i] {
            return a[i] > b[i];
        }
    }
    true
}

fn sub_le(a: &mut [u8; 33], b: &[u8; 33]) {
    let mut borrow = 0_i16;
    for i in 0..33 {
        let diff = i16::from(a[i]) - i16::from(b[i]) - borrow;
        if diff < 0 {
            a[i] = (diff + 256) as u8;
            borrow = 1;
        } else {
            a[i] = diff as u8;
            borrow = 0;
        }
    }
}

fn reduce_mod_l(input: &[u8]) -> [u8; 32] {
    let mut l33 = [0_u8; 33];
    l33[..32].copy_from_slice(&ORDER_L);
    let mut rem = [0_u8; 33];
    for byte in input.iter().rev() {
        for bit in (0..8).rev() {
            let mut carry = (byte >> bit) & 1;
            for slot in &mut rem {
                let next = (*slot << 1) | carry;
                carry = *slot >> 7;
                *slot = next;
            }
            if ge_le(&rem, &l33) {
                sub_le(&mut rem, &l33);
            }
        }
    }
    rem[..32].try_into().unwrap()
}

fn mul_add_mod_l(k: &[u8; 32], a: &[u8; 32], r: &[u8; 32]) -> [u8; 32] {
    let mut prod = [0_u32; 65];
    for i in 0..32 {
        for j in 0..32 {
            prod[i + j] += u32::from(k[i]) * u32::from(a[j]);
        }
    }
    for i in 0..32 {
        prod[i] += u32::from(r[i]);
    }
    let mut bytes = [0_u8; 65];
    let mut carry = 0_u32;
    for i in 0..65 {
        let total = prod[i] + carry;
        bytes[i] = (total & 0xff) as u8;
        carry = total >> 8;
    }
    reduce_mod_l(&bytes)
}

pub struct EphemeralKey {
    scalar: [u8; 32],
    prefix: [u8; 32],
    public: [u8; 32],
    key_id: [u8; 8],
}

impl EphemeralKey {
    pub fn from_seed(seed: [u8; 32], key_id: [u8; 8]) -> Self {
        let digest = sha512(&[&seed]);
        let mut scalar: [u8; 32] = digest[..32].try_into().unwrap();
        scalar[0] &= 248;
        scalar[31] &= 127;
        scalar[31] |= 64;
        let prefix: [u8; 32] = digest[32..64].try_into().unwrap();
        let public = Point::base().scalar_mul(&scalar).encode();
        Self { scalar, prefix, public, key_id }
    }

    fn ed25519_sign(&self, message: &[u8]) -> [u8; 64] {
        let r = reduce_mod_l(&sha512(&[&self.prefix, message]));
        let r_enc = Point::base().scalar_mul(&r).encode();
        let k = reduce_mod_l(&sha512(&[&r_enc, &self.public, message]));
        let s = mul_add_mod_l(&k, &self.scalar, &r);
        let mut sig = [0_u8; 64];
        sig[..32].copy_from_slice(&r_enc);
        sig[32..64].copy_from_slice(&s);
        sig
    }

    pub fn public_key_b64(&self) -> String {
        let mut raw = Vec::with_capacity(42);
        raw.extend_from_slice(b"Ed");
        raw.extend_from_slice(&self.key_id);
        raw.extend_from_slice(&self.public);
        let id_hex: String = self.key_id.iter().rev().map(|b| format!("{b:02X}")).collect();
        let text = format!(
            "untrusted comment: minisign public key {id_hex}\n{}\n",
            STANDARD.encode(&raw)
        );
        STANDARD.encode(text.as_bytes())
    }

    fn sign_minisign(&self, alg: [u8; 2], data: &[u8], trusted_comment: &str) -> String {
        let sig = self.ed25519_sign(data);
        let mut sig_line = Vec::with_capacity(74);
        sig_line.extend_from_slice(&alg);
        sig_line.extend_from_slice(&self.key_id);
        sig_line.extend_from_slice(&sig);
        let mut global_msg = Vec::with_capacity(64 + trusted_comment.len());
        global_msg.extend_from_slice(&sig);
        global_msg.extend_from_slice(trusted_comment.as_bytes());
        let global_sig = self.ed25519_sign(&global_msg);
        let text = format!(
            "untrusted comment: signature from minisign secret key\n{}\ntrusted comment: {trusted_comment}\n{}\n",
            STANDARD.encode(&sig_line),
            STANDARD.encode(global_sig),
        );
        STANDARD.encode(text.as_bytes())
    }

    pub fn sign_prehashed(&self, payload: &[u8], trusted_comment: &str) -> String {
        let prehash = blake2b_512(payload);
        self.sign_minisign(*b"ED", &prehash, trusted_comment)
    }

    pub fn sign_whole_file(&self, payload: &[u8], trusted_comment: &str) -> String {
        self.sign_minisign(*b"Ed", payload, trusted_comment)
    }
}
