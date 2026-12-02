use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use dashboard_base::test_fixtures::{NamedCountry, named_frame, recording_with_facts_frames};
use timeline::{Cache, Span};

use crate::{Done, Ended, Plan};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Campaign {
    _root: Dir,
    opened: crate::Opened,
    cache: Cache,
}

fn campaign(name: &str) -> Campaign {
    campaign_over(name, 100..148)
}

fn campaign_over(name: &str, hours: std::ops::Range<i32>) -> Campaign {
    dashboard_base::test_fixtures::game::enter();
    let root = Dir(std::env::temp_dir().join(format!("bake-present-{name}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let country = |hour: i32| NamedCountry { slot: 7, id: 701, tag: "ZZA", name_tag: "", colour: [0.25, 0.5, 0.75], group: "zeal", military: i64::from(hour % 5) };
    let frames = hours.map(|hour| named_frame(hour, &[country(hour)])).collect();
    let names = ("localisation/english/zz_l_english.yml", "\u{feff}l_english:\n ZZA:0 \"Zedland\"\n");
    let (path, _) = recording_with_facts_frames(&root.0, &[names], frames, true);
    let opened = crate::open_with(&path, &crate::Inputs { content_cache: root.0.join("bake-content"), ..crate::Inputs::default() }).unwrap();
    let cache = Cache::new(root.0.join("cache"), u64::MAX).unwrap();
    Campaign { _root: root, opened, cache }
}

fn countries() -> dataset::Instance {
    dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults())
}

fn holders() -> dataset::Instance {
    dataset::holders::HOLDERS.instance(dataset::holders::HOLDERS.defaults())
}

fn plan() -> Plan {
    let army = &dataset::army::DATASET;
    let factories = &dataset::factories::DATASET;
    let world = native_world::DATASETS[0].descriptor();
    let mut registered = core_chains();
    registered.push(native_world::DATASETS[0]);
    let instances = vec![
        army.descriptor.instance(army.descriptor.defaults()),
        army.descriptor.instance(army.descriptor.params([("count", "host")]).unwrap()),
        factories.descriptor.instance(factories.descriptor.defaults()),
        world.instance(world.defaults()),
        countries(),
        holders(),
    ];
    Plan { instances, from: None, through: None, workers: 1, registered }
}

struct Run {
    ended: Ended,
    outcomes: Vec<(usize, Done)>,
    report: crate::Report,
}

fn run(campaign: &Campaign, plan: &Plan) -> Run {
    let outcomes = Mutex::new(Vec::new());
    let progress = |p: crate::Progress| outcomes.lock().unwrap().push((p.instance, p.done));
    let baked = crate::bake(&campaign.opened, &campaign.cache, plan, &progress, &AtomicBool::new(false));
    Run { ended: baked.ended, outcomes: outcomes.into_inner().unwrap(), report: baked.report }
}

fn versions(name: &str) -> Option<u32> {
    catalogue::dataset(name).map(|registration| registration.descriptor().version)
}

fn manifest(campaign: &Campaign) -> dataset::Manifest {
    dataset::Manifest { recording: campaign.opened.recording.clone(), span: campaign.opened.span }
}

fn chunk(campaign: &Campaign) -> Span {
    dataset::chunks(campaign.opened.span)[0]
}

fn files(campaign: &Campaign, plan: &Plan, at: usize) -> Vec<PathBuf> {
    let instance = &plan.instances[at];
    let registration = crate::registration_of(&plan.registered, instance).unwrap();
    let mut out = Vec::new();
    if registration.chain() {
        out.push(campaign.cache.path(&dataset::cache_key(&campaign.opened.recording, instance, chunk(campaign))));
    }
    if registration.streams().is_some() {
        out.extend(crate::stream_keys(&campaign.opened.recording, instance, chunk(campaign)).iter().map(|(_, key)| campaign.cache.stream_path(key)));
    }
    out
}

fn bytes(paths: &[PathBuf]) -> Vec<Vec<u8>> {
    paths.iter().map(|path| std::fs::read(path).unwrap()).collect()
}

fn damage_a_record(path: &std::path::Path) {
    let mut held = std::fs::read(path).unwrap();
    let records: Vec<usize> = held.windows(4).enumerate().filter(|(at, w)| *at >= 256 && *w == b"BPTR").map(|(at, _)| at).collect();
    let at = records[records.len() / 2] + 24;
    held[at] ^= 0x55;
    std::fs::write(path, &held).unwrap();
}

fn reads_every_hour(campaign: &Campaign, instance: &dataset::Instance) -> bool {
    let span = chunk(campaign);
    let Ok(Some(mut cursor)) = campaign.cache.open(&dataset::cache_key(&campaign.opened.recording, instance, span), span, dataset::StateCodec) else { return false };
    (span.first()..=span.last()).all(|hour| cursor.seek(hour).is_ok())
}

fn folded(run: &Run) -> Vec<String> {
    run.report.costs.iter().filter(|(_, cost)| cost.hours > 0).map(|(label, _)| label.clone()).collect()
}

#[test]
fn a_run_over_a_baked_campaign_reads_and_writes_nothing() {
    let campaign = campaign("baked");
    let plan = plan();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    let paths: Vec<PathBuf> = (0..plan.instances.len()).flat_map(|at| files(&campaign, &plan, at)).collect();
    let before = bytes(&paths);
    let again = run(&campaign, &plan);
    assert!(matches!(again.ended, Ended::Complete), "{:?}", again.ended);
    let total = again.report.total();
    assert_eq!((total.hours, total.read_ns, total.store_ns, total.verify_ns), (0, 0, 0, 0), "a baked campaign was read, folded, opened for writing or scanned");
    assert_eq!(bytes(&paths), before, "a baked campaign's files changed");
    assert!(again.outcomes.iter().all(|(_, done)| *done == Done::Present), "a unit already whole under a published chain was not present: {:?}", again.outcomes);
}

#[test]
fn a_damaged_unit_under_a_published_chain_is_present_refused_by_a_reader_and_rebaked() {
    let campaign = campaign("damaged-published");
    let plan = plan();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    let instance = &plan.instances[2];
    let chain = files(&campaign, &plan, 2)[0].clone();
    damage_a_record(&chain);
    assert!(campaign.cache.open(&dataset::cache_key(&campaign.opened.recording, instance, chunk(&campaign)), chunk(&campaign), dataset::StateCodec).unwrap().is_some(), "the damage leaves the header readable");
    let damaged = std::fs::read(&chain).unwrap();
    run(&campaign, &plan);
    assert_eq!(std::fs::read(&chain).unwrap(), damaged, "a unit under a published chain was scanned or rewritten by the bake");
    assert!(!reads_every_hour(&campaign, instance), "a reader is refused at the damaged record");
    let registration = crate::registration_of(&plan.registered, instance).unwrap();
    assert!(dataset::discard_unit(&campaign.cache, &campaign.opened.recording, registration, instance, chunk(&campaign)).unwrap(), "a damaged unit no reader holds is discarded");
    let again = run(&campaign, &plan);
    assert!(again.outcomes.contains(&(2, Done::Baked)), "the ordinary bake writes the discarded unit again: {:?}", again.outcomes);
    assert!(reads_every_hour(&campaign, instance), "the rebaked unit reads at every hour");
}

#[test]
fn a_damaged_unit_with_no_manifest_is_scanned_and_folded_again() {
    let campaign = campaign("damaged-unpublished");
    let plan = plan();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    damage_a_record(&files(&campaign, &plan, 2)[0]);
    std::fs::remove_file(dataset::manifest_path(&campaign.cache, &manifest(&campaign))).unwrap();
    let again = run(&campaign, &plan);
    assert!(matches!(again.ended, Ended::Complete), "{:?}", again.ended);
    assert!(reads_every_hour(&campaign, &plan.instances[2]), "the damaged unit was found by its scan and folded again");
    assert_eq!(folded(&again), [plan.instances[2].to_string()], "only the damaged unit is folded: the whole ones are scanned and kept");
    assert!(dataset::published(&campaign.cache, &manifest(&campaign)).unwrap(), "the chain is published again");
}

#[test]
fn a_job_whose_other_units_are_present_folds_only_the_missing_one() {
    let campaign = campaign("one-missing");
    let plan = plan();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    for path in files(&campaign, &plan, 1) {
        std::fs::remove_file(path).unwrap();
    }
    let again = run(&campaign, &plan);
    assert!(matches!(again.ended, Ended::Complete), "{:?}", again.ended);
    assert_eq!(folded(&again), [plan.instances[1].to_string()], "the units already whole were folded again");
    assert!(again.outcomes.contains(&(1, Done::Baked)), "{:?}", again.outcomes);
}

#[test]
fn a_chain_with_a_series_reports_the_frontier_supported_by_both() {
    let campaign = campaign("chain-series-frontier");
    let plan = plan();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    let level = files(&campaign, &plan, 2).pop().unwrap();
    std::fs::remove_file(level).unwrap();
    let registration = crate::registration_of(&plan.registered, &plan.instances[2]).unwrap();
    let frontier = crate::frontier(&campaign.cache, &campaign.opened.recording, registration, &plan.instances[2], chunk(&campaign));
    assert_eq!(frontier, None, "a unit whose series lacks a level is not whole through any hour");
}

fn catalogued() -> Plan {
    let instances = catalogue::datasets().map(|d| d.descriptor().instance(d.descriptor().defaults())).collect();
    Plan { instances, from: None, through: None, workers: 1, registered: catalogue::datasets().collect() }
}

fn rewrite(cache: &Cache, key: &timeline::CacheKey, span: Span) -> i32 {
    let mut hours = Vec::new();
    let mut cursor = cache.open_stream(key, span).unwrap().expect("a stored stream");
    cursor.each_hour(span.first(), span.last(), |hour, bytes| hours.push((hour, bytes.to_vec()))).unwrap();
    drop(cursor);
    let at = hours.len() - 1;
    let changed = hours[at].0;
    hours[at].1 = if hours[at].1 == hours[0].1 { Vec::new() } else { hours[0].1.clone() };
    assert!(cache.discard_stream(key).unwrap());
    let mut writer = cache.stream_writer(key, span, &hours[0].1).unwrap();
    for (hour, bytes) in &hours[1..] {
        writer.append_hour(*hour, bytes).unwrap();
    }
    writer.close().unwrap();
    changed
}

#[test]
fn picture_verification_compares_a_bars_view_over_a_chain_and_names_one_over_a_series_as_not_covered() {
    let campaign = campaign("pictures");
    assert!(matches!(run(&campaign, &catalogued()).ended, Ended::Complete));
    let never = AtomicBool::new(false);
    let chain = catalogue::view("army-size", "race").unwrap();
    let series = catalogue::view("nuclear-arsenal", "race").unwrap();
    let p = crate::pictures::pictures_in(&campaign.opened, &campaign.cache, &[chain, series], 4, 7, &never).unwrap_or_else(|e| panic!("a bars view over a series stopped the run: {e}"));
    assert!(p.compared > 0 && p.equal == p.compared && p.first_difference.is_none(), "the view over a chain is compared and equal: {p:?}");
    assert_eq!(p.not_covered.iter().map(|(view, _)| view.as_str()).collect::<Vec<_>>(), ["nuclear-arsenal/race"], "{p:?}");
    assert!(p.not_covered[0].1.contains("world.nuclear-arsenal") && p.not_covered[0].1.contains("stream"), "the reason names the dataset and its storage: {p:?}");
    let every = crate::verify_pictures(&campaign.opened, &campaign.cache, 4, 7, &never).unwrap_or_else(|e| panic!("a registered view stopped the run: {e}"));
    assert!(every.compared > 0 && every.first_difference.is_none(), "a healthy recording passes: {every:?}");
    let covered = u32::try_from(catalogue::views().count() - every.not_covered.len()).unwrap();
    assert!(covered > 0 && every.compared % covered == 0, "every registered view is compared at each sampled hour or named: {every:?}");
}

#[test]
fn catalogued_streams_are_verified_and_a_changed_score_fails_cache_comparison() {
    let campaign = campaign("compare-streams");
    let plan = catalogued();
    let other_root = campaign._root.0.join("other");
    let other = Cache::new(&other_root, u64::MAX).unwrap();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    let baked = crate::bake(&campaign.opened, &other, &plan, &|_| {}, &AtomicBool::new(false));
    assert!(matches!(baked.ended, Ended::Complete), "{:?}", baked.ended);
    let reference = crate::other_cache_root(&other_root);
    let never = AtomicBool::new(false);
    for instance in &plan.instances {
        let v = crate::compare(&campaign.opened, &campaign.cache, &reference, instance, campaign.opened.span, &never).unwrap();
        assert!(v.compared > 0 && v.first_difference.is_none(), "{instance}: two caches of one bake compare equal and compare something: {v:?}");
    }
    let score = plan.instances.iter().find(|i| i.name() == "world.score").expect("the score is catalogued");
    let span = chunk(&campaign);
    let changed = rewrite(&other, &crate::stream_keys(&campaign.opened.recording, score, span)[0].1, span);
    let v = crate::compare(&campaign.opened, &campaign.cache, &reference, score, campaign.opened.span, &never).unwrap();
    let (hour, why) = v.first_difference.expect("caches that differ in a score's hour do not compare equal");
    assert_eq!(hour, changed, "the first differing hour is named: {why}");
    assert!(why.contains("world.score") && why.contains("hour stream") && why.contains(&span.first().to_string()), "the difference names the dataset, the chunk and the level: {why}");
}

#[test]
fn a_default_bake_verifies_every_catalogued_dataset_and_names_a_changed_level() {
    let campaign = campaign("verify-streams");
    let plan = catalogued();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    let never = AtomicBool::new(false);
    for instance in &plan.instances {
        let v = crate::verify(&campaign.opened, &campaign.cache, instance, campaign.opened.span, &never).unwrap_or_else(|e| panic!("{instance} cannot be verified: {e}"));
        assert!(v.compared > 0 && v.first_difference.is_none(), "{instance}: a healthy bake verifies and verifies something: {v:?}");
    }
    let score = plan.instances.iter().find(|i| i.name() == "world.score").expect("the score is catalogued");
    let span = chunk(&campaign);
    let keys = crate::stream_keys(&campaign.opened.recording, score, span);
    let changed = rewrite(&campaign.cache, &keys[1].1, keys[1].0.span(span));
    let v = crate::verify(&campaign.opened, &campaign.cache, score, campaign.opened.span, &never).unwrap();
    let (hour, why) = v.first_difference.expect("a level that is not the hour stream's levels does not verify");
    assert_eq!(hour, changed << 4, "the first hour of the differing bucket is named: {why}");
    assert!(why.contains("world.score") && why.contains("level of 16 hours"), "the difference names the dataset and the level: {why}");
}

#[test]
fn a_dataset_whose_fold_fails_is_withheld_by_name_and_the_others_bake() {
    let campaign = campaign_over("withheld", 4_300..4_340);
    let chunks = dataset::chunks(campaign.opened.span);
    assert_eq!(chunks.len(), 2, "the campaign spans two chunks");
    let (army, factories) = (&dataset::army::DATASET, &dataset::factories::DATASET);
    let faulty: &'static dataset::Dataset = Box::leak(Box::new(dataset::Dataset {
        descriptor: factories.descriptor,
        inputs: factories.inputs,
        stored: factories.stored,
        seed: factories.seed,
        series: false,
        open: |_, _| Box::new(crate::test_fold::Mistaken::new(4_310, |s| s.set_cell(9, 0, crate::test_fold::number(1)))),
    }));
    let instances = vec![
        army.descriptor.instance(army.descriptor.defaults()),
        army.descriptor.instance(army.descriptor.params([("count", "host")]).unwrap()),
        factories.descriptor.instance(factories.descriptor.defaults()),
    ];
    let plan = Plan { instances, from: None, through: None, workers: 1, registered: vec![dataset::Registration::Chain(army), dataset::Registration::Chain(faulty)] };
    let done = run(&campaign, &plan);
    let ended = format!("{:?}", done.ended);
    let Ended::Withheld(failed) = &done.ended else { panic!("a run with a failed dataset is withheld, not {ended}") };
    assert_eq!(failed.len(), 1, "only the dataset that failed is withheld: {failed:?}");
    assert_eq!(failed[0].0, plan.instances[2].to_string(), "the run's ending names the failed dataset");
    assert!(failed[0].1.contains(dataset::MISPLACED) && failed[0].1.contains("hour 4310"), "and its error: {}", failed[0].1);
    for instance in &plan.instances[..2] {
        for chunk in &chunks {
            let cursor = campaign.cache.open(&dataset::cache_key(&campaign.opened.recording, instance, *chunk), *chunk, dataset::StateCodec).unwrap();
            let frontier = cursor.unwrap_or_else(|| panic!("{instance} {chunk:?} was never baked: {ended}")).frontier();
            assert_eq!((frontier.fine_through, frontier.coarse_through), (chunk.last(), Some(chunk.last())), "{instance} {chunk:?} is baked whole");
        }
    }
    assert!(dataset::published(&campaign.cache, &manifest(&campaign)).unwrap(), "the datasets that baked are published");
    let factories_at = |chunk: Span| campaign.cache.open(&dataset::cache_key(&campaign.opened.recording, &plan.instances[2], chunk), chunk, dataset::StateCodec).unwrap().map(|c| c.frontier().fine_through);
    assert!(factories_at(chunks[0]).is_none_or(|through| through < 4_310), "nothing of the failed dataset from its failing hour on is stored");
    assert_eq!(factories_at(chunks[1]), None, "the failed dataset's later chunks are not attempted");
}

