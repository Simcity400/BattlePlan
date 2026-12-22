use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use app_state::speeds::{LEVELS, MapLevels};
use dataset::Identities;
use dataset::tenures::Tenures;
use recording_format::Codec;
use recording_format::codec::Compression;
use widget_data::model::{CodecError, Reader, Writer};

const MAGIC: &[u8; 8] = b"BPHDR001";
const VERSION: u32 = 1;

pub(crate) struct CachedBranchHeader {
    pub(crate) map_levels: MapLevels,
    pub(crate) game_start: Option<i32>,
    pub(crate) tenures: Tenures,
    pub(crate) identities: Identities,
    pub(crate) without_states: BTreeMap<u32, Vec<(i32, i32)>>,
}

pub(crate) fn key_digest(
    primary_root: [u8; 16],
    branch: u64,
    choices: &recording::Choices,
    language: &str,
    withheld: Option<&str>,
    has_session_facts: bool,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MAGIC);
    hasher.update(&VERSION.to_le_bytes());
    hasher.update(&primary_root);
    hasher.update(&branch.to_le_bytes());
    hasher.update(&(choices.parents.len() as u64).to_le_bytes());
    for (child, parent) in &choices.parents {
        hasher.update(&child.0.to_le_bytes());
        match parent {
            Some(candidate) => {
                hasher.update(&[1]);
                hasher.update(&candidate.run.0.to_le_bytes());
            }
            None => {
                hasher.update(&[0]);
            }
        }
    }
    hasher.update(&(language.len() as u64).to_le_bytes());
    hasher.update(language.as_bytes());
    match withheld {
        Some(why) => {
            hasher.update(&[1]);
            hasher.update(&(why.len() as u64).to_le_bytes());
            hasher.update(why.as_bytes());
        }
        None => {
            hasher.update(&[0]);
        }
    }
    hasher.update(&[u8::from(has_session_facts)]);
    *hasher.finalize().as_bytes()
}

fn cache_path(dir: &Path, branch: u64, key: &[u8; 32]) -> PathBuf {
    let hex: String = key[..8].iter().map(|byte| format!("{byte:02x}")).collect();
    dir.join(format!("header-{branch}-{hex}.bin"))
}

fn encode(key: &[u8; 32], header: &CachedBranchHeader) -> Vec<u8> {
    let mut w = Writer::default();
    w.bytes.extend_from_slice(key);
    match &header.map_levels {
        MapLevels::Unread => w.u8(0),
        MapLevels::Read(levels) => {
            w.u8(1);
            for &level in levels {
                w.bytes.extend_from_slice(&level.to_le_bytes());
            }
        }
        MapLevels::Missing(why) => {
            w.u8(2);
            w.str(why);
        }
    }
    w.opt(&header.game_start, |w, &start| w.i64(i64::from(start)));
    header.tenures.encode(&mut w);
    header.identities.encode(&mut w);
    w.usize(header.without_states.len());
    for (&slot, spans) in &header.without_states {
        w.u64(u64::from(slot));
        w.usize(spans.len());
        for &(first, last) in spans {
            w.i64(i64::from(first));
            w.i64(i64::from(last));
        }
    }
    let raw_len = w.bytes.len() as u32;
    let (codec, payload) = Codec::Lz4.compress(w.bytes);
    let mut out = Vec::with_capacity(MAGIC.len() + 5 + payload.len());
    out.extend_from_slice(MAGIC);
    out.push(codec.tag());
    out.extend_from_slice(&raw_len.to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

fn decode(expected_key: &[u8; 32], bytes: &[u8]) -> Result<CachedBranchHeader, CodecError> {
    if bytes.len() < MAGIC.len() + 5 || &bytes[..MAGIC.len()] != MAGIC {
        return Err(CodecError::BadTag(0));
    }
    let codec = Codec::from_tag(bytes[MAGIC.len()]).map_err(|_| CodecError::BadTag(bytes[MAGIC.len()]))?;
    let raw_len = u32::from_le_bytes(bytes[MAGIC.len() + 1..MAGIC.len() + 5].try_into().map_err(|_| CodecError::BadNumber)?) as usize;
    let mut raw = Vec::new();
    codec.decompress_into(&bytes[MAGIC.len() + 5..], raw_len, &mut raw).map_err(|_| CodecError::BadTag(0))?;
    let mut r = Reader::new(&raw);
    let held_key = r.raw(32)?;
    if held_key != expected_key {
        return Err(CodecError::BadTag(0));
    }
    let map_levels = match r.u8()? {
        0 => MapLevels::Unread,
        1 => {
            let mut levels = [0.0f64; LEVELS];
            for slot in &mut levels {
                let raw_f = r.raw(8)?;
                *slot = f64::from_le_bytes(raw_f.try_into().map_err(|_| CodecError::BadNumber)?);
            }
            MapLevels::Read(levels)
        }
        2 => MapLevels::Missing(r.str()?.to_string()),
        tag => return Err(CodecError::BadTag(tag)),
    };
    let game_start = r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?;
    let tenures = Tenures::decode(&mut r)?;
    let identities = Identities::decode(&mut r)?;
    let without_len = r.usize()?;
    let mut without_states = BTreeMap::new();
    for _ in 0..without_len {
        let slot = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
        let spans_len = r.usize()?;
        let mut spans = Vec::with_capacity(spans_len);
        for _ in 0..spans_len {
            let first = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
            let last = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
            spans.push((first, last));
        }
        without_states.insert(slot, spans);
    }
    if !r.is_done() {
        return Err(CodecError::BadTag(0));
    }
    Ok(CachedBranchHeader { map_levels, game_start, tenures, identities, without_states })
}

pub(crate) fn load(dir: &Path, branch: u64, key: &[u8; 32]) -> Option<CachedBranchHeader> {
    let bytes = std::fs::read(cache_path(dir, branch, key)).ok()?;
    decode(key, &bytes).ok()
}

pub(crate) fn save(dir: &Path, branch: u64, key: &[u8; 32], header: &CachedBranchHeader) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let final_path = cache_path(dir, branch, key);
    let tmp_path = final_path.with_extension(format!("tmp.{}", std::process::id()));
    let encoded = encode(key, header);
    if std::fs::write(&tmp_path, encoded).is_ok() && std::fs::rename(&tmp_path, &final_path).is_err() {
        let _ = std::fs::remove_file(&final_path);
        if std::fs::rename(&tmp_path, &final_path).is_err() {
            let _ = std::fs::remove_file(&tmp_path);
        }
    }
}

pub(crate) fn clear_dir(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("header-") && name.ends_with(".bin") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
