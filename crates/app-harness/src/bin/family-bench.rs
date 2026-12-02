use std::alloc::{GlobalAlloc, Layout};
use widget_core::model::Valid;
use std::sync::atomic::{AtomicU64, Ordering};

use app_harness::family_page::{Flags, JAN_1936, Kind, frame};
use scene_marks::{Fades, Rect, Scene, ShapedText, TextMeasure};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens, TypeStyle};
use scene_text::TextSystem;
use widget_bars::{Bars, BarsBuilder, BarsModel, BarsState, Who};
use widget_core::body::Subject;
use widget_core::model::{Codec, Model, Paint, Writer};
use widget_core::value::Direction;
use widget_core::{Body, Clock, Ctx, Family, Fixed, Format, Out, Panel, Pose, Value, frame as wframe};
use widget_table::{TableBuilder, TableFamily, TableModel, TableModelDelta, TableState, Who as TableWho};
use widget_time_chart::{ChartState, TimeChart, TimeChartBuilder, TimeChartDelta, TimeChartModel, Who as ChartWho};

#[path = "../meter_bench.rs"]
mod meter_bench;
#[path = "../timeline_bench.rs"]
mod timeline_bench;
#[path = "../series_bench.rs"]
mod series_bench;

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

fn table(hour: i32, n: usize) -> Valid<TableModel> {
    table_with(hour, n, None)
}

fn table_with(hour: i32, n: usize, set: Option<(usize, i64)>) -> Valid<TableModel> {
    let mut t = TableBuilder::new(hour);
    let name = t.who("country", "Country").pinned().id();
    let cols: Vec<_> = ["Factories", "Divisions", "Ships", "Planes", "Manpower"].iter().enumerate().map(|(k, l)| t.figure(&format!("c{k}"), l, Format::Integer).bars().id()).collect();
    t.sort(cols[0], Direction::Descending).ranked();
    for e in 0..n {
        let h = f64::from(hour - JAN_1936);
        let mut r = t.row(&format!("C{e:04}")).who(name, TableWho::named(&format!("Country {e}")).paint(Paint::Series((e % 20) as u8)).art(widget_core::Art::new(format!("flag:{}", e % 20), "XX")));
        for (k, c) in cols.iter().enumerate() {
            let s = (e * 5 + k) as f64 * 1.37;
            let quiet = (e + k) % 3 != 0;
            let hh = if quiet { (h / 24.0).floor() * 24.0 } else { h };
            let v = (120.0 * (1.0 + 0.4 * (s % 1.3)) * (1.0 + 0.3 * (hh * 0.0011 + s).sin())).round() as i64;
            let v = match set {
                Some((row, value)) if row == e && k == 1 => value,
                _ => v,
            };
            r = r.value(*c, Value::known(Fixed::integer(i128::from(v))));
        }
    }
    t.build().expect("table")
}

struct TableBench {
    label: &'static str,
    panels: Vec<Report>,
    step: Report,
    apply: Report,
    apply_only: Report,
    order: Report,
    layout: Report,
    marks: Report,
    patch_mean: usize,
    patch_max: usize,
    delta_mean: usize,
    full: usize,
}

fn table_panel(bench: &Bench<'_>, seconds: f64, label: &'static str, pair: [Valid<TableModel>; 2], cx: &Ctx<'_>) -> Report {
    let subject = Subject { subject: "countries".into(), things: "rows".into(), loading_label: None, pinned: false };
    let mut panel: Panel<TableFamily> = Panel::new(frame(Kind::Race, JAN_1936 + 2000, true), subject, (780.0, 1110.0));
    panel.set_body(Body::Picture);
    let mut patch = scene_marks::Patch::default();
    let mut pool = pair.map(Some);
    bench.measure(label, seconds, |i, c| {
        let k = i as usize % 2;
        let m = pool[k].take().expect("a recycled model");
        panel.set_model(m, None);
        panel.rebuild(cx, Fades::NONE);
        panel.patch_into(&mut patch);
        note(c, panel.scene(), &patch);
        if let Some(m) = panel.recycle() {
            pool[1 - k] = Some(m);
        }
    })
}

