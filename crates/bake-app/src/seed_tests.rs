use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use dashboard_base::test_fixtures::{NamedCountry, named_frame, recording_with_facts_frames};
use dataset::{Instance, Registration, Seed};
use timeline::Cache;

use bake::{Ended, Plan};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Campaign {
    root: Dir,
    opened: bake::Opened,
}

fn campaign(name: &str, hours: i32) -> Campaign {
    dashboard_base::test_fixtures::game::enter();
    let root = Dir(std::env::temp_dir().join(format!("bake-seed-{name}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let country = |hour: i32| NamedCountry { slot: 7, id: 701, tag: "ZZA", name_tag: "", colour: [0.25, 0.5, 0.75], group: "zeal", military: i64::from(hour / 24 % 5) };
    let frames = (0..hours).map(|hour| named_frame(hour, &[country(hour)])).collect();
    let names = ("localisation/english/zz_l_english.yml", "\u{feff}l_english:\n ZZA:0 \"Zedland\"\n");
    let (path, _) = recording_with_facts_frames(&root.0, &[names], frames, true);
    let opened = crate::open_with(&path, &crate::Inputs { content_cache: root.0.join("bake-content"), ..crate::Inputs::default() }).unwrap();
    Campaign { root, opened }
}

fn defaults(keep: impl Fn(Registration) -> bool) -> (Vec<Instance>, Vec<Registration>) {
    let registered: Vec<Registration> = catalogue::datasets().filter(|r| keep(*r)).collect();
    (registered.iter().map(|r| r.descriptor().instance(r.descriptor().defaults())).collect(), registered)
}

#[derive(Debug, Default)]
struct Counted {
    folded: u64,
    table_hours: u64,
}

fn bake_as_the_app(campaign: &Campaign, cache: &str, instances: &[Instance], registered: &[Registration], first: &[Instance], from: i32) -> [Counted; 2] {
    let cache = Cache::new(campaign.root.0.join(cache), u64::MAX).unwrap();
    let whole = Plan { instances: instances.to_vec(), from: Some(from), through: None, workers: 1, registered: registered.to_vec() };
    [Plan { instances: first.to_vec(), ..whole.clone() }, whole].map(|run| {
        let baked = bake::bake(&campaign.opened, &cache, &run, &|_| {}, &AtomicBool::new(false));
        assert!(matches!(baked.ended, Ended::Complete | Ended::Withheld(_) | Ended::Skipped), "{:?}", baked.ended);
        let total = baked.report.total();
        Counted { folded: total.hours, table_hours: total.table_hours }
    })
}

fn named(instances: &[Instance], names: &[&str]) -> Vec<Instance> {
    instances.iter().filter(|i| names.contains(&i.name())).cloned().collect()
}

fn seek(campaign: &Campaign, cache: &str, instances: &[Instance], registered: &[Registration], shown: &[Instance], from: i32) -> Counted {
    let cache = Cache::new(campaign.root.0.join(cache), u64::MAX).unwrap();
    let chunk = dataset::chunks(campaign.opened.span).into_iter().find(|c| c.first() <= from && from <= c.last()).unwrap();
    let plan = Plan { instances: shown.to_vec(), from: Some(from), through: None, workers: 1, registered: registered.to_vec() };
    let stop = AtomicBool::new(false);
    let done = std::sync::Mutex::new(0usize);
    let progress = |p: bake::Progress| {
        if p.chunk == chunk && p.done == bake::Done::Baked {
            let mut done = done.lock().unwrap();
            *done += 1;
            if *done == shown.len() {
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    };
    let baked = bake::bake(&campaign.opened, &cache, &plan, &progress, &stop);
    assert_eq!(*done.lock().unwrap(), shown.len(), "{:?}", baked.ended);
    let _ = instances;
    let total = baked.report.total();
    Counted { folded: total.hours, table_hours: total.table_hours }
}

#[test]
#[ignore = "the measurement of a five-year bake; run by name"]
fn measure_a_five_year_stretch_baked_as_the_app_bakes_it() {
    let hours = 5 * 365 * 24;
    let campaign = campaign("five-years", hours);
    let span = campaign.opened.span;
    let from = span.last() - 30 * 24;
    let (instances, registered) = defaults(|_| true);
    let (without, kept) = defaults(|r| r.seed() == Seed::HourBefore);
    let running: Vec<String> = registered.iter().filter(|r| r.seed() != Seed::HourBefore).map(|r| r.name().to_owned()).collect();
    eprintln!("stretch {} hours, {} chunks, {} instances, {} of them seed from the run start: {running:?}", dataset::hours(span), dataset::chunks(span).len(), instances.len(), running.len());
    let per = |folded: u64, n: usize| folded as f64 / (dataset::hours(span) as f64 * n as f64);
    for (case, shown) in [("a page of factories and army shown", &["world.factories", "land.army"][..]), ("a page with power spending shown", &["world.factories", "politics.power-spending"][..])] {
        let [first, rest] = bake_as_the_app(&campaign, &format!("all-{}", shown[1]), &instances, &registered, &named(&instances, shown), from);
        eprintln!("all {} instances, {case}: shown first {first:?}, then the rest {rest:?}; whole bake {} hours folded, {} table-hours = {:.2} per instance-hour", instances.len(), first.folded + rest.folded, first.table_hours + rest.table_hours, per(first.folded + rest.folded, instances.len()));
        let sought = seek(&campaign, &format!("seek-{}", shown[1]), &instances, &registered, &named(&instances, shown), from);
        eprintln!("seek to hour {from} on an empty cache, {case}: {sought:?} until the shown chunk's units are baked");
    }
    let [first, rest] = bake_as_the_app(&campaign, "hour-before", &without, &kept, &named(&without, &["world.factories", "land.army"]), from);
    eprintln!("without them ({} instances), a page of factories and army shown: shown first {first:?}, then the rest {rest:?} = {:.2} per instance-hour", without.len(), per(first.folded + rest.folded, without.len()));
}

fn beside(campaign: &Campaign, cache: &str, from: Option<i32>) -> bake::Report {
    let cache = Cache::new(campaign.root.0.join(cache), u64::MAX).unwrap();
    let registered: Vec<Registration> = catalogue::datasets().collect();
    let instances = ["world.factories", "politics.power-spending", "intelligence.raids"].map(|name| catalogue::dataset(name).map(|r| r.descriptor().instance(r.descriptor().defaults())).unwrap_or_else(|| panic!("{name} is catalogued")));
    let plan = Plan { instances: instances.to_vec(), from, through: None, workers: 1, registered };
    let baked = bake::bake(&campaign.opened, &cache, &plan, &|_| {}, &AtomicBool::new(false));
    assert!(matches!(baked.ended, Ended::Complete), "{:?}", baked.ended);
    baked.report
}

#[test]
fn each_dataset_is_folded_from_its_own_seed_and_a_running_total_folds_its_stretch_once() {
    let campaign = campaign("beside", 2 * dataset::CHUNK_HOURS + 200);
    let span = campaign.opened.span;
    let (hours, chunks) = (u64::try_from(dataset::hours(span)).unwrap(), dataset::chunks(span).len() as u64);
    assert_eq!(chunks, 3);
    for (cache, from) in [("from-the-start", None), ("from-the-end", Some(span.last()))] {
        let report = beside(&campaign, cache, from);
        let folded = |name: &str| report.costs.get(name).map_or(0, |cost| cost.hours);
        assert!(folded("world.factories") <= hours + chunks, "{cache}: a dataset that seeds from the hour before folds one hour before each chunk and the chunk, not the stretch from its start: {} hours for a stretch of {hours}", folded("world.factories"));
        for running in ["politics.power-spending?currency=political", "intelligence.raids"] {
            assert_eq!(folded(running), hours, "{cache}: {running} folds every hour of its stretch once, chunk after chunk: {:?}", report.costs.keys().collect::<Vec<_>>());
        }
    }
}

fn stored(campaign: &Campaign, cache: &str, names: &[&str]) -> Vec<(String, i32, Vec<u8>)> {
    let cache = Cache::new(campaign.root.0.join(cache), u64::MAX).unwrap();
    let mut out = Vec::new();
    for name in names {
        let registration = catalogue::dataset(name).unwrap();
        let instance = registration.descriptor().instance(registration.descriptor().defaults());
        for chunk in dataset::chunks(campaign.opened.span) {
            let keys = dataset::unit_keys(&campaign.opened.recording, registration, &instance, chunk);
            if let Some(key) = &keys.chain {
                let mut cursor = cache.open(key, chunk, dataset::StateCodec::of(instance.descriptor)).unwrap().expect("a stored chain");
                for hour in chunk.first()..=chunk.last() {
                    cursor.seek(hour).unwrap();
                    let mut bytes = Vec::new();
                    timeline::Codec::encode_full(&mut dataset::StateCodec::of(instance.descriptor), cursor.state().unwrap(), &mut bytes);
                    out.push((instance.to_string(), hour, bytes));
                }
            }
            for (level, key) in &keys.streams {
                let span = level.span(chunk);
                let mut cursor = cache.open_stream(key, span).unwrap().expect("a stored stream");
                cursor.each_hour(span.first(), span.last(), |hour, bytes| out.push((format!("{instance} {level:?}"), hour, bytes.to_vec()))).unwrap();
            }
        }
    }
    out
}

#[test]
fn a_running_total_rebaked_around_a_present_chunk_folds_each_hour_once_and_stores_what_it_stored() {
    let campaign = campaign("around", 2 * dataset::CHUNK_HOURS + 200);
    let span = campaign.opened.span;
    let hours = u64::try_from(dataset::hours(span)).unwrap();
    let chunks = dataset::chunks(span);
    let running = ["politics.power-spending", "intelligence.raids"];
    beside(&campaign, "whole", None);
    beside(&campaign, "around", None);
    let cache = Cache::new(campaign.root.0.join("around"), u64::MAX).unwrap();
    for (name, chunk) in [(running[0], chunks[0]), (running[0], chunks[2]), (running[1], chunks[2])] {
        let registration = catalogue::dataset(name).unwrap();
        let instance = registration.descriptor().instance(registration.descriptor().defaults());
        assert!(dataset::discard_unit(&cache, &campaign.opened.recording, registration, &instance, chunk).unwrap(), "{name} {}..{} was stored", chunk.first(), chunk.last());
    }
    let report = beside(&campaign, "around", Some(span.last()));
    let folded = |name: &str| report.costs.get(name).map_or(0, |cost| cost.hours);
    assert_eq!(folded("world.factories"), 0, "a dataset whose units are whole is not folded");
    for name in ["politics.power-spending?currency=political", "intelligence.raids"] {
        assert_eq!(folded(name), hours, "{name}: each hour from the stretch's start to the last missing unit is folded once, carried through the units still whole");
    }
    assert!(stored(&campaign, "around", &running) == stored(&campaign, "whole", &running), "the units baked again around a present one store what the first bake stored");
}
