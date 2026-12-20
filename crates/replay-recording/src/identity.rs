
use std::io;

use replay_data::codec::{Decoder, invalid_static as invalid, put_string};
use engine_allocation as allocation;
pub use replay_data::scope::CaptureMode;
pub use replay_identity::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionStart {
    pub id: u64,
    pub process_id: u32,
    pub process_start_time: u64,
    pub qpc_frequency: u64,
    pub sample_boundary: SampleBoundary,
    pub capture_mode: CaptureMode,
    pub identity: Identity,
}

impl SessionStart {
    pub fn encoded_bytes(&self) -> io::Result<usize> {
        allocation::add(30, self.identity.encoded_bytes()?)
    }
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            id: self.id,
            process_id: self.process_id,
            process_start_time: self.process_start_time,
            qpc_frequency: self.qpc_frequency,
            sample_boundary: self.sample_boundary,
            capture_mode: self.capture_mode,
            identity: self.identity.try_clone()?,
        })
    }
    pub fn validate(&self) -> io::Result<()> {
        if self.qpc_frequency == 0 {
            return Err(if allocation::capture_active() {
                io::ErrorKind::InvalidData.into()
            } else {
                io::Error::new(io::ErrorKind::InvalidData, "session QPC frequency is zero")
            });
        }
        self.identity.validate()
    }
}

pub trait IdentityCodec: Sized {
    fn encode(&self, out: &mut Vec<u8>) -> io::Result<()>;
    fn decode(decoder: &mut Decoder<'_>) -> io::Result<Self>;
}

fn put_count(out: &mut Vec<u8>, count: usize) -> io::Result<()> {
    let count = u32::try_from(count).map_err(|_| invalid("identity list exceeds u32"))?;
    allocation::reserve(out, 4)?;
    out.extend_from_slice(&count.to_le_bytes());
    Ok(())
}

fn hash(decoder: &mut Decoder<'_>) -> io::Result<[u8; 32]> {
    Ok(decoder.take(32)?.try_into().unwrap())
}

fn encode_roster(roster: &Roster, out: &mut Vec<u8>) -> io::Result<()> {
    allocation::reserve(out, roster.encoded_bytes()?)?;
    for list in [&roster.dlc, &roster.mods] {
        put_count(out, list.len())?;
        for id in list {
            put_string(out, id)?;
        }
    }
    Ok(())
}

fn decode_roster(decoder: &mut Decoder<'_>) -> io::Result<Roster> {
    fn ids(decoder: &mut Decoder<'_>) -> io::Result<Vec<String>> {
        let count = decoder.count(4)?;
        let mut ids = allocation::vec(count)?;
        for _ in 0..count {
            ids.push(decoder.string()?);
        }
        Ok(ids)
    }
    let roster = Roster {
        dlc: ids(decoder)?,
        mods: ids(decoder)?,
    };
    roster.validate()?;
    Ok(roster)
}

impl IdentityCodec for Identity {
    fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        self.validate()?;
        allocation::reserve(out, self.encoded_bytes()?)?;
        put_string(out, &self.game_version)?;
        out.extend_from_slice(&self.exe_hash);
        out.extend_from_slice(&self.exe_size.to_le_bytes());
        out.extend_from_slice(&self.vanilla_hash);
        put_count(out, self.dlc.len())?;
        for layer in &self.dlc {
            put_string(out, &layer.id)?;
            out.extend_from_slice(&layer.hash);
            out.push(u8::from(layer.declared_checksum.is_some()));
            if let Some(checksum) = &layer.declared_checksum {
                put_string(out, checksum)?;
            }
        }
        put_count(out, self.mods.len())?;
        for layer in &self.mods {
            put_string(out, &layer.id)?;
            put_string(out, &layer.display_name)?;
            put_string(out, &layer.declared_version)?;
            out.extend_from_slice(&layer.hash);
        }
        out.extend_from_slice(&self.coverage_policy.to_le_bytes());
        put_string(out, &self.language)?;
        put_string(out, &self.recorder_version)?;
        out.extend_from_slice(&self.collector_hash);
        match &self.verification {
            Verification::Unchecked => out.push(0),
            Verification::Verified { launcher, memory } => {
                out.push(1);
                encode_roster(launcher, out)?;
                encode_roster(memory, out)?;
            }
            Verification::Unverified {
                reason,
                launcher,
                memory,
            } => {
                out.push(2);
                put_string(out, reason)?;
                encode_roster(launcher, out)?;
                encode_roster(memory, out)?;
            }
            Verification::Partial {
                reason,
                launcher,
                memory,
                loaded,
            } => {
                out.push(3);
                put_string(out, reason)?;
                encode_roster(launcher, out)?;
                encode_roster(memory, out)?;
                encode_roster(&loaded.unproven, out)?;
                encode_roster(&loaded.absent, out)?;
                encode_roster(&loaded.order, out)?;
                encode_roster(&loaded.shadowed, out)?;
            }
        }
        Ok(())
    }

