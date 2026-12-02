use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Barrier};

use dataset::State;
use timeline::{Cache, CacheKey, Span, ViewKey};

use crate::drive::{self, Finished, Lane};
use crate::test_fold::{Hours, Scripted, state_of};
use crate::{Done, Ended, Skip, Unit, acquire, pool};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    Dir(std::env::temp_dir().join(format!("bake-review-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))))
}

fn unit() -> Unit {
    Unit { instance: 0, chunk: Span::new(0, 4_319).unwrap(), label: "test".into() }
}

#[test]
fn item_11_two_creators_of_one_timeline_never_fail_the_bake() {
    let root = dir("race");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    for round in 0..120 {
        let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("race").param("round", round.to_string()), 1);
        let gate = Barrier::new(2);
        let results: Vec<_> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..2)
                .map(|_| {
                    let (cache, key, gate) = (&cache, &key, &gate);
                    scope.spawn(move || {
                        gate.wait();
                        acquire(cache, key, span, || Arc::new(State::default())).map(|w| w.is_ok())
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for result in results {
            assert!(result.is_ok(), "round {round}: {:?}", result.err());
        }
    }
}

#[test]
fn item_14_the_branch_key_holds_the_full_id_and_its_resolved_segments() {
    let instance = dataset::catalogue::ARMY.instance(dataset::catalogue::ARMY.defaults());
    let chunk = Span::new(0, 4_319).unwrap();
    let segments = [(3u32, 0, 2_000), (4, 2_001, 4_319)];
    let a = crate::open::recording(vec![9; 8], u64::from(u32::MAX) + 1, &segments, None);
    let b = crate::open::recording(vec![9; 8], u64::from(u32::MAX) + 2, &segments, None);
    assert_ne!(dataset::cache_key(&a, &instance, chunk), dataset::cache_key(&b, &instance, chunk), "ids above u32::MAX collide");
    let other = crate::open::recording(vec![9; 8], 7, &[(3, 0, 1_000), (5, 1_001, 4_319)], None);
    let same = crate::open::recording(vec![9; 8], 7, &segments, None);
    assert_ne!(dataset::cache_key(&other, &instance, chunk), dataset::cache_key(&same, &instance, chunk), "a fork resolved through other segments keeps the key");
}

#[test]
fn item_6_a_branch_keeps_its_full_extent_and_its_recorded_coverage() {
    let (span, coverage) = crate::open::extent(100, 999, &[(1, 150, 400), (2, 500, 900)]).unwrap();
    assert_eq!((span.first(), span.last()), (100, 999), "the declared gaps at the ends belong to the branch");
    assert_eq!(coverage.iter().map(|s| (s.first(), s.last())).collect::<Vec<_>>(), [(150, 400), (500, 900)]);
}

#[test]
fn item_15_a_comparison_cache_is_opened_without_writing() {
    let absent = dir("compare-absent");
    let _ = crate::verify::other_cache_root(&absent.0);
    assert!(!absent.0.exists(), "opening a comparison input created its folder");
    let present = dir("compare-present");
    let cache = Cache::new(&present.0, u64::MAX).unwrap();
    let span = Span::new(0, 23).unwrap();
    let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("compare"), 1);
    let Ok(Ok(writer)) = acquire(&cache, &key, span, || Arc::new(State::default())) else { panic!("a fresh timeline gets a writer") };
    writer.close().unwrap();
    let path = cache.path(&key);
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_modified(old).unwrap();
    let other = crate::verify::other_cache_root(&present.0);
    assert!(crate::verify::read_only(&other, &key, span).unwrap().is_some());
    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), old, "a comparison read touched the file");
}

#[test]
fn a_timeline_a_reader_holds_is_skipped_and_reported_never_a_failed_bake() {
    let root = dir("readers");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("readers"), 1);
    let old = Span::new(0, 23).unwrap();
    let Ok(Ok(writer)) = acquire(&cache, &key, old, || Arc::new(State::default())) else { panic!("a fresh timeline gets a writer") };
    writer.close().unwrap();
    let reader = cache.open(&key, old, dataset::StateCodec).unwrap().expect("the reader opens the old timeline");
    let result = acquire(&cache, &key, Span::new(0, 47).unwrap(), || Arc::new(State::default()));
    assert!(matches!(result, Ok(Err(Skip::ReadersPresent))), "a timeline a reader holds must be skipped and reported");
    drop(reader);
    assert!(matches!(acquire(&cache, &key, Span::new(0, 47).unwrap(), || Arc::new(State::default())), Ok(Ok(_))), "once the reader lets go the timeline is rebuilt");
}

#[test]
fn item_r2_1_a_lost_creation_race_never_publishes_a_default_first_hour() {
    let root = dir("lost-race");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let evaluated = |n: i64| {
        let mut table = widget_core::model::Table::new(vec![widget_core::model::Column::new("battalions", "Battalions")]);
        table.push(widget_core::model::RowKey::from("AAA"), vec![widget_core::model::Cell::Int(n)]).unwrap();
        Arc::new(State::new(table))
    };
    let mut published = 0;
    for round in 0..60 {
        let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("lost-race").param("round", round.to_string()), 1);
        let gate = Barrier::new(3);
        std::thread::scope(|scope| {
            for n in [1, 2] {
                let (cache, key, gate, made) = (&cache, &key, &gate, evaluated(n));
                scope.spawn(move || {
                    gate.wait();
                    if let Ok(Ok(writer)) = acquire(cache, key, span, move || made) {
                        writer.close().unwrap();
                    }
                });
            }
            let (cache, key, gate) = (&cache, &key, &gate);
            scope.spawn(move || {
                gate.wait();
                let _ = cache.discard(key);
            });
        });
        if let Some(mut cursor) = cache.open(&key, span, dataset::StateCodec).unwrap() {
            cursor.seek(0).unwrap();
            let first = cursor.state().map(|s| (**s).clone());
            assert!(first == Some((*evaluated(1)).clone()) || first == Some((*evaluated(2)).clone()), "round {round}: the first hour is not a creator's evaluated state: {first:?}");
            published += 1;
        }
    }
    assert!(published > 0, "no round published a timeline");
}

fn container(blob: &[u8]) -> Vec<u8> {
    use replay_columnar::container::{ContainerWriter, Tags};
    let identity = replay_columnar::envelope::Identity { schema: [1; 32], campaign: b"campaign".to_vec(), content: b"content".to_vec(), capture_mode: 2 };
    let mut writer = ContainerWriter::create(std::io::Cursor::new(Vec::new()), identity, 3, None).unwrap();
    writer.put(replay_columnar::envelope::Kind::Stored, Tags::default(), u64::try_from(blob.len()).unwrap(), blob).unwrap();
    writer.commit(None, true, |_| Ok(())).unwrap();
    writer.file_mut().get_ref().clone()
}

#[test]
fn item_r2_2_the_identity_is_hashed_through_the_handle_the_bake_holds() {
    let root = dir("swap");
    std::fs::create_dir_all(&root.0).unwrap();
    let path = root.0.join("campaign.battleplan");
    let first = container(&(0..3u32 << 20).map(|i| (i % 241) as u8).collect::<Vec<u8>>());
    let second = container(&(0..3u32 << 20).map(|i| (i % 239) as u8).collect::<Vec<u8>>());
    std::fs::write(&path, &first).unwrap();
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 7);
    let held = options.open(&path).unwrap();
    let moved = root.0.join("moved.battleplan");
    std::fs::rename(&path, &moved).unwrap();
    std::fs::write(&path, &second).unwrap();
    let length = u64::try_from(first.len()).unwrap();
    let got = crate::open::snapshot_identity_of(&held, length).unwrap();
    assert_eq!(got, dataset::recording_identity(&moved).unwrap(), "the identity names the file the bake opened, not what the path names now");
}

fn named(text: &str) -> Arc<State> {
    let mut table = widget_core::model::Table::new(vec![widget_core::model::Column::new("name", "name")]);
    let name = widget_core::TextValue::from_option(Some(text), widget_core::Reason::new("no name").unwrap());
    table.push(widget_core::model::RowKey::from("AAA"), vec![widget_core::model::Cell::Text(name)]).unwrap();
    Arc::new(State::new(table))
}

