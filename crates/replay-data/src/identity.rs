
use std::io;

use crate::codec::{Decoder, invalid_static as invalid, put_string};
use engine_allocation as allocation;
pub use replay_identity::*;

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

#[cfg(test)]
mod tests {
    use super::*;
    use replay_identity::test_fixtures::identity as fixture;

    #[test]
    fn session_fields_keep_all_bits_and_hash_bytes() {
        let mut identity = fixture();
        identity.exe_size = u64::MAX;
        identity.coverage_policy = u32::MAX;
        let start = SessionStart {
            id: u64::MAX - 1,
            process_id: u32::MAX,
            process_start_time: u64::MAX - 2,
            qpc_frequency: u64::MAX - 3,
            sample_boundary: SampleBoundary::EndOfHour,
            capture_mode: CaptureMode::Map,
            identity,
        };
        let mut bytes = Vec::new();
        start.encode(&mut bytes).unwrap();
        assert_eq!(&bytes[..8], &(u64::MAX - 1).to_le_bytes());
        assert_eq!(&bytes[8..12], &u32::MAX.to_le_bytes());
        assert_eq!(&bytes[12..20], &(u64::MAX - 2).to_le_bytes());
        assert_eq!(&bytes[20..28], &(u64::MAX - 3).to_le_bytes());
        assert_eq!(bytes[28], 1);
        assert_eq!(bytes[29], 1);
        let mut decoder = Decoder::new(&bytes);
        assert_eq!(SessionStart::decode(&mut decoder).unwrap(), start);
        decoder.finish().unwrap();
        for length in 0..bytes.len() {
            assert!(SessionStart::decode(&mut Decoder::new(&bytes[..length])).is_err());
        }
    }

    #[test]
    fn session_refuses_zero_qpc_frequency_on_write_and_read() {
        let mut session = SessionStart {
            id: 1,
            process_id: 77_760,
            process_start_time: 134_000_000_000_000_000,
            qpc_frequency: 24_000_000,
            sample_boundary: SampleBoundary::EndOfHour,
            capture_mode: CaptureMode::Full,
            identity: fixture(),
        };
        let mut bytes = Vec::new();
        session.encode(&mut bytes).unwrap();
        bytes[20..28].fill(0);
        assert!(SessionStart::decode(&mut Decoder::new(&bytes)).is_err());
        session.qpc_frequency = 0;
        let mut output = vec![123];
        assert!(session.encode(&mut output).is_err());
        assert_eq!(output, [123]);
    }

    #[test]
    fn sample_boundary_is_explicit_and_rejects_unknown_tags() {
        let mut session = SessionStart {
            id: 7,
            process_id: 1,
            process_start_time: 2,
            qpc_frequency: 3,
            sample_boundary: SampleBoundary::EndOfHour,
            capture_mode: CaptureMode::Full,
            identity: fixture(),
        };
        let mut current = Vec::new();
        session.encode(&mut current).unwrap();
        assert_eq!(current[28], 1);
        let decoded = SessionStart::decode(&mut Decoder::new(&current)).unwrap();
        assert_eq!(decoded.sample_boundary, SampleBoundary::EndOfHour);
        let mut unknown = current.clone();
        unknown[28] = 2;
        assert!(SessionStart::decode(&mut Decoder::new(&unknown)).is_err());
        session.sample_boundary = SampleBoundary::AfterHourlyUpdate;
        let mut bytes = Vec::new();
        session.encode(&mut bytes).unwrap();
        assert_eq!(bytes.len(), current.len());
        let mut decoder = Decoder::new(&bytes);
        let decoded = SessionStart::decode(&mut decoder).unwrap();
        decoder.finish().unwrap();
        assert_eq!(decoded, session);
        assert_eq!(decoded.sample_boundary.name(), "after_hourly_update");
        assert_eq!(SampleBoundary::EndOfHour.to_string(), "end_of_hour");
    }

    #[test]
    fn capture_mode_is_explicit_and_earlier_formats_recorded_every_table() {
        let mut session = SessionStart {
            id: 7,
            process_id: 1,
            process_start_time: 2,
            qpc_frequency: 3,
            sample_boundary: SampleBoundary::EndOfHour,
            capture_mode: CaptureMode::Map,
            identity: fixture(),
        };
        let mut current = Vec::new();
        session.encode(&mut current).unwrap();
        assert_eq!(current[29], 1);
        assert_eq!(
            SessionStart::decode(&mut Decoder::new(&current))
                .unwrap()
                .capture_mode,
            CaptureMode::Map
        );
        let mut unknown = current.clone();
        unknown[29] = 2;
        assert!(SessionStart::decode(&mut Decoder::new(&unknown)).is_err());
        session.capture_mode = CaptureMode::Full;
        for mode in CaptureMode::ALL {
            assert_eq!(CaptureMode::from_name(mode.name()), Some(mode));
            assert_eq!(CaptureMode::from_byte(mode.byte()).unwrap(), mode);
        }
        assert_eq!(CaptureMode::from_name("Map"), None);
    }

