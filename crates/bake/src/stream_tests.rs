use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dataset::level::LEVELS;
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{Hour, Level, Stream};
use timeline::{Cache, CacheKey, Span, ViewKey};

use crate::drive::{self, Folding, Lane};
use crate::streams::{self, StreamLane};
use crate::test_fold::{Hours, Scripted, text};
use crate::{Done, Pass};

pub(crate) struct Ramp {
    out: SeriesOut,
}

impl Ramp {
    pub(crate) fn new() -> Self {
        Self { out: SeriesOut::new("no row") }
    }
}

impl Stream for Ramp {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        self.out.lit();
        for key in 0..3u64 {
            if (i64::from(at.hour) + key as i64).rem_euclid(5) == 0 {
                self.out.set(key, Reading::Value(i64::from(at.hour) / 7 + key as i64));
            }
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}

fn keys(name: &str, chunk: Span) -> Vec<(Level, CacheKey)> {
    Level::all().map(|level| (level, CacheKey::new(b"recording".to_vec(), 1, ViewKey::new(name).param("chunk", chunk.first().to_string()).param("level", format!("{level:?}")), 1))).collect()
}

pub(crate) fn read_back(cache: &Cache, keys: &[(Level, CacheKey)], chunk: Span) -> Vec<Vec<(i32, Vec<u8>)>> {
    keys.iter()
        .map(|(level, key)| {
            let span = level.span(chunk);
            let mut cursor = cache.open_stream(key, span).unwrap().expect("a stored stream");
            assert_eq!(cursor.verify().unwrap(), None, "{level:?} verifies");
            let mut out = Vec::new();
            cursor.each_hour(span.first(), span.last(), |h, b| out.push((h, b.to_vec()))).unwrap();
            out
        })
        .collect()
}

fn rows(hour: i32) -> Vec<(u32, Vec<widget_core::model::Cell>)> {
    vec![(1, vec![text(&format!("hour {hour}"))])]
}

fn job(cache: &Cache, chunk: Span, kill: Option<i32>) -> Option<(Done, Done)> {
    let stop = AtomicBool::new(false);
    let mut lanes = [Lane::for_pass(CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("chain").param("chunk", chunk.first().to_string()), 1), Pass::Fine)];
    let mut stream = [StreamLane::new(1, keys("ramp", chunk), chunk)];
    let mut folds = [Folding::Chain(Box::new(Scripted::new(&["name"], rows))), Folding::Stream(Box::new(Ramp::new()))];
    let mut feed = Hours { stop: kill.map(|at| (&stop, at)) };
    drive::produce(cache, chunk, &mut lanes, &mut stream, &mut folds, &mut feed, &stop);
    if kill.is_some() {
        return None;
    }
    let chain = match drive::finish(cache, chunk, &mut lanes[0]) {
        drive::Finished::Done(done) => done.unwrap(),
        drive::Finished::Rebuild => panic!("the chain was found damaged"),
    };
    let stream = match streams::finish(cache, chunk, &mut stream[0]) {
        streams::Finished::Done(done) => done.unwrap(),
        streams::Finished::Rebuild => panic!("the stream was found damaged"),
    };
    Some((chain, stream))
}

fn expected(chunk: Span) -> Vec<(i32, Vec<u8>)> {
    let mut ramp = Ramp::new();
    let mut out = Vec::new();
    for hour in chunk.first()..=chunk.last() {
        ramp.hour(&Hour::new(hour, false, &[], &[], &[]));
        let mut bytes = Vec::new();
        if hour == chunk.first() {
            ramp.take(&mut Vec::new());
            ramp.seed(&mut bytes);
        } else {
            ramp.take(&mut bytes);
        }
        out.push((hour, bytes));
    }
    out
}

#[test]
fn one_pass_writes_a_chain_and_a_stream_with_its_levels_and_a_killed_run_resumes_to_the_same_bytes() {
    let chunk = Span::new(4_100, 5_300).unwrap();
    let whole = crate::test_fold::temp_dir("stream-one-pass");
    let cache = Cache::new(&whole.0, u64::MAX).unwrap();
    assert_eq!(job(&cache, chunk, None), Some((Done::Baked, Done::Baked)), "one pass bakes both units");
    let stored = read_back(&cache, &keys("ramp", chunk), chunk);
    let hours = expected(chunk);
    assert_eq!(stored[0], hours, "the hour file holds what the stream emitted, a seed first");
    let levels = dataset::level::build(chunk, &hours).unwrap();
    for (l, &shift) in LEVELS.iter().enumerate() {
        assert_eq!(stored[l + 1], levels[l], "the level of 2^{shift} hours is the hour stream's levels");
    }
    let killed = crate::test_fold::temp_dir("stream-killed");
    let cache2 = Cache::new(&killed.0, u64::MAX).unwrap();
    assert_eq!(job(&cache2, chunk, Some(chunk.first() + 700)), None);
    assert_eq!(job(&cache2, chunk, None), Some((Done::Baked, Done::Baked)), "the resumed run finishes both units");
    assert_eq!(read_back(&cache2, &keys("ramp", chunk), chunk), stored, "a killed and resumed run stores the same bytes as a straight one");
}
