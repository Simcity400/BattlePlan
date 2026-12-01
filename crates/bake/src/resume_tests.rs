use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use dataset::{State, StateCodec};
use proptest::prelude::*;
use timeline::{Cache, CacheKey, Span, ViewKey};
use widget_core::model::Cell;

use crate::drive::{self, Lane};
use crate::test_fold::{Hours, Scripted, number, state_of, text};
use crate::{Done, Pass};

const SPAN: (i32, i32) = (1_000_011, 1_000_011 + 24 * 30 + 6);
const COLUMNS: [&str; 2] = ["name", "battalions"];

fn rows(hour: i32) -> Vec<(u32, Vec<Cell>)> {
    let mut out = Vec::new();
    for (i, tag) in ["AAA", "BBB", "CCC", "DDD"].into_iter().enumerate() {
        let step = [5, 7, 24, 61][i];
        if tag == "DDD" && (hour / 100) % 2 == 0 {
            continue;
        }
        out.push((u32::try_from(i).unwrap(), vec![text(tag), number(i64::from(hour / step) * (i as i64 + 1))]));
    }
    out
}

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    Dir(std::env::temp_dir().join(format!("bake-resume-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))))
}

fn key() -> CacheKey {
    CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("test.dataset").param("chunk", SPAN.0.to_string()), 1)
}

fn pass(cache: &Cache, span: Span, pass: Pass, kill: Option<i32>) -> Option<Done> {
    let stop = AtomicBool::new(false);
    let mut lanes = [Lane::for_pass(key(), pass)];
    let mut folds: Vec<Box<dyn dataset::Fold>> = vec![Box::new(Scripted::new(&COLUMNS, rows))];
    let mut feed = Hours { stop: kill.map(|at| (&stop, at)) };
    drive::produce_chains(cache, span, &mut lanes, &mut folds, &mut feed, &stop);
    if kill.is_some() {
        drop(lanes[0].writer.take());
        return None;
    }
    match drive::finish(cache, span, &mut lanes[0]) {
        drive::Finished::Done(done) => Some(done.unwrap()),
        drive::Finished::Rebuild => panic!("an uninterrupted bake was found corrupt"),
    }
}

fn bake(cache: &Cache, span: Span, kills: &[u16]) {
    let mut kills = kills.iter().map(|&k| span.first() + i32::from(k));
    for which in [Pass::Coarse, Pass::Fine] {
        loop {
            let kill = kills.next();
            match pass(cache, span, which, kill.filter(|&at| at < span.last())) {
                Some(Done::Baked) => break,
                Some(other) => panic!("an uninterrupted pass ended {other:?}"),
                None => {}
            }
        }
    }
}

fn read_all(cache: &Cache, span: Span) -> Vec<(timeline::Position, Arc<State>)> {
    let mut cursor = cache.open(&key(), span, StateCodec).unwrap().unwrap();
    cursor.verify_chain().unwrap();
    (span.first()..=span.last())
        .map(|hour| {
            let position = cursor.seek(hour).unwrap();
            (position, Arc::clone(cursor.state().unwrap()))
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]
    #[test]
    fn a_bake_killed_at_random_points_resumes_to_the_same_timeline(kills in proptest::collection::vec(1u16..700, 0..12)) {
        let span = Span::new(SPAN.0, SPAN.1).unwrap();
        let (whole, killed) = (dir(), dir());
        let (a, b) = (Cache::new(&whole.0, u64::MAX).unwrap(), Cache::new(&killed.0, u64::MAX).unwrap());
        bake(&a, span, &[]);
        bake(&b, span, &kills);
        let (expected, got) = (read_all(&a, span), read_all(&b, span));
        for ((hour, (pe, se)), (pg, sg)) in (span.first()..).zip(&expected).zip(&got) {
            prop_assert_eq!(pe, pg, "position at {}", hour);
            prop_assert_eq!(se, sg, "state at {}", hour);
            prop_assert_eq!(&**se, &state_of(&COLUMNS, rows, hour), "baked state at {}", hour);
        }
    }
}
