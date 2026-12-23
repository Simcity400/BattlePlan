
use std::{ops::Range, sync::OnceLock, time::Instant};

mod frame_cpu;
pub use frame_cpu::{
    FrameOwners, OwnerSample, ThreadSpan, begin_thread_frame, record_count,
    record_owner_sample, take_thread_spans, thread_span,
};
pub use viewer_runtime::thread_clock::cpu_clock_hz;

pub(crate) const SWEEP_START: u32 = 121;

pub fn hz() -> f64 {
    static HZ: OnceLock<f64> = OnceLock::new();
    *HZ.get_or_init(|| parse_hz(std::env::var("BATTLEPLAN_VIEWER_PROFILE_HZ").ok().as_deref()))
}

pub fn sweep() -> Range<u32> {
    static FRAMES: OnceLock<u32> = OnceLock::new();
    let frames = *FRAMES
        .get_or_init(|| parse_sweep(std::env::var("BATTLEPLAN_VIEWER_PROFILE_SWEEP").ok().as_deref()));
    sweep_range(frames)
}

pub(crate) fn parse_hz(value: Option<&str>) -> f64 {
    value
        .and_then(|value| value.trim().parse::<f64>().ok())
        .filter(|hz| hz.is_finite() && (1.0..=1000.0).contains(hz))
        .unwrap_or(60.0)
}

const MAX_SWEEP: u32 = 1_296_000;

pub(crate) fn parse_sweep(value: Option<&str>) -> u32 {
    value
        .and_then(|value| value.trim().parse::<u32>().ok())
        .filter(|frames| (1..=MAX_SWEEP).contains(frames))
        .unwrap_or(120)
}

pub(crate) fn sweep_range(frames: u32) -> Range<u32> {
    SWEEP_START..SWEEP_START.saturating_add(frames)
}

pub fn current_thread_cpu_time() -> Option<std::time::Duration> {
    viewer_runtime::thread_clock::current()
}

#[derive(Clone, Debug)]
pub struct BuilderSpan {
    pub name: &'static str,
    pub ms: f64,
    pub cpu_ms: Option<f64>,
}

pub struct BuilderSpans {
    enabled: bool,
    records: Vec<BuilderSpan>,
}

impl BuilderSpans {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            records: Vec::new(),
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn measure<T>(&mut self, name: &'static str, work: impl FnOnce(&mut Self) -> T) -> T {
        if !self.enabled {
            return work(self);
        }
        let started = Instant::now();
        let cpu_started = current_thread_cpu_time();
        let value = work(self);
        let cpu_ms = cpu_started
            .zip(current_thread_cpu_time())
            .and_then(|(before, after)| after.checked_sub(before))
            .map(|used| used.as_secs_f64() * 1000.0);
        self.records.push(BuilderSpan {
            name,
            ms: started.elapsed().as_secs_f64() * 1000.0,
            cpu_ms,
        });
        value
    }

    pub fn fork(&self) -> Self {
        Self {
            enabled: self.enabled,
            records: Vec::new(),
        }
    }

    pub fn append(&mut self, mut worker: Self) {
        if self.enabled {
            self.records.append(&mut worker.records);
        }
    }

    pub fn record(&mut self, record: BuilderSpan) {
        if self.enabled {
            self.records.push(record);
        }
    }

    pub fn into_records(self) -> Vec<BuilderSpan> {
        self.records
    }
}

