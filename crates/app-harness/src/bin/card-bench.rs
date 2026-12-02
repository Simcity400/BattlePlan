use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::{AtomicU64, Ordering};

use app_harness::card_page::{self, CardKind};
use app_harness::family_page::{Flags, JAN_1936};
use scene_marks::{Fades, Rect, Scene, ShapedText, TextMeasure};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens, TypeStyle};
use scene_text::TextSystem;
use widget_card::{Card, CardBuilder, CardDelta, CardModel, CardState};
use widget_meter::Who;
use widget_core::model::{Codec, Model, Valid};
use widget_core::{Art, Body, Ctx, Family, Fixed, Format, Out, Panel, Text, TextValue, Value};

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

fn card(hour: i32, n: usize, set: Option<(usize, i64)>) -> Valid<CardModel> {
    let reading = |e: usize, h: i32| (e as i64 * 37 + i64::from(h) * 13).rem_euclid(1000);
    let mut b = CardBuilder::new(hour, "Level", Format::Integer);
    b.flag(Art::new("flag:0", "ARV"));
    for (k, label) in ["Divisions", "Manpower", "Military factories"].into_iter().enumerate() {
        b.hero(&format!("h{k}"), label, Format::Integer, Value::known(Fixed::integer(i128::from(400 + reading(k, hour))))).change(Value::known(Fixed::integer(i128::from(400 + reading(k, hour - 720)))));
    }
    b.section("readiness", TextValue::Known(Text::new("Readiness").expect("text")));
    for i in 0..n {
        let v = match set {
            Some((at, v)) if at == i => v,
            _ => reading(i, hour),
        };
        b.meter(&format!("M{i:04}"), None, Who::named(&format!("Meter {i}")), Value::known(Fixed::integer(i128::from(v))), Value::known(Fixed::integer(1000)));
    }
    b.build().expect("bench card")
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

fn main() {
    let seconds: f64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(1.5);
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let system = TextSystem::bundled_only();
    let counted = Counted { text: &system, calls: std::sync::atomic::AtomicU64::new(0) };
    let cx =Ctx::new(&tokens, &styles, &counted, app_harness::ctx_revision(Mode::Dark, 1.0)).with_art(&Flags);
    let bench = Bench { counted: &counted };
    let size = (480.0, 600.0);
    let mut reports = Vec::new();
    let panel_recycling = |label: &'static str, pair: [Valid<CardModel>; 2]| {
        let mut panel: Panel<Card> = Panel::new(card_page::frame(CardKind::Heroes, true), card_page::subject(), size);
        panel.set_body(Body::Picture);
        let mut patch = scene_marks::Patch::default();
        let mut pool = pair.map(Some);
        bench.measure(label, seconds, |i, c| {
            let k = i as usize % 2;
            let m = pool[k].take().expect("a recycled model");
            panel.set_model(m, None);
            panel.rebuild(&cx, Fades::NONE);
            panel.patch_into(&mut patch);
            note(c, panel.scene(), &patch);
            if let Some(m) = panel.recycle() {
                pool[1 - k] = Some(m);
            }
        })
    };
    let h0 = JAN_1936 + 2000;
    reports.push(bench.measure("card: build a 12-meter card with 3 heroes", seconds, |i, _| {
        std::hint::black_box(card(h0 + (i % 64) as i32, 12, None));
    }));
    let models: Vec<Valid<CardModel>> = (0..64).map(|k| card(h0 + k, 12, None)).collect();
    let encoded: Vec<Vec<u8>> = models.windows(2).map(|w| w[0].diff(&w[1]).to_bytes()).collect();
    let mut held = models[0].clone();
    reports.push(bench.measure("card: decode + apply one hour's delta", seconds, |i, _| {
        let k = i as usize % encoded.len();
        if k == 0 {
            held = models[0].clone();
        }
        held.apply(&CardDelta::from_bytes(&encoded[k]).expect("delta")).expect("delta applies");
    }));
    let state = CardState::default();
    let body = Rect::new(12.0, 38.0, 468.0, 590.0);
    let mut scene = Scene::new();
    reports.push(bench.measure("card: 12 meters, full rebuild", seconds, |i, c| {
        let k = i as usize % models.len();
        let layout = Card::layout(&models[k], models.get(k + 1).map(|m| &**m), &state, body, &cx);
        let mut out = Out::new();
        Card::marks(&models[k], &layout, &state, &cx, &mut out);
        scene.reconcile(out.finish().0, Fades::NONE);
        let p = scene.patch();
        note(c, &scene, &p);
    }));
    reports.push(panel_recycling("card: 12 meters, hourly step, every row changes (panel)", [card(h0, 12, None), card(h0 + 1, 12, None)]));
    reports.push(panel_recycling("card: 12 meters, one value changed (panel)", [card(h0, 12, Some((5, 101))), card(h0, 12, Some((5, 102)))]));
    reports.push(panel_recycling("card: 12 meters, nothing changed (panel)", [card(h0, 12, None), card(h0, 12, None)]));
    reports.push(panel_recycling("card: 1,500 meters, one value changed (panel)", [card(h0, 1500, Some((3, 101))), card(h0, 1500, Some((3, 102)))]));
    reports.push(panel_recycling("card: 1,500 meters, hourly step, every row changes (panel)", [card(h0, 1500, None), card(h0 + 1, 1500, None)]));
    reports.push(panel_recycling("card: 1,500 meters, nothing changed (panel)", [card(h0, 1500, None), card(h0, 1500, None)]));
    let pages = [CardKind::Sections, CardKind::Narrow];
    for (kind, label) in pages.into_iter().zip(["card: dossier view, hourly step (panel)", "card: war goals view, hourly step (panel)"]) {
        reports.push(panel_recycling(label, [card_page::model(kind, h0), card_page::model(kind, h0 + 1)]));
    }
    for r in &reports {
        r.print();
    }
    println!("delta bytes per hourly step (12 meters, 3 heroes): mean {}, full model {}", encoded.iter().map(Vec::len).sum::<usize>() / encoded.len(), models[0].to_bytes().len());
    println!("per iteration, fastest of {REPEATS} runs: CPU on this thread, allocations, text measure calls, records built, records and bytes patched, groups kept of groups drawn, share of steps that restructured the order");
}
