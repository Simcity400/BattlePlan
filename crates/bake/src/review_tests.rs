use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Barrier};

use dataset::State;
use timeline::{Cache, CacheKey, Span, ViewKey};

use crate::{Acquired, Pass, Unit, acquire, dispatch};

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

fn unit(pass: Pass) -> Unit {
    Unit { instance: 0, chunk: Span::new(0, 4_319).unwrap(), pass, label: "test".into() }
}

#[test]
fn item_10_a_timelines_hourly_unit_never_runs_beside_its_daily_unit() {
    let units = [unit(Pass::Coarse), unit(Pass::Fine)];
    let (coarse_running, fine_started, overlapped) = (AtomicBool::new(false), AtomicBool::new(false), AtomicBool::new(false));
    let failure = dispatch(&units, 2, &AtomicBool::new(false), |u: &Unit, _: &mut ()| {
        match u.pass {
            Pass::Coarse => {
                coarse_running.store(true, Ordering::SeqCst);
                for _ in 0..200_000 {
                    if fine_started.load(Ordering::SeqCst) {
                        overlapped.store(true, Ordering::SeqCst);
                        break;
                    }
                    std::thread::yield_now();
                }
                coarse_running.store(false, Ordering::SeqCst);
            }
            Pass::Fine => {
                fine_started.store(true, Ordering::SeqCst);
                if coarse_running.load(Ordering::SeqCst) {
                    overlapped.store(true, Ordering::SeqCst);
                }
            }
        }
        Ok(())
    });
    assert!(failure.is_none());
    assert!(fine_started.load(Ordering::SeqCst));
    assert!(!overlapped.load(Ordering::SeqCst), "the hourly unit started while its timeline's daily unit was still running");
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
                        acquire(cache, key, span, || Arc::new(State::default())).map(|w| matches!(w, Acquired::Writer(_)))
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
    let Ok(Acquired::Writer(writer)) = acquire(&cache, &key, span, || Arc::new(State::default())) else { panic!("a fresh timeline gets a writer") };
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
    let Ok(Acquired::Writer(writer)) = acquire(&cache, &key, old, || Arc::new(State::default())) else { panic!("a fresh timeline gets a writer") };
    writer.close().unwrap();
    let reader = cache.open(&key, old, dataset::StateCodec).unwrap().expect("the reader opens the old timeline");
    let result = acquire(&cache, &key, Span::new(0, 47).unwrap(), || Arc::new(State::default()));
    assert!(matches!(result, Ok(Acquired::ReadersPresent)), "a timeline a reader holds must be skipped and reported");
    let mut cost = crate::Cost::default();
    assert!(Acquired::skip(&mut cost, result).unwrap().is_none());
    assert_eq!((cost.skipped, cost.readers_present), (0, 1), "readers present is counted apart from a busy writer");
    drop(reader);
    assert!(matches!(acquire(&cache, &key, Span::new(0, 47).unwrap(), || Arc::new(State::default())), Ok(Acquired::Writer(_))), "once the reader lets go the timeline is rebuilt");
}
