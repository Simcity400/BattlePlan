use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::{AtomicU64, Ordering};

use app_harness::family_page::Flags;
use app_harness::flow_page::{self, Shape};
use scene_marks::{Fades, Rect, Scene, ShapedText, TextMeasure};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens, TypeStyle};
use scene_text::TextSystem;
use widget_core::model::{Codec, Model, Paint, Valid};
use widget_core::{Body, Ctx, Family, Fixed, Format, Out, Panel, Value};
use widget_flow::{Flow, FlowBuilder, FlowDelta, FlowModel, FlowState, Side, Who};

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

#[derive(Default, Clone, Copy)]
struct Counts {
    allocations: u64,
    text: u64,
    records_built: u64,
    records_patched: u64,
    patch_bytes: u64,
    kept: u64,
    groups: u64,
    restructured: u64,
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
            "{:<52} {:>8.2} us | alloc {:>7.1} | text {:>6.1} | built {:>6.1} | patched {:>5.1} | bytes {:>7.1} | kept {:>5.1}/{:<5.1} | restructured {:>4.0}%",
            self.label,
            self.cpu_ns as f64 / 1000.0 / self.iterations as f64,
            self.per(c.allocations),
            self.per(c.text),
            self.per(c.records_built),
            self.per(c.records_patched),
            self.per(c.patch_bytes),
            self.per(c.kept),
            self.per(c.groups),
            100.0 * self.per(c.restructured),
        );
    }
}

struct Bench<'a> {
    counted: &'a Counted<'a>,
}

