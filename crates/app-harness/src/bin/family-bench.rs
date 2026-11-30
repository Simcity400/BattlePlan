use app_harness::family_page::{Flags, JAN_1936, Kind, frame};
use scene_marks::{Fades, Rect, Scene};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_bars::{Bars, BarsBuilder, BarsModel, BarsState, Who};
use widget_core::model::{Codec, Model, Paint, Writer};
use widget_core::value::Direction;
use widget_core::{Clock, Ctx, Family, Fixed, Format, Out, Pose, Value, frame as wframe};
use widget_time_chart::{ChartState, TimeChart, TimeChartBuilder, TimeChartDelta, TimeChartModel, Who as ChartWho};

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

fn race(hour: i32, n: usize) -> BarsModel {
    let mut b = BarsBuilder::race(hour, "Divisions", Format::Integer);
    b.unit("Divisions").ranked();
    for e in 0..n {
        let h = f64::from(hour - JAN_1936);
        let s = e as f64 * 1.37;
        let v = (120.0 * (1.0 + 0.4 * (s % 1.3)) * (1.0 + 0.3 * (h * 0.0011 + s).sin() + 0.12 * (h * 0.0071 + s * 2.1).sin())).round() as i64;
        b.row(&format!("C{e:03}"), Who::named(&format!("Country {e}"), Paint::Series((e % 20) as u8)).art(widget_core::Art::new(format!("flag:{}", e % 20), "XX")), Value::known(Fixed::integer(i128::from(v))));
    }
    b.sorted(Direction::Descending);
    b.build().expect("race")
}

struct Report {
    label: &'static str,
    iterations: usize,
    cpu_ns: u64,
}

impl Report {
    fn print(&self) {
        println!("{:<44} {:>9.2} us CPU per iteration ({} iterations)", self.label, self.cpu_ns as f64 / 1000.0 / self.iterations as f64, self.iterations);
    }
}

fn measure(label: &'static str, _hint: usize, mut f: impl FnMut(usize)) -> Report {
    for i in 0..64 {
        f(i);
    }
    let t0 = thread_cpu_ns();
    let mut iterations = 0usize;
    while thread_cpu_ns() - t0 < 1_500_000_000 {
        for _ in 0..256 {
            f(iterations);
            iterations += 1;
        }
    }
    Report { label, iterations, cpu_ns: thread_cpu_ns() - t0 }
}

fn main() {
    let iterations: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(20_000);
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let text = TextSystem::bundled_only();
    let cx = Ctx::new(&tokens, &styles, &text).with_art(&Flags);
    let hours: Vec<i32> = (0..64).map(|k| JAN_1936 + 2000 + k).collect();
    let models: Vec<BarsModel> = hours.iter().map(|&h| race(h, 20)).collect();
    let body = Rect::new(12.0, 38.0, 468.0, 590.0);
    let state = BarsState::default();

    let built = measure("view: build a 20-row race model", iterations, |i| {
        std::hint::black_box(race(hours[i % hours.len()], 20));
    });
    let mut delta_bytes = 0usize;
    let mut held = models[0].clone();
    let deltas: Vec<_> = models.windows(2).map(|w| w[0].diff(&w[1])).collect();
    let encoded: Vec<Vec<u8>> = deltas.iter().map(Codec::to_bytes).collect();
    let applied = measure("timeline: decode + apply one hour's delta", iterations, |i| {
        let k = i % encoded.len();
        if k == 0 {
            held = models[0].clone();
        }
        let d = widget_bars::BarsDelta::from_bytes(&encoded[k]).expect("delta");
        held.apply(&d);
        delta_bytes += encoded[k].len();
    });
    let mut scene = Scene::new();
    let mut patch_total = 0usize;
    let mut patch_max = 0usize;
    let mut steps = 0usize;
    let body_cost = measure("body: layout + marks + reconcile + patch", iterations, |i| {
        let k = i % models.len();
        let next = models.get(k + 1);
        let layout = Bars::layout(&models[k], next, &state, body, &cx);
        let mut out = Out::new();
        Bars::marks(&models[k], &layout, &state, &cx, &mut out);
        let (build, _) = out.finish();
        scene.reconcile(build, Fades::NONE);
        let bytes = scene.patch().bytes();
        if k > 0 {
            patch_total += bytes;
            patch_max = patch_max.max(bytes);
            steps += 1;
        }
    });
    let layout_only = measure("body: layout only", iterations, |i| {
        let k = i % models.len();
        std::hint::black_box(Bars::layout(&models[k], models.get(k + 1), &state, body, &cx));
    });
    let layout_marks = measure("body: layout + marks", iterations, |i| {
        let k = i % models.len();
        let layout = Bars::layout(&models[k], models.get(k + 1), &state, body, &cx);
        let mut out = Out::new();
        Bars::marks(&models[k], &layout, &state, &cx, &mut out);
        std::hint::black_box(out.finish());
    });
    let content = frame(Kind::Race, JAN_1936 + 2000, true);
    let mut frame_scene = Scene::new();
    let frame_cost = measure("frame: layout + marks + reconcile + patch", iterations, |_| {
        let fl = wframe::layout(&content, 480.0, 600.0, true, &cx);
        let mut out: Out<()> = Out::new();
        wframe::marks(&content, &fl, None, &cx, &mut out);
        frame_scene.reconcile(out.finish().0, Fades::NONE);
        std::hint::black_box(frame_scene.patch());
    });
    let big = race(JAN_1936 + 2000, 1500);
    let big_next = race(JAN_1936 + 2001, 1500);
    let mut big_scene = Scene::new();
    let big_cost = measure("body: 1,500-row race, visible window only", iterations / 20, |i| {
        let m = if i % 2 == 0 { &big } else { &big_next };
        let layout = Bars::layout(m, None, &state, body, &cx);
        let mut out = Out::new();
        Bars::marks(m, &layout, &state, &cx, &mut out);
        big_scene.reconcile(out.finish().0, Fades::NONE);
        std::hint::black_box(big_scene.patch());
    });
    for r in [&built, &applied, &layout_only, &layout_marks, &body_cost, &frame_cost, &big_cost] {
        r.print();
    }
    println!("patch bytes per hourly step (20-row race): mean {}, max {}", patch_total / steps.max(1), patch_max);
    println!("encoded model delta per hourly step: mean {} bytes; full model {} bytes", delta_bytes / applied.iterations.max(1), models[0].to_bytes().len());
    chart_bench(&cx, &tokens, iterations);
}

