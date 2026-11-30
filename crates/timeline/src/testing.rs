use crate::{CacheKey, Codec, CodecError, ViewKey};
use std::path::PathBuf;

pub(crate) struct Raw;

impl Codec for Raw {
    type State = Vec<u8>;

    fn encode_full(&mut self, state: &Vec<u8>, out: &mut Vec<u8>) {
        out.extend_from_slice(state);
    }

    fn decode_full(&mut self, bytes: &[u8]) -> Result<Vec<u8>, CodecError> {
        Ok(bytes.to_vec())
    }

    fn encode_delta(&mut self, _: &Vec<u8>, new: &Vec<u8>, out: &mut Vec<u8>) {
        out.extend_from_slice(new);
    }

    fn apply_delta(&mut self, state: &mut Vec<u8>, delta: &[u8]) -> Result<(), CodecError> {
        state.clear();
        state.extend_from_slice(delta);
        Ok(())
    }
}

pub(crate) struct Int;

impl Codec for Int {
    type State = i64;

    fn encode_full(&mut self, state: &i64, out: &mut Vec<u8>) {
        out.extend_from_slice(&state.to_le_bytes());
    }

    fn decode_full(&mut self, bytes: &[u8]) -> Result<i64, CodecError> {
        Ok(i64::from_le_bytes(bytes.try_into().map_err(|_| CodecError("integer state"))?))
    }

    fn encode_delta(&mut self, base: &i64, new: &i64, out: &mut Vec<u8>) {
        match new - base {
            1 => {}
            change @ -2..=2 => out.push(change as i8 as u8),
            change => {
                out.extend_from_slice(&change.to_le_bytes());
                out.resize(out.len() + 1024 - 8, 0);
            }
        }
    }

    fn apply_delta(&mut self, state: &mut i64, delta: &[u8]) -> Result<(), CodecError> {
        *state += match delta.len() {
            0 => 1,
            1 => i64::from(delta[0] as i8),
            1024 => i64::from_le_bytes(delta[..8].try_into().expect("eight bytes")),
            _ => return Err(CodecError("integer delta")),
        };
        Ok(())
    }

    fn reapply(&mut self, state: &mut i64, base: &i64, previous: Option<&[u8]>, delta: &[u8]) -> Result<(), CodecError> {
        if previous == Some(delta) {
            return Ok(());
        }
        *state = *base;
        self.apply_delta(state, delta)
    }
}

pub(crate) struct Dir(pub PathBuf);

impl Dir {
    pub(crate) fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join("timeline-tests").join(format!("unit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch directory");
        Self(dir)
    }

    pub(crate) fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn key() -> CacheKey {
    CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("unit"), 1)
}
