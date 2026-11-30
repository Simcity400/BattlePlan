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
fn keys_separate_views_and_a_foreign_file_is_replaced_not_read() {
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
    assert!(cache.open(&ger, span, Keyed::default()).expect("open").is_none());
    assert!(!cache.path(&ger).exists(), "the foreign file is removed");
    fs::copy(cache.path(&jap), cache.path(&ger)).expect("plant it again");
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
fn a_reader_leaves_a_salvageable_file_for_the_writer() {
    let scratch = Scratch::new("cache-salvage");
    let cache = Cache::new(&scratch.0, u64::MAX).expect("cache");
    let key = view_key(b"rec", "scoreboard", "JAP");
    let span = Span::new(EPOCH, EPOCH + 24 * 6 - 1).expect("span");
    let states = states(24 * 6, 8);
    let mut writer = cache.writer(&key, span, Keyed::default, || states[0].clone()).expect("writer");
    let mut ends = Vec::new();
    while let Some(hour) = writer.next_hour() {
        writer.append_hour(hour, Some(&states[(hour - span.first()) as usize])).expect("append");
        if hour == span.day_end(span.day_of(hour)) {
            writer.commit().expect("commit");
            ends.push(fs::metadata(cache.path(&key)).expect("metadata").len());
        }
    }
    writer.close().expect("close");
    let cut = ends[ends.len() - 2] - 1;
    fs::OpenOptions::new().write(true).open(cache.path(&key)).expect("open").set_len(cut).expect("cut");
    assert!(cache.open(&key, span, Keyed::default()).expect("open").is_none());
    assert!(cache.path(&key).exists(), "the read path leaves recovery to the writer");
    let writer = cache.writer(&key, span, Keyed::default, || states[0].clone()).expect("writer");
    assert_eq!(writer.frontier().fine_through, span.day_end(3));
    drop(writer);
    let mut cursor = cache.open(&key, span, Keyed::default()).expect("open").expect("salvaged");
    cursor.seek(span.day_end(3)).expect("seek");
    assert_eq!(cursor.state(), Some(&states[(span.day_end(3) - span.first()) as usize]));
}