fn faulty(series: bool, open: fn(&dataset::Instance, &dataset::Facts) -> Box<dyn dataset::Fold>) -> &'static dataset::Dataset {
    let factories = &dataset::factories::DATASET;
    Box::leak(Box::new(dataset::Dataset { descriptor: factories.descriptor, inputs: factories.inputs, stored: factories.stored, seed: factories.seed, series, open }))
}

fn refusing() -> dataset::Registration {
    let world = native_world::DATASETS[0];
    dataset::Registration::Stream(Box::leak(Box::new(dataset::StreamDataset { descriptor: world.descriptor(), inputs: &[], kind: dataset::Kind::Series, seed: world.seed(), open: |_, _| Box::new(crate::test_fold::Refusing::new(4_310)) })))
}

fn armies() -> Vec<dataset::Instance> {
    let army = &dataset::army::DATASET;
    vec![army.descriptor.instance(army.descriptor.defaults()), army.descriptor.instance(army.descriptor.params([("count", "host")]).unwrap())]
}

fn baked_whole(campaign: &Campaign, instance: &dataset::Instance, chunks: &[Span], ended: &Ended) {
    for chunk in chunks {
        let cursor = campaign.cache.open(&dataset::cache_key(&campaign.opened.recording, instance, *chunk), *chunk, dataset::StateCodec).unwrap();
        let frontier = cursor.unwrap_or_else(|| panic!("{instance} {chunk:?} was never baked: {ended:?}")).frontier();
        assert_eq!((frontier.fine_through, frontier.coarse_through), (chunk.last(), Some(chunk.last())), "{instance} {chunk:?} is baked whole");
    }
}

