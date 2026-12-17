use std::sync::Arc;

pub type Reason = Arc<str>;

pub const GAP: &str = "This hour was not recorded";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Revision {
    pub number: u64,
    pub length: u64,
    pub root: [u8; 16],
}

impl Revision {
    pub fn identity(self) -> Vec<u8> {
        revision_identity(self)
    }
}

pub fn revision_identity(revision: Revision) -> Vec<u8> {
    const IDENTITY_DOMAIN: &[u8] = b"battleplan-recording-revision/v3";
    let mut out = Vec::with_capacity(IDENTITY_DOMAIN.len() + 32);
    out.extend_from_slice(IDENTITY_DOMAIN);
    out.extend_from_slice(&revision.number.to_le_bytes());
    out.extend_from_slice(&revision.length.to_le_bytes());
    out.extend_from_slice(&revision.root);
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct LineId(pub u64);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct At {
    pub revision: Revision,
    pub line: LineId,
    pub hour: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    pub first: i32,
    pub last: i32,
    pub reason: Reason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frontier {
    pub through: i32,
    pub live: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Recorded { run: u32, ordinal: u32 },
    Gap(Gap),
    Outside { first: i32, last: i32 },
    Beyond { through: i32 },
}

#[derive(Clone, Debug, Default)]
pub struct Generation(Arc<std::sync::atomic::AtomicU64>);

impl Generation {
    pub fn new(value: u64) -> Self {
        Self(Arc::new(std::sync::atomic::AtomicU64::new(value)))
    }

    pub fn load(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn move_to(&self, value: u64) {
        self.0.store(value, std::sync::atomic::Ordering::Release);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    Complete,
    Truncated { missing: u32 },
    Unavailable(Reason),
    NotRecorded(Reason),
    Withheld(Reason),
}

pub fn line_of(branch: u64, tip: u32, stretches: &[(u32, i32, i32)]) -> LineId {
    let grown = stretches.iter().rev().take_while(|&&(run, ..)| run == tip).count();
    let (cut, open) = stretches.split_at(stretches.len() - grown);
    let mut hash = blake3::Hasher::new();
    hash.update(&branch.to_le_bytes());
    hash.update(&u64::try_from(cut.len()).unwrap_or(u64::MAX).to_le_bytes());
    for &(run, first, last) in cut {
        hash.update(&run.to_le_bytes());
        hash.update(&first.to_le_bytes());
        hash.update(&last.to_le_bytes());
    }
    if let Some(&(run, first, _)) = open.first() {
        hash.update(&run.to_le_bytes());
        hash.update(&first.to_le_bytes());
    }
    let digest = hash.finalize();
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&digest.as_bytes()[..8]);
    LineId(u64::from_le_bytes(bytes))
}
