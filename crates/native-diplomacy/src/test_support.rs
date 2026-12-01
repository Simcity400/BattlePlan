use std::sync::{Arc, Mutex};

use dataset::testing::Campaign;
use dataset::{Dataset, Facts, Fold, Hour, Instance, Registration, State, Stream, StreamDataset};

static CAPTURED: Mutex<Vec<State>> = Mutex::new(Vec::new());
static RUN_LOCK: Mutex<()> = Mutex::new(());
static TARGET: Mutex<Option<fn(&Instance, &Facts) -> Box<dyn Fold>>> = Mutex::new(None);

struct CaptureFold(Box<dyn Fold>);

impl Fold for CaptureFold {
    fn hour(&mut self, at: &Hour<'_>) {
        self.0.hour(at);
    }

    fn gap(&mut self, reason: &str) {
        self.0.gap(reason);
    }

    fn gap_at(&mut self, hour: i32, reason: &str) {
        self.0.gap_at(hour, reason);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let changed = self.0.take(out);
        CAPTURED.lock().unwrap().push(self.0.shown().clone());
        changed
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.0.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.0.fault()
    }

    fn shown(&self) -> &State {
        self.0.shown()
    }

    fn state(&self) -> Arc<State> {
        self.0.state()
    }
}

fn open_captured(instance: &Instance, facts: &Facts) -> Box<dyn Fold> {
    let opener = TARGET.lock().unwrap().expect("target opener");
    Box::new(CaptureFold(opener(instance, facts)))
}

pub fn capture_states(campaign: &Campaign, dataset: &'static Dataset, instance: &Instance) -> Vec<State> {
    let _guard = RUN_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    CAPTURED.lock().unwrap().clear();
    *TARGET.lock().unwrap() = Some(dataset.open);
    let leaked: &'static Dataset = Box::leak(Box::new(Dataset {
        descriptor: dataset.descriptor,
        inputs: dataset.inputs,
        stored: dataset.stored,
        seed: dataset.seed,
        series: dataset.series,
        open: open_captured,
    }));
    let _ = bake::testing::stored_digest(campaign, Registration::Chain(leaked), instance, &[]);
    let out = std::mem::take(&mut *CAPTURED.lock().unwrap());
    *TARGET.lock().unwrap() = None;
    out
}

#[macro_export]
macro_rules! make_campaign {
    ($facts:expr, $hours:expr, $stretches:expr, $write:expr) => {{
        let hours: u32 = $hours;
        dataset::testing::Campaign {
            facts: $facts,
            recording: dataset::testing::recording(hours, $write),
            stretches: $stretches,
            span: timeline::Span::new(0, hours as i32 - 1).unwrap(),
            witnessed: std::collections::BTreeMap::new(),
        }
    }};
}

static STREAM_TARGET: Mutex<Option<fn(&Instance, &Facts) -> Box<dyn Stream>>> = Mutex::new(None);
static STREAM_CAPTURED: Mutex<Streamed> = Mutex::new(Streamed { hour: i32::MIN, takes: Vec::new(), seeds: Vec::new() });

struct Streamed {
    hour: i32,
    takes: Vec<(i32, Vec<u8>)>,
    seeds: Vec<(i32, Vec<u8>)>,
}

struct CaptureStream(Box<dyn Stream>);

impl Stream for CaptureStream {
    fn hour(&mut self, at: &Hour<'_>) {
        STREAM_CAPTURED.lock().unwrap().hour = at.hour;
        self.0.hour(at);
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        STREAM_CAPTURED.lock().unwrap().hour = hour;
        self.0.gap(hour, reason);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let from = out.len();
        let changed = self.0.take(out);
        let mut captured = STREAM_CAPTURED.lock().unwrap();
        let hour = captured.hour;
        captured.takes.push((hour, out[from..].to_vec()));
        changed
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        let from = out.len();
        self.0.seed(out);
        let mut captured = STREAM_CAPTURED.lock().unwrap();
        let hour = captured.hour;
        captured.seeds.push((hour, out[from..].to_vec()));
    }
}

fn open_stream_captured(instance: &Instance, facts: &Facts) -> Box<dyn Stream> {
    let opener = STREAM_TARGET.lock().unwrap().expect("target opener");
    Box::new(CaptureStream(opener(instance, facts)))
}

pub fn capture_stream(campaign: &Campaign, dataset: &'static StreamDataset, instance: &Instance) -> Vec<(i32, Vec<u8>)> {
    let _guard = RUN_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    *STREAM_CAPTURED.lock().unwrap() = Streamed { hour: i32::MIN, takes: Vec::new(), seeds: Vec::new() };
    *STREAM_TARGET.lock().unwrap() = Some(dataset.open);
    let leaked: &'static StreamDataset = Box::leak(Box::new(StreamDataset { descriptor: dataset.descriptor, inputs: dataset.inputs, kind: dataset.kind, seed: dataset.seed, open: open_stream_captured }));
    let _ = bake::testing::stored_digest(campaign, Registration::Stream(leaked), instance, &[]);
    let captured = std::mem::replace(&mut *STREAM_CAPTURED.lock().unwrap(), Streamed { hour: i32::MIN, takes: Vec::new(), seeds: Vec::new() });
    *STREAM_TARGET.lock().unwrap() = None;
    let first = campaign.span.first();
    let seed = captured.seeds.into_iter().find(|&(hour, _)| hour == first).expect("a seed at the chunk's first hour");
    std::iter::once(seed).chain(captured.takes.into_iter().filter(|&(hour, _)| hour != first)).collect()
}