fn fine_through(cache: &Cache, key: &CacheKey, span: Span) -> i32 {
    cache.open(key, span, dataset::StateCodec).unwrap().expect("the timeline is published").frontier().fine_through
}

fn hourly(hour: i32) -> Vec<(u32, Vec<widget_core::model::Cell>)> {
    crate::test_fold::named(hour)
}

fn fold() -> Box<dyn dataset::Fold> {
    Box::new(Scripted::new(&["name"], hourly))
}

fn bake_one(cache: &Cache, key: &CacheKey, span: Span, stop: &AtomicBool, stop_at: Option<i32>) -> std::io::Result<Done> {
    let mut lanes = [Lane::new(key.clone())];
    let mut folds = vec![fold()];
    let mut feed = Hours { stop: stop_at.map(|at| (stop, at)) };
    drive::produce_chains(cache, span, &mut lanes, &mut folds, &mut feed, stop);
    match drive::finish(cache, span, &mut lanes[0]) {
        Finished::Done(done) => done,
        Finished::Rebuild => drive::rebuild(cache, key, span, stop, || Ok((fold(), Box::new(Hours { stop: None }) as Box<dyn drive::Feed>))).1,
    }
}

#[test]
fn item_r3_2_a_branch_with_no_hour_left_to_bake_completes_without_reading_on() {
    let root = dir("short");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    for (name, span, resumed_through) in [("two hours", Span::new(10, 11).unwrap(), None), ("one hour left", Span::new(10, 20).unwrap(), Some(19))] {
        let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("short").param("case", name), 1);
        if let Some(through) = resumed_through {
            let stop = AtomicBool::new(false);
            assert_eq!(bake_one(&cache, &key, span, &stop, Some(through)).unwrap(), Done::Stopped, "{name}");
            assert_eq!(fine_through(&cache, &key, span), through, "{name}");
        }
        assert_eq!(bake_one(&cache, &key, span, &AtomicBool::new(false), None).unwrap(), Done::Baked, "{name}");
        assert_eq!(fine_through(&cache, &key, span), span.last(), "{name}");
        let mut cursor = cache.open(&key, span, dataset::StateCodec).unwrap().unwrap();
        cursor.seek(span.last()).unwrap();
        assert_eq!(**cursor.state().unwrap(), state_of(&["name"], hourly, span.last()), "{name}");
    }
}

#[test]
fn item_r3_3_a_stop_during_the_bake_closes_the_prefix_and_is_reported() {
    let root = dir("stop");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("stop"), 1);
    let stop = AtomicBool::new(false);
    assert_eq!(bake_one(&cache, &key, span, &stop, Some(1)).unwrap(), Done::Stopped, "a stopped unit is reported as stopped, not baked");
    assert_eq!(fine_through(&cache, &key, span), 1, "the stop closed the completed prefix");
}

#[test]
fn item_r3_3_a_stop_set_before_the_bake_is_an_interrupted_outcome() {
    let units = [unit(), unit()];
    let ran = AtomicBool::new(false);
    let ended = pool(&units, 2, &AtomicBool::new(true), |_: &Unit, _: &mut ()| {
        ran.store(true, Ordering::Relaxed);
        Ok(true)
    });
    assert!(!ran.load(Ordering::Relaxed));
    assert!(matches!(ended, Ended::Interrupted), "a bake that ran nothing is not a success: {ended:?}");
}

#[test]
fn item_r3_4_each_skip_is_reported_with_its_reason_and_survives_a_later_failure() {
    let mut second = unit();
    second.instance = 1;
    second.label = "other".into();
    let units = [unit(), second];
    let seen = std::sync::Mutex::new(Vec::new());
    let progress = |p: crate::Progress| seen.lock().unwrap().push((p.instance, p.done));
    let (report, ended) = crate::run_units(
        &units,
        1,
        &AtomicBool::new(false),
        &progress,
        &crate::Withheld::default(),
        |u: &Unit, _: &mut ()| match u.instance {
            0 => vec![(u.clone(), crate::Cost::default(), Ok(crate::Done::Skipped(Skip::InUse)))],
            _ => vec![(u.clone(), crate::Cost::default(), Err(std::io::Error::other("the second unit fails")))],
        },
        |_| None,
    );
    assert!(matches!(ended, Ended::Failed(_)), "{ended:?}");
    assert_eq!(*seen.lock().unwrap(), [(0, crate::Done::Skipped(Skip::InUse))], "the skip was reported with its reason when it happened");
    let total = report.total();
    assert_eq!((total.writer_busy, total.in_use), (0, 1), "a unit the store found in use is not counted as held by another writer");
}

fn damaged_day(cache: &Cache, key: &CacheKey, span: Span) -> PathBuf {
    assert_eq!(bake_one(cache, key, span, &AtomicBool::new(false), None).unwrap(), Done::Baked);
    let path = cache.path(key);
    let mut bytes = std::fs::read(&path).unwrap();
    let at = bytes.windows(7).position(|window| window == b"hour 23").expect("the day 0 delta");
    bytes[at] = b'H';
    std::fs::write(&path, &bytes).unwrap();
    path
}

fn reads_every_hour(cache: &Cache, key: &CacheKey, span: Span) {
    let mut cursor = cache.open(key, span, dataset::StateCodec).unwrap().expect("the rebuilt timeline opens");
    cursor.verify_chain().expect("the rebuilt chain checks");
    for hour in span.first()..=span.last() {
        cursor.seek(hour).unwrap();
        assert_eq!(**cursor.state().unwrap(), state_of(&["name"], hourly, hour), "hour {hour}");
    }
}

#[test]
fn item_r3_5_corruption_found_after_a_resume_removes_the_file_and_the_same_run_rebuilds() {
    let root = dir("corrupt");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("corrupt"), 1);
    damaged_day(&cache, &key, span);
    let done = bake_one(&cache, &key, span, &AtomicBool::new(false), None).unwrap();
    assert_eq!(done, Done::Baked, "the damaged daily payload is found when the unit completes, and the unit is rebuilt in the same run");
    reads_every_hour(&cache, &key, span);
}

#[test]
fn item_r3_6_the_picture_check_sees_a_wrong_time_chip_or_progress_label() {
    use widget_core::{Body, TimeChip};
    let tokens = scene_style::Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Dark), scene_style::Scale::ONE);
    let styles = scene_style::FamilyStyles::at(scene_style::Scale::ONE);
    let text = widget_core::testing::MonoMeasure { em: 0.55 };
    let cx = widget_core::Ctx::new(&tokens, &styles, &text, 0);
    let view = catalogue::view("factories", "race").unwrap();
    let rect = scene_marks::Rect::new(0.0, 0.0, 520.0, 340.0);
    let broken: [fn(&mut widget_core::FrameContent); 2] = [|f| f.time = Some(TimeChip::Held { hour: 5 }), |f| f.summary = Some("Baked 50% hourly, 0% daily".into())];
    for (case, break_it) in broken.into_iter().enumerate() {
        let mut shown = crate::pictures::reference(view, rect);
        let mut frame = shown.frame().clone();
        break_it(&mut frame);
        shown.set_frame(frame);
        let mut direct = crate::pictures::reference(view, rect);
        for panel in [&mut shown, &mut direct] {
            panel.set_body(Body::NotRecorded { reason: Some("not recorded".into()), span: None });
            panel.rebuild(&cx, scene_marks::Fades::NONE);
            panel.pose(&cx, &widget_core::Clock::still(0.0));
        }
        assert!(crate::pictures::difference(&shown, &direct).is_some(), "case {case}: a wrong frame on the page went unseen");
    }
}

