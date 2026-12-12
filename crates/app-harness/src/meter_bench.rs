use app_harness::family_page::{JAN_1936, NAMES, TAGS};
use scene_marks::{Fades, Rect, Scene};
use widget_core::model::{Codec, Model, Valid};
use widget_core::{Art, Body, Ctx, Family, Fixed, Format, NumberFormat, Out, Panel, Percent, Value};
use widget_card::meter::{MeterBuilder, MeterDelta, MeterModel, MeterState, Meters, Who};

use super::{Bench, note};

fn meters(hour: i32, n: usize, set: Option<(usize, i64)>) -> Valid<MeterModel> {
    let mut b = MeterBuilder::new(hour, "Within Level", Format::Number(NumberFormat::new(0).percent(Percent::Fraction)));
    b.ends();
    for i in 0..n {
        let e = i % NAMES.len();
        let v = match set {
            Some((at, v)) if at == i => v,
            _ => (i as i64 * 37 + i64::from(hour) * 13).rem_euclid(1000),
        };
        let who = Who::named(&format!("{} {i}", NAMES[e])).art(Art::new(format!("flag:{e}"), TAGS[e]));
        b.meter(&format!("M{i:04}"), who, Value::known(Fixed::new(i128::from(v), 3).unwrap_or(Fixed::ZERO)), Value::known(Fixed::integer(1))).threshold(Value::known(Fixed::new(500, 3).unwrap_or(Fixed::ZERO)), None);
    }
    b.build().expect("bench meters build")
}

pub fn run(bench: &Bench<'_>, seconds: f64, cx: &Ctx<'_>) {
    let h0 = JAN_1936 + 2000;
    let size = (480.0, 600.0);
    let subject = widget_core::body::Subject { subject: "subjects".into(), things: "meters".into(), loading_label: None, pinned: false };
    let content = widget_core::FrameContent { title: "Autonomy".into(), ..widget_core::FrameContent::default() };
    let recycling = |label: &'static str, pair: [Valid<MeterModel>; 2]| {
        let mut panel: Panel<Meters> = Panel::new(content.clone(), subject.clone(), size);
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
    let models: Vec<Valid<MeterModel>> = (0..64).map(|k| meters(h0 + k, 12, None)).collect();
    let body = Rect::new(12.0, 38.0, 468.0, 590.0);
    let state = MeterState::default();
    let mut reports = vec![bench.measure("meters: build a 12-row model", seconds, |i, _| {
        std::hint::black_box(meters(h0 + (i % 64) as i32, 12, None));
    })];
    let encoded: Vec<Vec<u8>> = models.windows(2).map(|w| w[0].diff(&w[1]).to_bytes()).collect();
    let mut held = models[0].clone();
    reports.push(bench.measure("meters: decode + apply one hour's delta", seconds, |i, _| {
        let k = i as usize % encoded.len();
        if k == 0 {
            held = models[0].clone();
        }
        let d = MeterDelta::from_bytes(&encoded[k]).expect("delta");
        held.apply(&d).expect("delta applies");
    }));
    let mut scene = Scene::new();
    reports.push(bench.measure("meters: 12 rows, full rebuild", seconds, |i, c| {
        let k = i as usize % models.len();
        let layout = Meters::layout(&models[k], models.get(k + 1).map(|m| &**m), &state, body, cx);
        let mut out = Out::new();
        Meters::marks(&models[k], &layout, &state, cx, &mut out);
        scene.reconcile(out.finish().0, Fades::NONE);
        let p = scene.patch();
        note(c, &scene, &p);
    }));
    reports.push(recycling("meters: 12 rows, hourly step (panel)", [meters(h0, 12, None), meters(h0 + 1, 12, None)]));
    reports.push(recycling("meters: 12 rows, one value changed (panel)", [meters(h0, 12, Some((5, 101))), meters(h0, 12, Some((5, 102)))]));
    reports.push(recycling("meters: 12 rows, nothing changed (panel)", [meters(h0, 12, None), meters(h0, 12, None)]));
    reports.push(recycling("meters: 1,500 rows, hourly step (panel)", [meters(h0, 1500, None), meters(h0 + 1, 1500, None)]));
    reports.push(recycling("meters: 1,500 rows, nothing changed (panel)", [meters(h0, 1500, None), meters(h0, 1500, None)]));
    println!("-- meters --");
    for r in &reports {
        r.print();
    }
    println!("encoded meter delta per hourly step (12 rows): mean {} bytes; full model {} bytes", encoded.iter().map(Vec::len).sum::<usize>() / encoded.len(), models[0].to_bytes().len());
}