#[test]
fn a_one_hour_chunk_ends_with_its_hour_and_its_day() {
    for (name, hours) in [("the last chunk one hour", 4_300..4_321), ("the first chunk one hour", 4_319..4_340), ("a one-hour branch", 4_320..4_321)] {
        let campaign = campaign_over(&format!("one-hour-{}", hours.start * 10 + hours.end % 10), hours);
        let chunks = dataset::chunks(campaign.opened.span);
        assert!(chunks.iter().any(|c| c.first() == c.last()), "{name}: a chunk is one hour long: {chunks:?}");
        let plan = Plan { instances: armies(), from: None, through: None, workers: 1, registered: vec![dataset::Registration::Chain(&dataset::army::DATASET)] };
        let first = run(&campaign, &plan);
        assert!(matches!(first.ended, Ended::Complete), "{name}: {:?}", first.ended);
        assert!(first.outcomes.iter().all(|(_, done)| *done == Done::Baked), "{name}: {:?}", first.outcomes);
        for instance in &plan.instances {
            baked_whole(&campaign, instance, &chunks, &first.ended);
        }
        let again = run(&campaign, &plan);
        assert!(again.outcomes.iter().all(|(_, done)| *done == Done::Present), "{name}: a unit whole in its hours and its day is present: {:?}", again.outcomes);
    }
}