#[test]
fn item_r3_8_configured_content_that_cannot_be_keyed_is_refused_by_name() {
    let configured = |game: &str| dashboard_base::products::LoadContext {
        content: Some(dashboard_base::products::ContentOptions {
            options: content_reader_layers::ResolveOptions { game_dir: game.into(), user_dir: "user".into(), cache_dir: "cache".into() },
            allow_unverified: false,
            presentation: Default::default(),
        }),
    };
    let none = dashboard_base::products::LoadContext { content: None };
    assert_eq!(crate::open::content_key(&none, |_| panic!("nothing is configured, nothing is resolved")).unwrap(), None);
    let refused = crate::open::content_key(&configured(""), |_| Err(std::io::Error::other("the recording carries no game facts"))).expect_err("facts that fail to resolve must not be keyed as no content");
    assert!(refused.to_string().contains("the recording carries no game facts") && refused.to_string().contains("game facts cannot be read"), "the refusal names what failed: {refused}");
    let digest = ([4; 32], "english".to_owned());
    assert_eq!(crate::open::content_key(&configured(""), |_| Ok(digest.clone())).unwrap(), Some(digest));
}

#[test]
fn item_r3_10_a_variant_without_a_readable_timeline_never_hides_a_finished_one() {
    let root = dir("variants");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let variant = |content: u8| dataset::Manifest { recording: crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], Some(([content; 32], "english".into()))), span };
    let (a, b) = (variant(1), variant(2));
    let key_a = dataset::cache_key(&a.recording, &instance, span);
    let Ok(Ok(writer)) = acquire(&cache, &key_a, span, || named("hour 0")) else { panic!("variant A gets a writer") };
    writer.close().unwrap();
    publish_one(&cache, &a, &key_a, span, &crate::Publication::default(), crate::Done::Baked);
    assert_eq!(dataset::read_manifests(&cache, &[9; 8]).unwrap(), std::slice::from_ref(&a));
    let key_b = dataset::cache_key(&b.recording, &instance, span);
    let published = crate::Publication::default();
    publish_one(&cache, &b, &key_b, span, &published, crate::Done::Baked);
    assert_eq!(dataset::read_manifests(&cache, &[9; 8]).unwrap(), std::slice::from_ref(&a), "variant B has no readable timeline yet, so A stays discoverable");
    let Ok(Ok(writer)) = acquire(&cache, &key_b, span, || named("hour 0")) else { panic!("variant B gets a writer") };
    publish_one(&cache, &b, &key_b, span, &published, crate::Done::Baked);
    assert_eq!(dataset::published(&cache, &b).unwrap(), true, "once B's timeline is readable B is published");
    assert_eq!(dataset::published(&cache, &a).unwrap(), true, "beside A, which it does not touch");
    drop(writer);
}

#[test]
fn item_r4_1_a_recording_at_any_derived_destination_is_refused_before_anything_is_written() {
    let root = dir("destinations");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let recording = crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], None);
    let instances = vec![dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults()), dataset::catalogue::ARMY.instance(dataset::catalogue::ARMY.defaults())];
    let plan = crate::Plan { instances, from: None, through: None, workers: 1, registered: core_chains() };
    let published = dataset::Manifest { recording: recording.clone(), span };
    let manifest = dataset::manifest_path(&cache, &published);
    let timeline = cache.path(&dataset::cache_key(&recording, &plan.instances[1], span));
    let stream = cache.stream_path(&dataset::stream_key(&recording, &plan.instances[1], span, dataset::Level::Hour));
    let started = dataset::discovery_path(&cache, &published);
    assert_eq!(crate::outputs(&cache, &published, &plan).len(), 13, "the manifest, the report, the discovery record, one timeline per dataset, and its series' hour file and three level files");
    for (name, stand_in) in [("manifest", &manifest), ("discovery record", &started), ("timeline", &timeline), ("series", &stream)] {
        std::fs::create_dir_all(stand_in.parent().unwrap()).unwrap();
        std::fs::write(stand_in, b"the user's recording").unwrap();
        let refused = crate::refuse_overwriting(stand_in, &cache, &published, &plan).expect_err(name);
        assert!(refused.to_string().contains("input recording"), "{name}: {refused}");
        assert_eq!(std::fs::read(stand_in).unwrap(), b"the user's recording", "{name}");
        std::fs::remove_file(stand_in).unwrap();
    }
    let elsewhere = root.0.join("campaign.battleplan");
    std::fs::write(&elsewhere, b"the user's recording").unwrap();
    std::fs::write(&manifest, b"an older manifest").unwrap();
    crate::refuse_overwriting(&elsewhere, &cache, &published, &plan).unwrap();
}

#[test]
fn item_r4_2_a_variant_skipped_for_corruption_never_displaces_a_good_manifest() {
    let root = dir("corrupt-variant");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let variant = |content: u8| dataset::Manifest { recording: crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], Some(([content; 32], "english".into()))), span };
    let (a, b) = (variant(1), variant(2));
    let key_a = dataset::cache_key(&a.recording, &instance, span);
    let Ok(Ok(writer)) = acquire(&cache, &key_a, span, || named("hour 0")) else { panic!("variant A gets a writer") };
    writer.close().unwrap();
    publish_one(&cache, &a, &key_a, span, &crate::Publication::default(), crate::Done::Baked);
    let key_b = dataset::cache_key(&b.recording, &instance, span);
    damaged_day(&cache, &key_b, span);
    let reader = cache.open(&key_b, span, dataset::StateCodec).unwrap().expect("a reader holds the damaged timeline");
    let done = bake_one(&cache, &key_b, span, &AtomicBool::new(false), None).unwrap();
    assert_eq!(done, crate::Done::Skipped(Skip::ReadersPresent), "the damaged file cannot be removed while a reader holds it");
    publish_one(&cache, &b, &key_b, span, &crate::Publication::default(), done);
    assert_eq!(dataset::read_manifests(&cache, &[9; 8]).unwrap(), [a], "a variant known to be corrupt replaced the good one");
    drop(reader);
}

#[test]
fn item_r4_3_a_stop_ends_verification_and_comparison_and_says_so() {
    let root = dir("verify-stop");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let recording = crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], None);
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let key = dataset::cache_key(&recording, &instance, span);
    let Ok(Ok(writer)) = acquire(&cache, &key, span, || named("hour 0")) else { panic!("a fresh timeline gets a writer") };
    writer.close().unwrap();
    let other = crate::verify::other_cache_root(&root.0);
    for (stop, expect_stopped) in [(false, false), (true, true)] {
        let stop = AtomicBool::new(stop);
        let compared = crate::verify::compare_in(&recording, span, &cache, &other, &instance, &stop).unwrap();
        assert_eq!((compared.stopped, compared.compared == 0), (expect_stopped, expect_stopped), "comparison: {compared:?}");
        let verified = crate::verify::sampled(&recording, span, &cache, &instance, vec![0, 0, 0], |_| named("hour 0"), &stop).unwrap();
        assert_eq!((verified.stopped, verified.compared == 0), (expect_stopped, expect_stopped), "verification: {verified:?}");
    }
}

#[test]
fn item_r4_4_the_picture_check_expects_the_choose_body_when_no_country_is_chosen() {
    use widget_core::Body;
    use widget_core::body::Choice;
    let view = catalogue::view("factories", "country").unwrap();
    let options = view.options([("country".to_owned(), views::OptionValue::Country(None))]).unwrap();
    let mut direct = crate::pictures::reference(view, scene_marks::Rect::new(0.0, 0.0, 520.0, 340.0));
    let mut missing = State::default();
    missing.missing = Some("the hour is not recorded".into());
    for state in [State::default(), missing] {
        crate::pictures::expect(&mut direct, view, &options, &state, 0);
        assert_eq!(*direct.body(), Body::Choose { choice: Choice::Country { prompt: Some("Choose a country to see its factories".into()) } }, "missing {:?}", state.missing);
    }
}

