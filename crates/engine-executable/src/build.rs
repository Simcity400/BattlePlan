use crate::availability::{Verified, Withheld};
use sha2::{Digest, Sha256};
use std::{fmt::Write as _, io::{self, Read}};

pub const FIXED_MODIFIER_GAP: u32 = 0x29a;

#[derive(Debug, Clone, Copy)]
pub struct Build {
    pub version: &'static str,
    pub exe_size: u64,
    pub exe_sha256: [u8; 32],
}

pub const PINNED_BUILD: Build = BUILD_1_19_5;
pub const CURRENT_BUILD: Build = BUILD_1_20_2_1;
pub const POSTERN_1_20_2: [Build; 2] = [BUILD_1_20_2, BUILD_1_20_2_1];

pub const BUILD_1_19_4_2: Build = Build {
    version: "1.19.4.2",
    exe_size: 56_535_160,
    exe_sha256: [
        0xbc, 0xcc, 0x62, 0x90, 0x9b, 0x6a, 0x1e, 0xc2, 0xc1, 0xd5, 0xa4, 0x6e, 0xf1, 0x86, 0x08,
        0xe4, 0xd0, 0xc7, 0xcd, 0xc8, 0x9a, 0xd3, 0x41, 0xb7, 0x40, 0x2a, 0x23, 0xc4, 0x0f, 0x7a,
        0x80, 0x37,
    ],
};

pub const BUILD_1_19_5: Build = Build {
    version: "1.19.5.0",
    exe_size: 56_535_160,
    exe_sha256: [
        0x70, 0x9f, 0x91, 0x6a, 0xfb, 0xeb, 0xcf, 0xe6, 0x4a, 0x26, 0x67, 0x87, 0x02, 0x69, 0x1a,
        0xeb, 0x40, 0x94, 0x5d, 0x20, 0x60, 0x74, 0xc2, 0xa8, 0x0d, 0xe8, 0xe9, 0xd6, 0x01, 0xfc,
        0xe1, 0x48,
    ],
};

pub const BUILD_1_20_1: Build = Build {
    version: "1.20.1.0",
    exe_size: 56_556_664,
    exe_sha256: [
        0xb6, 0xea, 0xc1, 0x9f, 0x0e, 0xbf, 0x96, 0x6a, 0x2b, 0xf2, 0x02, 0x5c, 0x0f, 0xd1, 0xba,
        0xa1, 0x87, 0x46, 0x8e, 0x40, 0x78, 0xad, 0x15, 0xbc, 0xfb, 0xb7, 0x12, 0xa2, 0x6f, 0x65,
        0xe4, 0x32,
    ],
};

pub const BUILD_1_20_2: Build = Build {
    version: "1.20.2.0",
    exe_size: 56_600_184,
    exe_sha256: [
        0x7c, 0x0b, 0xe4, 0xea, 0xbf, 0x7d, 0xff, 0x4b, 0x9f, 0x01, 0x96, 0x85, 0x05, 0x87, 0x32,
        0x56, 0x68, 0xf3, 0x83, 0x18, 0x0a, 0xe2, 0x7a, 0x6d, 0x50, 0x62, 0x3c, 0xe3, 0x07, 0x68,
        0x3e, 0xcf,
    ],
};

pub const BUILD_1_20_2_1: Build = Build {
    version: "1.20.2.1",
    exe_size: 56_600_184,
    exe_sha256: [
        0xd4, 0x58, 0x4f, 0xda, 0xf6, 0x59, 0x3c, 0xa0, 0x86, 0x96, 0x71, 0x5c, 0x8f, 0xb7, 0x73,
        0xa8, 0x7b, 0xde, 0x28, 0x72, 0x7c, 0x92, 0xb6, 0xb7, 0xf7, 0x96, 0xc9, 0xb0, 0x1a, 0xab,
        0x16, 0xfe,
    ],
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutableIdentity {
    pub size: u64,
    pub sha256: [u8; 32],
}

impl Build {
    pub fn matches(&self, identity: &ExecutableIdentity) -> bool {
        identity.size == self.exe_size && identity.sha256 == self.exe_sha256
    }
}

impl ExecutableIdentity {
    pub fn of(bytes: &[u8]) -> Self {
        Self {
            size: bytes.len() as u64,
            sha256: Sha256::digest(bytes).into(),
        }
    }

    pub fn postern_1_20_2(&self) -> bool {
        POSTERN_1_20_2.iter().any(|build| build.matches(self))
    }

    pub fn recognised(&self) -> bool {
        CURRENT_BUILD.matches(self) || PINNED_BUILD.matches(self)
    }

    pub fn warning(&self, version: Option<&str>) -> Option<String> {
        if self.recognised() {
            return None;
        }
        let found = match version {
            Some(version) => format!("{version} ({})", describe(self.size, &self.sha256)),
            None => describe(self.size, &self.sha256),
        };
        Some(format!(
            "Unrecognised game build: this release was made for version {} ({}), but the game is {found}. \
             Parts that fail their own checks on this build are withheld.",
            CURRENT_BUILD.version,
            describe(CURRENT_BUILD.exe_size, &CURRENT_BUILD.exe_sha256),
        ))
    }
}

pub struct RecordedBuild<'a> {
    pub version: &'a str,
    pub identity: ExecutableIdentity,
}

