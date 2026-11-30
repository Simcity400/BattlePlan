use std::collections::BTreeMap;

use timeline::{Cache, WriterStats};

use crate::{Opened, Pass, Plan, Unit};

pub(crate) fn timed<T>(work: impl FnOnce() -> T) -> (T, u64) {
    let start = platform::meter::thread_cpu_ns();
    let out = work();
    (out, platform::meter::thread_cpu_ns().saturating_sub(start))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    pub steps: u64,
    pub evaluate_ns: u64,
    pub encode_ns: u64,
    pub advance_ns: u64,
    pub readings: u64,
    pub keyframes: u64,
    pub payload_bytes: u64,
    pub replies: u64,
    pub states: u64,
    pub changed: u64,
    pub skipped: u64,
    pub readers_present: u64,
    pub unsettled: u64,
    pub quiet_ns: u64,
}

impl Cost {
    pub(crate) fn add(&mut self, steps: u64, evaluate: u64, encode: u64, advance: u64) {
        self.steps += steps;
        self.evaluate_ns += evaluate;
        self.encode_ns += encode;
        self.advance_ns += advance;
    }

    pub(crate) fn readings(&mut self, stats: &WriterStats) {
        self.readings += stats.readings + stats.coarse_days;
        self.keyframes += stats.keyframes;
        self.payload_bytes += stats.payload_bytes;
    }

    fn merge(&mut self, other: &Cost) {
        self.steps += other.steps;
        self.evaluate_ns += other.evaluate_ns;
        self.encode_ns += other.encode_ns;
        self.advance_ns += other.advance_ns;
        self.readings += other.readings;
        self.keyframes += other.keyframes;
        self.payload_bytes += other.payload_bytes;
        self.replies += other.replies;
        self.states += other.states;
        self.changed += other.changed;
        self.skipped += other.skipped;
        self.readers_present += other.readers_present;
        self.unsettled += other.unsettled;
        self.quiet_ns += other.quiet_ns;
    }

    pub(crate) fn counted(&mut self, before: dashboard_base::datasets::Counts, after: dashboard_base::datasets::Counts) {
        self.replies += after.replies - before.replies;
        self.states += after.states - before.states;
        self.changed += after.changed - before.changed;
    }
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub costs: BTreeMap<(String, &'static str), Cost>,
    pub file_bytes: BTreeMap<String, u64>,
    pub process_cpu_ns: u64,
    pub peak_private: u64,
    started: u64,
}

impl Report {
    pub(crate) fn new(_plan: &Plan) -> Self {
        Self { started: platform::meter::process_cpu_ns(), ..Self::default() }
    }

    pub(crate) fn add(&mut self, unit: &Unit, cost: Cost) {
        let pass = match unit.pass {
            Pass::Coarse => "daily",
            Pass::Fine => "hourly",
        };
        self.costs.entry((unit.label.clone(), pass)).or_default().merge(&cost);
    }

    pub(crate) fn finish(&mut self, cache: &Cache, opened: &Opened, plan: &Plan) {
        self.process_cpu_ns = platform::meter::process_cpu_ns().saturating_sub(self.started);
        self.peak_private = platform::meter::memory().peak_private;
        for instance in &plan.instances {
            let bytes = dataset::chunks(opened.span)
                .into_iter()
                .filter_map(|chunk| std::fs::metadata(cache.path(&dataset::cache_key(&opened.recording, instance, chunk))).ok())
                .map(|meta| meta.len())
                .sum();
            self.file_bytes.insert(instance.to_string(), bytes);
        }
    }
}