const TEN_YEARS: i32 = 24 * 365 * 10;

fn reading(e: usize, h: i32) -> i64 {
    let x = f64::from(h - JAN_1936);
    let s = e as f64 * 1.37;
    (100_000.0 * (1.0 + 0.3 * (x * 0.0011 + s).sin() + 0.1 * (x * 0.013 + s * 2.1).sin()) * (1.0 + x / 90_000.0)).round() as i64
}

fn ten_year_chart(trailing: Option<u32>) -> TimeChartModel {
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

fn chart_deltas(base: &TimeChartModel, n: usize, stride: i32) -> Vec<Vec<u8>> {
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
        m.apply(&d);
        out.push(d.to_bytes());
    }
    out
}

fn chart_bench(cx: &Ctx<'_>, tokens: &Tokens, iterations: usize) {
    let body = Rect::new(12.0, 38.0, 708.0, 420.0);
    let state = ChartState::default();
    for (label, trailing, stride) in [("10 years drawn in, hourly step", None, 1), ("10 years drawn in, top speed (24 h a step)", None, 24), ("14-day window, top speed (24 h a step)", Some(14), 24)] {
        let base = ten_year_chart(trailing);
        let deltas = chart_deltas(&base, 256, stride);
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
        let decode = measure("chart: decode + apply one step's delta", iterations, |_| {
            if k == deltas.len() {
                model = base.clone();
                k = 0;
            }
            model.apply(&TimeChartDelta::from_bytes(&deltas[k]).expect("delta"));
            k += 1;
        });
        let mut model = base.clone();
        let mut scene = Scene::new();
        let mut pose = Pose::new();
        let mut k = 0usize;
        let mut bytes = (0usize, 0usize, 0usize);
        let clock = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0 / 60.0, playing: true, reduced: false, reset: false };
        let full = measure("chart: apply + layout + marks + reconcile + pose + patch", iterations, |_| {
            if k == deltas.len() {
                model = base.clone();
                k = 0;
            }
            model.apply(&TimeChartDelta::from_bytes(&deltas[k]).expect("delta"));
            k += 1;
            let layout = TimeChart::layout(&model, None, &state, body, cx);
            let mut out = Out::new().holding(scene.held());
            TimeChart::marks(&model, &layout, &state, cx, &mut out);
            let (build, picture) = out.finish();
            scene.reconcile(build, Fades::NONE);
            pose.apply(&picture, &clock, tokens, &mut scene);
            let p = scene.patch().bytes();
            if k > 1 {
                bytes = (bytes.0 + p, bytes.1.max(p), bytes.2 + 1);
            }
        });
        let fixed = model.clone();
        let layout_only = measure("chart: layout only", iterations, |_| {
            std::hint::black_box(TimeChart::layout(&fixed, None, &state, body, cx));
        });
        let held = scene.held();
        let marks_only = measure("chart: layout + marks (history kept)", iterations, |_| {
            let layout = TimeChart::layout(&fixed, None, &state, body, cx);
            let mut out = Out::new().holding(held.clone());
            TimeChart::marks(&fixed, &layout, &state, cx, &mut out);
            std::hint::black_box(out.finish());
        });
        let cold = measure("chart: first picture (nothing kept)", iterations / 50, |_| {
            let layout = TimeChart::layout(&fixed, None, &state, body, cx);
            let mut out = Out::new();
            TimeChart::marks(&fixed, &layout, &state, cx, &mut out);
            let mut s = Scene::new();
            s.reconcile(out.finish().0, Fades::NONE);
            std::hint::black_box(s.patch());
        });
        for r in [&decode, &layout_only, &marks_only, &full, &cold] {
            r.print();
        }
        println!("patch bytes per step: mean {}, max {}; scene holds {} marks, {} records", bytes.0 / bytes.2.max(1), bytes.1, scene.mark_count(), scene.record_count());
    }
}
