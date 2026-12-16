use content_reader_layers::{content::facts, disk_cache};
use replay_data::identity::Identity;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const FACTS_CACHE_VERSION: u32 = 3;

fn facts_cache_path(
    cache: &Path,
    identity: &Identity,
    executable: &Result<Vec<u8>, String>,
) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    FACTS_CACHE_VERSION.hash(&mut hasher);
    replay::campaign::live::SESSION_FACTS_FORMAT.hash(&mut hasher);
    identity.vanilla_hash.hash(&mut hasher);
    identity.language.hash(&mut hasher);
    for dlc in &identity.dlc {
        dlc.id.hash(&mut hasher);
        dlc.hash.hash(&mut hasher);
    }
    for m in &identity.mods {
        m.id.hash(&mut hasher);
        m.hash.hash(&mut hasher);
    }
    executable.hash(&mut hasher);
    cache.join(format!("session-facts-{:016x}.bin", hasher.finish()))
}

pub fn pack(
    layers: &content_reader_layers::ResolvedLayers,
    withheld: BTreeMap<usize, String>,
    identity: &Identity,
    cache: &Path,
    file: &Path,
    executable: Result<Vec<u8>, String>,
    cancelled: &AtomicBool,
) -> Result<String, String> {
    let cached = facts_cache_path(cache, identity, &executable);
    let key = disk_cache::Digest(layers.context_digest());
    let staged = file.with_extension("bin.tmp");
    let publish = |bytes: &[u8]| {
        std::fs::write(&staged, bytes).and_then(|()| std::fs::rename(&staged, file))
    };
    if withheld.is_empty()
        && let Some(size) = disk_cache::read_verified_with(&cached, FACTS_CACHE_VERSION, key, |bytes| {
            replay::campaign::session_facts_for(bytes, identity)?;
            publish(bytes).ok()?;
            Some(bytes.len())
        })
    {
        return Ok(format!("reused packed facts ({:.1} MB)", size as f64 / 1e6));
    }
    let source = facts::Source { layers, withheld };
    let (pack, stats) = facts::write(&source, identity, executable, cache, &|| {
        cancelled.load(Ordering::Acquire)
    }, content_reader_key_names::equipment_facts::gather)
    .map_err(|error| error.to_string())?;
    let bytes =
        replay::campaign::encode_session_facts(identity, &pack).map_err(|e| e.to_string())?;
    drop(pack);
    publish(&bytes).map_err(|error| format!("{}: {error}", file.display()))?;
    if source.withheld.is_empty() && stats.withheld_layers == 0 {
        let _ = disk_cache::write_verified(&cached, FACTS_CACHE_VERSION, key, &bytes);
    }
    drop(bytes);
    engine_allocation::collect();
    Ok(format!(
        "{} files, {:.1} MB, carried in {:.1} MB ({} of {} chunks reused)",
        stats.files,
        stats.raw_bytes as f64 / 1e6,
        stats.pack_bytes as f64 / 1e6,
        stats.cached_chunks,
        stats.chunks
    ))
}
