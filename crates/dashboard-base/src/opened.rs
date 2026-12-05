use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dashboard_core::dto::BranchMetadata;
use dataset::Facts;

use crate::Source;
use crate::products::{ContentOptions, LoadContext};

pub struct Opened {
    pub source: Arc<Source>,
    pub branch: u64,
    pub stretches: Vec<(u32, i32, i32)>,
    pub first: i32,
    pub last: i32,
    pub facts: Facts,
}

pub struct Indexed {
    pub source: Arc<Source>,
    pub metadata: dashboard_core::dto::ReplayMetadata,
    pub stretches: std::collections::BTreeMap<u64, Vec<(u32, i32, i32)>>,
}

pub fn index(path: &Path, choices: &replay::campaign::timelines::Choices) -> io::Result<Indexed> {
    let key = crate::SourceKey { source_id: "battleplan".into(), revision: dashboard_core::protocol::replay_revision(path)? };
    let source = Arc::new(Source::open_choosing(key, path.to_owned(), choices, &std::sync::atomic::AtomicBool::new(false))?);
    let metadata = source.metadata().map_err(|error| io::Error::other(format!("its histories could not be read: {error}")))?;
    let mut stretches = std::collections::BTreeMap::new();
    for branch in &metadata.branches {
        let Ok(id) = branch.id.parse::<u64>() else { continue };
        let timeline = dashboard_query::timeline::resolve(source.replay_ref(), id).map_err(|error| io::Error::other(format!("its history {id} could not be read: {error}")))?;
        stretches.insert(id, timeline.stretches.iter().map(|stretch| (stretch.run, stretch.first, stretch.last)).collect());
    }
    Ok(Indexed { source, metadata, stretches })
}

pub fn recorded(cache: &Path) -> LoadContext {
    LoadContext {
        content: Some(ContentOptions {
            options: content_reader_layers::ResolveOptions { game_dir: PathBuf::new(), user_dir: PathBuf::new(), cache_dir: cache.to_path_buf() },
            allow_unverified: false,
            presentation: Default::default(),
        }),
    }
}

pub fn chosen(branches: &[BranchMetadata], branch: Option<u64>) -> Option<&BranchMetadata> {
    let id = |b: &BranchMetadata| b.id.parse::<u64>().ok();
    match branch {
        Some(wanted) => branches.iter().find(|b| id(b) == Some(wanted)),
        None => branches.iter().min_by_key(|b| (!b.main, id(b).is_none(), id(b))),
    }
}

pub use recording_facts::WITHHELD;

pub fn unverified(source: &Source) -> Option<String> {
    let replay = source.replay_ref();
    recording_facts::unverified(&replay.identity, replay.sessions.iter().map(|session| &session.identity))
}

fn later<T>(name: &'static str, source: &Arc<Source>, load: &LoadContext, make: impl FnOnce(&Source, &LoadContext) -> T + Send + 'static) -> impl FnOnce() -> T + Send + 'static {
    let (source, content) = (Arc::clone(source), load.content.clone());
    move || source.in_scope(|| crate::stamps::span(name, || make(&source, &LoadContext { content })))
}

