
use crate::{
    leaf::{Reader, Writer},
};
use std::io;

#[cfg(test)]
mod tests;

pub const UNIT_ORDINALS: u32 = 720;
const CAPTURE_IDENTITY_VERSION: u64 = 1;
pub fn digest(bytes: &[u8]) -> [u8; 16] {
    let hash = blake3::hash(bytes);
    hash.as_bytes()[..16].try_into().expect("sixteen bytes")
}

pub fn schema_digest(schema: &[Vec<crate::state::Kind>]) -> [u8; 32] {
    tables_digest(schema.iter().map(Vec::as_slice))
}

fn tables_digest<'k>(tables: impl Iterator<Item = &'k [crate::state::Kind]>) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    for table in tables {
        hasher.update(&(table.len() as u64).to_le_bytes());
        for &kind in table {
            hasher.update(&[kind as u8]);
        }
    }
    *hasher.finalize().as_bytes()
}

pub mod epoch {
    pub const START: u8 = 0;
    pub const LOAD: u8 = 1;
    pub const BRANCH: u8 = 2;
    pub const GAP: u8 = 3;
    pub const WORLD_DISCONTINUITY: u8 = 4;
    pub const CONTINUATION: u8 = 5;
    pub const RECOVERY_RESUME: u8 = 6;
    pub const ADMISSION_REFUSAL: u8 = 7;
    pub const WRITE_FAILURE: u8 = 8;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub schema: [u8; 32],
    pub campaign: Vec<u8>,
    pub content: Vec<u8>,
    pub capture_mode: u8,
}

impl Identity {
    pub fn chain_bytes(&self) -> io::Result<Vec<u8>> {
        let mut writer = Writer::new();
        writer.varint(CAPTURE_IDENTITY_VERSION)?;
        writer.raw(&self.schema)?;
        writer.varint(self.campaign.len() as u64)?;
        writer.raw(&self.campaign)?;
        writer.varint(self.content.len() as u64)?;
        writer.raw(&self.content)?;
        writer.u8(self.capture_mode)?;
        Ok(writer.into_bytes())
    }

    pub fn read_capture(bytes: &[u8]) -> io::Result<Self> {
        let mut identity = Reader::new(bytes);
        let version = identity.varint()?;
        if version != CAPTURE_IDENTITY_VERSION {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("a capture identity of version {version}; this build reads version {CAPTURE_IDENTITY_VERSION} only")));
        }
        let schema = identity.raw(32)?.try_into().expect("thirty-two bytes");
        let length = identity.count()?;
        let campaign = identity.raw(length)?.to_vec();
        let length = identity.count()?;
        let content = identity.raw(length)?.to_vec();
        let capture_mode = identity.u8()?;
        identity.finish()?;
        Ok(Self { schema, campaign, content, capture_mode })
    }
}
