use super::current_thread_cpu_time;
use std::{
    cell::RefCell,
    marker::PhantomData,
    rc::Rc,
    thread::ThreadId,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Record {
    name: &'static str,
    wall_ms: f64,
    cpu_ms: Option<f64>,
    calls: u64,
}

#[derive(Default)]
struct Frame {
    epoch: u64,
    spans: Vec<Record>,
    counts: Vec<(&'static str, u64)>,
    owners: Vec<OwnerRecord>,
}

std::thread_local! {
    static FRAME: RefCell<Frame> = RefCell::new(Frame::default());
}

pub fn begin_thread_frame() {
    if viewer_runtime::profile_writer::profiling() {
        FRAME.with(|frame| {
            let mut frame = frame.borrow_mut();
            frame.epoch = frame.epoch.wrapping_add(1);
            frame.spans.clear();
            frame.counts.clear();
            frame.owners.clear();
        });
    }
}

#[derive(Clone, Copy)]
pub struct FrameOwners {
    origin: Option<(ThreadId, u64)>,
}

impl Default for FrameOwners {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameOwners {
    pub fn new() -> Self {
        Self::with_enabled(viewer_runtime::profile_writer::profiling())
    }

    fn with_enabled(enabled: bool) -> Self {
        Self {
            origin: enabled.then(|| {
                (
                    std::thread::current().id(),
                    FRAME.with(|frame| frame.borrow().epoch),
                )
            }),
        }
    }

    pub fn measure<T>(
        self,
        name: &'static str,
        work: impl FnOnce() -> T,
    ) -> (T, Option<OwnerSample>) {
        let Some((origin, epoch)) = self.origin else {
            return (work(), None);
        };
        let main = std::thread::current().id() == origin;
        let started = current_thread_cpu_time();
        let value = work();
        let cpu_ms = started
            .zip(current_thread_cpu_time())
            .and_then(|(before, after)| after.checked_sub(before))
            .map(|used| used.as_secs_f64() * 1000.0);
        (
            value,
            Some(OwnerSample {
                name,
                origin,
                epoch,
                main,
                cpu_ms,
            }),
        )
    }
}

#[derive(Clone, Copy)]
pub struct OwnerSample {
    name: &'static str,
    origin: ThreadId,
    epoch: u64,
    main: bool,
    cpu_ms: Option<f64>,
}

struct OwnerUsage {
    calls: u64,
    cpu_ms: Option<f64>,
}

impl Default for OwnerUsage {
    fn default() -> Self {
        Self {
            calls: 0,
            cpu_ms: Some(0.0),
        }
    }
}

struct OwnerRecord {
    name: &'static str,
    main: OwnerUsage,
    helper: OwnerUsage,
}

impl OwnerRecord {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            main: OwnerUsage::default(),
            helper: OwnerUsage::default(),
        }
    }

    fn add(&mut self, main: bool, cpu_ms: Option<f64>) {
        let usage = if main {
            &mut self.main
        } else {
            &mut self.helper
        };
        usage.calls += 1;
        usage.cpu_ms = usage.cpu_ms.zip(cpu_ms).map(|(a, b)| a + b);
    }
}

fn adopt_owner(frame: &mut Frame, receiver: ThreadId, sample: OwnerSample) {
    if receiver != sample.origin || frame.epoch != sample.epoch {
        return;
    }
    if let Some(owner) = frame
        .owners
        .iter_mut()
        .find(|owner| owner.name == sample.name)
    {
        owner.add(sample.main, sample.cpu_ms);
    } else {
        let mut owner = OwnerRecord::new(sample.name);
        owner.add(sample.main, sample.cpu_ms);
        frame.owners.push(owner);
    }
}

pub fn record_owner_sample(sample: Option<OwnerSample>) {
    if let Some(sample) = sample {
        let receiver = std::thread::current().id();
        FRAME.with(|frame| adopt_owner(&mut frame.borrow_mut(), receiver, sample));
    }
}

#[must_use = "a thread span records when finished or dropped"]
pub struct ThreadSpan {
    name: &'static str,
    clock: Option<(u64, Instant, Option<Duration>)>,
    same_thread: PhantomData<Rc<()>>,
}

pub fn thread_span(name: &'static str) -> ThreadSpan {
    ThreadSpan::new(name, viewer_runtime::profile_writer::profiling())
}

impl ThreadSpan {
    fn new(name: &'static str, enabled: bool) -> Self {
        let clock = enabled.then(|| {
            let cpu = current_thread_cpu_time();
            (
                FRAME.with(|frame| frame.borrow().epoch),
                Instant::now(),
                cpu,
            )
        });
        Self {
            name,
            clock,
            same_thread: PhantomData,
        }
    }

    pub fn finish(self) {}
}

impl Drop for ThreadSpan {
    fn drop(&mut self) {
        let Some((epoch, started, cpu)) = self.clock else {
            return;
        };
        let wall_ms = started.elapsed().as_secs_f64() * 1000.0;
        let cpu_ms = cpu
            .zip(current_thread_cpu_time())
            .and_then(|(before, after)| after.checked_sub(before))
            .map(|used| used.as_secs_f64() * 1000.0);
        FRAME.with(|frame| {
            let mut frame = frame.borrow_mut();
            if frame.epoch == epoch {
                add(&mut frame.spans, self.name, wall_ms, cpu_ms);
            }
        });
    }
}

pub(super) struct FrameRecords {
    spans: Vec<Record>,
    counts: Vec<(&'static str, u64)>,
    owners: Vec<OwnerRecord>,
}

pub(super) fn take_frame_records() -> FrameRecords {
    FRAME.with(|frame| {
        let mut frame = frame.borrow_mut();
        FrameRecords {
            spans: std::mem::take(&mut frame.spans),
            counts: std::mem::take(&mut frame.counts),
            owners: std::mem::take(&mut frame.owners),
        }
    })
}

pub(super) fn adopt_frame_records(records: FrameRecords) {
    FRAME.with(|frame| merge_frame_records(&mut frame.borrow_mut(), records));
}

fn merge_frame_records(frame: &mut Frame, records: FrameRecords) {
    for span in records.spans {
        match frame.spans.iter_mut().find(|own| own.name == span.name) {
            Some(own) => {
                own.wall_ms += span.wall_ms;
                own.cpu_ms = own.cpu_ms.zip(span.cpu_ms).map(|(a, b)| a + b);
                own.calls += span.calls;
            }
            None => frame.spans.push(span),
        }
    }
    for (name, value) in records.counts {
        match frame.counts.iter_mut().find(|(key, _)| *key == name) {
            Some((_, count)) => *count += value,
            None => frame.counts.push((name, value)),
        }
    }
    for owner in records.owners {
        match frame.owners.iter_mut().find(|own| own.name == owner.name) {
            Some(own) => {
                own.main.merge(owner.main);
                own.helper.merge(owner.helper);
            }
            None => frame.owners.push(owner),
        }
    }
}

impl OwnerUsage {
    fn merge(&mut self, other: Self) {
        self.calls += other.calls;
        self.cpu_ms = self.cpu_ms.zip(other.cpu_ms).map(|(a, b)| a + b);
    }
}

pub fn record_count(name: &'static str, value: u64) {
    if viewer_runtime::profile_writer::profiling() {
        FRAME.with(|frame| {
            let mut frame = frame.borrow_mut();
            if let Some((_, count)) = frame.counts.iter_mut().find(|(key, _)| *key == name) {
                *count += value;
            } else {
                frame.counts.push((name, value));
            }
        });
    }
}

fn add(spans: &mut Vec<Record>, name: &'static str, wall_ms: f64, cpu_ms: Option<f64>) {
    if let Some(span) = spans.iter_mut().find(|span| span.name == name) {
        span.wall_ms += wall_ms;
        span.cpu_ms = span.cpu_ms.zip(cpu_ms).map(|(a, b)| a + b);
        span.calls += 1;
    } else {
        spans.push(Record {
            name,
            wall_ms,
            cpu_ms,
            calls: 1,
        });
    }
}

fn line(spans: &[Record], counts: &[(&'static str, u64)], owners: &[OwnerRecord]) -> String {
    let mut fields = Vec::new();
    for span in spans {
        fields.push(format!(
            "mt_{}={:.3} mt_{}_cpu={} mt_{}_calls={}",
            span.name,
            span.wall_ms,
            span.name,
            span.cpu_ms
                .map_or_else(|| "unavailable".to_owned(), |ms| format!("{ms:.3}")),
            span.name,
            span.calls
        ));
    }
    for (name, value) in counts {
        fields.push(format!("{name}={value}"));
    }
    for owner in owners {
        let placement = match (owner.main.calls > 0, owner.helper.calls > 0) {
            (true, false) => "main",
            (false, true) => "helper",
            (true, true) => "mixed",
            (false, false) => "not_run",
        };
        let cpu_ms = owner
            .main
            .cpu_ms
            .zip(owner.helper.cpu_ms)
            .map(|(a, b)| a + b);
        fields.push(format!(
            "owner_{}={} owner_{}_cpu={} owner_{}_calls={}",
            owner.name,
            placement,
            owner.name,
            cpu_ms.map_or_else(|| "unavailable".to_owned(), |ms| format!("{ms:.3}")),
            owner.name,
            owner.main.calls + owner.helper.calls,
        ));
        if placement == "mixed" {
            fields.push(format!(
                "owner_{}_main_cpu={} owner_{}_helper_cpu={}",
                owner.name,
                owner
                    .main
                    .cpu_ms
                    .map_or_else(|| "unavailable".to_owned(), |ms| format!("{ms:.3}")),
                owner.name,
                owner
                    .helper
                    .cpu_ms
                    .map_or_else(|| "unavailable".to_owned(), |ms| format!("{ms:.3}")),
            ));
        }
    }
    fields.join(" ")
}

pub fn take_thread_spans() -> String {
    FRAME.with(|frame| {
        let mut frame = frame.borrow_mut();
        for name in [
            "frame",
            "render",
            "overlay_draw",
            "sprite_upload",
            "units_upload",
            "overlay_prepare",
        ] {
            if !frame.spans.iter().any(|span| span.name == name) {
                frame.spans.push(Record {
                    name,
                    cpu_ms: Some(0.0),
                    ..Default::default()
                });
            }
        }
        for name in [
            "overlay_reprepare",
            "overlay_reason_key",
            "overlay_reason_artwork",
            "overlay_reason_engagement",
            "overlay_reason_raid_missing",
        ] {
            if !frame.counts.iter().any(|(key, _)| *key == name) {
                frame.counts.push((name, 0));
            }
        }
        for name in [
            "counters",
            "other",
            "labels",
            "raids",
            "intel",
            "resources",
            "occupation",
            "adjacency",
        ] {
            if !frame.owners.iter().any(|owner| owner.name == name) {
                frame.owners.push(OwnerRecord::new(name));
            }
        }
        let result = line(&frame.spans, &frame.counts, &frame.owners);
        frame.spans.clear();
        frame.counts.clear();
        frame.owners.clear();
        result
    })
}
