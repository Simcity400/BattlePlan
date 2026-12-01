use std::collections::BTreeMap;

use timeline::{Cache, WriterStats};

use crate::{Opened, Plan, Skip, Unit};

pub(crate) fn timed<T>(work: impl FnOnce() -> T) -> (T, u64) {
    let start = platform::meter::precise_thread_ns();
    let out = work();
    (out, platform::meter::precise_thread_ns().saturating_sub(start))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    pub hours: u64,
    pub table_hours: u64,
    pub read_ns: u64,
    pub fold_ns: u64,
    pub store_ns: u64,
    pub verify_ns: u64,
    pub readings: u64,
    pub keyframes: u64,
    pub payload_bytes: u64,
    pub writer_busy: u64,
    pub in_use: u64,
    pub readers_present: u64,
    pub corrupt: u64,
    pub unsettled: u64,
    pub rebuilt: u64,
    pub damaged: u64,
}

impl Cost {
    pub(crate) fn readings(&mut self, stats: &WriterStats) {
        self.readings += stats.readings + stats.coarse_days;
        self.keyframes += stats.keyframes;
        self.payload_bytes += stats.payload_bytes;
    }

    fn merge(&mut self, other: &Cost) {
        self.hours += other.hours;
        self.table_hours += other.table_hours;
        self.read_ns += other.read_ns;
        self.fold_ns += other.fold_ns;
        self.store_ns += other.store_ns;
        self.verify_ns += other.verify_ns;
        self.readings += other.readings;
        self.keyframes += other.keyframes;
        self.payload_bytes += other.payload_bytes;
        self.writer_busy += other.writer_busy;
        self.in_use += other.in_use;
        self.readers_present += other.readers_present;
        self.corrupt += other.corrupt;
        self.unsettled += other.unsettled;
        self.rebuilt += other.rebuilt;
        self.damaged += other.damaged;
    }

    pub(crate) fn skipped(&mut self, skip: Skip) {
        *match skip {
            Skip::WriterBusy => &mut self.writer_busy,
            Skip::InUse => &mut self.in_use,
            Skip::ReadersPresent => &mut self.readers_present,
            Skip::Corrupt => &mut self.corrupt,
            Skip::Unsettled(_) => &mut self.unsettled,
        } += 1;
    }

    pub fn skips(&self) -> u64 {
        self.writer_busy + self.in_use + self.readers_present + self.corrupt + self.unsettled
    }
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub costs: BTreeMap<String, Cost>,
    pub file_bytes: BTreeMap<String, u64>,
    pub process_cpu_ns: u64,
    pub peak_private: u64,
    started: u64,
}

impl Report {
    pub(crate) fn new() -> Self {
        Self { started: platform::meter::process_cpu_ns(), ..Self::default() }
    }

    fn entry(&mut self, unit: &Unit) -> &mut Cost {
        self.costs.entry(unit.label.clone()).or_default()
    }

    pub(crate) fn absorb(&mut self, other: Report) {
        for (label, cost) in other.costs {
            self.costs.entry(label).or_default().merge(&cost);
        }
    }

    pub(crate) fn add(&mut self, unit: &Unit, cost: Cost) {
        self.entry(unit).merge(&cost);
    }

    pub(crate) fn skip(&mut self, unit: &Unit, skip: Skip) {
        self.entry(unit).skipped(skip);
    }

    pub fn total(&self) -> Cost {
        let mut total = Cost::default();
        for cost in self.costs.values() {
            total.merge(cost);
        }
        total
    }

    pub(crate) fn finish(&mut self, cache: &Cache, opened: &Opened, plan: &Plan) {
        self.process_cpu_ns = platform::meter::process_cpu_ns().saturating_sub(self.started);
        self.peak_private = platform::meter::memory().peak_private;
        for instance in &plan.instances {
            let Ok(registration) = crate::registration_of(&plan.registered, instance) else { continue };
            let bytes = dataset::chunks(opened.span)
                .into_iter()
                .flat_map(|chunk| dataset::unit_keys(&opened.recording, registration, instance, chunk).paths(cache))
                .filter_map(|path| std::fs::metadata(path).ok())
                .map(|meta| meta.len())
                .sum();
            self.file_bytes.insert(instance.to_string(), bytes);
        }
    }
}