#[test]
fn a_unit_removed_after_planning_is_not_reported_present() {
    let campaign = campaign("discarded-after-planning");
    let plan = plan();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    let (span, recording) = (chunk(&campaign), &campaign.opened.recording);
    let factories = &plan.instances[2];
    let registration = crate::registration_of(&plan.registered, factories).unwrap();
    let outcomes = Mutex::new(Vec::new());
    let discarded = AtomicBool::new(false);
    let progress = |p: crate::Progress| {
        if p.instance == 0 && !discarded.swap(true, std::sync::atomic::Ordering::SeqCst) {
            assert!(dataset::discard_unit(&campaign.cache, recording, registration, factories, span).unwrap(), "the app discards a unit the plan judged present");
        }
        outcomes.lock().unwrap().push((p.instance, p.done));
    };
    let baked = crate::bake(&campaign.opened, &campaign.cache, &plan, &progress, &AtomicBool::new(false));
    assert!(discarded.load(std::sync::atomic::Ordering::SeqCst), "the discard fell between planning and the unit's settlement");
    assert!(matches!(baked.ended, Ended::Complete), "{:?}", baked.ended);
    let outcomes = outcomes.into_inner().unwrap();
    let whole = crate::frontier(&campaign.cache, recording, registration, factories, span) == Some(span.last());
    assert!(whole || !outcomes.contains(&(2, Done::Present)), "a unit discarded after planning was reported present: {outcomes:?}");
    assert!(outcomes.contains(&(2, Done::Baked)) && whole, "the run bakes the discarded unit again: {outcomes:?}");
    let report = dataset::read_report(&campaign.cache, &manifest(&campaign), versions).unwrap().expect("a report");
    assert!(report.iter().all(|(_, outcome)| *outcome == dataset::Reported::Whole), "{report:?}");
}

#[test]
fn a_combined_fold_fault_stops_its_series_at_the_same_hour() {
    let campaign = campaign_over("combined-fault", 4_300..4_340);
    let chunks = dataset::chunks(campaign.opened.span);
    let mut instances = armies();
    let factories = &dataset::factories::DATASET;
    instances.push(factories.descriptor.instance(factories.descriptor.defaults()));
    let registered = vec![dataset::Registration::Chain(&dataset::army::DATASET), dataset::Registration::Chain(faulty(true, |_, _| Box::new(crate::test_fold::MistakenSeries::new(4_310))))];
    let plan = Plan { instances, from: None, through: None, workers: 1, registered };
    let done = run(&campaign, &plan);
    let Ended::Withheld(failed) = &done.ended else { panic!("the faulting dataset is withheld, not {:?}", done.ended) };
    assert_eq!(failed.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), [plan.instances[2].to_string()], "{failed:?}");
    let recording = &campaign.opened.recording;
    let chain = campaign.cache.open(&dataset::cache_key(recording, &plan.instances[2], chunks[0]), chunks[0], dataset::StateCodec).unwrap().map(|c| c.frontier().fine_through);
    let series = campaign.cache.open_stream(&dataset::stream_key(recording, &plan.instances[2], chunks[0], dataset::Level::Hour), chunks[0]).unwrap().map(|c| c.frontier().fine_through);
    assert!(chain.is_none_or(|t| t < 4_310) && series.is_none_or(|t| t < 4_310), "the chain stopped at {chain:?} and its series at {series:?}: neither may hold the faulting hour");
    for instance in &plan.instances[..2] {
        baked_whole(&campaign, instance, &chunks, &done.ended);
    }
}

#[test]
fn a_stream_refusal_allows_other_datasets_to_finish() {
    let campaign = campaign_over("stream-refusal", 4_300..4_340);
    let chunks = dataset::chunks(campaign.opened.span);
    let world = native_world::DATASETS[0].descriptor();
    let mut instances = armies();
    instances.push(world.instance(world.defaults()));
    let plan = Plan { instances, from: None, through: None, workers: 1, registered: vec![dataset::Registration::Chain(&dataset::army::DATASET), refusing()] };
    let done = run(&campaign, &plan);
    let Ended::Withheld(failed) = &done.ended else { panic!("a stream's refusal withholds its dataset, not {:?}", done.ended) };
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(failed[0].0 == plan.instances[2].to_string() && failed[0].1.contains("coverage"), "the refusing stream is named with its refusal: {failed:?}");
    for instance in &plan.instances[..2] {
        baked_whole(&campaign, instance, &chunks, &done.ended);
    }
}

#[test]
fn a_stream_fold_refusal_withholds_only_its_instance() {
    let campaign = campaign_over("own-refusals", 4_300..4_340);
    let chunks = dataset::chunks(campaign.opened.span);
    let world = native_world::DATASETS[0].descriptor();
    let factories = &dataset::factories::DATASET;
    let mut instances = armies();
    instances.push(world.instance(world.defaults()));
    instances.push(factories.descriptor.instance(factories.descriptor.defaults()));
    let plan = Plan { instances, from: None, through: None, workers: 1, registered: vec![dataset::Registration::Chain(&dataset::army::DATASET), refusing()] };
    let done = run(&campaign, &plan);
    let Ended::Withheld(failed) = &done.ended else { panic!("a refusal of one dataset's own withholds it, not {:?}", done.ended) };
    let mut named: Vec<&str> = failed.iter().map(|(name, _)| name.as_str()).collect();
    named.sort_unstable();
    let mut expected = vec![plan.instances[2].to_string(), plan.instances[3].to_string()];
    expected.sort_unstable();
    assert_eq!(named, expected, "the refusing stream and the unregistered dataset are withheld, and only they: {failed:?}");
    for instance in &plan.instances[..2] {
        baked_whole(&campaign, instance, &chunks, &done.ended);
    }
}

static FAULT_SEEN: AtomicBool = AtomicBool::new(false);

struct Late(crate::test_fold::Mistaken);