impl Bench<'_> {
    fn measure(&self, label: &'static str, seconds: f64, mut f: impl FnMut(u64, &mut Counts)) -> Report {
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
            let budget = (seconds * 1e9 / REPEATS as f64) as u64;
            let mut iterations = 0u64;
            while thread_cpu_ns() - t0 < budget {
                for _ in 0..64 {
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
    counts.records_patched += patch.records.len() as u64;
    counts.patch_bytes += patch.bytes() as u64;
    counts.kept += r.groups_kept as u64;
    counts.groups += r.groups as u64;
    counts.restructured += u64::from(r.restructured);
}

fn many(hour: i32, n: usize, changed: Option<(usize, i64)>) -> Valid<FlowModel> {
    let mut b = FlowBuilder::centred(hour, "Delivered a day", Format::Integer);
    b.headers("Imports from", "Exports to").others("other partner", "other partners");
    b.node("centre", Side::Centre, Who::named("Centre"));
    let h = i64::from(hour - flow_page::hour());
    for e in 0..n {
        let k = format!("C{e:04}");
        b.node(&k, Side::Left, Who::named(&format!("Country {e}")).paint(Paint::Series((e % 20) as u8)));
        let v = match changed {
            Some((at, v)) if at == e => v,
            _ => ((n - e) as i64 * 7 + (h * 13 + e as i64 * 5).rem_euclid(11)).max(1),
        };
        b.edge(&k, "centre", Value::known(Fixed::integer(i128::from(v))));
    }
    for e in 0..3 {
        let k = format!("R{e}");
        b.node(&k, Side::Right, Who::named(&format!("Receiver {e}")).paint(Paint::Series(e as u8)));
        b.edge("centre", &k, Value::known(Fixed::integer(i128::from(40 + e as i64 + h.rem_euclid(5)))));
    }
    b.build().expect("bench flows build")
}

fn main() {
    let seconds: f64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(1.5);
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let system = TextSystem::bundled_only();
    let counted = Counted { text: &system, calls: std::sync::atomic::AtomicU64::new(0) };
    let cx = Ctx::new(&tokens, &styles, &counted, app_harness::ctx_revision(Mode::Dark, 1.0)).with_art(&Flags);
    let bench = Bench { counted: &counted };
    let size = Shape::Licences.size();
    let mut reports = Vec::new();
    let panel_recycling = |label: &'static str, pair: [Valid<FlowModel>; 2], with_next: bool| {
        let mut panel: Panel<Flow> = Panel::new(flow_page::frame(Shape::TradeMany, true), flow_page::subject(), size);
        panel.set_body(Body::Picture);
        let mut patch = scene_marks::Patch::default();
        let mut pool = pair.map(Some);
        bench.measure(label, seconds, |i, c| {
            let k = i as usize % 2;
            let m = pool[k].take().expect("a recycled model");
            let next = with_next.then(|| m.clone());
            panel.set_model(m, next);
            panel.rebuild(&cx, Fades::NONE);
            panel.patch_into(&mut patch);
            note(c, panel.scene(), &patch);
            if let Some(m) = panel.recycle() {
                pool[1 - k] = Some(m);
            }
        })
    };
    let h0 = flow_page::hour();
    for (shape, labels) in [
        (Shape::Licences, ["licences: a reading that changes every value (panel)", "licences: same, with a next reading (panel, 1 clone)", "licences: nothing changed (panel)"]),
        (Shape::TradeMany, ["trade, 26 partners: a reading that changes every value", "trade, 26 partners: same, with a next reading (1 clone)", "trade, 26 partners: nothing changed (panel)"]),
        (Shape::Volunteers, ["volunteers: a reading that changes every value (panel)", "volunteers: same, with a next reading (panel, 1 clone)", "volunteers: nothing changed (panel)"]),
    ] {
        reports.push(panel_recycling(labels[0], [flow_page::model(shape, h0), flow_page::model(shape, h0 + 240)], false));
        reports.push(panel_recycling(labels[1], [flow_page::model(shape, h0), flow_page::model(shape, h0 + 240)], true));
        reports.push(panel_recycling(labels[2], [flow_page::model(shape, h0), flow_page::model(shape, h0)], false));
    }
    reports.push(panel_recycling("1,500 senders: hourly step (panel)", [many(h0, 1500, None), many(h0 + 1, 1500, None)], false));
    reports.push(panel_recycling("1,500 senders: one folded row changed (panel)", [many(h0, 1500, Some((900, 5))), many(h0, 1500, Some((900, 6)))], false));
    reports.push(panel_recycling("1,500 senders: one shown row changed (panel)", [many(h0, 1500, Some((2, 10_500))), many(h0, 1500, Some((2, 10_501)))], false));
    reports.push(panel_recycling("1,500 senders: nothing changed (panel)", [many(h0, 1500, None), many(h0, 1500, None)], false));
    let models: Vec<Valid<FlowModel>> = (0..64).map(|k| flow_page::model(Shape::TradeMany, h0 + 240 * k)).collect();
    let encoded: Vec<Vec<u8>> = models.windows(2).map(|w| w[0].diff(&w[1]).to_bytes()).collect();
    let mut held = models[0].clone();
    reports.push(bench.measure("trade, 26 partners: decode + apply one reading's delta", seconds, |i, _| {
        let k = i as usize % encoded.len();
        if k == 0 {
            held = models[0].clone();
        }
        held.apply(&FlowDelta::from_bytes(&encoded[k]).expect("delta")).expect("delta applies");
    }));
    let big: Vec<Valid<FlowModel>> = (0..2).map(|k| many(h0 + k, 1500, None)).collect();
    let big_encoded = big[0].diff(&big[1]).to_bytes();
    let mut big_held = big[0].clone();
    reports.push(bench.measure("1,500 senders: decode + apply one hour's delta", seconds, |i, _| {
        if i % 2 == 0 {
            big_held = big[0].clone();
            let d = FlowDelta::from_bytes(&big_encoded).expect("delta");
            big_held.apply(&d).expect("delta applies");
        }
    }));
    let state = FlowState::default();
    let body = Rect::new(12.0, 38.0, size.0 - 12.0, size.1 - 10.0);
    let mut scene = Scene::new();
    reports.push(bench.measure("trade, 26 partners: full rebuild", seconds, |i, c| {
        let m = &models[i as usize % models.len()];
        let layout = Flow::layout(m, None, &state, body, &cx);
        let mut out = Out::new();
        Flow::marks(m, &layout, &state, &cx, &mut out);
        scene.reconcile(out.finish().0, Fades::NONE);
        let p = scene.patch();
        note(c, &scene, &p);
    }));
    for r in &reports {
        r.print();
    }
    println!("delta bytes per reading (trade, 26 partners): mean {}, full model {}", encoded.iter().map(Vec::len).sum::<usize>() / encoded.len(), models[0].to_bytes().len());
    println!("delta bytes per hour (1,500 senders): {}, full model {}", big_encoded.len(), big[0].to_bytes().len());
    println!("per iteration, fastest of {REPEATS} runs: CPU on this thread, allocations, text measure calls, records built, records and bytes patched, groups kept of groups drawn, share of steps that restructured the order");
}
