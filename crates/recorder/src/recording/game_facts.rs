
use content_reader_layers::{LayerRole, content::{GatheredContent, facts}, disk_cache};
use replay_data::identity::Identity;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

pub(super) struct GameFacts {
    cancelled: Arc<AtomicBool>,
    packing: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<String, String>>>,
}

struct Packed(Arc<AtomicBool>);

impl Drop for Packed {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl GameFacts {
    pub(super) fn start(
        content: &GatheredContent,
        identity: &Identity,
        session: &Path,
        cache: &Path,
    ) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&cancelled);
        let packing = Arc::new(AtomicBool::new(true));
        let packed = Packed(Arc::clone(&packing));
        let layers = content.layers.clone();
        let withheld = changed_layers(content, identity);
        let identity = identity.clone();
        let file = session.join(replay::campaign::SESSION_FACTS_FILE);
        let cache = cache.to_owned();
        let thread = std::thread::Builder::new()
            .name("game facts".into())
            .spawn(move || {
                let _ = job_priority::worker(true);
                let _packed = packed;
                if packed_already(&file, &identity) {
                    return Ok("kept as the session packed them".to_owned());
                }
                let withheld = withheld?;
                pack(&layers, withheld, &identity, &cache, &file, &stopping)
            })
            .ok();
        Self { cancelled, packing, thread }
    }

    pub(super) fn packing(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.packing)
    }

    pub(super) fn finish(mut self) -> Result<String, String> {
        match self.thread.take() {
            Some(thread) => thread
                .join()
                .unwrap_or_else(|_| Err("the game facts worker panicked".to_owned())),
            None => Err("the game facts worker could not start".to_owned()),
        }
    }
}

impl Drop for GameFacts {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.cancelled.store(true, Ordering::Release);
            let _ = thread.join();
        }
    }
}

fn packed_already(file: &Path, identity: &Identity) -> bool {
    std::fs::File::open(file)
        .ok()
        .and_then(|mut file| replay::campaign::session_facts_place(&mut file, identity).ok())
        .flatten()
        .is_some()
}

fn changed_layers(
    content: &GatheredContent,
    identity: &Identity,
) -> Result<BTreeMap<usize, String>, String> {
    if content.language != identity.language {
        return Err(format!(
            "the game's language is {} now, and the session recorded {}",
            content.language, identity.language
        ));
    }
    if !content
        .dlc
        .iter()
        .map(|dlc| &dlc.id)
        .eq(identity.dlc.iter().map(|dlc| &dlc.id))
    {
        return Err("the DLC installed now are not those the session recorded".to_owned());
    }
    if !content
        .mods
        .iter()
        .map(|layer| &layer.id)
        .eq(identity.mods.iter().map(|layer| &layer.id))
    {
        return Err("the mods enabled now are not those the session recorded".to_owned());
    }
    let changed = |kind: &str, id: &str, now: [u8; 32], then: [u8; 32]| {
        (now != then).then(|| format!("{kind} {id} changed since the session began"))
    };
    let mut withheld = BTreeMap::new();
    for (index, layer) in content.layers.layers.iter().enumerate() {
        let why = match layer.role {
            LayerRole::Dlc => content
                .dlc
                .iter()
                .zip(&identity.dlc)
                .find(|(now, _)| now.id == layer.id)
                .and_then(|(now, then)| changed("DLC", &now.id, now.hash, then.hash)),
            LayerRole::Mod => content
                .mods
                .iter()
                .zip(&identity.mods)
                .find(|(now, _)| now.id == layer.id)
                .and_then(|(now, then)| changed("Mod", &now.id, now.hash, then.hash)),
            LayerRole::Vanilla | LayerRole::Builtin | LayerRole::AboveMods => {
                (content.vanilla_hash != identity.vanilla_hash)
                    .then(|| "the base game changed since the session began".to_owned())
            }
            LayerRole::UserDirectory | LayerRole::Visual => None,
        };
        if let Some(why) = why {
            withheld.insert(index, why);
        }
    }
    Ok(withheld)
}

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

fn pack(
    layers: &content_reader_layers::ResolvedLayers,
    withheld: BTreeMap<usize, String>,
    identity: &Identity,
    cache: &Path,
    file: &PathBuf,
    cancelled: &AtomicBool,
) -> Result<String, String> {
    let executable = engine_executable::executable_tables::recorded_facts();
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
