use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Barrier};

use dataset::State;
use timeline::{Cache, CacheKey, Span, ViewKey};

use crate::{Pass, Unit, acquire, dispatch};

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
                        acquire(cache, key, span, || Arc::new(State::default())).map(|w| w.is_some())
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
    acquire(&cache, &key, span, || Arc::new(State::default())).unwrap().unwrap().close().unwrap();
    let path = cache.path(&key);
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_modified(old).unwrap();
    let other = crate::verify::other_cache_root(&present.0);
    assert!(crate::verify::read_only(&other, &key, span).unwrap().is_some());
    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), old, "a comparison read touched the file");
}

#[test]
fn item_r2_1_a_lost_creation_race_never_publishes_a_default_first_hour() {
    let root = dir("lost-race");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let span = Span::new(0, 47).unwrap();
    let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("lost-race"), 1);
    let evaluated = {
        let mut table = widget_core::model::Table::new(vec![widget_core::model::Column::new("battalions", "Battalions")]);
        table.push(widget_core::model::RowKey::from("AAA"), vec![widget_core::model::Cell::Int(42)]).unwrap();
        Arc::new(State::new(table))
    };
    let mut attempts = 0;
    let held = Arc::clone(&evaluated);
    let writer = crate::acquire_with(
        |make| {
            attempts += 1;
            if attempts == 1 {
                let _ = make();
                return Err(timeline::Error::Exists);
            }
            cache.writer(&key, span, || dataset::StateCodec, make)
        },
        move || held,
    )
    .unwrap()
    .unwrap();
    writer.close().unwrap();
    let mut cursor = cache.open(&key, span, dataset::StateCodec).unwrap().unwrap();
    cursor.seek(0).unwrap();
    assert_eq!(cursor.state().map(|s| (**s).clone()), Some((*evaluated).clone()), "the retry created the timeline with a default first hour");
}

#[test]
fn item_r2_2_the_identity_is_hashed_through_the_handle_the_bake_holds() {
    let root = dir("swap");
    std::fs::create_dir_all(&root.0).unwrap();
    let path = root.0.join("campaign.battleplan");
    let first: Vec<u8> = (0..3u32 << 20).map(|i| (i % 241) as u8).collect();
    let second: Vec<u8> = (0..3u32 << 20).map(|i| (i % 239) as u8).collect();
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