    fn decode(decoder: &mut Decoder<'_>) -> io::Result<Self> {
        let game_version = decoder.string()?;
        let exe_hash = hash(decoder)?;
        let exe_size = decoder.u64()?;
        let vanilla_hash = hash(decoder)?;
        let count = decoder.count(37)?;
        let mut dlc = allocation::vec(count)?;
        for _ in 0..count {
            dlc.push(Dlc {
                id: decoder.string()?,
                hash: hash(decoder)?,
                declared_checksum: if decoder.bool()? {
                    Some(decoder.string()?)
                } else {
                    None
                },
            });
        }
        let count = decoder.count(44)?;
        let mut mods = allocation::vec(count)?;
        for _ in 0..count {
            mods.push(Mod {
                id: decoder.string()?,
                display_name: decoder.string()?,
                declared_version: decoder.string()?,
                hash: hash(decoder)?,
            });
        }
        let coverage_policy = decoder.u32()?;
        let language = decoder.string()?;
        let recorder_version = decoder.string()?;
        let collector_hash = hash(decoder)?;
        let verification = match decoder.u8()? {
            0 => Verification::Unchecked,
            1 => Verification::Verified {
                launcher: decode_roster(decoder)?,
                memory: decode_roster(decoder)?,
            },
            2 => Verification::Unverified {
                reason: decoder.string()?,
                launcher: decode_roster(decoder)?,
                memory: decode_roster(decoder)?,
            },
            3 => Verification::Partial {
                reason: decoder.string()?,
                launcher: decode_roster(decoder)?,
                memory: decode_roster(decoder)?,
                loaded: Loaded {
                    unproven: decode_roster(decoder)?,
                    absent: decode_roster(decoder)?,
                    order: decode_roster(decoder)?,
                    shadowed: decode_roster(decoder)?,
                },
            },
            _ => return Err(invalid("unknown identity verification tag")),
        };
        let identity = Self {
            game_version,
            exe_hash,
            exe_size,
            vanilla_hash,
            dlc,
            mods,
            coverage_policy,
            language,
            recorder_version,
            collector_hash,
            verification,
        };
        identity.validate()?;
        Ok(identity)
    }
}

impl IdentityCodec for SessionStart {
    fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        self.validate()?;
        allocation::reserve(out, self.encoded_bytes()?)?;
        out.extend_from_slice(&self.id.to_le_bytes());
        out.extend_from_slice(&self.process_id.to_le_bytes());
        out.extend_from_slice(&self.process_start_time.to_le_bytes());
        out.extend_from_slice(&self.qpc_frequency.to_le_bytes());
        out.push(self.sample_boundary.byte());
        out.push(self.capture_mode.byte());
        self.identity.encode(out)
    }

    fn decode(decoder: &mut Decoder<'_>) -> io::Result<Self> {
        let session = Self {
            id: decoder.u64()?,
            process_id: decoder.u32()?,
            process_start_time: decoder.u64()?,
            qpc_frequency: decoder.u64()?,
            sample_boundary: SampleBoundary::from_byte(decoder.u8()?)?,
            capture_mode: CaptureMode::from_byte(decoder.u8()?)?,
            identity: Identity::decode(decoder)?,
        };
        session.validate()?;
        Ok(session)
    }
}
