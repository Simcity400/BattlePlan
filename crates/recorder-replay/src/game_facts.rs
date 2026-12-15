use content_reader_layers::{content::facts, disk_cache};
use replay_data::identity::{Identity, Loaded};
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
};

const FACTS_CACHE_VERSION: u32 = 4;

fn facts_cache_path(
    cache: &Path,
    identity: &Identity,
    executable: &Result<Vec<u8>, String>,
) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    FACTS_CACHE_VERSION.hash(&mut hasher);
    replay::campaign::file::SESSION_FACTS_FORMAT.hash(&mut hasher);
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
    loaded: Option<Loaded>,
    identity: &Identity,
    cache: &Path,
    file: &Path,
    executable: Result<Vec<u8>, String>,
) -> Result<String, String> {
    let cached = facts_cache_path(cache, identity, &executable);
    let key = disk_cache::Digest(layers.context_digest());
    let staged = file.with_extension("bin.tmp");
    let stage = |fill: &mut dyn FnMut(&mut dyn Write) -> std::io::Result<bool>| -> std::io::Result<bool> {
        let mut out = std::io::BufWriter::new(std::fs::File::create(&staged)?);
        let kept = fill(&mut out)?;
        drop(out.into_inner().map_err(std::io::IntoInnerError::into_error)?);
        if !kept {
            let _ = std::fs::remove_file(&staged);
        }
        Ok(kept)
    };
    let publish = || std::fs::rename(&staged, file);
    let heard = loaded.is_some();
    let loaded = loaded.unwrap_or_else(|| Loaded { unproven: identity.roster(), ..Default::default() });
    let as_expected = heard && loaded == Loaded::default();
    if withheld.is_empty()
        && as_expected
        && let Ok(true) = stage(&mut |out| {
            Ok(disk_cache::copy_verified(&cached, FACTS_CACHE_VERSION, key, out).ok().flatten().is_some())
        })
    {
        let held = std::fs::File::open(&staged)
            .ok()
            .and_then(|mut held| replay::campaign::session_facts_place(&mut held, identity).ok())
            .flatten();
        if held.is_some() && publish().is_ok() {
            let size = std::fs::metadata(file).map_or(0, |metadata| metadata.len());
            return Ok(format!("reused packed facts ({:.1} KB)", size as f64 / 1e3));
        }
        let _ = std::fs::remove_file(&staged);
    }
    let source = facts::Source { layers, withheld, loaded };
    let head = replay::campaign::session_facts_head(identity).map_err(|e| e.to_string())?;
    let mut executable = Some(executable);
    let mut written = None;
    stage(&mut |out| {
        out.write_all(&head)?;
        let executable = executable.take().unwrap_or_else(|| Err("the executable's tables were already packed".to_owned()));
        written = Some(facts::write_manifest_only_to(
            &source,
            identity,
            executable,
            content_reader_key_names::equipment_facts::AWAITING_VERDICT,
            out,
        )?);
        Ok(true)
    })
    .and_then(|_| publish())
    .map_err(|error| {
        let _ = std::fs::remove_file(&staged);
        format!("{}: {error}", file.display())
    })?;
    let stats = written.ok_or("the game facts were not written")?;
    if source.withheld.is_empty() && as_expected && stats.withheld_layers == 0 {
        let _ = disk_cache::write_verified_file(&cached, FACTS_CACHE_VERSION, key, file);
    }
    engine_allocation::collect();
    Ok(format!(
        "install-backed manifest ({:.1} KB, {} game files embedded)",
        stats.pack_bytes as f64 / 1e3,
        stats.files,
    ))
}
