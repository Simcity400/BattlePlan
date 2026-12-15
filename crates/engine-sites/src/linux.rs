use super::Rva;
use sha2::{Digest, Sha256};

// Native x86-64 Operation Postern. Verify the code and the relocatable
// read-only data independently of packaging, symbols and the file hash.
const TEXT: [u8; 32] = [
    0xe3, 0x6d, 0x93, 0x03, 0xb0, 0x18, 0x32, 0x75, 0xf8, 0xe6, 0xcc, 0x35, 0x24, 0xf1, 0x90, 0x46, 0x0a, 0x04, 0x32,
    0x17, 0x78, 0x95, 0x51, 0x88, 0xf5, 0xf4, 0x6a, 0x78, 0x4d, 0x9e, 0x03, 0x99,
];
const REL_RO: [u8; 32] = [
    0x03, 0x82, 0x59, 0x75, 0x38, 0xd2, 0x80, 0x31, 0x0c, 0x96, 0xf8, 0x95, 0x9b, 0x50, 0x09, 0x24, 0x2d, 0xcd, 0x52,
    0x4c, 0xdf, 0x38, 0x9d, 0x94, 0x8d, 0x69, 0xda, 0xb7, 0xc2, 0xb7, 0x23, 0x6b,
];

pub struct Layout(());

pub struct Located {
    base: usize,
}

pub const MODIFIER_FLAGS_GETTER: Rva = Rva(0x20add20);

impl Layout {
    pub fn verify(file: &[u8]) -> Result<Self, &'static str> {
        if !file.starts_with(b"\x7fELF\x02\x01\x01") || file.get(16..20) != Some(&[3, 0, 62, 0]) {
            return Err("The native hoi4 executable is not an x86-64 Linux ELF image");
        }
        for (start, length, hash, reason) in [
            (
                0x5171c0,
                0x3177e3e,
                TEXT,
                "HOI4 native campaign and hourly update code is unverified",
            ),
            (
                0x43571b0,
                0x1c3848,
                REL_RO,
                "HOI4 native game object layouts are unverified",
            ),
        ] {
            let bytes = file.get(start..start + length).ok_or(reason)?;
            if Sha256::digest(bytes)[..] != hash {
                return Err(reason);
            }
        }
        Ok(Self(()))
    }

    pub fn locate(self, base: usize) -> Option<Located> {
        base.checked_add(0x481c530)?;
        Some(Located { base })
    }
}

impl Located {
    pub fn at(&self, site: Rva) -> Option<usize> {
        match site.0 {
            address if address == MODIFIER_FLAGS_GETTER.0 => self.base.checked_add(address),
            0x43581b0..0x451b9f8 | 0x454c700..0x481c530 => self.base.checked_add(site.0),
            _ => None,
        }
    }
}
