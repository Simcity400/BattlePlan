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
