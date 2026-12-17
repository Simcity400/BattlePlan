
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

const FACTS_CACHE_VERSION: u32 = 4;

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
    let _ = cancelled;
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

#[cfg(test)]
mod tests {
    use super::*;
    use content_reader_layers::{GatherOptions, gather};
    use std::{fs, sync::Arc};

    fn mod_stack(root: &Path) -> GatherOptions {
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("game/hoi4.exe", "synthetic executable");
        write("game/common/ideas/base.txt", "ideas = { base = {} }");
        fs::create_dir_all(root.join("game/dlc")).unwrap();
        write("user/settings.txt", "language=l_english");
        write(
            "user/dlc_load.json",
            r#"{"enabled_mods":["mod/changed.mod"],"disabled_dlcs":[]}"#,
        );
        write("user/mod/changed.mod", r#"name="Changed" path="changed""#);
        write(
            "user/changed/common/ideas/mod.txt",
            "ideas = { first = {} }",
        );
        let cache = root.join("private cache");
        let parsed = super::super::parse_options("record", vec!["--cache-dir".into(), cache.clone().into()]).unwrap();
        let user = root.join("user");
        let capture = super::super::cli_capture(&parsed, &user);
        assert_eq!(capture.cache, cache);
        GatherOptions {
            game_dir: root.join("game"),
            user_dir: capture.user.to_owned(),
            cache_dir: capture.cache.to_owned(),
            dlc_order: None,
        }
    }

    fn new_session(options: &GatherOptions, name: &str) -> (Vec<u8>, String) {
        let content = gather(options).unwrap();
        let identity = content.identity("build".into(), [1; 32], 20, "test".into(), [2; 32]).unwrap();
        let session = options.cache_dir.join(name);
        fs::create_dir_all(&session).unwrap();
        fs::write(session.join("content.json"), serde_json::json!({ "verification": { "state": "verified" } }).to_string()).unwrap();
        let report = GameFacts::start(&content, &identity, &session, &options.cache_dir).finish().unwrap();
        let bytes = fs::read(session.join(replay::campaign::SESSION_FACTS_FILE)).unwrap();
        let pack = replay::campaign::session_facts_for(&bytes, &identity).unwrap().to_vec();
        (pack, report)
    }

    #[test]
    fn recorder_oracle_session_facts_without_the_collectors_verdict_serve_any_verdict() {
        use content_reader_layers::content::{ResolveOptions, facts::Pack, playback};
        let root = crate::test_support::allocation_test_directory("recorder-oracle-session-no-verdict");
        let options = mod_stack(&root);
        fs::write(options.user_dir.join("changed/common/ideas/base.txt"), "ideas = { changed = {} }").unwrap();
        let content = gather(&options).unwrap();
        let mut identity = content.identity("build".into(), [1; 32], 20, "test".into(), [2; 32]).unwrap();
        let session = root.join("unheard");
        fs::create_dir_all(&session).unwrap();
        let report = GameFacts::start(&content, &identity, &session, &options.cache_dir).finish().unwrap();
        assert!(!report.starts_with("reused packed facts"), "{report}");
        let bytes = fs::read(session.join(replay::campaign::SESSION_FACTS_FILE)).unwrap();
        let bytes = replay::campaign::session_facts_for(&bytes, &identity).unwrap().to_vec();
        let length = bytes.len() as u64;
        let pack = Arc::new(Pack::open(Arc::new(bytes), 0, length).unwrap());
        assert!(pack.is_install_backed());
        assert!(report.contains("0 game files embedded"), "{report}");
        identity.verification = replay_data::identity::Verification::Partial {
            reason: "the game did not load the mod".into(),
            launcher: identity.roster(),
            memory: identity.roster(),
            loaded: replay_data::identity::Loaded { absent: identity.roster(), ..Default::default() },
        };
        let missing = ResolveOptions { game_dir: root.join("no game"), user_dir: root.join("no user"), cache_dir: options.cache_dir.clone() };
        let missing_played = playback(&identity, Ok(Arc::clone(&pack)), &missing).unwrap();
        let why = missing_played.layers.read("common/ideas/base.txt").unwrap_err().to_string();
        assert!(why.contains("not installed"), "a missing install refuses cleanly by name: {why}");
        let resolve = ResolveOptions { game_dir: options.game_dir, user_dir: options.user_dir, cache_dir: options.cache_dir };
        let played = playback(&identity, Ok(pack), &resolve).unwrap();
        assert_eq!(played.layers.read("common/ideas/base.txt").unwrap(), b"ideas = { base = {} }", "an install-backed pack honors the collector's verdict and skips an absent mod's overrides");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recorder_oracle_session_rebuilds_a_damaged_facts_cache() {
        let root = crate::test_support::allocation_test_directory("recorder-oracle-session-facts");
        let options = mod_stack(&root);
        let (original, _) = new_session(&options, "first");
        let (reused, report) = new_session(&options, "intact");
        assert!(report.starts_with("reused packed facts"), "{report}");
        assert_eq!(reused, original);
        let cached = fs::read_dir(&options.cache_dir).unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.file_name().unwrap().to_string_lossy().starts_with("session-facts-"))
            .unwrap();
        let mut bytes = fs::read(&cached).unwrap();
        fs::write(&cached, &bytes[..bytes.len() - 1]).unwrap();
        assert_eq!(new_session(&options, "truncated").0, original);
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&cached, bytes).unwrap();
        assert_eq!(new_session(&options, "corrupt").0, original);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recorder_oracle_session_facts_follow_a_mod_repacked_as_an_archive() {
        let root = crate::test_support::allocation_test_directory("recorder-oracle-session-archive");
        let options = mod_stack(&root);
        new_session(&options, "folder");
        let zip = content_reader_layers::content::fixtures::raw_zip(&[
            (b"common/ideas/mod.txt", 0, b"ideas = { first = {} }"),
        ]);
        fs::write(options.user_dir.join("changed.zip"), zip).unwrap();
        fs::write(options.user_dir.join("mod/changed.mod"), r#"name="Changed" archive="changed.zip""#).unwrap();
        let (bytes, _) = new_session(&options, "archive");
        let length = bytes.len() as u64;
        let pack = facts::Pack::open(Arc::new(bytes), 0, length).unwrap();
        assert!(pack.layers.iter().find(|layer| layer.role == LayerRole::Mod).unwrap().archive);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recorder_oracle_session_records_a_mod_it_cannot_prove_as_withheld_by_name() {
        let root = crate::test_support::allocation_test_directory("recorder-oracle-unprovable-mod");
        let options = mod_stack(&root);
        fs::write(
            options.user_dir.join("dlc_load.json"),
            r#"{"enabled_mods":["mod/changed.mod","mod/split.mod","mod/tangled.mod"],"disabled_dlcs":[]}"#,
        )
        .unwrap();
        fs::write(options.user_dir.join("mod/split.mod"), r#"name="Split" path="split" archive="split.zip""#).unwrap();
        fs::write(options.user_dir.join("mod/tangled.mod"), r#"name="Tangled" path="tangled" dependencies={ x = y }"#).unwrap();
        fs::create_dir_all(options.user_dir.join("tangled/common")).unwrap();
        fs::write(options.user_dir.join("tangled/common/tangled.txt"), "tangled").unwrap();
        fs::create_dir_all(options.user_dir.join("split/common")).unwrap();
        fs::write(options.user_dir.join("split/common/split.txt"), "split").unwrap();
        let content = gather(&options).unwrap();
        let demand = super::super::scripted_map_capture(&content).expect("a withheld mod does not stop the capture");
        assert_eq!(demand["all_controllers"], true, "{demand}");
        let (pack, _) = new_session(&options, "unprovable");
        let length = pack.len() as u64;
        let pack = facts::Pack::open(Arc::new(pack), 0, length).unwrap();
        let mods: Vec<_> = pack.layers.iter().filter(|layer| layer.role == LayerRole::Mod).collect();
        assert_eq!(mods.iter().map(|layer| layer.id.as_str()).collect::<Vec<_>>(), ["changed.mod", "split.mod", "tangled.mod"]);
        assert_eq!(mods[0].withheld(), None, "the provable mod keeps its facts");
        assert_eq!(mods[2].withheld(), None, "a readable mod whose descriptor the game may read otherwise keeps its facts");
        assert!(
            content.order_notes.iter().any(|note| note.layers.as_ref().is_some_and(|layers| layers.mods == ["tangled.mod"])),
            "the collector is told the mod's handling is unproven: {:?}",
            content.order_notes
        );
        let reason = mods[1].withheld().expect("the unprovable mod is withheld by name");
        assert!(reason.contains("Mod mod/split.mod") && reason.contains("exactly one of path or archive"), "{reason}");
        assert!(!reason.contains(&*root.to_string_lossy()), "a recording names no machine path: {reason}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recorder_oracle_names_no_text_from_a_mod_the_game_did_not_prove() {
        let root = crate::test_support::allocation_test_directory("recorder-oracle-unproven-naming");
        let options = mod_stack(&root);
        fs::create_dir_all(options.user_dir.join("changed/localisation/english")).unwrap();
        fs::write(
            options.user_dir.join("changed/localisation/english/changed_l_english.yml"),
            "\u{feff}l_english:\n GER:0 \"Changed Germany\"\n",
        )
        .unwrap();
        let content = gather(&options).unwrap();
        let session = root.join("session");
        fs::create_dir_all(&session).unwrap();
        let named = |state: serde_json::Value| {
            fs::write(session.join("content.json"), serde_json::json!({ "verification": state }).to_string()).unwrap();
            let layers = super::super::naming_layers(&content.layers, &session, || false).unwrap();
            content_reader_localisation::localisation::read(&layers, "english").unwrap()
        };
        let unknown = super::super::naming_layers(&content.layers, &session, || false).err().unwrap_or_default();
        assert!(unknown.contains("named by tag"), "with no verdict yet, no text names a recording: {unknown}");
        assert_eq!(named(serde_json::json!({ "state": "verified" })).get("GER"), Some("Changed Germany"));
        let partial = named(serde_json::json!({ "state": "partial", "reason": "mod changed.mod was not mounted", "unproven_dlc": [], "unproven_mods": ["changed.mod"] }));
        assert_eq!(partial.get("GER"), Some(content_reader_localisation::localisation::WITHHELD_TEXT), "a recording is never named from a mod the game did not prove it loaded");
        assert!(partial.refused.iter().any(|note| note.contains("Changed")), "{:?}", partial.refused);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_take_over_withholds_a_changed_mod_and_keeps_facts_already_packed() {
        let root = crate::test_support::allocation_test_directory("take-over-changed-mod-facts");
        let options = mod_stack(&root);
        let began = gather(&options).unwrap();
        let identity = began
            .identity("build".into(), [1; 32], 20, "test".into(), [2; 32])
            .unwrap();
        fs::write(
            root.join("user/changed/common/ideas/mod.txt"),
            "ideas = { second = {} }",
        ).unwrap();
        let now = gather(&options).unwrap();
        let session = root.join("session");
        fs::create_dir_all(&session).unwrap();
        let file = session.join(replay::campaign::SESSION_FACTS_FILE);
        GameFacts::start(&now, &identity, &session, &options.cache_dir)
            .finish()
            .unwrap();
        let packed = fs::read(&file).unwrap();
        let pack = replay::campaign::session_facts_for(&packed, &identity).unwrap();
        let pack = facts::Pack::open(Arc::new(pack.to_vec()), 0, pack.len() as u64).unwrap();
        let layer = |role| pack.layers.iter().find(|layer| layer.role == role).unwrap();
        assert_eq!(layer(LayerRole::Vanilla).withheld(), None);
        let changed = layer(LayerRole::Mod);
        let reason = changed
            .withheld()
            .expect("the changed mod's facts were carried");
        assert!(reason.contains("changed since"), "{reason}");
        GameFacts::start(&began, &identity, &session, &options.cache_dir)
            .finish()
            .unwrap();
        assert_eq!(fs::read(&file).unwrap(), packed);
        fs::remove_dir_all(root).unwrap();
    }
}