#[test]
fn item_r4_5_sampling_a_full_range_span_reaches_its_upper_half() {
    let hours = crate::verify::sample_hours(i32::MIN, i32::MAX, 256, 0x5eed);
    assert!(hours.iter().any(|&h| h > 0), "no sample fell in the upper half of the range");
    assert!(hours.iter().filter(|&&h| h == i32::MIN).count() < 4, "offsets above i32::MAX were folded onto the first hour");
    let short = crate::verify::sample_hours(i32::MAX - 2, i32::MAX, 64, 7);
    assert!(short.iter().all(|&h| h >= i32::MAX - 2) && short.contains(&i32::MAX));
}

#[test]
fn completed_resume_verifies_before_publish() {
    let root = dir("resumed-complete");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("resumed-complete"), 1);
    let stop = AtomicBool::new(false);
    let mut lanes = [Lane::new(key.clone())];
    drive::produce_chains(&cache, span, &mut lanes, &mut vec![fold()], &mut Hours { stop: None }, &stop);
    lanes[0].writer.as_mut().expect("the pass holds its writer").commit().unwrap();
    drop(lanes[0].writer.take());
    let path = cache.path(&key);
    let mut bytes = std::fs::read(&path).unwrap();
    let at = bytes.windows(7).position(|window| window == b"hour 23").expect("the day 0 delta");
    bytes[at] = b'H';
    std::fs::write(&path, &bytes).unwrap();
    assert_eq!(bake_one(&cache, &key, span, &stop, None).unwrap(), Done::Baked);
    let mut cursor = cache.open(&key, span, dataset::StateCodec).unwrap().expect("the resumed unit opens");
    cursor.verify_chain().expect("a resumed unit that was never verified is checked before it is reported baked");
}

#[test]
fn healthy_sibling_cannot_publish_damaged_variant() {
    let root = dir("damaged-sibling");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let factories = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let army = dataset::catalogue::ARMY.instance(dataset::catalogue::ARMY.defaults());
    let variant = |content: u8| dataset::Manifest { recording: crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], Some(([content; 32], "english".into()))), span };
    let (a, b) = (variant(1), variant(2));
    for (manifest, instance) in [(&a, &factories), (&b, &factories)] {
        let key = dataset::cache_key(&manifest.recording, instance, span);
        let Ok(Ok(writer)) = acquire(&cache, &key, span, || named("hour 0")) else { panic!("a fresh timeline gets a writer") };
        writer.close().unwrap();
    }
    publish_one(&cache, &a, &dataset::cache_key(&a.recording, &factories, span), span, &crate::Publication::default(), Done::Baked);
    let unit = |instance: usize| Unit { instance, chunk: span, label: "test".into() };
    let damaged = crate::Cost { damaged: 1, ..crate::Cost::default() };
    let outcomes = vec![
        (dataset::cache_key(&b.recording, &army, span), false, (unit(1), damaged, Ok(Done::Skipped(Skip::ReadersPresent)))),
        (dataset::cache_key(&b.recording, &factories, span), false, (unit(0), crate::Cost::default(), Ok(Done::Baked))),
    ];
    crate::publish_job(&cache, &b, outcomes, &crate::Publication::default(), &crate::Withheld::default());
    assert_eq!(dataset::read_manifests(&cache, &[9; 8]).unwrap(), [a], "B's manifest would point readers at its damaged army unit");
}

#[test]
fn day_end_can_be_the_first_hour() {
    let root = dir("first-day-end");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(23, 47).unwrap();
    let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("first-day-end"), 1);
    assert_eq!(bake_one(&cache, &key, span, &AtomicBool::new(false), None).unwrap(), Done::Baked);
    let mut cursor = cache.open(&key, span, dataset::StateCodec).unwrap().expect("the daily pass is stored");
    assert_eq!(cursor.frontier().coarse_through, Some(47), "both day ends are stored");
    cursor.verify_chain().unwrap();
    for hour in [23, 47] {
        let position = cursor.seek(hour).unwrap();
        assert_eq!(position.shows, hour, "hour {hour} shows its own day end");
        assert_eq!(**cursor.state().unwrap(), state_of(&["name"], hourly, hour), "hour {hour}");
    }
}

#[test]
fn checks_distinguish_damage_from_missing() {
    let root = dir("damage-or-missing");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let recording = crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], None);
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let never = AtomicBool::new(false);
    let absent = crate::verify::verify_with(&recording, span, &cache, &instance, &never, |_, _, _| Ok(false)).unwrap();
    assert_eq!((absent.not_exact, absent.damaged, absent.first_difference.is_some()), (1, 0, false), "a unit never baked is missing, not damaged: {absent:?}");
    let key = dataset::cache_key(&recording, &instance, span);
    let Ok(Ok(writer)) = acquire(&cache, &key, span, || named("hour 0")) else { panic!("a fresh timeline gets a writer") };
    writer.close().unwrap();
    let path = cache.path(&key);
    let mut bytes = std::fs::read(&path).unwrap();
    let at = bytes.windows(6).position(|window| window == b"hour 0").expect("the initial state");
    bytes[at] = b'H';
    std::fs::write(&path, &bytes).unwrap();
    let damaged = crate::verify::verify_with(&recording, span, &cache, &instance, &never, |_, _, _| Ok(false)).unwrap();
    assert_eq!(damaged.damaged, 1, "a damaged initial payload is damage: {damaged:?}");
    assert!(damaged.first_difference.as_ref().is_some_and(|(_, why)| why.contains("damaged")), "and it is named, so the check fails: {damaged:?}");
}

#[test]
fn a_stop_ends_verification_when_no_chunk_is_stored() {
    let root = dir("verify-absent-stop");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let recording = crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], None);
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let verified = crate::verify::verify_with(&recording, Span::new(0, 47).unwrap(), &cache, &instance, &AtomicBool::new(true), |_, _, _| Ok(false)).unwrap();
    assert!(verified.stopped, "a stop is read before an absent chunk is passed over: {verified:?}");
}

#[test]
fn the_seed_hour_of_the_first_hour_of_the_range_does_not_overflow() {
    assert_eq!(drive::seed_hour(i32::MIN, i32::MIN, false), i32::MIN);
    assert_eq!(drive::seed_hour(10, 15, false), 14);
    assert_eq!(drive::seed_hour(10, 15, true), 10);
}

#[test]
fn the_baker_takes_the_main_history_else_the_lowest_branch() {
    let branch = |id: &str, last_hour: i32, main: bool| dashboard_core::dto::BranchMetadata {
        id: id.into(),
        session_id: "1".into(),
        first_hour: 0,
        last_hour,
        main,
        fork: None,
        joins: Vec::new(),
        sample_boundary: "end".into(),
        gaps: Vec::new(),
        event_losses: None,
        catalogue_hour: None,
    };
    let branches = [branch("7", 99_999, false), branch("3", 10, true), branch("2", 50, false)];
    assert_eq!(crate::open::chosen(&branches, None).map(|b| b.id.as_str()), Some("3"), "the main history, not the longest branch");
    let side = [branch("7", 99_999, false), branch("12", 10, false), branch("4", 50, false)];
    assert_eq!(crate::open::chosen(&side, None).map(|b| b.id.as_str()), Some("4"), "with no main history, the lowest id");
    assert_eq!(crate::open::chosen(&side, Some(12)).map(|b| b.id.as_str()), Some("12"), "a named branch is that branch");
}

fn variants(span: Span) -> (dataset::Manifest, dataset::Manifest) {
    let variant = |content: u8| dataset::Manifest { recording: crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], Some(([content; 32], "english".into()))), span };
    (variant(1), variant(2))
}

fn published_a(cache: &Cache, a: &dataset::Manifest, span: Span) {
    let factories = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let key = dataset::cache_key(&a.recording, &factories, span);
    let Ok(Ok(writer)) = acquire(cache, &key, span, || named("hour 0")) else { panic!("variant A gets a writer") };
    writer.close().unwrap();
    publish_one(cache, a, &key, span, &crate::Publication::default(), Done::Baked);
    assert_eq!(dataset::read_manifests(cache, &[9; 8]).unwrap(), std::slice::from_ref(a));
}