fn bench_table(bench: &Bench<'_>, seconds: f64, label: &'static str, n: usize, body: Rect, cx: &Ctx<'_>) -> TableBench {
    let h0 = JAN_1936 + 2000;
    let tenth = widget_table::sorted_keys(&table(h0, n), &TableState::default())[10.min(n - 1)].clone();
    let one = tenth.as_str()[1..].parse::<usize>().expect("row index");
    let panels = vec![
        table_panel(bench, seconds, "table: hourly step (panel)", [table(h0, n), table(h0 + 1, n)], cx),
        table_panel(bench, seconds, "table: one value changed (panel)", [table_with(h0, n, Some((one, 101))), table_with(h0, n, Some((one, 102)))], cx),
        table_panel(bench, seconds, "table: nothing changed (panel)", [table(h0, n), table(h0, n)], cx),
    ];
    let hours: Vec<i32> = (0..64).map(|k| JAN_1936 + 2000 + k).collect();
    let models: Vec<Valid<TableModel>> = hours.iter().map(|&h| table(h, n)).collect();
    let deltas: Vec<TableModelDelta> = models.windows(2).map(|w| w[0].diff(&w[1])).collect();
    let encoded: Vec<Vec<u8>> = deltas.iter().map(Codec::to_bytes).collect();
    let state = TableState::default();
    let mut held = models[0].clone();
    let apply = bench.measure("table: decode + apply one hour's delta", seconds, |i, _| {
        let k = i as usize % encoded.len();
        if k == 0 {
            held = models[0].clone();
        }
        held.apply(&TableModelDelta::from_bytes(&encoded[k]).expect("delta")).expect("delta applies");
    });
    let mut cur = models[0].clone();
    let mut scene = Scene::new();
    let (mut patch_total, mut patch_max, mut steps) = (0usize, 0usize, 0usize);
    let step = bench.measure("table: apply + layout + marks + reconcile + patch", seconds, |i, c| {
        let k = i as usize % deltas.len();
        if k == 0 {
            cur = models[0].clone();
        }
        cur.apply(&deltas[k]).expect("delta applies");
        let layout = TableFamily::layout(&cur, None, &state, body, cx);
        let mut out = Out::new();
        TableFamily::marks(&cur, &layout, &state, cx, &mut out);
        scene.reconcile(out.finish().0, Fades::NONE);
        let p = scene.patch();
        note(c, &scene, &p);
        let bytes = p.bytes();
        if k > 0 {
            patch_total += bytes;
            patch_max = patch_max.max(bytes);
            steps += 1;
        }
    });
    let mut cur2 = models[0].clone();
    let order_cost = bench.measure("table: apply + order", seconds, |i, _| {
        let k = i as usize % deltas.len();
        if k == 0 {
            cur2 = models[0].clone();
        }
        cur2.apply(&deltas[k]).expect("delta applies");
        std::hint::black_box(widget_table::sorted_keys(&cur2, &state).len());
    });
    let mut cur3 = models[0].clone();
    let apply_only = bench.measure("table: apply only (decoded)", seconds, |i, _| {
        let k = i as usize % deltas.len();
        if k == 0 {
            cur3 = models[0].clone();
        }
        cur3.apply(&deltas[k]).expect("delta applies");
    });
    let warm = &models[1];
    let layout = bench.measure("table: layout only (warm order)", seconds, |_, _| {
        std::hint::black_box(TableFamily::layout(warm, None, &state, body, cx));
    });
    let marks = bench.measure("table: layout + marks (warm order)", seconds, |_, _| {
        let l = TableFamily::layout(warm, None, &state, body, cx);
        let mut out = Out::new();
        TableFamily::marks(warm, &l, &state, cx, &mut out);
        std::hint::black_box(out.finish());
    });
    TableBench {
        label,
        panels,
        step,
        apply,
        apply_only,
        order: order_cost,
        layout,
        marks,
        patch_mean: patch_total / steps.max(1),
        patch_max,
        delta_mean: encoded.iter().map(Vec::len).sum::<usize>() / encoded.len(),
        full: models[0].to_bytes().len(),
    }
}

