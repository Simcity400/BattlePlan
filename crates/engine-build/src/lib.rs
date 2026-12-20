use sha2::{Digest, Sha256};
use std::{fmt::Write as _, io::{self, Read}};

pub mod linux;

#[derive(Debug, Clone, Copy)]
pub struct Build {
    pub version: &'static str,
    pub exe_size: u64,
    pub exe_sha256: [u8; 32],
}

pub const PINNED_BUILD: Build = BUILD_1_19_5;
pub const CURRENT_BUILD: Build = BUILD_1_20_2_1;
pub const POSTERN_1_20_2: [Build; 2] = [BUILD_1_20_2, BUILD_1_20_2_1];

pub const NATIVE_1_20_2: Build = Build {
    version: "1.20.2.0",
    exe_size: 72_663_240,
    exe_sha256: [
        0x3c, 0x0b, 0x4f, 0x5c, 0x3f, 0xe7, 0x64, 0xe1, 0xd2, 0xfa, 0x7b, 0x9e, 0xa2, 0x04, 0x00, 0x63,
        0x79, 0xda, 0x5f, 0x26, 0x8e, 0xd7, 0xe4, 0x2d, 0x76, 0xc5, 0x33, 0x7b, 0x2d, 0xb4, 0x93, 0x4b,
    ],
};

pub const NATIVE_1_20_2_1: Build = Build {
    version: "1.20.2.1",
    exe_size: 72_663_240,
    exe_sha256: [
        0xa8, 0x1f, 0x82, 0x33, 0x1a, 0x2b, 0x3a, 0x46, 0xe8, 0xd4, 0x75, 0x46, 0xde, 0xad, 0xff, 0xbc,
        0x5f, 0x4f, 0xdb, 0x49, 0x90, 0xdf, 0xb3, 0xcc, 0xe7, 0xfe, 0x14, 0x58, 0x9e, 0xd7, 0xe2, 0x97,
    ],
};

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

    pub fn native_postern_1_20_2(&self) -> bool {
        linux::CodeLayout::for_build(self).is_some()
    }

    pub fn recognised(&self) -> bool {
        CURRENT_BUILD.matches(self) || PINNED_BUILD.matches(self) || self.native_postern_1_20_2()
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
            "Unrecognised game build: this release was made for version {}. The game is {found}. \
             Parts that fail their own checks on this build are withheld.",
            CURRENT_BUILD.version,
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
    let mut text = format!("executable of {size} bytes, SHA-256 ");
    for byte in &sha256[..6] {
        let _ = write!(text, "{byte:02x}");
    }
    text.push('…');
    text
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
        for build in [BUILD_1_19_5, BUILD_1_20_2_1, NATIVE_1_20_2, NATIVE_1_20_2_1] {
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
            assert!(!warning.contains("hoi4.exe"), "an unknown executable may be native Linux");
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
        for build in [NATIVE_1_20_2, NATIVE_1_20_2_1] {
            let identity = ExecutableIdentity { size: build.exe_size, sha256: build.exe_sha256 };
            assert!(identity.native_postern_1_20_2());
            assert!(!identity.postern_1_20_2());
        }
        for build in [BUILD_1_19_4_2, BUILD_1_19_5, BUILD_1_20_1] {
            assert!(!ExecutableIdentity { size: build.exe_size, sha256: build.exe_sha256 }.postern_1_20_2());
        }
    }

}