pub fn open(source: &Arc<Source>, branch: Option<u64>, load: &LoadContext, commands: impl FnOnce(u64, &[(u32, i32, i32)]) -> dataset::Commands) -> io::Result<Opened> {
    source.in_scope(|| {
        let metadata = source.metadata().map_err(|e| io::Error::other(e.to_string()))?;
        let chosen = chosen(&metadata.branches, branch).ok_or_else(|| io::Error::other("the recording holds no such branch"))?;
        let branch: u64 = chosen.id.parse().map_err(io::Error::other)?;
        let query = crate::stamps::span("open: branch query", || crate::queries::query(source, branch))?;
        let stretches: Vec<(u32, i32, i32)> = query.timeline.stretches.iter().map(|s| (s.run, s.first, s.last)).collect();
        drop(query);
        let first = stretches.first().map_or(chosen.first_hour, |s| s.1.min(chosen.first_hour));
        let last = stretches.last().map_or(chosen.last_hour, |s| s.2.max(chosen.last_hour));
        if first > last {
            return Err(io::Error::other("the branch holds no recorded hour"));
        }
        let withheld = crate::stamps::span("open: content check", || unverified(source));
        let facts = Facts {
            identities: Arc::new(dataset::Identities::later(later("facts: identities", source, load, move |source, load| crate::world::identities::identities(source, load, branch)))),
            groups: Arc::new(dataset::army::Groups::later(later("facts: army groups", source, load, crate::army_groups::groups))),
            names: Arc::new(match &withheld {
                Some(why) => dataset::Names::unavailable(why.as_str()),
                None => dataset::Names::later(later("facts: names", source, load, |source, load| crate::content::names(source, load.content.as_ref()))),
            }),
            definitions: Arc::new(match &withheld {
                Some(why) => dataset::definitions::Definitions::unavailable(why.as_str()),
                None => crate::stamps::span("facts: definitions", || crate::content::definitions(source, load.content.as_ref())),
            }),
            commands: Arc::new(crate::stamps::span("facts: commands", || commands(branch, &stretches))),
            tenures: Arc::new(crate::stamps::span("facts: tenures", || dataset::tenures::Tenures::read(source.replay_ref().recording(), &stretches))),
            resolved: Arc::default(),
        };
        Ok(Opened { source: Arc::clone(source), branch, stretches, first, last, facts })
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use widget_core::TextValue;

    use crate::test_fixtures::{NamedCountry, named_frame, recording_with_facts_frames};

    #[test]
    fn an_open_reads_the_recordings_index_and_reads_as_much_for_a_long_history_as_for_a_short_one() {
        let root = std::env::temp_dir().join(format!("bp-opened-index-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let visits = |hours: i32| {
            let path = root.join(format!("campaign-{hours}.battleplan"));
            crate::test_fixtures::bakeable_recording(&path, b"campaign-index", hours);
            let (indexed, reads) = replay_recording::cells::count_reads(|| super::index(&path, &Default::default()).unwrap());
            assert!(indexed.stretches.values().any(|stretches| !stretches.is_empty()), "the histories' stretches are read: {:?}", indexed.stretches);
            assert!(reads.values().all(|stats| stats.visited_ordinals <= 1 && stats.backward_seeks == 0), "opening reads at most one hour of any table: {reads:?}");
            reads.into_iter().map(|(table, stats)| (table, stats.visited_ordinals)).collect::<Vec<_>>()
        };
        assert_eq!(visits(48), visits(1_200), "a history 25 times longer reads the same table hours to open");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_recording_whose_content_is_unverified_opens_with_a_warning_and_withholds_its_names_by_name() {
        crate::test_fixtures::game::enter();
        let root = std::env::temp_dir().join(format!("bp-opened-unverified-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let names = ("localisation/english/zz_l_english.yml", "\u{feff}l_english:\n ZZA:0 \"Zedland\"\n zz_foot:0 \"Striders\"\n");
        let units = ("common/units/zz_walkers.txt", "sub_units = {\n\tzz_walkers = {\n\t\tgroup = zz_foot\n\t}\n}\n");
        let zza = NamedCountry { slot: 7, id: 701, tag: "ZZA", name_tag: "", colour: [0.25, 0.5, 0.75], group: "zeal", military: 5 };
        for verified in [true, false] {
            let folder = root.join(if verified { "verified" } else { "unverified" });
            std::fs::create_dir_all(&folder).unwrap();
            let frames = (100..=110).map(|hour| named_frame(hour, &[zza])).collect();
            let (path, _) = recording_with_facts_frames(&folder, &[names, units], frames, verified);
            let key = crate::SourceKey { source_id: "opened".into(), revision: path.display().to_string() };
            let source = Arc::new(crate::Source::open_choosing(key, path, &Default::default(), &AtomicBool::new(false)).unwrap());
            let opened = super::open(&source, None, &super::recorded(&folder.join("content")), |_, _| dataset::Commands::default()).expect("a recording opens whether or not its content was verified");
            let identity = opened.facts.identities.at("ZZA", 105);
            let replay = source.replay_ref();
            let at = replay.fact_packs.len() - 1;
            let mut pack = vec![0; usize::try_from(replay.fact_packs[at].stored).unwrap()];
            replay.read_facts(at, 0, &mut pack).unwrap();
            let withheld = super::unverified(&source);
            let from_pack = recording_facts::facts(Some((recording_facts::SESSION_FACTS_FORMAT, Arc::new(pack))), Some(&replay.identity), withheld.as_deref());
            let digest = |names: &dataset::Names| {
                let mut hash = blake3::Hasher::new();
                names.digest(&mut hash);
                hash.finalize()
            };
            assert_eq!(digest(&from_pack.names), digest(&opened.facts.names), "the pack's names are today's, every key in the recorded language");
            assert_eq!(from_pack.names.get("ZZA"), opened.facts.names.get("ZZA"));
            assert_eq!(*from_pack.groups, *opened.facts.groups, "the pack's unit groups are today's");
            match super::unverified(&source) {
                None => {
                    assert!(verified, "an unverified recording is warned about");
                    assert_eq!(opened.facts.names.get("ZZA"), Ok(Some("Zedland".to_owned())));
                    assert!(matches!(&identity.name, TextValue::Known(text) if text.as_str() == "Zedland"), "{:?}", identity.name);
                }
                Some(warning) => {
                    assert!(!verified, "a verified recording is not warned about: {warning}");
                    assert!(warning.starts_with(super::WITHHELD), "{warning}");
                    assert!(opened.facts.names.get("ZZA").is_err_and(|why| why.contains(super::WITHHELD)), "names are withheld by name");
                    assert!(!matches!(identity.name, TextValue::Known(_)), "a country's recorded name is withheld, with its reason: {:?}", identity.name);
                    assert_ne!(identity.paint, widget_core::model::Paint::Role(scene_style::ColourRole::Missing), "the recorded colour does not depend on the content and is still shown");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
