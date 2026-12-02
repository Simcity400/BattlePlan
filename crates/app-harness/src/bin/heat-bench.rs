use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::{AtomicU64, Ordering};

use app_harness::family_page::{Flags, JAN_1936};
use app_harness::heat_page::{HeatKind, frame, lanes, matrix};
use scene_marks::{Fades, Scene, ShapedText, TextMeasure};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens, TypeStyle};
use scene_text::TextSystem;
use widget_core::body::Subject;
use widget_core::model::{Codec, Model, Valid};
use widget_core::{Body, Ctx, Family, Fixed, Format, Panel, Value};
use widget_heat::{Entry, Head, HeatLanes, HeatMatrix, LanesModel, MatrixBuilder, MatrixModel, Scale as HeatScale};

const REPEATS: u32 = 5;

struct Counting;

static HEAP: engine_heap::Heap = engine_heap::Heap;

static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

// SAFETY: every call is forwarded unchanged to the engine heap; the wrapper only counts.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller's contract for `alloc` is passed through to the engine heap.
        unsafe { HEAP.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller's contract for `alloc_zeroed` is passed through to the engine heap.
        unsafe { HEAP.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: `ptr` came from this allocator, which hands out the engine heap's blocks.
        unsafe { HEAP.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from this allocator, which hands out the engine heap's blocks.
        unsafe { HEAP.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[cfg(windows)]
fn thread_cpu_ns() -> u64 {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut c, mut e, mut k, mut u) = (zero, zero, zero, zero);
    // SAFETY: GetCurrentThread returns a pseudo-handle valid for the calling thread, and every out pointer is a live local.
    let ok = unsafe { GetThreadTimes(GetCurrentThread(), &raw mut c, &raw mut e, &raw mut k, &raw mut u) };
    assert!(ok != 0, "GetThreadTimes failed");
    let t = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    (t(k) + t(u)) * 100
}

#[cfg(not(windows))]
fn thread_cpu_ns() -> u64 {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat").expect("schedstat");
    s.split_whitespace().next().and_then(|v| v.parse().ok()).expect("on-CPU nanoseconds")
}

struct Counted<'a> {
    text: &'a TextSystem,
    calls: std::sync::atomic::AtomicU64,
}

impl TextMeasure for Counted<'_> {
    fn shape(&self, text: &str, style: &TypeStyle, max_width: Option<f32>) -> ShapedText {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.text.shape(text, style, max_width)
    }

    fn width(&self, text: &str, style: &TypeStyle) -> f32 {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.text.width(text, style)
    }
}

#[derive(Default)]
struct Counts {
    allocations: u64,
    text: u64,
    records_built: u64,
    patch_bytes: u64,
    kept: u64,
    groups: u64,
}

struct Report {
    label: &'static str,
    iterations: u64,
    cpu_ns: u64,
    counts: Counts,
}

impl Report {
    fn per(&self, v: u64) -> f64 {
        v as f64 / self.iterations as f64
    }

    fn print(&self) {
        let c = &self.counts;
        println!(
            "| {} | {:.2} µs | {:.1} | {:.1} | {:.1} | {:.1} | {:.1}/{:.1} |",
            self.label,
            self.cpu_ns as f64 / 1000.0 / self.iterations as f64,
            self.per(c.allocations),
            self.per(c.text),
            self.per(c.records_built),
            self.per(c.patch_bytes),
            self.per(c.kept),
            self.per(c.groups),
        );
    }
}

struct Bench<'a> {
    counted: &'a Counted<'a>,
    seconds: f64,
}

impl Bench<'_> {
    fn measure(&self, label: &'static str, mut f: impl FnMut(u64, &mut Counts)) -> Report {
        let mut scratch = Counts::default();
        for i in 0..64 {
            f(i, &mut scratch);
        }
        let mut best: Option<Report> = None;
        let mut next = 64u64;
        for _ in 0..REPEATS {
            let mut counts = Counts::default();
            let (a0, s0) = (ALLOCATIONS.load(Ordering::Relaxed), self.counted.calls.load(std::sync::atomic::Ordering::Relaxed));
            let t0 = thread_cpu_ns();
            let budget = (self.seconds * 1e9 / f64::from(REPEATS)) as u64;
            let mut iterations = 0u64;
            while thread_cpu_ns() - t0 < budget {
                for _ in 0..16 {
                    f(next, &mut counts);
                    next += 1;
                    iterations += 1;
                }
            }
            let cpu_ns = thread_cpu_ns() - t0;
            counts.allocations = ALLOCATIONS.load(Ordering::Relaxed) - a0;
            counts.text = self.counted.calls.load(std::sync::atomic::Ordering::Relaxed) - s0;
            let run = Report { label, iterations, cpu_ns, counts };
            if best.as_ref().is_none_or(|b| run.cpu_ns * b.iterations < b.cpu_ns * run.iterations) {
                best = Some(run);
            }
        }
        best.expect("at least one run")
    }
}

