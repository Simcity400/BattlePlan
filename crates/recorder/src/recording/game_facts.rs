
use content_reader_layers::{LayerRole, content::{GatheredContent, facts}, disk_cache};
use replay_data::identity::Identity;
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

pub(super) struct GameFacts {
    cancelled: Arc<AtomicBool>,
    settled: Arc<AtomicBool>,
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
        let settled = Arc::new(AtomicBool::new(false));
        let ending = Arc::clone(&settled);
        let verdict = session.to_owned();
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
                let loaded = loaded_by_the_game(&verdict, &stopping, &ending);
                pack(&layers, withheld, loaded, &identity, &cache, &file, &stopping)
            })
            .ok();
        Self { cancelled, settled, packing, thread }
    }

    pub(super) fn packing(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.packing)
    }

    pub(super) fn finish(mut self) -> Result<String, String> {
        self.settled.store(true, Ordering::Release);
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
    let mut withheld = content.withheld.clone();
    for (index, layer) in content.layers.layers.iter().enumerate() {
        if withheld.contains_key(&index) {
            continue;
        }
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

fn loaded_by_the_game(session: &Path, cancelled: &AtomicBool, ending: &AtomicBool) -> Option<replay_data::identity::Loaded> {
    loop {
        match super::content_loaded(session) {
            Some(loaded) => return Some(loaded.unwrap_or_default()),
            None if cancelled.load(Ordering::Acquire) || ending.load(Ordering::Acquire) => return None,
            None => std::thread::sleep(std::time::Duration::from_millis(200)),
        }
    }
}

fn pack(
    layers: &content_reader_layers::ResolvedLayers,
    withheld: BTreeMap<usize, String>,
    loaded: Option<replay_data::identity::Loaded>,
    identity: &Identity,
    cache: &Path,
    file: &PathBuf,
    cancelled: &AtomicBool,
) -> Result<String, String> {
    let executable = engine_executable::executable_tables::recorded_facts();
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
    let loaded = loaded.unwrap_or_else(|| replay_data::identity::Loaded { unproven: identity.roster(), ..Default::default() });
    let gather_needs: fn(&content_reader_layers::ResolvedLayers) -> Result<Vec<u8>, String> = if heard {
        content_reader_key_names::equipment_facts::gather
    } else {
        content_reader_key_names::equipment_facts::gather_awaiting_verdict
    };
    let as_expected = heard && loaded == replay_data::identity::Loaded::default();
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
            return Ok(format!("reused packed facts ({:.1} MB)", size as f64 / 1e6));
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
        written = Some(facts::write_to(&source, identity, executable, cache, &|| {
            cancelled.load(Ordering::Acquire)
        }, gather_needs, out)?);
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
        "{} files, {:.1} MB, carried in {:.1} MB ({} of {} chunks reused)",
        stats.files,
        stats.raw_bytes as f64 / 1e6,
        stats.pack_bytes as f64 / 1e6,
        stats.cached_chunks,
        stats.chunks
    ))
}
