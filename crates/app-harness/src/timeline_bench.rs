use app_harness::family_page::{JAN_1936, NAMES, TAGS};
use scene_marks::{Fades, Rect, Scene};
use widget_core::model::{Codec, Model, Paint, Valid};
use widget_core::{Art, Body, Ctx, Family, Out, Panel, Text, TextValue};
use widget_timeline::{Timeline, TimelineBuilder, TimelineDelta, TimelineModel, TimelineState};

use super::{Bench, note};

const DAY: i32 = 24;
const YEAR: i32 = 24 * 365;

fn text(s: &str) -> TextValue {
    TextValue::Known(Text::new(s).expect("text"))
}

fn lanes(hour: i32, n: usize, closed_upto: Option<usize>) -> Valid<TimelineModel> {
    let mut b = TimelineBuilder::new(hour, JAN_1936);
    for i in 0..n {
        let e = i % NAMES.len();
        let key = format!("L{i:04}");
        b.lane(&key, text(&format!("{} {i}", NAMES[e]))).flag(Art::new(format!("flag:{e}"), TAGS[e]));
        let offset = i32::try_from(i % 97).unwrap_or(0) * DAY;
        for k in 0..3 {
            let start = JAN_1936 + offset + k * 200 * DAY;
            b.run(&key, &format!("r{k}"), start, Some(start + 150 * DAY)).label(text(&format!("Stage {k}"))).paint(Paint::Series(u8::try_from(e).unwrap_or(0)));
        }
        let start = JAN_1936 + offset + 600 * DAY;
        if let Some(upto) = closed_upto.filter(|&u| i < u) {
            let at = hour - i32::try_from(upto - i).unwrap_or(0);
            b.run(&key, "open", start, Some(at)).paint(Paint::Series(u8::try_from(e).unwrap_or(0)));
            b.run(&key, "next", at + 1, None).paint(Paint::Series(u8::try_from(e).unwrap_or(0)));
        } else {
            b.run(&key, "open", start, None).paint(Paint::Series(u8::try_from(e).unwrap_or(0)));
        }
    }
    b.build().expect("bench timelines build")
}

pub fn run(bench: &Bench<'_>, seconds: f64, cx: &Ctx<'_>) {
    let h0 = JAN_1936 + 2 * YEAR + 100 * DAY;
    let size = (640.0, 600.0);
    let subject = widget_core::body::Subject { subject: "wars".into(), things: "lanes".into(), loading_label: None, pinned: false };
    let content = widget_core::FrameContent { title: "Wars".into(), ..widget_core::FrameContent::default() };
    let recycling = |label: &'static str, pair: [Valid<TimelineModel>; 2]| {
        let mut panel: Panel<Timeline> = Panel::new(content.clone(), subject.clone(), size);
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
    };
    let cycling = |label: &'static str, models: Vec<Valid<TimelineModel>>| {
        let mut panel: Panel<Timeline> = Panel::new(content.clone(), subject.clone(), size);
        panel.set_body(Body::Picture);
        let mut patch = scene_marks::Patch::default();
        let n = models.len();
        let mut pool: Vec<Option<Valid<TimelineModel>>> = models.into_iter().map(Some).collect();
        let mut last = n - 1;
        bench.measure(label, seconds, |i, c| {
            let k = i as usize % n;
            let m = pool[k].take().expect("a cycled model");
            panel.set_model(m, None);
            panel.rebuild(cx, Fades::NONE);
            panel.patch_into(&mut patch);
            note(c, panel.scene(), &patch);
            if let Some(m) = panel.recycle() {
                pool[last] = Some(m);
            }
            last = k;
        })
    };
    let models: Vec<Valid<TimelineModel>> = (0..64).map(|k| lanes(h0 + k, 20, None)).collect();
    let body = Rect::new(12.0, 38.0, 628.0, 590.0);
    let state = TimelineState::default();
    let mut reports = vec![bench.measure("timeline: build a 20-lane model", seconds, |i, _| {
        std::hint::black_box(lanes(h0 + (i % 64) as i32, 20, None));
    })];
    let encoded: Vec<Vec<u8>> = models.windows(2).map(|w| w[0].diff(&w[1]).to_bytes()).collect();
    let mut held = models[0].clone();
    reports.push(bench.measure("timeline: decode + apply one hour's delta", seconds, |i, _| {
        let k = i as usize % encoded.len();
        if k == 0 {
            held = models[0].clone();
        }
        let d = TimelineDelta::from_bytes(&encoded[k]).expect("delta");
        held.apply(&d).expect("delta applies");
    }));
    let mut scene = Scene::new();
    reports.push(bench.measure("timeline: 20 lanes, full rebuild", seconds, |i, c| {
        let k = i as usize % models.len();
        let layout = Timeline::layout(&models[k], models.get(k + 1).map(|m| &**m), &state, body, cx);
        let mut out = Out::new();
        Timeline::marks(&models[k], &layout, &state, cx, &mut out);
        scene.reconcile(out.finish().0, Fades::NONE);
        let p = scene.patch();
        note(c, &scene, &p);
    }));
    reports.push(recycling("timeline: 20 lanes, hourly step (panel)", [lanes(h0, 20, None), lanes(h0 + 1, 20, None)]));
    reports.push(recycling("timeline: 20 lanes, nothing changed (panel)", [lanes(h0, 20, None), lanes(h0, 20, None)]));
    reports.push(recycling("timeline: 1,500 lanes, hourly step (panel)", [lanes(h0, 1500, None), lanes(h0 + 1, 1500, None)]));
    reports.push(cycling("timeline: 20 lanes, a run closes and one starts each hour (panel)", (0..64).map(|k| lanes(h0 + i32::try_from(k).unwrap_or(0) + 1, 20, Some(k % 20 + 1))).collect()));
    reports.push(cycling("timeline: 1,500 lanes, a run closes and one starts each hour (panel)", (0..64).map(|k| lanes(h0 + i32::try_from(k).unwrap_or(0) + 1, 1500, Some(k + 1))).collect()));
    reports.push(recycling("timeline: 1,500 lanes, nothing changed (panel)", [lanes(h0, 1500, None), lanes(h0, 1500, None)]));
    println!("-- timeline --");
    for r in &reports {
        r.print();
    }
    println!("encoded timeline delta per hourly step (20 lanes): mean {} bytes; full model {} bytes", encoded.iter().map(Vec::len).sum::<usize>() / encoded.len(), models[0].to_bytes().len());
}
