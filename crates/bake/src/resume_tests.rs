use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use dataset::{State, StateCodec};
use proptest::prelude::*;
use timeline::{Cache, CacheKey, Span, ViewKey};
use widget_core::model::{Cell as Field, Column, RowKey, Table};
use widget_core::{Fixed, Value};

use crate::{Appender, Cost, close, days, hours};

const SPAN: (i32, i32) = (1_000_011, 1_000_011 + 24 * 30 + 6);

fn state_at(hour: i32) -> Arc<State> {
    let mut table = Table::new(vec![Column::new("name", "name"), Column::new("battalions", "Battalions")]);
    for (i, tag) in ["AAA", "BBB", "CCC", "DDD"].into_iter().enumerate() {
        let step = [5, 7, 24, 61][i];
        if tag == "DDD" && (hour / 100) % 2 == 0 {
            continue;
        }
        let value = Value::known(Fixed::from(i64::from(hour / step) * (i as i64 + 1)));
        table.push(RowKey::from(tag), vec![Field::Empty, Field::Value(value)]).unwrap();
    }
    Arc::new(State::new(table))
}

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!("bake-resume-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    Dir(path)
}

fn key() -> CacheKey {
    CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("test.dataset").param("chunk", SPAN.0.to_string()), 1)
}

fn appender(cache: &Cache, span: Span) -> Appender {
    Appender::new(cache.writer(&key(), span, || StateCodec, || state_at(span.first())).unwrap())
}

fn bake(cache: &Cache, span: Span, kills: &[u16]) {
    let mut kills = kills.iter().copied();
    loop {
        let mut appender = appender(cache, span);
        let done = appender.writer.next_day().is_none() && appender.writer.next_hour().is_none();
        if done {
            close(appender, &mut Cost::default()).unwrap();
            return;
        }
        let budget = kills.next();
        let left = Cell::new(budget.map_or(u32::MAX, u32::from));
        let stop = AtomicBool::new(false);
        let at = |hour: i32| {
            left.set(left.get().saturating_sub(1));
            if left.get() == 0 {
                stop.store(true, Ordering::Relaxed);
            }
            state_at(hour)
        };
        let mut cost = Cost::default();
        days(&mut appender, span, &stop, &mut cost, at).unwrap();
        if !stop.load(Ordering::Relaxed) {
            hours(&mut appender, span.last(), &stop, &mut cost, at).unwrap();
        }
        if budget.is_some() {
            drop(appender);
        } else {
            close(appender, &mut cost).unwrap();
        }
    }
}

fn read_all(cache: &Cache, span: Span) -> Vec<(timeline::Position, Arc<State>)> {
    let mut cursor = cache.open(&key(), span, StateCodec).unwrap().unwrap();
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
    fn a_bake_killed_at_random_points_resumes_to_the_same_timeline(kills in proptest::collection::vec(1u16..400, 0..12)) {
        let span = Span::new(SPAN.0, SPAN.1).unwrap();
        let (whole, killed) = (dir(), dir());
        let (a, b) = (Cache::new(&whole.0, u64::MAX).unwrap(), Cache::new(&killed.0, u64::MAX).unwrap());
        bake(&a, span, &[]);
        bake(&b, span, &kills);
        let (expected, got) = (read_all(&a, span), read_all(&b, span));
        for ((hour, (pe, se)), (pg, sg)) in (span.first()..).zip(&expected).zip(&got) {
            prop_assert_eq!(pe, pg, "position at {}", hour);
            prop_assert_eq!(se, sg, "state at {}", hour);
            prop_assert_eq!(&**se, &*state_at(hour), "baked state at {}", hour);
        }
    }
}