    #[test]
    fn verified_requires_both_rosters_and_identity_order() {
        let mut identity = fixture();
        let roster = identity.roster();
        identity.verification = Verification::Verified {
            launcher: roster.clone(),
            memory: roster.clone(),
        };
        let mut bytes = Vec::new();
        identity.encode(&mut bytes).unwrap();
        assert_eq!(
            Identity::decode(&mut Decoder::new(&bytes)).unwrap(),
            identity
        );

        let mut reversed = roster.clone();
        reversed.dlc.reverse();
        identity.verification = Verification::Verified {
            launcher: roster,
            memory: reversed.clone(),
        };
        assert!(identity.validate().is_err());
        identity.verification = Verification::Verified {
            launcher: reversed.clone(),
            memory: reversed,
        };
        assert!(identity.validate().is_err());

        identity.verification = Verification::Unchecked;
        bytes.clear();
        identity.encode(&mut bytes).unwrap();
        bytes.pop();
        bytes.push(1);
        encode_roster(&Roster::default(), &mut bytes).unwrap();
        encode_roster(&Roster::default(), &mut bytes).unwrap();
        assert!(Identity::decode(&mut Decoder::new(&bytes)).is_err());
    }

    #[test]
    fn unverified_retains_both_lists_and_the_reason() {
        let mut identity = fixture();
        let launcher = identity.roster();
        let mut memory = launcher.clone();
        memory.mods.reverse();
        identity.verification = Verification::Unverified {
            reason: "in-memory mod order differs from launcher".into(),
            launcher,
            memory,
        };
        let mut bytes = Vec::new();
        identity.encode(&mut bytes).unwrap();
        assert_eq!(
            Identity::decode(&mut Decoder::new(&bytes)).unwrap(),
            identity
        );
        let whole = bytes;

        let Verification::Unverified { launcher, memory, .. } = identity.verification.clone() else {
            unreachable!()
        };
        assert!(identity.mods.len() >= 2, "the case needs two mods");
        let ids: Vec<String> = identity.mods.iter().map(|layer| layer.id.clone()).collect();
        identity.verification = Verification::Partial {
            reason: "mod mounted out of order".into(),
            launcher,
            memory,
            loaded: Loaded {
                unproven: Roster { dlc: Vec::new(), mods: vec![ids[0].clone()] },
                absent: Roster { dlc: Vec::new(), mods: vec![ids[1].clone()] },
                order: Roster { dlc: Vec::new(), mods: ids.iter().filter(|id| **id != ids[1]).rev().cloned().collect() },
                shadowed: Roster { dlc: Vec::new(), mods: vec![ids[0].clone()] },
            },
        };
        identity.validate().unwrap();
        let mut bytes = Vec::new();
        identity.encode(&mut bytes).unwrap();
        assert_eq!(Identity::decode(&mut Decoder::new(&bytes)).unwrap(), identity, "what the game left out and the order it mounted in round-trip");
        assert_ne!(bytes, whole);
        let held = identity.clone();
        let held_shadow = identity.clone();
        let Verification::Partial { loaded, .. } = &mut identity.verification else { unreachable!() };
        loaded.unproven.mods = vec!["not-recorded".into()];
        assert!(identity.validate().is_err(), "an unproven layer must be one the session recorded");
        let mut identity = held.clone();
        let Verification::Partial { loaded, .. } = &mut identity.verification else { unreachable!() };
        loaded.order.mods.push(ids[1].clone());
        assert!(identity.validate().is_err(), "the game's order never names a layer it did not mount");
        let mut identity = held;
        let Verification::Partial { loaded, .. } = &mut identity.verification else { unreachable!() };
        loaded.absent.mods.push(ids[0].clone());
        assert!(identity.validate().is_err(), "a layer is either left out by the game or unproven, never both");
        let mut identity = held_shadow;
        let Verification::Partial { loaded, .. } = &mut identity.verification else { unreachable!() };
        loaded.unproven.mods.clear();
        assert!(identity.validate().is_err(), "a layer packed before it became unproven is unproven");
    }

    #[test]
    fn identifiers_refuse_paths_and_duplicates_on_write_and_read() {
        for id in [
            "",
            " ",
            ".",
            "..",
            "../mod",
            "mods/local.mod",
            "C:\\mods\\local.mod",
            "C:local.mod",
            "/tmp/local.mod",
            "\\\\host\\mod",
            "line\nbreak",
        ] {
            let mut identity = fixture();
            identity.mods[0].id = id.into();
            assert!(identity.encode(&mut Vec::new()).is_err(), "accepted {id:?}");
        }
        let mut identity = fixture();
        identity.dlc.push(identity.dlc[0].clone());
        assert!(identity.validate().is_err());

        let mut bytes = Vec::new();
        fixture().encode(&mut bytes).unwrap();
        let at = bytes.windows(9).position(|s| s == b"dlc_alpha").unwrap();
        bytes[at..at + 9].copy_from_slice(b"../escape");
        assert!(Identity::decode(&mut Decoder::new(&bytes)).is_err());
    }

    #[test]
    fn unknown_verification_tags_and_missing_required_metadata_are_refused() {
        let mut bytes = Vec::new();
        fixture().encode(&mut bytes).unwrap();
        *bytes.last_mut().unwrap() = 4;
        assert!(Identity::decode(&mut Decoder::new(&bytes)).is_err());
        let mut identity = fixture();
        identity.language.clear();
        assert!(identity.validate().is_err());
        identity = fixture();
        identity.exe_size = 0;
        assert!(identity.validate().is_err());
    }
}