pub fn laps_line(laps: &[(&'static str, f64)], min_ms: f64) -> String {
    laps.iter()
        .filter(|(_, ms)| *ms >= min_ms)
        .map(|(name, ms)| format!("{name}={ms:.3}"))
        .collect::<Vec<_>>()
        .join(" ")
}

std::thread_local! {
    static SPANS: std::cell::RefCell<Vec<(&'static str, f64, bool)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

pub struct Span {
    name: &'static str,
    start: Option<Instant>,
    cycles: Option<Option<u64>>,
}

pub fn span(name: &'static str) -> Span {
    Span {
        name,
        start: viewer_runtime::profile_writer::profiling().then(Instant::now),
        cycles: (replay_frame::cpu::enabled() && shader_pipeline::gpu::stats::on_window_thread())
            .then(replay_frame::cpu::thread_cycles),
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some(cycles) = self.cycles {
            replay_frame::cpu::note(self.name, "span", cycles);
        }
        let Some(start) = self.start else {
            return;
        };
        SPANS.with(|spans| {
            add_span(
                &mut spans.borrow_mut(),
                self.name,
                start.elapsed().as_secs_f64() * 1000.0,
                false,
            );
        });
    }
}

pub fn record_lap(name: &'static str, elapsed: std::time::Duration) {
    if viewer_runtime::profile_writer::profiling() {
        SPANS.with(|spans| {
            add_span(
                &mut spans.borrow_mut(),
                name,
                elapsed.as_secs_f64() * 1000.0,
                true,
            );
        });
    }
}

fn add_span(
    spans: &mut Vec<(&'static str, f64, bool)>,
    name: &'static str,
    ms: f64,
    required: bool,
) {
    match spans.iter_mut().find(|(span, _, _)| *span == name) {
        Some((_, total, always)) => {
            *total += ms;
            *always |= required;
        }
        None => spans.push((name, ms, required)),
    }
}

fn spans_line(spans: &[(&'static str, f64, bool)]) -> String {
    spans
        .iter()
        .filter(|(_, ms, required)| *required || *ms >= 0.05)
        .map(|(name, ms, _)| format!("{name}={ms:.3}"))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn take_spans() -> String {
    SPANS.with(|spans| spans_line(&std::mem::take(&mut *spans.borrow_mut())))
}

pub struct ThreadRecords {
    frame: frame_cpu::FrameRecords,
    spans: Vec<(&'static str, f64, bool)>,
}

pub fn take_thread_records() -> Option<ThreadRecords> {
    viewer_runtime::profile_writer::profiling().then(|| ThreadRecords {
        frame: frame_cpu::take_frame_records(),
        spans: SPANS.with(|spans| std::mem::take(&mut *spans.borrow_mut())),
    })
}

pub fn adopt_thread_records(records: Option<ThreadRecords>) {
    let Some(records) = records else {
        return;
    };
    frame_cpu::adopt_frame_records(records.frame);
    SPANS.with(|spans| {
        let mut spans = spans.borrow_mut();
        for (name, ms, required) in records.spans {
            add_span(&mut spans, name, ms, required);
        }
    });
}

std::thread_local! {
    static PASS_COUNTS: std::cell::RefCell<PassCounts> = std::cell::RefCell::default();
}

type GpuCounts = [u64; shader_pipeline::gpu::stats::NAMES.len()];

#[derive(Default)]
struct PassCounts {
    last: Option<GpuCounts>,
    laps: Vec<(&'static str, GpuCounts)>,
}

fn pass_counts(name: &'static str) {
    let now = shader_pipeline::gpu::stats::peek();
    PASS_COUNTS.with(|counts| {
        let mut counts = counts.borrow_mut();
        let since = counts.last.map_or([0; shader_pipeline::gpu::stats::NAMES.len()], |last| {
            std::array::from_fn(|at| now[at].saturating_sub(last[at]))
        });
        counts.last = Some(now);
        match counts.laps.iter_mut().find(|(lap, _)| *lap == name) {
            Some((_, total)) => total.iter_mut().zip(since).for_each(|(total, n)| *total += n),
            None => counts.laps.push((name, since)),
        }
    });
}

pub fn take_pass_counts() -> Vec<(&'static str, Vec<(&'static str, u64)>)> {
    PASS_COUNTS.with(|counts| {
        let mut counts = counts.borrow_mut();
        counts.last = None;
        std::mem::take(&mut counts.laps)
            .into_iter()
            .filter_map(|(lap, counts)| {
                let named: Vec<_> = shader_pipeline::gpu::stats::NAMES
                    .iter()
                    .copied()
                    .zip(counts)
                    .filter(|(_, n)| *n != 0)
                    .collect();
                (!named.is_empty()).then_some((lap, named))
            })
            .collect()
    })
}

#[derive(Default)]
pub struct CpuLaps {
    last: Option<Instant>,
    laps: Vec<(&'static str, f64)>,
    cycles: Option<Option<u64>>,
    walls: Option<(Instant, Option<std::time::Duration>)>,
}

impl CpuLaps {
    pub fn start(&mut self, clock: Option<Instant>) {
        self.last = clock;
        self.laps.clear();
        self.cycles = replay_frame::cpu::enabled().then(replay_frame::cpu::thread_cycles);
        self.walls = None;
    }

    pub fn record_walls(&mut self) {
        if viewer_runtime::view_record::on() {
            self.walls = Some((Instant::now(), current_thread_cpu_time()));
        }
    }

    pub fn lap(&mut self, name: &'static str) {
        self.note(name);
        if self.last.is_some() {
            self.lap_at(name, Instant::now(), false);
        }
    }

    pub fn lap_sum(&mut self, name: &'static str) {
        self.note(name);
        if self.last.is_some() {
            self.lap_at(name, Instant::now(), true);
        }
    }

    fn note(&mut self, name: &'static str) {
        if let Some((wall, cpu)) = self.walls {
            let (now, now_cpu) = (Instant::now(), current_thread_cpu_time());
            viewer_runtime::view_record::add("render_wall_us", name, (now - wall).as_micros() as u64);
            if let (Some(cpu), Some(now_cpu)) = (cpu, now_cpu) {
                viewer_runtime::view_record::add("render_cpu_us", name, now_cpu.saturating_sub(cpu).as_micros() as u64);
            }
            self.walls = Some((now, now_cpu));
        }
        if let Some(cycles) = self.cycles {
            replay_frame::cpu::note(name, "lap", cycles);
            self.cycles = Some(replay_frame::cpu::thread_cycles());
            pass_counts(name);
        }
    }

    fn lap_at(&mut self, name: &'static str, now: Instant, sum: bool) {
        let Some(last) = self.last else {
            return;
        };
        let ms = now.duration_since(last).as_secs_f64() * 1000.0;
        if let Some((_, total)) = self
            .laps
            .iter_mut()
            .find(|(label, _)| sum && *label == name)
        {
            *total += ms;
        } else {
            self.laps.push((name, ms));
        }
        self.last = Some(now);
    }

    pub fn line(&self) -> String {
        laps_line(&self.laps, 0.0)
    }

    pub fn line_with_prefix(&self, prefix: &str) -> String {
        self.laps
            .iter()
            .map(|(name, ms)| format!("{prefix}{}={ms:.3}", name.replace(' ', "_")))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

pub fn counting() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BATTLEPLAN_VIEWER_COUNT_OVERLAY").is_some())
}