#[test]
fn damage_recovery_finds_holds_back_the_variant() {
    let root = dir("recovery-damage");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let (a, b) = variants(span);
    published_a(&cache, &a, span);
    let army = dataset::catalogue::ARMY.instance(dataset::catalogue::ARMY.defaults());
    let factories = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let (army_key, factories_key) = (dataset::cache_key(&b.recording, &army, span), dataset::cache_key(&b.recording, &factories, span));
    assert_eq!(bake_one(&cache, &army_key, span, &AtomicBool::new(false), None).unwrap(), Done::Baked);
    let path = cache.path(&army_key);
    let mut bytes = std::fs::read(&path).unwrap();
    let at = bytes.windows(7).rposition(|window| window == b"hour 47").expect("the last hour's payload, which recovery reads");
    bytes[at] = b'H';
    std::fs::write(&path, &bytes).unwrap();
    let reader = cache.open(&army_key, span, dataset::StateCodec).unwrap().expect("a reader holds the damaged unit");
    let stop = AtomicBool::new(false);
    let mut lanes = [Lane::new(army_key.clone()), Lane::new(factories_key.clone())];
    drive::produce_chains(&cache, span, &mut lanes, &mut vec![fold(), fold()], &mut Hours { stop: None }, &stop);
    let outcomes: Vec<(CacheKey, bool, crate::Outcome)> = lanes
        .iter_mut()
        .zip([(1, army_key), (0, factories_key)])
        .map(|(lane, (instance, key))| {
            let done = match drive::finish(&cache, span, lane) {
                Finished::Done(done) => done,
                Finished::Rebuild => Ok(Done::Skipped(Skip::Corrupt)),
            };
            (key, false, (Unit { instance, chunk: span, label: "test".into() }, lane.cost, done))
        })
        .collect();
    assert!(matches!(outcomes[0].2.2, Ok(Done::Skipped(Skip::ReadersPresent))), "{:?}", outcomes[0].2.2);
    crate::publish_job(&cache, &b, outcomes, &crate::Publication::default(), &crate::Withheld::default());
    assert_eq!(dataset::read_manifests(&cache, &[9; 8]).unwrap(), [a], "B was published over a unit whose recovery found damage");
    drop(reader);
}

#[test]
fn damage_found_after_publication_takes_the_variant_back() {
    let root = dir("late-damage");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let (a, b) = variants(span);
    published_a(&cache, &a, span);
    let factories = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let army = dataset::catalogue::ARMY.instance(dataset::catalogue::ARMY.defaults());
    let healthy = dataset::cache_key(&b.recording, &factories, span);
    let Ok(Ok(writer)) = acquire(&cache, &healthy, span, || named("hour 0")) else { panic!("a fresh timeline gets a writer") };
    writer.close().unwrap();
    let unit = |instance: usize| Unit { instance, chunk: span, label: "test".into() };
    let publication = crate::Publication::default();
    crate::publish_job(&cache, &b, vec![(healthy, false, (unit(0), crate::Cost::default(), Ok(Done::Baked)))], &publication, &crate::Withheld::default());
    let held = crate::Cost { damaged: 1, ..crate::Cost::default() };
    crate::publish_job(&cache, &b, vec![(dataset::cache_key(&b.recording, &army, span), false, (unit(1), held, Ok(Done::Skipped(Skip::ReadersPresent))))], &publication, &crate::Withheld::default());
    assert!(dataset::read_manifests(&cache, &[9; 8]).unwrap().iter().all(|held| *held != b), "once the run knows a unit of B is damaged, no manifest names B");
}

fn publish_one(cache: &Cache, manifest: &dataset::Manifest, key: &CacheKey, span: Span, publication: &crate::Publication, done: Done) {
    publication.settle(cache, manifest, &[crate::Settled { key, chunk: span, done: Some(done), damaged: false, stream: false }]).unwrap();
    publication.finish(cache, manifest).unwrap();
}

#[test]
fn a_unit_is_counted_rebuilt_when_it_has_been_rebuilt() {
    let root = dir("rebuilt-count");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("rebuilt-count"), 1);
    damaged_day(&cache, &key, span);
    let stop = AtomicBool::new(false);
    let mut lanes = [Lane::new(key.clone())];
    drive::produce_chains(&cache, span, &mut lanes, &mut vec![fold()], &mut Hours { stop: None }, &stop);
    assert!(matches!(drive::finish(&cache, span, &mut lanes[0]), Finished::Rebuild), "verification found the damage and removed the file");
    stop.store(true, Ordering::Relaxed);
    let (cost, done) = drive::rebuild(&cache, &key, span, &stop, || Ok((fold(), Box::new(Hours { stop: None }) as Box<dyn drive::Feed>)));
    assert_eq!(done.unwrap(), Done::Stopped);
    assert!(!cache.path(&key).exists(), "nothing was rebuilt");
    assert_eq!(cost.rebuilt, 0, "a stopped rebuild is not counted as one");
}

fn stored_unit(cache: &Cache, recording: &dataset::Recording, instance: &dataset::Instance, span: Span) -> std::path::PathBuf {
    let key = dataset::cache_key(recording, instance, span);
    let Ok(Ok(writer)) = acquire(cache, &key, span, || named("hour 0")) else { panic!("a fresh timeline gets a writer") };
    writer.close().unwrap();
    cache.path(&key)
}

#[test]
fn a_timeline_cut_to_its_magic_is_damage() {
    let root = dir("cut-to-magic");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let recording = crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], None);
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let path = stored_unit(&cache, &recording, &instance, span);
    std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(8).unwrap();
    let verified = crate::verify::verify_with(&recording, span, &cache, &instance, &AtomicBool::new(false), |_, _, _| Ok(false)).unwrap();
    assert_eq!((verified.damaged, verified.not_exact), (1, 0), "a stored file that does not open as its unit is damage, not absence: {verified:?}");
    assert!(verified.first_difference.is_some(), "and it fails the check");
}

#[test]
fn damage_in_the_reference_cache_is_damage() {
    let root = dir("reference-damage");
    let (mine, theirs) = (root.0.join("mine"), root.0.join("theirs"));
    let (cache, other) = (Cache::new(&mine, u64::MAX).unwrap(), Cache::new(&theirs, u64::MAX).unwrap());
    let span = Span::new(0, 47).unwrap();
    let recording = crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], None);
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    stored_unit(&cache, &recording, &instance, span);
    let path = stored_unit(&other, &recording, &instance, span);
    let mut bytes = std::fs::read(&path).unwrap();
    let at = bytes.windows(6).position(|window| window == b"hour 0").expect("the initial state");
    bytes[at] = b'H';
    std::fs::write(&path, &bytes).unwrap();
    let compared = crate::verify::compare_in(&recording, span, &cache, &crate::verify::other_cache_root(&theirs), &instance, &AtomicBool::new(false)).unwrap();
    assert_eq!((compared.damaged, compared.not_exact), (1, 8), "the reference cache's damage is damage, and the four series files this fixture never wrote are missing from each cache: {compared:?}");
    assert!(compared.first_difference.as_ref().is_some_and(|(_, why)| why.contains("damaged")), "{compared:?}");
}

#[test]
fn a_stop_ends_a_comparison_when_no_chunk_is_stored() {
    let root = dir("compare-absent-stop");
    let cache = Cache::new(root.0.join("mine"), u64::MAX).unwrap();
    let recording = crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], None);
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let compared = crate::verify::compare_in(&recording, Span::new(0, 47).unwrap(), &cache, &crate::verify::other_cache_root(&root.0.join("theirs")), &instance, &AtomicBool::new(true)).unwrap();
    assert!(compared.stopped, "a stop is read before an absent chunk is passed over: {compared:?}");
}