fn race(hour: i32, n: usize) -> Valid<BarsModel> {
    race_with(hour, n, None)
}

fn race_with(hour: i32, n: usize, set: Option<(usize, i64)>) -> Valid<BarsModel> {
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
    let cx = Ctx::new(&tokens, &styles, &counted, app_harness::ctx_revision(Mode::Dark, 1.0)).with_art(&Flags);
    let bench = Bench { counted: &counted };
    if std::env::args().nth(2).as_deref() == Some("series") {
        series_bench::run(&cx);
        return;
    }
    let hours: Vec<i32> = (0..64).map(|k| JAN_1936 + 2000 + k).collect();
    let models: Vec<Valid<BarsModel>> = hours.iter().map(|&h| race(h, 20)).collect();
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
        held.apply(&d).expect("delta applies");
    }));

    let mut scene = Scene::new();
    reports.push(bench.measure("20-bar race, full rebuild (W1-0 path)", seconds, |i, c| {
        let k = i as usize % models.len();
        let layout = Bars::layout(&models[k], models.get(k + 1).map(|m| &**m), &state, body, &cx);
        let mut out = Out::new();
        Bars::marks(&models[k], &layout, &state, &cx, &mut out);
        scene.reconcile(out.finish().0, Fades::NONE);
        let p = scene.patch();
        note(c, &scene, &p);
    }));

    let panel_cloning = |label: &'static str, pick: &dyn Fn(u64) -> (Valid<BarsModel>, Option<Valid<BarsModel>>)| {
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
    let panel_recycling = |label: &'static str, pair: [Valid<BarsModel>; 2]| {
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
    let seen = (cx.revision, cx.art.revision());
    reports.push(bench.measure("panel environment check (revisions equal)", seconds, |_, _| {
        std::hint::black_box(std::hint::black_box(seen) == (std::hint::black_box(cx.revision), cx.art.revision()));
    }));

    let mut frame_scene = Scene::new();
    reports.push(bench.measure("frame alone, full rebuild", seconds, |_, c| {
        let fl = wframe::layout(&content, size.0, size.1, true, &cx);
        let mut out: Out<()> = Out::new();
        wframe::marks(&content, &fl, None, false, &cx, &mut out);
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
    println!("encoded model delta per hourly step (20-row race): mean {} bytes; full model {} bytes", encoded.iter().map(Vec::len).sum::<usize>() / encoded.len(), models[0].to_bytes().len());
    let table_body = Rect::new(12.0, 38.0, 768.0, 1100.0);
    for t in [bench_table(&bench, seconds, "28 rows x 6 columns", 28, table_body, &cx), bench_table(&bench, seconds, "1,500 rows x 6 columns (visible window)", 1500, table_body, &cx)] {
        println!("-- table, {} --", t.label);
        for r in [&t.apply, &t.apply_only, &t.order, &t.layout, &t.marks, &t.step].into_iter().chain(&t.panels) {
            r.print();
        }
        println!("patch bytes per hourly step: mean {}, max {}; encoded delta mean {} bytes; full model {} bytes", t.patch_mean, t.patch_max, t.delta_mean, t.full);
    }
    chart_bench(&bench, seconds, &cx, &tokens);
    meter_bench::run(&bench, seconds, &cx);
    timeline_bench::run(&bench, seconds, &cx);
}

const TEN_YEARS: i32 = 24 * 365 * 10;

fn reading(e: usize, h: i32) -> i64 {
    let x = f64::from(h - JAN_1936);
    let s = e as f64 * 1.37;
    (100_000.0 * (1.0 + 0.3 * (x * 0.0011 + s).sin() + 0.1 * (x * 0.013 + s * 2.1).sin()) * (1.0 + x / 90_000.0)).round() as i64
}

fn ten_year_chart(trailing: Option<u32>) -> Valid<TimeChartModel> {
    let end = JAN_1936 + TEN_YEARS - 1;
    let mut b = TimeChartBuilder::lines(JAN_1936, end, "Manpower", Format::Integer);
    if let Some(d) = trailing {
        b.trailing_days(d);
    }
    for e in 0..20 {
        let who = ChartWho::named(&format!("Country {e}"), Paint::Series((e % 20) as u8)).art(widget_core::Art::new(format!("flag:{}", e % 20), "XX"));
        b.line(&format!("C{e:02}"), who).readings((JAN_1936..=end).map(|h| (h, Value::known(Fixed::integer(i128::from(reading(e, h)))))));
    }
    b.build().expect("ten-year chart")
}

fn chart_deltas(base: &Valid<TimeChartModel>, n: usize, stride: i32) -> Vec<Vec<u8>> {
    let mut m = base.clone();
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let to = m.hour() + stride;
        let mut st = m.step(to).expect("step");
        for h in m.hour() + 1..=to {
            for e in 0..20 {
                st.reading_at(&format!("C{e:02}"), h, &Value::known(Fixed::integer(i128::from(reading(e, h)))));
            }
        }
        let d = st.finish().expect("delta");
        m.apply(&d).expect("delta applies");
        out.push(d.to_bytes());
    }
    out
}

fn chart_bench(bench: &Bench<'_>, seconds: f64, cx: &Ctx<'_>, tokens: &Tokens) {
    let body = Rect::new(12.0, 38.0, 708.0, 420.0);
    let size = (720.0, 432.0);
    let state = ChartState::default();
    let content = frame(Kind::Chart(app_harness::family_charts::Chart::Lines), JAN_1936, true);
    let subject = Subject { subject: "armies".into(), things: "divisions".into(), loading_label: None, pinned: false };
    let clock = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0 / 60.0, playing: true, reduced: false, reset: false };
    for (label, trailing, stride) in [("10 years drawn in, hourly step", None, 1), ("10 years drawn in, top speed (24 h a step)", None, 24), ("14-day window, top speed (24 h a step)", Some(14), 24)] {
        let base = ten_year_chart(trailing);
        let deltas = chart_deltas(&base, 256, stride);
        let decoded: Vec<TimeChartDelta> = deltas.iter().map(|d| TimeChartDelta::from_bytes(d).expect("delta")).collect();
        let mut w = Writer::default();
        let mut block_bytes = 0usize;
        let mut blocks = 0usize;
        base.encode_keyframe(&mut w, &mut |b| {
            block_bytes += b.encoded_len();
            blocks += 1;
        });
        println!("--- 20-series chart, {label}");
        println!("model memory {} KiB; full encoding {} KiB; keyframe naming its blocks {} bytes (+{} history blocks, {} KiB, each stored once)", base.memory() / 1024, base.to_bytes().len() / 1024, w.bytes.len(), blocks, block_bytes / 1024);
        println!("encoded delta per step: mean {} bytes", deltas.iter().map(Vec::len).sum::<usize>() / deltas.len());
        let mut model = base.clone();
        let mut k = 0usize;
        let decode = bench.measure("chart: decode + apply one step's delta", seconds, |_, _| {
            if k == deltas.len() {
                model = base.clone();
                k = 0;
            }
            model.apply(&TimeChartDelta::from_bytes(&deltas[k]).expect("delta")).expect("delta applies");
            k += 1;
        });
        let mut model = base.clone();
        let mut k = 0usize;
        let applied = bench.measure("chart: apply one decoded delta (twice per panel step below)", seconds, |_, _| {
            if k == decoded.len() {
                model = base.clone();
                k = 0;
            }
            model.apply(&decoded[k]).expect("delta applies");
            k += 1;
        });
        let mut panel: Panel<TimeChart> = Panel::new(content.clone(), subject.clone(), size);
        panel.set_body(Body::Picture);
        let mut patch = scene_marks::Patch::default();
        let mut spare: Option<Valid<TimeChartModel>> = None;
        let mut k = 0usize;
        let mut bytes = (0usize, 0usize, 0usize);
        let step = bench.measure("chart: panel step (2 delta applies + relayout + marks + reconcile + pose + patch)", seconds, |_, c| {
            if k + 1 >= decoded.len() || spare.is_none() {
                let mut a = base.clone();
                panel.set_model(a.clone(), None);
                panel.rebuild(cx, Fades::NONE);
                panel.pose(cx, &clock);
                panel.patch_into(&mut patch);
                while panel.recycle().is_some() {}
                a.apply(&decoded[0]).expect("delta applies");
                panel.set_model(a, None);
                panel.rebuild(cx, Fades::NONE);
                panel.pose(cx, &clock);
                panel.patch_into(&mut patch);
                spare = panel.recycle();
                let mut b = spare.take().expect("a retired model");
                b.apply(&decoded[0]).expect("delta applies");
                spare = Some(b);
                k = 1;
            }
            let mut m = spare.take().expect("a retired model");
            m.apply(&decoded[k]).expect("delta applies");
            panel.set_model(m, None);
            panel.rebuild(cx, Fades::NONE);
            panel.pose(cx, &clock);
            panel.patch_into(&mut patch);
            note(c, panel.scene(), &patch);
            let p = patch.bytes();
            bytes = (bytes.0 + p, bytes.1.max(p), bytes.2 + 1);
            let mut r = panel.recycle().expect("a retired model");
            r.apply(&decoded[k]).expect("delta applies");
            spare = Some(r);
            k += 1;
        });
        let fixed = model.clone();
        let mut still: Panel<TimeChart> = Panel::new(content.clone(), subject.clone(), size);
        still.set_body(Body::Picture);
        let mut pool = [Some(fixed.clone()), Some(fixed.clone())];
        let mut i = 0usize;
        let nothing = bench.measure("chart: panel step, nothing changed", seconds, |_, c| {
            let m = pool[i % 2].take().expect("a recycled model");
            still.set_model(m, None);
            still.rebuild(cx, Fades::NONE);
            still.pose(cx, &clock);
            still.patch_into(&mut patch);
            note(c, still.scene(), &patch);
            if let Some(m) = still.recycle() {
                pool[(i + 1) % 2] = Some(m);
            }
            i += 1;
        });
        let layout_only = bench.measure("chart: layout only", seconds, |_, _| {
            std::hint::black_box(TimeChart::layout(&fixed, None, &state, body, cx));
        });
        let mut scene = Scene::new();
        let mut pose = Pose::new();
        let rebuild = bench.measure("chart: full rebuild (fresh Out, no keeping)", seconds, |_, c| {
            let layout = TimeChart::layout(&fixed, None, &state, body, cx);
            let mut out = Out::new();
            TimeChart::marks(&fixed, &layout, &state, cx, &mut out);
            let (build, picture) = out.finish();
            scene.reconcile(build, Fades::NONE);
            pose.apply(&picture, &clock, tokens, &mut scene);
            let p = scene.patch();
            note(c, &scene, &p);
        });
        let cold = bench.measure("chart: first picture (fresh panel)", seconds, |_, c| {
            let mut p: Panel<TimeChart> = Panel::new(content.clone(), subject.clone(), size);
            p.set_body(Body::Picture);
            p.set_model(fixed.clone(), None);
            p.rebuild(cx, Fades::NONE);
            p.pose(cx, &clock);
            let out = p.patch();
            note(c, p.scene(), &out);
        });
        for r in [&decode, &applied, &layout_only, &rebuild, &step, &nothing, &cold] {
            r.print();
        }
        let s = panel.scene();
        println!("panel step patch bytes: mean {}, max {}; scene holds {} marks, {} records, order {}", bytes.0 / bytes.2.max(1), bytes.1, s.mark_count(), s.record_count(), s.order_len());
    }
}
