
use content_reader_layers::{LayerRole, content::GatheredContent};
use replay_data::identity::Identity;
use std::{
    collections::BTreeMap,
    path::Path,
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
                recorder_replay::game_facts::pack(
                    &layers, withheld, loaded, &identity, &cache, &file,
                    engine_executable::executable_tables::recorded_facts(),
                )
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

fn loaded_by_the_game(session: &Path, cancelled: &AtomicBool, ending: &AtomicBool) -> Option<replay_data::identity::Loaded> {
    loop {
        match super::content_loaded(session) {
            Some(loaded) => return Some(loaded.unwrap_or_default()),
            None if cancelled.load(Ordering::Acquire) || ending.load(Ordering::Acquire) => return None,
            None => std::thread::sleep(std::time::Duration::from_millis(200)),
        }
    }
}
