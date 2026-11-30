mod support;

use std::{
    fs,
    time::{Duration, SystemTime},
};
use support::{Keyed, Profile, Rng, Scratch, Table, bake_fine, table_states};
use timeline::{Cache, CacheKey, Span, ViewKey};

const EPOCH: i32 = 43_800_000;

fn view_key(recording: &[u8], product: &str, country: &str) -> CacheKey {
    CacheKey::new(recording.to_vec(), 1, ViewKey::new(product).param("country", country), 3)
}

fn states(hours: usize, seed: u64) -> Vec<Table> {
    table_states(seed, Profile { rows: 20, columns: 3, change_per_mille: 700, rows_per_change: 3, churn_per_mille: 40 }, hours)
}

fn bake(cache: &Cache, key: &CacheKey, span: Span, states: &[Table]) {
    let mut writer = cache.writer(key, span, Keyed::default, || states[0].clone()).expect("writer");
    bake_fine(&mut writer, states, span.last(), &mut Rng(1), 50);
    writer.close().expect("close");
}

fn set_used(cache: &Cache, key: &CacheKey, seconds: u64) {
    let file = fs::OpenOptions::new().write(true).open(cache.path(key)).expect("open");
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + seconds)).expect("set time");
}

#[test]
fn keys_separate_views_and_only_the_writer_replaces_a_foreign_file() {
    let scratch = Scratch::new("cache-keys");
    let cache = Cache::new(&scratch.0, u64::MAX).expect("cache");
    let span = Span::new(EPOCH, EPOCH + 200).expect("span");
    let (jap, ger) = (view_key(b"rec", "scoreboard", "JAP"), view_key(b"rec", "scoreboard", "GER"));
    assert_ne!(cache.path(&jap), cache.path(&ger));
    assert_eq!(cache.path(&jap).parent(), cache.path(&ger).parent());
    assert_ne!(cache.path(&jap), cache.path(&view_key(b"rec", "scoreboard", "JAP").with_content(b"mods".to_vec(), "english")));
    assert!(cache.open(&jap, span, Keyed::default()).expect("open").is_none());
    let (jap_states, ger_states) = (states(201, 1), states(201, 2));
    bake(&cache, &jap, span, &jap_states);
    let mut cursor = cache.open(&jap, span, Keyed::default()).expect("open").expect("baked");
    cursor.seek(EPOCH + 150).expect("seek");
    assert_eq!(cursor.state(), Some(&jap_states[150]));
    drop(cursor);
    fs::copy(cache.path(&jap), cache.path(&ger)).expect("plant a foreign file");
    let planted = fs::read(cache.path(&ger)).expect("read");
    assert!(cache.open(&ger, span, Keyed::default()).expect("open").is_none());
    assert_eq!(fs::read(cache.path(&ger)).expect("read"), planted, "the read path never deletes or changes a file");
    assert!(matches!(timeline::Writer::resume(&cache.path(&ger), &ger, Keyed::default()), Err(timeline::Error::ForeignKey)));
    bake(&cache, &ger, span, &ger_states);
    let mut cursor = cache.open(&ger, span, Keyed::default()).expect("open").expect("baked");
    cursor.seek(EPOCH + 150).expect("seek");
    assert_eq!(cursor.state(), Some(&ger_states[150]));
}

#[test]
fn a_reader_stating_another_span_misses_and_a_writer_replaces_the_file() {
    let scratch = Scratch::new("cache-span");
    let cache = Cache::new(&scratch.0, u64::MAX).expect("cache");
    let key = view_key(b"rec", "scoreboard", "JAP");
    let long = states(300, 4);
    let (short_span, long_span) = (Span::new(EPOCH, EPOCH + 99).expect("span"), Span::new(EPOCH, EPOCH + 299).expect("span"));
    bake(&cache, &key, short_span, &long);
    assert!(cache.open(&key, long_span, Keyed::default()).expect("open").is_none());
    assert!(cache.path(&key).exists(), "a reader never deletes a timeline for another span");
    assert!(cache.open(&key, short_span, Keyed::default()).expect("open").is_some());
    bake(&cache, &key, long_span, &long);
    assert!(cache.open(&key, short_span, Keyed::default()).expect("open").is_none());
    let mut cursor = cache.open(&key, long_span, Keyed::default()).expect("open").expect("baked");
    cursor.seek(EPOCH + 250).expect("seek");
    assert_eq!(cursor.state(), Some(&long[250]));
}