fn note(counts: &mut Counts, scene: &Scene, patch: &scene_marks::Patch) {
    let r = scene.last_reconcile();
    counts.records_built += r.records_built as u64;
    counts.patch_bytes += patch.bytes() as u64;
    counts.kept += r.groups_kept as u64;
    counts.groups += r.groups as u64;
}

fn sparse(hour: i32, n: usize) -> Valid<MatrixModel> {
    let mut b = MatrixBuilder::new(hour, HeatScale::sequential(Format::Integer).fixed(Fixed::ZERO, Fixed::integer(1000)));
    for i in 0..n {
        b.column(&format!("C{i:04}"), Head::named(&format!("Country {i}")));
    }
    for i in 0..n {
        let v = if i == 3 { (hour - JAN_1936).rem_euclid(900) } else { (i % 900) as i32 };
        b.row(&format!("C{i:04}"), Head::named(&format!("Country {i}"))).absent(Entry::word("None")).cell(&format!("C{:04}", (i + 1) % n), Entry::value(Value::known(Fixed::integer(i128::from(v)))));
    }
    b.build().expect("a sparse matrix")
}

fn panel_steps<F: Family>(bench: &Bench<'_>, label: &'static str, cx: &Ctx<'_>, kind: HeatKind, size: (f32, f32), models: &[Valid<F::Model>]) -> Report
where
    F::Model: Clone,
{
    let subject = Subject { subject: "heat".into(), things: "cells".into(), loading_label: None, pinned: false };
    let mut panel: Panel<F> = Panel::new(frame(kind, true), subject, size);
    panel.set_body(Body::Picture);
    let mut patch = scene_marks::Patch::default();
    bench.measure(label, |i, c| {
        let m = models[i as usize % models.len()].clone();
        panel.set_model(m, None);
        panel.rebuild(cx, Fades::NONE);
        panel.patch_into(&mut patch);
        note(c, panel.scene(), &patch);
    })
}

fn panel_recycled<F: Family>(bench: &Bench<'_>, label: &'static str, cx: &Ctx<'_>, kind: HeatKind, size: (f32, f32), models: &[Valid<F::Model>]) -> Report
where
    F::Model: Clone + Codec,
{
    let n = models.len();
    let deltas: Vec<<F::Model as Model>::Delta> = (0..n).map(|j| models[(j + n - 2) % n].diff(&models[j])).collect();
    let subject = Subject { subject: "heat".into(), things: "cells".into(), loading_label: None, pinned: false };
    let mut panel: Panel<F> = Panel::new(frame(kind, true), subject, size);
    panel.set_body(Body::Picture);
    let mut patch = scene_marks::Patch::default();
    let mut spare: Option<Valid<F::Model>> = None;
    bench.measure(label, |i, c| {
        let j = i as usize % n;
        let m = match spare.take() {
            Some(mut held) => {
                held.apply(&deltas[j]).expect("the two-step delta applies to the recycled model");
                held
            }
            None => models[j].clone(),
        };
        panel.set_model(m, None);
        panel.rebuild(cx, Fades::NONE);
        panel.patch_into(&mut patch);
        note(c, panel.scene(), &patch);
        spare = panel.recycle();
    })
}

fn applies<M: Model + Clone + Codec>(bench: &Bench<'_>, label: &'static str, models: &[Valid<M>]) -> Report {
    let encoded: Vec<Vec<u8>> = models.windows(2).map(|w| w[0].diff(&w[1]).to_bytes()).collect();
    let mut held = models[0].clone();
    bench.measure(label, |i, _| {
        let k = i as usize % encoded.len();
        if k == 0 {
            held = models[0].clone();
        }
        let d = M::Delta::from_bytes(&encoded[k]).expect("a delta");
        held.apply(&d).expect("the delta applies");
    })
}

fn main() {
    let seconds: f64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(1.5);
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let system = TextSystem::bundled_only();
    let counted = Counted { text: &system, calls: std::sync::atomic::AtomicU64::new(0) };
    let cx = Ctx::new(&tokens, &styles, &counted, app_harness::ctx_revision(Mode::Dark, 1.0)).with_art(&Flags);
    let bench = Bench { counted: &counted, seconds };
    let h0 = JAN_1936 + 24 * 40;
    let hours: Vec<i32> = (0..64).map(|k| h0 + k).collect();
    let trade: Vec<Valid<MatrixModel>> = hours.iter().map(|&h| matrix(HeatKind::TradeFlows, h).expect("trade")).collect();
    let still = vec![trade[0].clone(), trade[0].clone()];
    let big: Vec<Valid<MatrixModel>> = hours.iter().map(|&h| sparse(h, 1500)).collect();
    let convoys: Vec<Valid<LanesModel>> = hours.iter().map(|&h| lanes(HeatKind::Convoys, h).expect("convoys")).collect();
    let lanes_still = vec![convoys[0].clone(), convoys[0].clone()];
    let weather: Vec<Valid<LanesModel>> = hours.iter().map(|&h| lanes(HeatKind::Weather, h).expect("weather")).collect();
    println!("| Scenario | thread CPU per step | allocations | text calls | records built | patch bytes | groups kept |");
    println!("|---|---|---|---|---|---|---|");
    let reports = [
        panel_steps::<HeatMatrix>(&bench, "matrix 10×10: hourly step (panel)", &cx, HeatKind::TradeFlows, (560.0, 340.0), &trade),
        panel_steps::<HeatMatrix>(&bench, "matrix 10×10: nothing changed (panel)", &cx, HeatKind::TradeFlows, (560.0, 340.0), &still),
        panel_steps::<HeatMatrix>(&bench, "matrix 1,500×1,500 sparse: one cell changes per hour (panel)", &cx, HeatKind::TradeFlows, (900.0, 700.0), &big),
        panel_recycled::<HeatMatrix>(&bench, "matrix 1,500×1,500 sparse: one cell per hour, recycled model + delta (panel)", &cx, HeatKind::TradeFlows, (900.0, 700.0), &big),
        panel_recycled::<HeatMatrix>(&bench, "matrix 10×10: hourly step, recycled model + delta (panel)", &cx, HeatKind::TradeFlows, (560.0, 340.0), &trade),
        applies::<MatrixModel>(&bench, "matrix 10×10: decode + apply one hour's delta", &trade),
        panel_steps::<HeatLanes>(&bench, "lanes 4 × 40 days: hourly step (panel)", &cx, HeatKind::Convoys, (560.0, 240.0), &convoys),
        panel_recycled::<HeatLanes>(&bench, "lanes 4 × 40 days: hourly step, recycled model + delta (panel)", &cx, HeatKind::Convoys, (560.0, 240.0), &convoys),
        panel_steps::<HeatLanes>(&bench, "lanes 4 × 40 days: nothing changed (panel)", &cx, HeatKind::Convoys, (560.0, 240.0), &lanes_still),
        panel_steps::<HeatLanes>(&bench, "lanes 5 categorical × 40 days: hourly step (panel)", &cx, HeatKind::Weather, (560.0, 240.0), &weather),
        applies::<LanesModel>(&bench, "lanes 4 × 40 days: decode + apply one hour's delta", &convoys),
    ];
    for r in &reports {
        r.print();
    }
    let bytes = |m: &[Valid<MatrixModel>]| m.windows(2).map(|w| w[0].diff(&w[1]).to_bytes().len()).sum::<usize>() / (m.len() - 1);
    let lane_bytes = |m: &[Valid<LanesModel>]| m.windows(2).map(|w| w[0].diff(&w[1]).to_bytes().len()).sum::<usize>() / (m.len() - 1);
    println!("encoded delta per hour: matrix 10×10 {} B (model {} B), 1,500 sparse {} B, convoy lanes {} B (model {} B)", bytes(&trade), trade[0].to_bytes().len(), bytes(&big), lane_bytes(&convoys), convoys[0].to_bytes().len());
}
