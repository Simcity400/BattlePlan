use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

use app_harness::family_page::{Flags, JAN_1936, Kind, frame};
use scene_marks::{Fades, Rect, Scene, ShapedText, TextMeasure};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens, TypeStyle};
use scene_text::TextSystem;
use widget_bars::{Bars, BarsBuilder, BarsModel, BarsState, Who};
use widget_core::body::Subject;
use widget_core::model::{Codec, Model, Paint};
use widget_core::value::Direction;
use widget_core::{Body, Ctx, Family, Fixed, Format, Out, Panel, Value, frame as wframe};

const REPEATS: u32 = 5;

struct Counting;

static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

// SAFETY: every call is forwarded unchanged to the system allocator; the wrapper only counts.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller's contract for `alloc` is passed through to the system allocator.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller's contract for `alloc_zeroed` is passed through to the system allocator.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: `ptr` came from this allocator, which hands out the system allocator's blocks.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from this allocator, which hands out the system allocator's blocks.
        unsafe { System.dealloc(ptr, layout) }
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
    calls: Cell<u64>,
}

impl TextMeasure for Counted<'_> {
    fn shape(&self, text: &str, style: &TypeStyle, max_width: Option<f32>) -> ShapedText {
        self.calls.set(self.calls.get() + 1);
        self.text.shape(text, style, max_width)
    }

    fn width(&self, text: &str, style: &TypeStyle) -> f32 {
        self.calls.set(self.calls.get() + 1);
        self.text.width(text, style)
    }
}

fn race(hour: i32, n: usize) -> BarsModel {
    race_with(hour, n, None)
}