#[test]
fn eviction_drops_least_recently_used_files_and_skips_open_ones() {
    let scratch = Scratch::new("cache-evict");
    let unbounded = Cache::new(&scratch.0, u64::MAX).expect("cache");
    let span = Span::new(EPOCH, EPOCH + 24 * 10).expect("span");
    let keys: Vec<CacheKey> =
        (0..5).map(|index| view_key(format!("recording-{}", index % 2).as_bytes(), "scoreboard", &format!("C{index}"))).collect();
    for (index, key) in keys.iter().enumerate() {
        bake(&unbounded, key, span, &states(241, index as u64));
        set_used(&unbounded, key, index as u64 * 10);
    }
    let sizes: Vec<u64> = keys.iter().map(|key| fs::metadata(unbounded.path(key)).expect("metadata").len()).collect();
    let stale = unbounded.path(&keys[0]).with_extension("bptl.123-0-0.tmp");
    fs::write(&stale, b"left by a crashed creator").expect("stale temp");
    let held = unbounded.open(&keys[0], span, Keyed::default()).expect("open").expect("baked");
    set_used(&unbounded, &keys[0], 0);
    let budget = sizes[3] + sizes[4] + sizes[0];
    let cache = Cache::new(&scratch.0, budget).expect("cache");
    let report = cache.evict().expect("evict");
    assert!(!stale.exists());
    assert!(unbounded.path(&keys[0]).exists(), "a file a reader holds open survives");
    assert!(!unbounded.path(&keys[1]).exists());
    assert!(!unbounded.path(&keys[2]).exists());
    assert!(unbounded.path(&keys[3]).exists());
    assert!(unbounded.path(&keys[4]).exists());
    assert_eq!(report.busy_files, 1);
    assert_eq!(report.removed_files, 3);
    assert_eq!(report.kept_bytes, budget);
    drop(held);
    let tight = Cache::new(&scratch.0, 0).expect("cache");
    let writer = tight.writer(&keys[3], span, Keyed::default, || states(1, 9)[0].clone()).expect("writer");
    let report = tight.evict().expect("evict");
    assert_eq!(report.busy_files, 1, "an open writer's file survives");
    assert!(tight.path(&keys[3]).exists());
    assert!(!tight.discard(&keys[3]).expect("discard"));
    drop(writer);
    assert!(tight.discard(&keys[3]).expect("discard"));
    tight.evict().expect("evict");
    assert_eq!(tight.usage().expect("usage"), 0);
}

#[test]
fn a_corrupt_timeline_is_rebuilt_unless_a_reader_holds_it() {
    let scratch = Scratch::new("cache-corrupt");
    let cache = Cache::new(&scratch.0, u64::MAX).expect("cache");
    let key = view_key(b"rec", "scoreboard", "JAP");
    let span = Span::new(EPOCH, EPOCH + 24 * 4 - 1).expect("span");
    let states = states(24 * 4, 12);
    let mut writer = cache.writer(&key, span, Keyed::default, || states[0].clone()).expect("writer");
    bake_fine(&mut writer, &states, span.day_end(1), &mut Rng(2), 0);
    writer.commit().expect("older commit");
    bake_fine(&mut writer, &states, span.day_end(2), &mut Rng(3), 0);
    writer.close().expect("newer commit");
    let path = cache.path(&key);
    let len = fs::metadata(&path).expect("metadata").len();
    fs::OpenOptions::new().write(true).open(&path).expect("open").set_len(len - 1).expect("cut");
    let reader = cache.open(&key, span, Keyed::default()).expect("open").expect("a reader still takes the older commit");
    let before = fs::read(&path).expect("read");
    assert!(matches!(cache.writer(&key, span, Keyed::default, || states[0].clone()), Err(timeline::Error::ReadersPresent)));
    assert_eq!(fs::read(&path).expect("read"), before, "a refused rebuild changes nothing");
    drop(reader);
    let writer = cache.writer(&key, span, Keyed::default, || states[0].clone()).expect("rebuild once readers let go");
    assert_eq!(writer.frontier().fine_through, span.first(), "a new file, not a fall-back");
    drop(writer);
    bake(&cache, &key, span, &states);
    let mut cursor = cache.open(&key, span, Keyed::default()).expect("open").expect("rebuilt");
    cursor.seek(span.day_end(2)).expect("seek");
    assert_eq!(cursor.state(), Some(&states[(span.day_end(2) - span.first()) as usize]));
}

