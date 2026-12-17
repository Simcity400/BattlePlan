
use serde::Serialize;
#[cfg(any(test, feature = "test-support"))]
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    io,
};

#[derive(Default)]
pub struct Distribution {
    samples_ns: Vec<u64>,
    pub total_ns: u64,
    cached: Cell<Option<Percentiles>>,
    scratch: RefCell<Vec<u64>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Percentiles {
    pub p50_ns: u64,
    pub p95_ns: u64,
    pub p99_ns: u64,
    pub max_ns: u64,
}

fn exact_percentiles(samples: &mut [u64]) -> Percentiles {
    if samples.is_empty() {
        return Percentiles::default();
    }
    let max_ns = samples.iter().copied().max().unwrap();
    let ranks = [50, 95, 99].map(|percent| {
        samples.len() / 100 * percent + (samples.len() % 100 * percent).div_ceil(100) - 1
    });
    let mut values = [0; 3];
    let mut remaining = samples;
    let mut offset = 0;
    let mut selected = 0;
    for (rank, value) in ranks.into_iter().zip(&mut values) {
        if rank >= offset {
            let (_, at_rank, suffix) = remaining.select_nth_unstable(rank - offset);
            selected = *at_rank;
            remaining = suffix;
            offset = rank + 1;
        }
        *value = selected;
    }
    Percentiles {
        p50_ns: values[0],
        p95_ns: values[1],
        p99_ns: values[2],
        max_ns,
    }
}

impl Distribution {
    pub fn record_ticks(&mut self, ticks: i64, frequency: u64) {
        let ns = ((ticks.max(0) as u128 * 1_000_000_000) / u128::from(frequency)) as u64;
        self.record_ns(ns);
    }

    pub fn record_ns(&mut self, ns: u64) {
        if engine_allocation::reserve(&mut self.samples_ns, 1).is_err() {
            return;
        }
        self.total_ns = self.total_ns.saturating_add(ns);
        self.samples_ns.push(ns);
        self.cached.set(None);
    }

    pub fn try_percentiles(&self) -> io::Result<Percentiles> {
        if let Some(cached) = self.cached.get() {
            return Ok(cached);
        }
        let mut scratch = self.scratch.borrow_mut();
        scratch.clear();
        engine_allocation::reserve(&mut scratch, self.samples_ns.len())?;
        scratch.extend_from_slice(&self.samples_ns);
        let result = exact_percentiles(&mut scratch);
        self.cached.set(Some(result));
        Ok(result)
    }

    pub fn status(&self) -> io::Result<DistributionStatus> {
        let percentiles = self.try_percentiles()?;
        let count = self.samples_ns.len();
        Ok(DistributionStatus {
            calls: count,
            total_ns: self.total_ns,
            mean_ns: if count == 0 {
                0.0
            } else {
                self.total_ns as f64 / count as f64
            },
            p50_ns: percentiles.p50_ns,
            p95_ns: percentiles.p95_ns,
            p99_ns: percentiles.p99_ns,
            max_ns: percentiles.max_ns,
        })
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn json(&self) -> Value {
        serde_json::to_value(self.status().unwrap()).unwrap()
    }
}

#[derive(Clone, Copy, Default, Serialize)]
pub struct DistributionStatus {
    calls: usize,
    total_ns: u64,
    mean_ns: f64,
    p50_ns: u64,
    p95_ns: u64,
    p99_ns: u64,
    max_ns: u64,
}