fn race_with(hour: i32, n: usize, set: Option<(usize, i64)>) -> BarsModel {
    let mut b = BarsBuilder::race(hour, "Divisions", Format::Integer);
    b.unit("Divisions").ranked();
    for e in 0..n {
        let h = f64::from(hour - JAN_1936);
        let s = e as f64 * 1.37;
        let v = (120.0 * (1.0 + 0.4 * (s % 1.3)) * (1.0 + 0.3 * (h * 0.0011 + s).sin() + 0.12 * (h * 0.0071 + s * 2.1).sin())).round() as i64;
        let v = match set {
            Some((row, value)) if row == e => value,
            _ => v,
        };
        b.row(&format!("C{e:03}"), Who::named(&format!("Country {e}"), Paint::Series((e % 20) as u8)).art(widget_core::Art::new(format!("flag:{}", e % 20), "XX")), Value::known(Fixed::integer(i128::from(v))));
    }
    b.sorted(Direction::Descending);
    b.build().expect("race")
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
            let (a0, s0) = (ALLOCATIONS.load(Ordering::Relaxed), self.counted.calls.get());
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
            counts.text = self.counted.calls.get() - s0;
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
    let counted = Counted { text: &system, calls: Cell::new(0) };
    let cx = Ctx::new(&tokens, &styles, &counted).with_art(&Flags);
    let bench = Bench { counted: &counted };
    let hours: Vec<i32> = (0..64).map(|k| JAN_1936 + 2000 + k).collect();
    let models: Vec<BarsModel> = hours.iter().map(|&h| race(h, 20)).collect();
    let body = Rect::new(12.0, 38.0, 468.0, 590.0);
    let size = (480.0, 600.0);
    let state = BarsState::default();
    let content = frame(Kind::Race, JAN_1936 + 2000, true);
    let subject = Subject { subject: "armies".into(), things: "divisions".into(), loading_label: None, pinned: false };
    let mut reports = Vec::new();

    reports.push(bench.measure("view: build a 20-row race model", seconds, |i, _| {
        std::hint::black_box(race(hours[i as usize % hours.len()], 20));
    }));
    reports.push(bench.measure("model clone (20 rows), included in panel steps", seconds, |i, _| {
        std::hint::black_box(models[i as usize % models.len()].clone());
    }));
    let mut held = models[0].clone();
    let encoded: Vec<Vec<u8>> = models.windows(2).map(|w| w[0].diff(&w[1]).to_bytes()).collect();
    reports.push(bench.measure("timeline: decode + apply one hour's delta", seconds, |i, _| {
        let k = i as usize % encoded.len();
        if k == 0 {
            held = models[0].clone();
        }
        let d = widget_bars::BarsDelta::from_bytes(&encoded[k]).expect("delta");
        held.apply(&d);
    }));

    let mut scene = Scene::new();
    reports.push(bench.measure("20-bar race, full rebuild (W1-0 path)", seconds, |i, c| {
        let k = i as usize % models.len();
        let layout = Bars::layout(&models[k], models.get(k + 1), &state, body, &cx);
        let mut out = Out::new();
        Bars::marks(&models[k], &layout, &state, &cx, &mut out);
        scene.reconcile(out.finish().0, Fades::NONE);
        let p = scene.patch();
        note(c, &scene, &p);
    }));

    let panel_cloning = |label: &'static str, pick: &dyn Fn(u64) -> (BarsModel, Option<BarsModel>)| {
        let mut panel: Panel<Bars> = Panel::new(content.clone(), subject.clone(), size);
        panel.set_body(Body::Picture);
        let mut patch = scene_marks::Patch::default();
        bench.measure(label, seconds, |i, c| {
            let (m, n) = pick(i);
            panel.set_model(m, n);
            panel.rebuild(&cx, Fades::NONE);
            panel.patch_into(&mut patch);
            note(c, panel.scene(), &patch);
        })
    };
    let panel_recycling = |label: &'static str, pair: [BarsModel; 2]| {
        let mut panel: Panel<Bars> = Panel::new(content.clone(), subject.clone(), size);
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
    reports.push(panel_cloning("20-bar race, hourly step with next (panel, 2 clones)", &|i| {
        let k = i as usize % models.len();
        (models[k].clone(), models.get(k + 1).cloned())
    }));
    let base = race(JAN_1936 + 2000, 20);
    let rank = base.rows.rows().len() / 2;
    let row = base.rows.rows()[rank].key.as_str()[1..].parse::<usize>().expect("row index");
    let value = base.rows.column(widget_bars::col::VALUE).expect("value column");
    let current = base.rows.cell(rank, value).value().and_then(Value::measured).map(|f| f.approx_f64() as i64).expect("value");
    reports.push(panel_recycling("20-bar race, hourly step (panel)", [race(JAN_1936 + 2000, 20), race(JAN_1936 + 2001, 20)]));
    reports.push(panel_recycling(
        "20-bar race, one value changed (panel)",
        [race_with(JAN_1936 + 2000, 20, Some((row, current + 1))), race_with(JAN_1936 + 2000, 20, Some((row, current + 2)))],
    ));
    reports.push(panel_recycling("20-bar race, nothing changed (panel)", [base.clone(), base]));

    let big = [race(JAN_1936 + 2000, 1500), race(JAN_1936 + 2001, 1500)];
    let mut big_scene = Scene::new();
    reports.push(bench.measure("1,500-row race, full rebuild (W1-0 path)", seconds, |i, c| {
        let m = &big[i as usize % 2];
        let layout = Bars::layout(m, None, &state, body, &cx);
        let mut out = Out::new();
        Bars::marks(m, &layout, &state, &cx, &mut out);
        big_scene.reconcile(out.finish().0, Fades::NONE);
        let p = big_scene.patch();
        note(c, &big_scene, &p);
    }));
    reports.push(panel_recycling("1,500-row race, nothing changed (panel)", [big[0].clone(), big[0].clone()]));
    reports.push(panel_recycling("1,500-row race, hourly step (panel)", big));
    let other = tokens.clone();
    reports.push(bench.measure("panel environment check (tokens + styles equal)", seconds, |_, _| {
        std::hint::black_box(std::hint::black_box(&other) == std::hint::black_box(&tokens) && std::hint::black_box(&styles) == std::hint::black_box(&styles));
    }));

    let mut frame_scene = Scene::new();
    reports.push(bench.measure("frame alone, full rebuild", seconds, |_, c| {
        let fl = wframe::layout(&content, size.0, size.1, true, &cx);
        let mut out: Out<()> = Out::new();
        wframe::marks(&content, &fl, None, &cx, &mut out);
        frame_scene.reconcile(out.finish().0, Fades::NONE);
        let p = frame_scene.patch();
        note(c, &frame_scene, &p);
    }));

    for r in &reports {
        r.print();
    }
    println!("per iteration, fastest of {REPEATS} runs: CPU on this thread, allocations, text measure calls, records built, records and bytes patched, groups kept of groups drawn, share of steps that restructured the order");
    println!("text system: {:?}", system.stats());
    let mut panel: Panel<Bars> = Panel::new(content.clone(), subject.clone(), size);
    panel.set_body(Body::Picture);
    for (k, m) in models.iter().enumerate() {
        panel.set_model(m.clone(), models.get(k + 1).cloned());
        panel.rebuild(&cx, Fades::NONE);
        let _ = panel.patch();
    }
    let s = panel.scene();
    println!("order after {} hourly steps: {} entries for {} live records ({} marks)", models.len(), s.order_len(), s.record_count(), s.mark_count());
}