#[test]
fn a_timeline_with_a_damaged_initial_state_is_rebuilt_by_the_writer() {
    let scratch = Scratch::new("cache-initial");
    let cache = Cache::new(&scratch.0, u64::MAX).expect("cache");
    let key = view_key(b"rec", "scoreboard", "JAP");
    let span = Span::new(EPOCH, EPOCH + 24 * 40 - 1).expect("span");
    let states = states(24 * 40, 13);
    let mut writer = cache.writer(&key, span, Keyed::default, || states[0].clone()).expect("writer");
    while let Some(day) = writer.next_day() {
        writer.append_day(day, Some(&states[(span.day_end(day) - span.first()) as usize])).expect("day");
    }
    bake_fine(&mut writer, &states, span.last(), &mut Rng(4), 100);
    writer.close().expect("close");
    let path = cache.path(&key);
    let mut bytes = fs::read(&path).expect("read");
    let offset = u64::from_le_bytes(bytes[48..56].try_into().expect("offset")) as usize;
    bytes[offset] ^= 0x40;
    fs::write(&path, &bytes).expect("damage the initial state");
    assert!(cache.open(&key, span, Keyed::default()).expect("open").is_none());
    bake(&cache, &key, span, &states);
    let mut cursor = cache.open(&key, span, Keyed::default()).expect("open").expect("rebuilt");
    cursor.seek(span.first() + 500).expect("seek");
    assert_eq!(cursor.state(), Some(&states[500]));
}

#[test]
fn a_damaged_slot_that_remembers_an_old_commit_is_corrupt_on_resume_and_rebuilt() {
    let scratch = Scratch::new("cache-damaged-slot");
    let cache = Cache::new(&scratch.0, u64::MAX).expect("cache");
    let key = view_key(b"rec", "scoreboard", "JAP");
    let span = Span::new(EPOCH, EPOCH + 24 * 2 - 1).expect("span");
    let initial = states(1, 21).remove(0);
    let mut changed = initial.clone();
    changed.rows.insert(u64::MAX, vec![7; initial.columns]);
    let old = scratch.file("old.bptl");
    let mut writer = timeline::Writer::create(&old, &key, span, Keyed::default(), &initial).expect("create");
    for hour in span.first() + 1..=span.first() + 10 {
        writer.append_hour(hour, None).expect("quiet hour");
    }
    writer.commit().expect("the old commit through hour 10");
    drop(writer);
    let old_slot = fs::read(&old).expect("read")[64..128].to_vec();
    let path = cache.path(&key);
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    drop(timeline::Writer::create(&path, &key, span, Keyed::default(), &initial).expect("create"));
    let mut damaged = old_slot.clone();
    damaged[0] = 0;
    let mut bytes = fs::read(&path).expect("read");
    bytes[64..128].copy_from_slice(&damaged);
    fs::write(&path, &bytes).expect("plant the damaged slot");
    match timeline::Writer::resume(&path, &key, Keyed::default()) {
        Err(timeline::Error::Corrupt(_)) => {}
        Ok(mut resumed) => {
            resumed.append_hour(span.first() + 1, Some(&changed)).expect("append");
            resumed.commit().expect("commit sequence 2 into the damaged slot");
            drop(resumed);
            let mut bytes = fs::read(&path).expect("read");
            let first_byte_only: Vec<u8> = std::iter::once(bytes[64]).chain(old_slot[1..].iter().copied()).collect();
            bytes[64..128].copy_from_slice(&first_byte_only);
            fs::write(&path, &bytes).expect("only the first byte of the slot write landed");
            let mut cursor = timeline::Cursor::open(&path, &key, span, Keyed::default()).expect("open");
            let position = cursor.seek(span.first() + 10).expect("seek");
            panic!("resume proceeded over a damaged slot; seek(10) is now {position:?} with frontier {:?}", cursor.frontier());
        }
        Err(error) => panic!("expected Corrupt, got {error}"),
    }
    let writer = cache.writer(&key, span, Keyed::default, || initial.clone()).expect("rebuild");
    assert_eq!(writer.frontier().fine_through, span.first());
}

#[test]
fn eviction_leaves_a_recording_folder_a_writer_has_just_made() {
    let scratch = Scratch::new("cache-sweep");
    let cache = Cache::new(&scratch.0, 0).expect("cache");
    let key = view_key(b"rec", "scoreboard", "JAP");
    let path = cache.path(&key);
    fs::create_dir_all(path.parent().expect("parent")).expect("the writer makes its folder");
    cache.evict().expect("evict");
    let span = Span::new(EPOCH, EPOCH + 23).expect("span");
    timeline::Writer::create(&path, &key, span, Keyed::default(), &states(1, 1)[0]).expect("creation finds its folder");
}