impl RecordedBuild<'_> {
    pub fn warning(&self, installed: (&ExecutableIdentity, Option<&str>)) -> Option<String> {
        let (identity, version) = installed;
        if *identity == self.identity {
            return None;
        }
        let installed = match version {
            Some(version) => format!("{version} ({})", describe(identity.size, &identity.sha256)),
            None => describe(identity.size, &identity.sha256),
        };
        Some(format!(
            "This recording was made with game {} ({}), but the installed game is {installed}.",
            self.version,
            describe(self.identity.size, &self.identity.sha256),
        ))
    }
}

fn describe(size: u64, sha256: &[u8; 32]) -> String {
    let mut text = format!("hoi4.exe of {size} bytes, SHA-256 ");
    for byte in &sha256[..6] {
        let _ = write!(text, "{byte:02x}");
    }
    text.push('…');
    text
}

pub fn version_banner(read_only_data: &[&[u8]]) -> Verified<String> {
    let mut found = None;
    for data in read_only_data {
        for at in memchr::memmem::find_iter(data, b" v") {
            let start = data[..at].iter().rposition(|&byte| byte == 0).map_or(0, |nul| nul + 1);
            let Some(length) = data[start..].iter().position(|&byte| byte == 0) else {
                continue;
            };
            let text = &data[start..start + length];
            if is_banner(text, at - start) {
                if found.replace(text).is_some_and(|previous| previous != text) {
                    return Err(Withheld::new(
                        "game version text",
                        "the executable holds more than one version-shaped string",
                    ));
                }
            }
        }
    }
    let text = found.ok_or_else(|| {
        Withheld::new(
            "game version text",
            "the executable holds no version-shaped string",
        )
    })?;
    Ok(String::from_utf8(text.to_vec()).expect("banner shape is ASCII"))
}

fn is_banner(text: &[u8], separator: usize) -> bool {
    let (title, version) = (&text[..separator], &text[separator + 2..]);
    if title.len() > 64
        || !title.first().is_some_and(u8::is_ascii_uppercase)
        || !title.iter().all(|&byte| byte.is_ascii_alphabetic() || byte == b' ')
    {
        return false;
    }
    let parts: Vec<_> = version.split(|&byte| byte == b'.').collect();
    let Some((build, numbers)) = parts.split_last() else {
        return false;
    };
    numbers.len() >= 3
        && numbers
            .iter()
            .all(|part| !part.is_empty() && part.len() <= 4 && part.iter().all(u8::is_ascii_digit))
        && (1..=8).contains(&build.len())
        && build.iter().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte))
}

pub fn hash_executable(mut source: impl Read) -> io::Result<ExecutableIdentity> {
    let mut hash = Sha256::new();
    let mut size = 0_u64;
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = match source.read(&mut buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if count == 0 {
            return Ok(ExecutableIdentity {
                size,
                sha256: hash.finalize().into(),
            });
        }
        size = size
            .checked_add(count as u64)
            .ok_or_else(|| io::Error::other("executable too large"))?;
        hash.update(&buffer[..count]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_change_and_length_change_both_change_the_identity() {
        let original = hash_executable(&b"engine"[..]).unwrap();
        let build = Build {
            version: "test",
            exe_size: original.size,
            exe_sha256: original.sha256,
        };
        assert!(build.matches(&original));
        assert_eq!(original, ExecutableIdentity::of(b"engine"));
        assert!(!build.matches(&hash_executable(&b"Engine"[..]).unwrap()));
        assert!(!build.matches(&ExecutableIdentity {
            size: original.size + 1,
            ..original
        }));
    }

    #[test]
    fn current_and_reference_builds_require_the_exact_executable() {
        for build in [BUILD_1_19_5, BUILD_1_20_2_1] {
            let mut identity = ExecutableIdentity {
                size: build.exe_size,
                sha256: build.exe_sha256,
            };
            assert!(identity.recognised());
            assert!(identity.warning(None).is_none());
            assert_eq!(PINNED_BUILD.matches(&identity), build.version == "1.19.5.0");
            identity.size += 1;
            assert!(!identity.recognised());
            identity.size -= 1;
            identity.sha256[31] ^= 1;
            assert!(!identity.recognised());
            let warning = identity.warning(Some(build.version)).unwrap();
            assert!(warning.contains("made for version 1.20.2.1"));
            assert!(warning.contains(build.version));
        }
    }

    #[test]
    fn only_the_exact_postern_1_20_2_executables_share_its_layouts() {
        for build in POSTERN_1_20_2 {
            let mut identity = ExecutableIdentity { size: build.exe_size, sha256: build.exe_sha256 };
            assert!(identity.postern_1_20_2());
            identity.sha256[0] ^= 1;
            assert!(!identity.postern_1_20_2());
        }
        for build in [BUILD_1_19_4_2, BUILD_1_19_5, BUILD_1_20_1] {
            assert!(!ExecutableIdentity { size: build.exe_size, sha256: build.exe_sha256 }.postern_1_20_2());
        }
    }

    #[test]
    fn version_text_is_the_one_banner_shaped_string() {
        let data: &[u8] = b"\0x v1\0Synthetic Label v2.31.4.0.9af3\0lower v1.2.3.ab\0Two v1.2\0";
        assert_eq!(
            version_banner(&[data]).unwrap(),
            "Synthetic Label v2.31.4.0.9af3"
        );
        assert_eq!(
            version_banner(&[data, b"\0Other Label v2.31.4.0.9af4\0"])
                .unwrap_err()
                .reason,
            "the executable holds more than one version-shaped string"
        );
        assert!(version_banner(&[b"\0Title v1.2.zz\0"]).is_err());
    }

}