#[test]
fn a_variant_taken_back_leaves_the_earlier_one_published() {
    let root = dir("displaced");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let (a, b) = variants(span);
    published_a(&cache, &a, span);
    let factories = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let army = dataset::catalogue::ARMY.instance(dataset::catalogue::ARMY.defaults());
    let healthy = dataset::cache_key(&b.recording, &factories, span);
    let Ok(Ok(writer)) = acquire(&cache, &healthy, span, || named("hour 0")) else { panic!("a fresh timeline gets a writer") };
    writer.close().unwrap();
    let unit = |instance: usize| Unit { instance, chunk: span, label: "test".into() };
    let publication = crate::Publication::default();
    crate::publish_job(&cache, &b, vec![(healthy, false, (unit(0), crate::Cost::default(), Ok(Done::Baked)))], &publication, &crate::Withheld::default());
    assert_eq!(dataset::published(&cache, &a).unwrap(), true, "B's publication leaves A published while B bakes");
    let held = crate::Cost { damaged: 1, ..crate::Cost::default() };
    crate::publish_job(&cache, &b, vec![(dataset::cache_key(&b.recording, &army, span), false, (unit(1), held, Ok(Done::Skipped(Skip::ReadersPresent))))], &publication, &crate::Withheld::default());
    assert_eq!(dataset::read_manifests(&cache, &[9; 8]).unwrap(), [a], "readers are never left with nothing while A's files exist");
}

#[test]
fn one_pass_writes_both_the_hours_and_the_days() {
    let root = dir("one-pass");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(5, 71).unwrap();
    let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("one-pass"), 1);
    let stop = AtomicBool::new(false);
    let mut lanes = [Lane::new(key.clone())];
    drive::produce_chains(&cache, span, &mut lanes, &mut vec![fold()], &mut Hours { stop: None }, &stop);
    assert!(matches!(drive::finish(&cache, span, &mut lanes[0]), Finished::Done(Ok(Done::Baked))));
    let mut cursor = cache.open(&key, span, dataset::StateCodec).unwrap().expect("the unit is stored");
    assert_eq!((cursor.frontier().fine_through, cursor.frontier().coarse_through), (71, Some(71)), "one pass over the chunk wrote every hour and every day");
    cursor.verify_chain().expect("the day chain agrees with the hour chain at every day end");
}

#[test]
fn an_unchanged_stretch_commits_rarely() {
    let root = dir("rare-commits");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 2015).unwrap();
    let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("rare-commits"), 1);
    let still: crate::test_fold::Rows = |_| vec![(1, vec![crate::test_fold::text("still")])];
    let mut lanes = [Lane::new(key)];
    let mut folds: Vec<Box<dyn dataset::Fold>> = vec![Box::new(Scripted::new(&["name"], still))];
    drive::produce_chains(&cache, span, &mut lanes, &mut folds, &mut Hours { stop: None }, &AtomicBool::new(false));
    let commits = lanes[0].writer.as_ref().expect("the lane holds its writer").stats().commits;
    assert_eq!(commits, 1, "twelve weeks in which nothing changed paid commits beyond the one that created the unit");
    assert!(matches!(drive::finish(&cache, span, &mut lanes[0]), Finished::Done(Ok(Done::Baked))));
}

#[test]
fn datasets_over_shared_tables_share_one_reader_per_table() {
    let recording = dataset::testing::Plan::new(vec![dataset::testing::RunPlan::new(vec![dataset::testing::HourPlan::recorded(Vec::new())])]).write();
    let (army, factories) = (&dataset::army::DATASET, &dataset::factories::DATASET);
    let alone = |dataset: &'static dataset::Dataset| drive::Readers::new(&recording.recording, &recording.stretches, &[dataset], &recording.facts).tables();
    assert_eq!((alone(army), alone(factories)), (5, 3));
    assert_eq!(drive::Readers::new(&recording.recording, &recording.stretches, &[army, factories], &recording.facts).tables(), 6, "the holder tables both read are opened once");
}

fn chains(span: Span) -> (dataset::Manifest, dataset::Manifest) {
    let chain = |segments: &[(u32, i32, i32)]| dataset::Manifest { recording: crate::open::recording(vec![9; 8], 1, segments, None), span };
    (chain(&[(0, 0, 47)]), chain(&[(0, 0, 23), (1, 24, 47)]))
}

fn publish_chain(cache: &Cache, manifest: &dataset::Manifest, publication: &crate::Publication) {
    let factories = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    stored_unit(cache, &manifest.recording, &factories, manifest.span);
    publish_one(cache, manifest, &dataset::cache_key(&manifest.recording, &factories, manifest.span), manifest.span, publication, Done::Baked);
}

fn finds_held_damage(cache: &Cache, manifest: &dataset::Manifest, publication: &crate::Publication) {
    let army = dataset::catalogue::ARMY.instance(dataset::catalogue::ARMY.defaults());
    let unit = Unit { instance: 1, chunk: manifest.span, label: "test".into() };
    let held = crate::Cost { damaged: 1, ..crate::Cost::default() };
    crate::publish_job(cache, manifest, vec![(dataset::cache_key(&manifest.recording, &army, manifest.span), false, (unit, held, Ok(Done::Skipped(Skip::ReadersPresent))))], publication, &crate::Withheld::default());
}

fn manifests(cache: &Cache) -> Vec<dataset::Manifest> {
    dataset::read_manifests(cache, &[9; 8]).unwrap()
}

fn a_untouched(cache: &Cache, a: &dataset::Manifest, what: &str) {
    assert_eq!(manifests(cache), std::slice::from_ref(a), "{what}");
    assert_eq!(dataset::published(cache, a).unwrap(), true, "{what}");
}

#[test]
fn a_take_back_never_puts_back_the_chain_it_takes_back() {
    let root = dir("put-back");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let (a, b) = chains(Span::new(0, 47).unwrap());
    publish_chain(&cache, &b, &crate::Publication::default());
    publish_chain(&cache, &a, &crate::Publication::default());
    finds_held_damage(&cache, &b, &crate::Publication::default());
    assert!(manifests(&cache).iter().all(|held| *held != b), "a bake that found a unit of B damaged and held put B's manifest back in place: {:?}", manifests(&cache));
    a_untouched(&cache, &a, "and B's take-back touched A");
}

#[test]
fn a_finishing_bake_keeps_the_copy_another_chain_made_of_it() {
    let root = dir("finish-keeps-copy");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let (a, b) = chains(Span::new(0, 47).unwrap());
    let (of_a, of_b) = (crate::Publication::default(), crate::Publication::default());
    publish_chain(&cache, &a, &of_a);
    publish_chain(&cache, &b, &of_b);
    finds_held_damage(&cache, &b, &of_b);
    a_untouched(&cache, &a, "A's complete bake was lost to B's, which was taken back");
}

#[test]
fn an_interrupted_republication_leaves_the_complete_chain_restorable() {
    let root = dir("interrupted-republication");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let (a, b) = chains(Span::new(0, 47).unwrap());
    publish_chain(&cache, &a, &crate::Publication::default());
    let of_b = crate::Publication::default();
    publish_chain(&cache, &b, &of_b);
    dataset::write_manifest(&cache, &a).unwrap();
    finds_held_damage(&cache, &b, &of_b);
    a_untouched(&cache, &a, "a republication of A beside B's bake left A's complete bake unpublished");
}

#[test]
fn a_publication_between_another_runs_displace_and_write_is_kept() {
    let root = dir("displace-write-race");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let (a, b) = chains(Span::new(0, 47).unwrap());
    publish_chain(&cache, &a, &crate::Publication::default());
    dataset::write_manifest(&cache, &b).unwrap();
    finds_held_damage(&cache, &b, &crate::Publication::default());
    a_untouched(&cache, &a, "B's write replaced A's complete bake, published before it");
}

#[test]
fn a_bake_that_skipped_a_busy_unit_keeps_the_displaced_copy() {
    let root = dir("busy-skip");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let (a, b) = chains(span);
    publish_chain(&cache, &a, &crate::Publication::default());
    let factories = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let army = dataset::catalogue::ARMY.instance(dataset::catalogue::ARMY.defaults());
    stored_unit(&cache, &b.recording, &factories, span);
    let unit = |instance: usize| Unit { instance, chunk: span, label: "test".into() };
    let outcomes = vec![
        (dataset::cache_key(&b.recording, &factories, span), false, (unit(0), crate::Cost::default(), Ok(Done::Baked))),
        (dataset::cache_key(&b.recording, &army, span), false, (unit(1), crate::Cost::default(), Ok(Done::Skipped(Skip::WriterBusy)))),
    ];
    crate::publish_job(&cache, &b, outcomes, &crate::Publication::default(), &crate::Withheld::default());
    finds_held_damage(&cache, &b, &crate::Publication::default());
    a_untouched(&cache, &a, "a bake of B that left a unit to another writer, then lost B to damage, took A with it");
}

