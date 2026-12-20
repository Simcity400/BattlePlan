use super::{ExecutableIdentity, NATIVE_1_20_2, NATIVE_1_20_2_1};
use sha2::{Digest, Sha256};
use std::ops::Range;

const TEXT_START: usize = 0x5171c0;
const INITIAL_TEXT_END: usize = 0x368effe;
const HOTFIX_TEXT_END: usize = 0x368f0de;
const REL_RO: Range<usize> = 0x43571b0..0x451a9f8;
const UNVERIFIED_CODE: &str = "The native HOI4 campaign code (.text) differs from the verified 1.20.2.0 and 1.20.2.1 layouts.";
const UNVERIFIED_LAYOUT: &str = "The native HOI4 object tables (.data.rel.ro) differ from the verified 1.20.2.0 and 1.20.2.1 layouts.";
const TEXT_INITIAL: [u8; 32] = [
    0xe3, 0x6d, 0x93, 0x03, 0xb0, 0x18, 0x32, 0x75, 0xf8, 0xe6, 0xcc, 0x35, 0x24, 0xf1, 0x90, 0x46,
    0x0a, 0x04, 0x32, 0x17, 0x78, 0x95, 0x51, 0x88, 0xf5, 0xf4, 0x6a, 0x78, 0x4d, 0x9e, 0x03, 0x99,
];
const TEXT_HOTFIX: [u8; 32] = [
    0xe1, 0x3c, 0xca, 0xae, 0x76, 0x0e, 0xbe, 0xc8, 0xd5, 0xe2, 0x35, 0x86, 0xcb, 0x50, 0x73, 0x9a,
    0x30, 0x39, 0xd8, 0x2a, 0x49, 0xbc, 0xc9, 0xe0, 0xeb, 0x91, 0x18, 0xe6, 0xdf, 0xf7, 0x14, 0x6d,
];
const REL_RO_INITIAL: [u8; 32] = [
    0x03, 0x82, 0x59, 0x75, 0x38, 0xd2, 0x80, 0x31, 0x0c, 0x96, 0xf8, 0x95, 0x9b, 0x50, 0x09, 0x24,
    0x2d, 0xcd, 0x52, 0x4c, 0xdf, 0x38, 0x9d, 0x94, 0x8d, 0x69, 0xda, 0xb7, 0xc2, 0xb7, 0x23, 0x6b,
];
const REL_RO_HOTFIX: [u8; 32] = [
    0x03, 0x94, 0xea, 0xec, 0x38, 0x0b, 0x95, 0xd7, 0xb0, 0xed, 0x2e, 0x31, 0xd8, 0x7a, 0xe5, 0xb5,
    0x23, 0x08, 0xbe, 0x53, 0xf8, 0xa8, 0x8e, 0xbe, 0x9c, 0x1c, 0x37, 0xd3, 0x81, 0xf5, 0xad, 0x66,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeLayout {
    Initial,
    Hotfix,
}

impl CodeLayout {
    pub fn for_build(identity: &ExecutableIdentity) -> Option<Self> {
        if NATIVE_1_20_2.matches(identity) {
            Some(Self::Initial)
        } else if NATIVE_1_20_2_1.matches(identity) {
            Some(Self::Hotfix)
        } else {
            None
        }
    }

    pub fn verify(file: &[u8]) -> Result<Self, &'static str> {
        if !file.starts_with(b"\x7fELF\x02\x01\x01") || file.get(16..20) != Some(&[3, 0, 62, 0]) {
            return Err("The native hoi4 executable is not an x86-64 Linux ELF image");
        }
        let data = file.get(REL_RO).ok_or(UNVERIFIED_LAYOUT)?;
        let hash: [u8; 32] = Sha256::digest(data).into();
        let (layout, end, expected) = match hash {
            REL_RO_INITIAL => (Self::Initial, INITIAL_TEXT_END, TEXT_INITIAL),
            REL_RO_HOTFIX => (Self::Hotfix, HOTFIX_TEXT_END, TEXT_HOTFIX),
            _ => return Err(UNVERIFIED_LAYOUT),
        };
        let text = file.get(TEXT_START..end).ok_or(UNVERIFIED_CODE)?;
        if Sha256::digest(text)[..] != expected {
            return Err(UNVERIFIED_CODE);
        }
        Ok(layout)
    }

    pub const fn address(self, original: usize) -> usize {
        if let Self::Initial = self {
            return original;
        }
        let shift = match original {
            0xa376a0..0x1171660 => 0x30,
            0x1171660..0x119ff60 => 0x40,
            0x119ff60..0x1d0c640 => 0x60,
            0x21b1004 => 0x94,
            0x1d0c640..0x21b15c0 => 0x90,
            0x21b15c0..0x2f35dd0 => 0xd0,
            0x2f35dd0..INITIAL_TEXT_END => 0xe0,
            _ => 0,
        };
        original + shift
    }

    pub const fn rva(self, original: u32) -> u32 {
        self.address(original as usize) as u32
    }

    pub fn range(self, original: Range<usize>) -> Range<usize> {
        let start = self.address(original.start);
        start..start + original.len()
    }
}