impl dataset::Fold for Late {
    fn hour(&mut self, at: &dataset::Hour<'_>) {
        if at.hour == 4_320 {
            for _ in 0..50_000_000 {
                if FAULT_SEEN.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                std::thread::yield_now();
            }
        }
        self.0.hour(at);
    }

    fn gap(&mut self, why: &str) {
        self.0.gap(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.0.take(out)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.0.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        let fault = self.0.fault();
        if fault.is_some() {
            FAULT_SEEN.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        fault
    }

    fn shown(&self) -> &dataset::State {
        self.0.shown()
    }
}

#[test]
fn a_later_chunk_finishing_after_its_instance_faults_is_withheld() {
    let campaign = campaign_over("withheld-concurrent", 4_300..4_340);
    let chunks = dataset::chunks(campaign.opened.span);
    let factories = &dataset::factories::DATASET;
    let mut instances = armies();
    instances.push(factories.descriptor.instance(factories.descriptor.defaults()));
    let late = faulty(false, |_, _| Box::new(Late(crate::test_fold::Mistaken::new(4_310, |s| s.set_cell(9, 0, crate::test_fold::number(1))))));
    let plan = Plan { instances, from: None, through: None, workers: 2, registered: vec![dataset::Registration::Chain(&dataset::army::DATASET), dataset::Registration::Chain(late)] };
    let outcomes = Mutex::new(Vec::new());
    let baked = crate::bake(&campaign.opened, &campaign.cache, &plan, &|p: crate::Progress| outcomes.lock().unwrap().push((p.instance, p.chunk, p.done)), &AtomicBool::new(false));
    let Ended::Withheld(failed) = &baked.ended else { panic!("the faulting dataset is withheld, not {:?}", baked.ended) };
    assert_eq!(failed.len(), 1, "{failed:?}");
    let counted: Vec<_> = outcomes.lock().unwrap().iter().filter(|(i, ..)| *i == 2).cloned().collect();
    assert!(counted.iter().all(|(_, _, done)| !matches!(done, Done::Baked | Done::Present)), "a unit of the withheld dataset was counted after it faulted: {counted:?}");
    for instance in &plan.instances[..2] {
        baked_whole(&campaign, instance, &chunks, &baked.ended);
    }
}

#[test]
fn recovery_scan_work_and_stream_bytes_appear_in_the_bake_report() {
    let campaign = campaign("report-costs");
    let plan = plan();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    std::fs::remove_file(dataset::manifest_path(&campaign.cache, &manifest(&campaign))).unwrap();
    let again = run(&campaign, &plan);
    assert!(matches!(again.ended, Ended::Complete), "{:?}", again.ended);
    assert!(again.report.total().verify_ns > 0, "the scans that recovered the units were not charged: {:?}", again.report.total());
    let score = plan.instances[3].to_string();
    assert!(again.report.file_bytes.get(&score).is_some_and(|&bytes| bytes > 0), "a stream-only dataset's files were not counted: {:?}", again.report.file_bytes);
}

fn discard(campaign: &Campaign, plan: &Plan, at: usize) -> bool {
    let instance = &plan.instances[at];
    let registration = crate::registration_of(&plan.registered, instance).unwrap();
    dataset::discard_unit(&campaign.cache, &campaign.opened.recording, registration, instance, chunk(campaign)).unwrap()
}

#[test]
fn a_held_discard_removes_what_it_can_leaves_publication_alone_and_the_bake_writes_the_unit_again() {
    let campaign = campaign("discard-held");
    let plan = plan();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    let several = files(&campaign, &plan, 2);
    assert_eq!(several.len(), 5, "factories is a chain, an hour file and three level files");
    let manifest_file = dataset::manifest_path(&campaign.cache, &manifest(&campaign));
    let published = std::fs::read(&manifest_file).unwrap();
    let span = chunk(&campaign);
    let keys = crate::stream_keys(&campaign.opened.recording, &plan.instances[2], span);
    let reader = campaign.cache.open_stream(&keys[2].1, keys[2].0.span(span)).unwrap().expect("a reader holds a healthy level");
    assert!(!discard(&campaign, &plan, 2), "a unit a reader holds a file of is not reported gone");
    assert!(several[3].exists(), "the held file is kept");
    assert!(several.iter().filter(|path| **path != several[3]).all(|path| !path.exists()), "every file no one holds is removed");
    assert_eq!(std::fs::read(&manifest_file).unwrap(), published, "a refused discard leaves publication exactly as it was");
    drop(reader);
    let again = run(&campaign, &plan);
    assert!(matches!(again.ended, Ended::Complete), "{:?}", again.ended);
    assert!(again.outcomes.contains(&(2, Done::Baked)), "the half-removed unit is not whole and is baked again: {:?}", again.outcomes);
    assert!(crate::streams::verify_unit(&campaign.cache, &keys, span).unwrap().into_iter().all(|ok| ok) && reads_every_hour(&campaign, &plan.instances[2]), "every file of the unit is whole again");
}

#[test]
fn a_discard_is_refused_by_a_writer_and_an_absent_unit_is_gone() {
    let campaign = campaign("discard-writer");
    let plan = plan();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    let span = chunk(&campaign);
    let key = dataset::cache_key(&campaign.opened.recording, &plan.instances[0], span);
    let writer = crate::acquire(&campaign.cache, &key, span, || std::sync::Arc::new(dataset::State::default())).unwrap().expect("the writer of a whole unit");
    assert!(!discard(&campaign, &plan, 0), "a unit a writer holds is not reported gone");
    assert!(campaign.cache.path(&key).exists(), "and its chain is kept");
    drop(writer);
    assert!(discard(&campaign, &plan, 0), "once the writer lets go the unit is discarded");
    assert!(files(&campaign, &plan, 0).iter().all(|path| !path.exists()), "every file of the unit is gone");
    assert!(discard(&campaign, &plan, 0), "a unit already absent is gone");
}

#[test]
fn a_score_level_baked_before_missing_reasons_were_preserved_is_rebuilt() {
    let campaign = campaign("previous-epoch");
    let plan = catalogued();
    let names: Vec<&str> = plan.instances.iter().map(dataset::Instance::name).collect();
    assert!(names.contains(&"world.score") && names.contains(&"diplomacy.subjects"), "both stream datasets are baked: {names:?}");
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    let (recording, span) = (&campaign.opened.recording, chunk(&campaign));
    for instance in &plan.instances {
        let registration = crate::registration_of(&plan.registered, instance).unwrap();
        let now = dataset::unit_keys(recording, registration, instance, span).paths(&campaign.cache);
        let before = dataset::unit_keys_at(dataset::BAKE_EPOCH - 1, recording, registration, instance, span).paths(&campaign.cache);
        for (now, before) in now.iter().zip(&before) {
            std::fs::create_dir_all(before.parent().unwrap()).unwrap();
            std::fs::rename(now, before).unwrap();
        }
    }
    let published = manifest(&campaign);
    std::fs::rename(dataset::manifest_path(&campaign.cache, &published), dataset::manifest_path_at(&campaign.cache, dataset::BAKE_EPOCH - 1, &published)).unwrap();
    let again = run(&campaign, &plan);
    assert!(matches!(again.ended, Ended::Complete), "{:?}", again.ended);
    assert!(again.outcomes.iter().all(|(_, done)| *done == Done::Baked), "a unit stored under the previous epoch was taken for this one: {:?}", again.outcomes);
    for instance in &plan.instances {
        let registration = crate::registration_of(&plan.registered, instance).unwrap();
        assert_eq!(crate::frontier(&campaign.cache, recording, registration, instance, span), Some(span.last()), "{instance} is baked again under this epoch");
    }
}

#[test]
fn background_bake_preserves_the_withheld_instance_and_reason() {
    let campaign = campaign_over("report", 4_300..4_340);
    let factories = &dataset::factories::DATASET;
    let world = native_world::DATASETS[0].descriptor();
    let mut instances = armies();
    instances.push(factories.descriptor.instance(factories.descriptor.defaults()));
    instances.push(world.instance(world.defaults()));
    let registered = vec![dataset::Registration::Chain(&dataset::army::DATASET), dataset::Registration::Chain(faulty(false, |_, _| Box::new(crate::test_fold::Mistaken::new(4_310, |s| s.set_cell(9, 0, crate::test_fold::number(1))))))];
    let plan = Plan { instances, from: None, through: None, workers: 1, registered };
    let done = run(&campaign, &plan);
    assert!(matches!(done.ended, Ended::Withheld(_)), "{:?}", done.ended);
    let report = dataset::read_report(&campaign.cache, &manifest(&campaign), versions).unwrap().expect("the run left a report beside its chain's manifest");
    let outcome = |at: usize| report.iter().find(|(name, _)| *name == plan.instances[at].to_string()).map(|(_, outcome)| outcome.clone());
    assert_eq!((outcome(0), outcome(1)), (Some(dataset::Reported::Whole), Some(dataset::Reported::Whole)), "{report:?}");
    let Some(dataset::Reported::Withheld(why)) = outcome(2) else { panic!("the failed dataset is reported withheld: {report:?}") };
    assert!(why.contains(dataset::MISPLACED) && why.contains("hour 4310"), "with its reason: {why}");
    let Some(dataset::Reported::Withheld(why)) = outcome(3) else { panic!("a dataset with no registration is reported withheld: {report:?}") };
    assert!(why.contains("no fold is registered"), "with its reason: {why}");
}

#[test]
fn discard_preserves_the_input_at_a_sibling_level_destination() {
    let campaign = campaign("discard-input");
    let plan = plan();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    let several = files(&campaign, &plan, 2);
    let input = std::fs::read(&campaign.opened.path).unwrap();
    std::fs::write(&several[3], &input).unwrap();
    let instance = &plan.instances[2];
    let registration = crate::registration_of(&plan.registered, instance).unwrap();
    let refused = dataset::discard_unit(&campaign.cache, &campaign.opened.recording, registration, instance, chunk(&campaign));
    assert!(refused.is_err(), "a discard over a unit one of whose paths holds the recording went ahead: {refused:?}");
    assert_eq!(std::fs::read(&several[3]).unwrap(), input, "the recording at a level's path was removed");
    assert!(several.iter().all(|path| path.exists()), "a sibling was removed before the recording was found among the unit's paths");
}

#[test]
fn score_only_republication_does_not_certify_held_factories_damage() {
    let campaign = campaign("score-only-republication");
    let plan = plan();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    let span = chunk(&campaign);
    let factories = files(&campaign, &plan, 2);
    damage_a_record(&factories[0]);
    std::fs::remove_file(factories.last().unwrap()).unwrap();
    let reader = campaign.cache.open(&dataset::cache_key(&campaign.opened.recording, &plan.instances[2], span), span, dataset::StateCodec).unwrap().expect("a reader holds the damaged chain");
    run(&campaign, &plan);
    assert!(!dataset::published(&campaign.cache, &manifest(&campaign)).unwrap(), "the run that met held damage withdrew the manifest");
    run(&campaign, &Plan { instances: vec![plan.instances[3].clone()], ..plan.clone() });
    assert!(!dataset::published(&campaign.cache, &manifest(&campaign)).unwrap(), "a score-only run republished a manifest withdrawn for factories' damage");
    let again = run(&campaign, &plan);
    assert!(!again.outcomes.iter().any(|(at, done)| *at == 2 && matches!(done, Done::Baked | Done::Present)), "the held damaged factories unit was reported whole: {:?}", again.outcomes);
    let report = dataset::read_report(&campaign.cache, &manifest(&campaign), versions).unwrap().unwrap_or_default();
    assert!(!report.iter().any(|(name, outcome)| *name == plan.instances[2].to_string() && *outcome == dataset::Reported::Whole), "{report:?}");
    drop(reader);
}

#[test]
fn a_limited_bake_checks_its_requested_chunks_and_reports_its_actual_coverage() {
    let campaign = campaign_over("limited", 4_300..4_340);
    let plan = Plan { instances: armies(), from: None, through: Some(4_319), workers: 1, registered: core_chains() };
    let done = run(&campaign, &plan);
    assert!(matches!(done.ended, Ended::Complete), "{:?}", done.ended);
    assert!(!dataset::published(&campaign.cache, &manifest(&campaign)).unwrap(), "a run limited to the first chunk published a manifest that spans both");
    assert_eq!(dataset::read_report(&campaign.cache, &manifest(&campaign), versions).unwrap(), None, "a run limited to the first chunk wrote a report for the whole span");
    let checked = crate::requested(campaign.opened.span, plan.through).expect("the limit asks for a chunk");
    assert_eq!((checked.first(), checked.last()), (4_300, 4_319), "the requested chunks are the first alone");
    let never = AtomicBool::new(false);
    for instance in &plan.instances {
        let verified = crate::verify(&campaign.opened, &campaign.cache, instance, checked, &never).unwrap();
        assert!(verified.passed(), "{instance}: the units the run was asked for verify: {}", verified.failures());
    }
}

#[test]
fn a_score_only_run_preserves_an_unresolved_army_refusal() {
    let campaign = campaign_over("refusal-kept", 4_300..4_340);
    let world = native_world::DATASETS[0].descriptor();
    let army = &dataset::army::DATASET;
    let faulty_army: &'static dataset::Dataset = Box::leak(Box::new(dataset::Dataset { open: |_, _| Box::new(crate::test_fold::Mistaken::new(4_310, |s| s.set_cell(9, 0, crate::test_fold::number(1)))), ..*army }));
    let instances = vec![army.descriptor.instance(army.descriptor.defaults()), world.instance(world.defaults())];
    let registered = vec![dataset::Registration::Chain(faulty_army), native_world::DATASETS[0]];
    let plan = Plan { instances, from: None, through: None, workers: 1, registered };
    assert!(matches!(run(&campaign, &plan).ended, Ended::Withheld(_)));
    let withheld = |report: &[(String, dataset::Reported)]| report.iter().any(|(name, outcome)| *name == plan.instances[0].to_string() && matches!(outcome, dataset::Reported::Withheld(_)));
    assert!(withheld(&dataset::read_report(&campaign.cache, &manifest(&campaign), versions).unwrap().expect("a report")));
    run(&campaign, &Plan { instances: vec![plan.instances[1].clone()], ..plan.clone() });
    let report = dataset::read_report(&campaign.cache, &manifest(&campaign), versions).unwrap().expect("a report");
    assert!(withheld(&report), "a score-only run erased army's refusal: {report:?}");
}

#[test]
fn duplicate_canonical_instances_produce_one_outcome() {
    let campaign = campaign("duplicates");
    let army = &dataset::army::DATASET;
    let factories = &dataset::factories::DATASET;
    let world = native_world::DATASETS[0].descriptor();
    let spelled = army.descriptor.instance(army.descriptor.params([("count", "owner")]).unwrap());
    let instances = vec![army.descriptor.instance(army.descriptor.defaults()), spelled, factories.descriptor.instance(factories.descriptor.defaults()), world.instance(world.defaults()), countries(), holders()];
    assert_eq!(instances[0], instances[1], "the two spellings are one instance");
    let mut registered = core_chains();
    registered.push(native_world::DATASETS[0]);
    let plan = Plan { instances, from: None, through: None, workers: 1, registered };
    let done = run(&campaign, &plan);
    assert!(matches!(done.ended, Ended::Complete), "{:?}", done.ended);
    assert!(done.outcomes.iter().all(|(at, _)| *at != 1), "the second spelling was planned as an instance of its own: {:?}", done.outcomes);
    let report = dataset::read_report(&campaign.cache, &manifest(&campaign), versions).unwrap().expect("a report");
    let rows = report.iter().filter(|(name, _)| *name == plan.instances[0].to_string()).count();
    assert_eq!(rows, 1, "{report:?}");
}

#[test]
fn a_fault_observed_in_warmup_withholds_the_chunk_at_its_original_hour() {
    let campaign = campaign_over("warmup-fault", 4_300..4_340);
    let chunks = dataset::chunks(campaign.opened.span);
    let flickers: &'static dataset::Dataset = faulty(false, |_, _| Box::new(crate::test_fold::Flicker::new(4_319)));
    let registration = dataset::Registration::Chain(flickers);
    let instance = flickers.descriptor.instance(flickers.descriptor.defaults());
    let opened = &campaign.opened;
    let chunk = chunks[1];
    let key = dataset::cache_key(&opened.recording, &instance, chunk);
    let mut lanes = [crate::drive::Lane::new(key.clone())];
    lanes[0].fold = Some(0);
    let mut folds = [crate::drive::Folding::open(registration, &instance, &opened.facts)];
    opened.source.in_scope(|| {
        let mut feed = crate::drive::Readers::new(opened.source.replay_ref().recording(), &opened.recording.segments, &[registration], &opened.facts);
        crate::drive::produce(&campaign.cache, chunk, &mut lanes, &mut [], &mut folds, &mut feed, &AtomicBool::new(false));
    });
    let why = match crate::drive::finish(&campaign.cache, chunk, &mut lanes[0]) {
        crate::drive::Finished::Done(done) => done.expect_err("a chunk whose warm-up saw a fault is never baked").to_string(),
        crate::drive::Finished::Rebuild => panic!("a fault is not damage to rebuild"),
    };
    assert!(why.contains(crate::test_fold::FLICKER) && why.contains("hour 4319"), "the fault is named with the warm-up hour it was seen at: {why}");
    let through = campaign.cache.open(&key, chunk, dataset::StateCodec).unwrap().map(|cursor| cursor.frontier().fine_through);
    assert!(through.is_none_or(|through| through < chunk.first() + 1), "the chunk stored hours past its first: {through:?}");
}

#[test]
fn discard_does_not_report_gone_across_a_concurrent_recreation() {
    let campaign = campaign("discard-recreated");
    let plan = plan();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    let (span, recording) = (chunk(&campaign), &campaign.opened.recording);
    let instance = &plan.instances[2];
    let registration = crate::registration_of(&plan.registered, instance).unwrap();
    let key = dataset::cache_key(recording, instance, span);
    let mut recreate = true;
    let gone = dataset::discard_unit_between(&campaign.cache, recording, registration, instance, span, || {
        if std::mem::take(&mut recreate) {
            let writer = crate::acquire(&campaign.cache, &key, span, || std::sync::Arc::new(dataset::State::default())).unwrap().expect("a bake recreates the chain the discard just removed");
            writer.close().unwrap();
        }
    })
    .unwrap();
    assert!(!gone, "a discard reported the unit gone while a bake had recreated its chain");
    assert!(campaign.cache.path(&key).exists());
}

fn variants(campaign: &Campaign) -> Vec<dataset::Discovered> {
    let recording = &campaign.opened.recording;
    dataset::chain_variants(&campaign.cache, &recording.identity, recording.branch, &recording.segments).unwrap()
}

fn discovered(campaign: &Campaign, certified: bool) -> Vec<dataset::Discovered> {
    vec![dataset::Discovered { manifest: manifest(campaign), certified }]
}

type Watched = (Cache, dataset::Manifest, Vec<PathBuf>);

static WATCHED: Mutex<Option<Watched>> = Mutex::new(None);
static SEEN_BEFORE_WRITING: Mutex<Option<(Vec<dataset::Discovered>, Vec<PathBuf>)>> = Mutex::new(None);

fn look_before_writing(_: &mut dataset::Shown<u32>) {
    let watched = WATCHED.lock().unwrap();
    let Some((cache, manifest, unit_files)) = watched.as_ref() else { return };
    let recording = &manifest.recording;
    let variants = dataset::chain_variants(cache, &recording.identity, recording.branch, &recording.segments).unwrap();
    let written = unit_files.iter().filter(|path| path.exists()).cloned().collect();
    SEEN_BEFORE_WRITING.lock().unwrap().get_or_insert((variants, written));
}

#[test]
fn a_first_bake_is_discoverable_before_its_first_unit_is_written() {
    let campaign = campaign("discoverable-first");
    let factories = &dataset::factories::DATASET;
    let mut instances = armies();
    instances.push(factories.descriptor.instance(factories.descriptor.defaults()));
    let watching = faulty(false, |_, _| Box::new(crate::test_fold::Mistaken::new(100, look_before_writing)));
    let plan = Plan { instances, from: None, through: None, workers: 1, registered: vec![dataset::Registration::Chain(&dataset::army::DATASET), dataset::Registration::Chain(watching)] };
    let unit_files = (0..plan.instances.len()).flat_map(|at| files(&campaign, &plan, at)).collect();
    *WATCHED.lock().unwrap() = Some((campaign.cache.clone(), manifest(&campaign), unit_files));
    let done = run(&campaign, &plan);
    *WATCHED.lock().unwrap() = None;
    let (seen, written) = SEEN_BEFORE_WRITING.lock().unwrap().take().expect("the watching fold saw the chunk's first hour");
    assert!(matches!(done.ended, Ended::Complete), "{:?}", done.ended);
    assert!(written.is_empty(), "the first hour was folded after a unit file was written: {written:?}");
    assert_eq!(seen, discovered(&campaign, false), "a first bake was not discoverable before its first unit was written");
    assert_eq!(variants(&campaign), discovered(&campaign, true), "the full run that ended certifies the variant it started");
}

#[test]
fn a_discovery_record_certifies_nothing_to_the_planner() {
    let campaign = campaign("discovery-plans-nothing");
    let plan = plan();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    let manifest = manifest(&campaign);
    let planned = |with_record: bool| {
        for path in [dataset::manifest_path(&campaign.cache, &manifest), dataset::discovery_path(&campaign.cache, &manifest)] {
            let _ = std::fs::remove_file(path);
        }
        if with_record {
            dataset::write_discovery(&campaign.cache, &manifest).unwrap();
        }
        assert_eq!(variants(&campaign), if with_record { discovered(&campaign, false) } else { Vec::new() });
        let mut again = run(&campaign, &plan);
        assert!(matches!(again.ended, Ended::Complete), "{:?}", again.ended);
        again.outcomes.sort_by_key(|(at, _)| *at);
        let scanned: Vec<String> = again.report.costs.iter().filter(|(_, cost)| cost.verify_ns > 0).map(|(label, _)| label.clone()).collect();
        (folded(&again), scanned, again.outcomes)
    };
    let trusted = planned(true);
    let neither = planned(false);
    assert!(trusted.2.iter().all(|(_, done)| *done == Done::Baked), "a unit was called present under a discovery record alone: {:?}", trusted.2);
    assert_eq!(trusted.1.len(), plan.instances.len(), "every unit under a discovery record alone is scanned: {:?}", trusted.1);
    assert_eq!(trusted, neither, "a chain with a discovery record and no manifest is planned differently from a chain with neither");
}

#[test]
fn an_interrupted_first_bake_leaves_its_units_readable_and_discoverable() {
    let campaign = campaign_over("discoverable-interrupted", 4_300..4_340);
    let chunks = dataset::chunks(campaign.opened.span);
    assert_eq!(chunks.len(), 2, "the campaign spans two chunks");
    let plan = Plan { instances: armies(), from: None, through: None, workers: 1, registered: vec![dataset::Registration::Chain(&dataset::army::DATASET)] };
    let stop = AtomicBool::new(false);
    let outcomes = Mutex::new(Vec::new());
    let progress = |p: crate::Progress| {
        outcomes.lock().unwrap().push((p.instance, p.chunk, p.done));
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
    };
    let baked = crate::bake(&campaign.opened, &campaign.cache, &plan, &progress, &stop);
    let outcomes = outcomes.into_inner().unwrap();
    assert!(matches!(baked.ended, Ended::Interrupted), "{:?}", baked.ended);
    assert!(!dataset::published(&campaign.cache, &manifest(&campaign)).unwrap(), "an interrupted run certified the chain");
    assert_eq!(variants(&campaign), discovered(&campaign, false), "an interrupted first bake left its chain undiscoverable: {outcomes:?}");
    let baked_first: Vec<usize> = outcomes.iter().filter(|(_, chunk, done)| *chunk == chunks[0] && *done == Done::Baked).map(|(at, ..)| *at).collect();
    assert!(!baked_first.is_empty(), "the first chunk baked before the stop: {outcomes:?}");
    for at in baked_first {
        assert!(reads_every_hour(&campaign, &plan.instances[at]), "{}: a unit the interrupted run baked does not read", plan.instances[at]);
    }
    assert!(outcomes.iter().all(|(_, chunk, _)| *chunk == chunks[0]), "the run stopped after its first chunk: {outcomes:?}");
}

#[test]
fn damage_never_withdraws_a_discovery_record_and_never_needs_to() {
    let campaign = campaign("discovery-damage");
    let plan = plan();
    assert!(matches!(run(&campaign, &plan).ended, Ended::Complete));
    let record = dataset::discovery_path(&campaign.cache, &manifest(&campaign));
    let started = std::fs::read(&record).expect("the first bake recorded that it started");
    let span = chunk(&campaign);
    let factories = files(&campaign, &plan, 2);
    damage_a_record(&factories[0]);
    std::fs::remove_file(factories.last().unwrap()).unwrap();
    let reader = campaign.cache.open(&dataset::cache_key(&campaign.opened.recording, &plan.instances[2], span), span, dataset::StateCodec).unwrap().expect("a reader holds the damaged chain");
    run(&campaign, &plan);
    assert!(!dataset::published(&campaign.cache, &manifest(&campaign)).unwrap(), "the run that met held damage withdrew the manifest");
    assert_eq!(std::fs::read(&record).unwrap(), started, "damage changed the discovery record");
    assert_eq!(variants(&campaign), discovered(&campaign, false), "a withdrawn variant stays discoverable as started");
    drop(reader);
    let again = run(&campaign, &plan);
    assert!(matches!(again.ended, Ended::Complete), "{:?}", again.ended);
    assert!(again.outcomes.contains(&(2, Done::Baked)), "the damaged unit is baked again: {:?}", again.outcomes);
    assert_eq!(variants(&campaign), discovered(&campaign, true), "the next full run certifies the variant beside its record, which nothing removed");
}

fn core_chains() -> Vec<dataset::Registration> {
    vec![dataset::Registration::Chain(&dataset::army::DATASET), dataset::Registration::Chain(&dataset::factories::DATASET), dataset::Registration::Chain(&dataset::countries::DATASET), dataset::Registration::Chain(&dataset::holders::DATASET)]
}