#[test]
fn a_run_that_skipped_a_unit_does_not_end_complete() {
    let mut second = unit();
    second.instance = 1;
    let units = [unit(), second];
    let (_, ended) = crate::run_units(
        &units,
        1,
        &AtomicBool::new(false),
        &|_| {},
        &crate::Withheld::default(),
        |u: &Unit, _: &mut ()| {
            let done = if u.instance == 0 { Done::Baked } else { Done::Skipped(Skip::WriterBusy) };
            vec![(u.clone(), crate::Cost::default(), Ok(done))]
        },
        |_| None,
    );
    assert!(matches!(ended, Ended::Skipped), "a run that left a unit to another writer reported every unit baked: {ended:?}");
}

#[test]
fn a_cell_the_fold_could_not_place_fails_its_unit_by_name() {
    let cases: [(&str, i32, fn(&mut dataset::Shown<u32>)); 3] = [
        ("row 9 is not shown", 40, |s| s.set_cell(9, 0, crate::test_fold::number(1))),
        ("row 9 is not shown", 0, |s| s.set_cell(9, 0, crate::test_fold::number(1))),
        ("the columns changed this hour and row 1 was not set whole", 40, |s| {
            s.reset(vec![widget_core::model::Column::new("other", "other")]);
            s.set_cell(1, 0, crate::test_fold::number(1));
        }),
    ];
    for (named, at, mistake) in cases {
        let root = dir("misplaced");
        let cache = Cache::new(&root.0, u64::MAX).unwrap();
        let span = Span::new(0, 99).unwrap();
        let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("misplaced"), 1);
        let stop = AtomicBool::new(false);
        let mut lanes = [Lane::new(key.clone())];
        let mut folds: Vec<Box<dyn dataset::Fold>> = vec![Box::new(crate::test_fold::Mistaken::new(at, mistake))];
        drive::produce_chains(&cache, span, &mut lanes, &mut folds, &mut Hours { stop: None }, &stop);
        let done = match drive::finish(&cache, span, &mut lanes[0]) {
            Finished::Done(done) => done,
            Finished::Rebuild => panic!("{named}: a fold's mistake is not damage to rebuild"),
        };
        let why = done.expect_err("a unit whose fold could not place a cell is never baked").to_string();
        assert!(why.contains(dataset::MISPLACED) && why.contains(named) && why.contains(&format!("hour {at}")), "{named} at hour {at}: {why}");
        let through = cache.open(&key, span, dataset::StateCodec).unwrap().map(|cursor| cursor.frontier().fine_through);
        assert!(through.is_none_or(|through| through < at), "{named}: nothing from hour {at} on is stored, through {through:?}");
    }
}

#[test]
fn verification_reports_a_fault_first_raised_by_the_day_take() {
    use dashboard_base::test_fixtures::{NamedCountry, named_frame, recording_with_facts_frames};
    dashboard_base::test_fixtures::game::enter();
    let root = dir("verify-day-fault");
    std::fs::create_dir_all(&root.0).unwrap();
    let country = |hour: i32| NamedCountry { slot: 7, id: 701, tag: "ZZA", name_tag: "", colour: [0.25, 0.5, 0.75], group: "zeal", military: i64::from(hour % 5) };
    let frames = (100..148).map(|hour| named_frame(hour, &[country(hour)])).collect();
    let names = ("localisation/english/zz_l_english.yml", "\u{feff}l_english:\n ZZA:0 \"Zedland\"\n");
    let (path, _) = recording_with_facts_frames(&root.0, &[names], frames, true);
    let opened = crate::open_with(&path, &crate::Inputs { content_cache: root.0.join("bake-content"), ..crate::Inputs::default() }).unwrap();
    let cache = Cache::new(root.0.join("cache"), u64::MAX).unwrap();
    let chunk = dataset::chunks(opened.span)[0];
    let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("day-fault"), 1);
    let stop = AtomicBool::new(false);
    let mut lanes = [Lane::new(key.clone())];
    drive::produce_chains(&cache, chunk, &mut lanes, &mut vec![fold()], &mut Hours { stop: None }, &stop);
    assert!(matches!(drive::finish(&cache, chunk, &mut lanes[0]), Finished::Done(Ok(Done::Baked))));
    let mut cursor = cache.open(&key, chunk, dataset::StateCodec).unwrap().unwrap();
    let dataset = &crate::test_fold::FAULTS_AT_DAY;
    let instance = dataset.descriptor.instance(dataset.descriptor.defaults());
    let verified = opened.source.in_scope(|| crate::verify::against_fresh(&opened, dataset, &instance, chunk, &mut cursor, &stop, &mut crate::verify::Verified::default()));
    let why = verified.expect_err("a fold whose day take faults fails its verification").to_string();
    let day_end = chunk.day_end(0);
    assert!(why.contains(crate::test_fold::DAY_FAULT) && why.contains(&format!("hour {day_end}")), "the fault is named with the day's last hour, {day_end}: {why}");
}

#[test]
fn a_fold_fault_stops_its_series_before_the_bad_hour_even_if_the_chain_is_busy() {
    let span = Span::new(0, 47).unwrap();
    let recording = crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], None);
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    for (name, busy) in [("the chain writing", false), ("the chain busy", true)] {
        let root = dir("fault-series");
        let cache = Cache::new(&root.0, u64::MAX).unwrap();
        let key = dataset::cache_key(&recording, &instance, span);
        let keys = dataset::stream_keys(&recording, &instance, span);
        let held = busy.then(|| acquire(&cache, &key, span, || Arc::new(State::default())).unwrap().unwrap());
        let mut lanes = [Lane::new(key.clone())];
        let mut streams = [crate::streams::StreamLane::new(0, keys.clone(), span)];
        let mut folds = [drive::Folding::Chain(Box::new(crate::test_fold::MistakenSeries::new(40)))];
        drive::produce(&cache, span, &mut lanes, &mut streams, &mut folds, &mut Hours { stop: None }, &AtomicBool::new(false));
        let done = match crate::streams::finish(&cache, span, &mut streams[0]) {
            crate::streams::Finished::Done(done) => done,
            crate::streams::Finished::Rebuild => panic!("{name}: a fold's fault is not damage to rebuild"),
        };
        let why = done.expect_err("the series of a fold that faulted is never baked").to_string();
        assert!(why.contains(dataset::MISPLACED) && why.contains("hour 40"), "{name}: the series ends with its fold's own fault: {why}");
        let through = cache.open_stream(&keys[0].1, span).unwrap().map(|cursor| cursor.frontier().fine_through);
        assert!(through.is_none_or(|through| through < 40), "{name}: the series stored hours from the bad hour on, through {through:?}");
        drop(held);
    }
}

#[test]
fn a_full_disk_wins_over_a_sibling_fold_fault() {
    let fault = || Err(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{} (noticed at hour 40)", dataset::MISPLACED)));
    let disk = || Err(std::io::Error::other("no space left on the device"));
    for (name, done) in [("fault then disk", crate::combine(fault(), disk())), ("disk then fault", crate::combine(disk(), fault()))] {
        let error = done.expect_err(name);
        assert_ne!(error.kind(), std::io::ErrorKind::InvalidData, "{name}: a storage failure was hidden behind a fold's fault: {error}");
    }
    let (_, ended) = crate::run_units(&[unit()], 1, &AtomicBool::new(false), &|_| {}, &crate::Withheld::default(), |u: &Unit, _: &mut ()| vec![(u.clone(), crate::Cost::default(), crate::combine(fault(), disk()))], |_| None);
    assert!(matches!(ended, Ended::Failed(_)), "a unit whose series could not be stored ends the run: {ended:?}");
}

#[test]
fn failure_to_withdraw_a_held_damaged_variant_fails_the_run() {
    let root = dir("withdraw-held");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let (_, b) = chains(Span::new(0, 47).unwrap());
    publish_chain(&cache, &b, &crate::Publication::default());
    let path = dataset::manifest_path(&cache, &b);
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 1);
    let held = options.open(&path).unwrap();
    #[cfg(unix)]
    let restore = {
        use std::os::unix::fs::PermissionsExt;
        let folder = path.parent().unwrap().to_path_buf();
        let before = std::fs::metadata(&folder).unwrap().permissions();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        (folder, before)
    };
    let army = dataset::catalogue::ARMY.instance(dataset::catalogue::ARMY.defaults());
    let unit = Unit { instance: 1, chunk: b.span, label: "test".into() };
    let damaged = crate::Cost { damaged: 1, ..crate::Cost::default() };
    let settled = crate::publish_job(&cache, &b, vec![(dataset::cache_key(&b.recording, &army, b.span), false, (unit, damaged, Ok(Done::Skipped(Skip::ReadersPresent))))], &crate::Publication::default(), &crate::Withheld::default());
    #[cfg(unix)]
    std::fs::set_permissions(&restore.0, restore.1).unwrap();
    drop(held);
    assert!(path.exists(), "the hold kept the manifest");
    assert!(settled[0].2.is_err(), "a withdrawal that failed was reported as {:?}", settled[0].2);
}

#[test]
fn verification_and_comparison_fail_when_a_requested_unit_is_missing_or_short() {
    let root = dir("short-checks");
    let (mine, theirs) = (root.0.join("mine"), root.0.join("theirs"));
    let (cache, other) = (Cache::new(&mine, u64::MAX).unwrap(), Cache::new(&theirs, u64::MAX).unwrap());
    let span = Span::new(0, 47).unwrap();
    let recording = crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], None);
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let never = AtomicBool::new(false);
    stored_unit(&cache, &recording, &instance, span);
    stored_unit(&other, &recording, &instance, span);
    let verified = crate::verify::verify_with(&recording, span, &cache, &instance, &never, |_, _, _| Ok(false)).unwrap();
    assert!(verified.not_exact > 0, "a chain stored through its first hour alone verified as whole: {verified:?}");
    let compared = crate::verify::compare_in(&recording, span, &cache, &crate::verify::other_cache_root(&theirs), &instance, &never).unwrap();
    assert!(compared.equal <= 1, "two chains stored through their first hour alone counted their fallback positions as equal: {compared:?}");
}

#[test]
fn discard_between_chain_and_stream_settlement_cannot_report_baked() {
    let root = dir("settle-read");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let recording = crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], None);
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let key = dataset::cache_key(&recording, &instance, span);
    let mut lanes = [Lane::new(key.clone())];
    lanes[0].fold = Some(0);
    let mut streams = [crate::streams::StreamLane::new(0, dataset::stream_keys(&recording, &instance, span), span)];
    let mut folds = [drive::Folding::Chain(Box::new(crate::test_fold::MistakenSeries::new(i32::MAX)))];
    drive::produce(&cache, span, &mut lanes, &mut streams, &mut folds, &mut Hours { stop: None }, &AtomicBool::new(false));
    assert!(matches!(drive::finish(&cache, span, &mut lanes[0]), Finished::Done(Ok(Done::Baked))), "the chain scans and its writer closes");
    assert!(cache.discard(&key).unwrap(), "a discard the app asked for earlier removes the closed chain while the streams are still being written");
    let [mut chain] = lanes;
    chain.done = Some(Ok(Done::Baked));
    let [stream] = streams;
    let mut unit = crate::UnitLanes { chain: Some(chain), stream: Some(stream) };
    let done = match crate::finish_unit(&cache, span, &mut unit) {
        crate::Settles::Done(_, done) => done,
        crate::Settles::Rebuild(_) => panic!("a removed chain is not damage to rebuild"),
    };
    assert!(!matches!(done, Ok(Done::Baked)), "a unit whose chain was gone at settlement was reported baked");
}

#[test]
fn compare_rejects_a_missing_daily_frontier_on_either_side() {
    let root = dir("compare-days");
    let (mine, theirs) = (root.0.join("mine"), root.0.join("theirs"));
    let span = Span::new(0, 47).unwrap();
    let recording = crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], None);
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let key = dataset::cache_key(&recording, &instance, span);
    for (side, days) in [(&mine, true), (&theirs, false)] {
        let cache = Cache::new(side, u64::MAX).unwrap();
        let Ok(Ok(mut writer)) = acquire(&cache, &key, span, || named("hour 0")) else { panic!("a fresh timeline gets a writer") };
        for hour in 1..=47 {
            if days && span.day_end(span.day_of(hour)) == hour {
                writer.append_day(span.day_of(hour), None).unwrap();
            }
            writer.append_hour(hour, None).unwrap();
        }
        writer.close().unwrap();
    }
    let cache = Cache::new(&mine, u64::MAX).unwrap();
    let compared = crate::verify::compare_chains(&recording, span, &cache, &crate::verify::other_cache_root(&theirs), &instance, &AtomicBool::new(false)).unwrap();
    assert!(compared.not_exact > 0, "the other cache's chain has every hour and no day, and compared equal: {compared:?}");
}

#[test]
fn a_busy_stream_still_validates_hours_before_its_chain_writes() {
    let root = dir("busy-validates");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let recording = crate::open::recording(vec![9; 8], 1, &[(1, 0, 47)], None);
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let key = dataset::cache_key(&recording, &instance, span);
    let keys = dataset::stream_keys(&recording, &instance, span);
    let held = cache.stream_writer(&keys[0].1, span, &[]).unwrap();
    let mut lanes = [Lane::new(key.clone())];
    lanes[0].fold = Some(0);
    let mut streams = [crate::streams::StreamLane::new(0, keys, span)];
    let mut folds = [drive::Folding::Chain(Box::new(crate::test_fold::RefusingSeries::new(40)))];
    drive::produce(&cache, span, &mut lanes, &mut streams, &mut folds, &mut Hours { stop: None }, &AtomicBool::new(false));
    let why = match drive::finish(&cache, span, &mut lanes[0]) {
        Finished::Done(done) => done.expect_err("the chain of a fold whose series is refused is never baked").to_string(),
        Finished::Rebuild => panic!("a refusal is not damage to rebuild"),
    };
    assert!(why.contains("coverage") && why.contains("hour 40"), "the chain ends with its series' refusal: {why}");
    let through = cache.open(&key, span, dataset::StateCodec).unwrap().map(|cursor| cursor.frontier().fine_through);
    assert!(through.is_none_or(|through| through < 40), "the chain stored hours from the refused hour on, through {through:?}");
    drop(held);
}

#[test]
fn a_worker_paused_before_counting_cannot_count_after_withholding() {
    let withheld = crate::Withheld::default();
    let seen = std::sync::Mutex::new(Vec::new());
    let (_, ended) = crate::run_units(
        &[unit()],
        1,
        &AtomicBool::new(false),
        &|p: crate::Progress| seen.lock().unwrap().push(p.done),
        &withheld,
        |u: &Unit, _: &mut ()| {
            withheld.add(u, "the fold set a cell it could not place (noticed at hour 40)");
            vec![(u.clone(), crate::Cost::default(), Ok(Done::Baked))]
        },
        |_| None,
    );
    assert!(seen.lock().unwrap().is_empty(), "a unit of an instance withheld before it was counted was reported: {:?}", seen.lock().unwrap());
    assert!(matches!(ended, Ended::Withheld(_)), "{ended:?}");
}

fn core_chains() -> Vec<dataset::Registration> {
    vec![dataset::Registration::Chain(&dataset::army::DATASET), dataset::Registration::Chain(&dataset::factories::DATASET), dataset::Registration::Chain(&dataset::countries::DATASET)]
}
