use app_harness::{Gpu, Look, Offscreen, Shot, golden};
use scene_marks::{
    Area, AreaPaint, ArtId, Build, Color, Corners, Fades, Glass, GlassSource, Hatch, Key, Paint, Point, RampId, Rect,
    RectStyle, Scene, SceneBuilder, Shadow, SlotId, TextMeasure, Transform, Tween,
};
use scene_render::{BackdropSpec, GlassTier, Layer, Placement, RendererOptions};
use scene_style::{ColourRole, GlassSurface, Mode, RampKind, Scale, Theme, Tokens, TypeRole};
use scene_text::TextSystem;
use std::sync::{Mutex, OnceLock};

const SIZE: (u32, u32) = (224, 136);

fn gpu() -> std::sync::MutexGuard<'static, Gpu> {
    static GPU: OnceLock<Mutex<Gpu>> = OnceLock::new();
    GPU.get_or_init(|| Mutex::new(Gpu::new().expect("a GPU adapter for offscreen rendering")))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn tokens(mode: Mode) -> Tokens {
    Tokens::resolve(Theme::built_in(mode), Scale::ONE)
}

fn look(t: &Tokens, tier: GlassTier) -> Look {
    Look {
        backdrop: BackdropSpec::ambient(&t.backdrop(), t.glass_saturation, 8.0),
        tier,
        text_gamma: (scene_render::TEXT_GAMMA[0], scene_render::TEXT_GAMMA[1]),
    }
}

fn sampler(t: &Tokens, text: &TextSystem, value: f32, order: &[u32], slot_y: f32) -> Build {
    let ink = |r: ColourRole| -> Color { t.colour(r).into() };
    let g = t.glass(GlassTier::Full, GlassSurface::Panel);
    let flat = t.glass(GlassTier::Flat, GlassSurface::Panel);
    let mut b = SceneBuilder::new();
    let panel = Rect::new(8.0, 8.0, 216.0, 128.0);
    for (i, s) in g.shadow.iter().enumerate() {
        b.shadow(Key::of(("shadow", i)), panel, g.radius, &Shadow { dx: s.x, dy: s.y, blur: s.blur, spread: s.spread, color: s.colour.into() });
    }
    b.glass(
        Key::of("panel"),
        panel,
        g.radius,
        &Glass { tint: g.tint.into(), flat_tint: flat.tint.into(), highlight: g.highlight.into(), edge: g.edge.into(), edge_width: g.edge_width, source: GlassSource::Backdrop },
    );
    let title = text.shape("Manpower 1,204", &t.type_scale.get(TypeRole::Title), None);
    b.text(Key::of("title"), Point::new(18.0, 28.0), &title, ink(ColourRole::TextPrimary));
    for (k, &i) in order.iter().enumerate() {
        let c: Color = t.series.slot(i as usize).expect("slot").into();
        let y = 38.0 + k as f32 * 14.0;
        b.rect(
            Key::of(("bar", i)),
            Tween::new(Rect::new(18.0, y, 18.0 + 40.0, y + 10.0), Rect::new(18.0, y, 18.0 + 40.0 + value * (i + 1) as f32, y + 10.0)),
            &RectStyle::fill(c).radius(3.0).corners(Corners::ROUND_RIGHT),
        );
    }
    let row = b.slot(Key::of("row"), Transform::translate(0.0, slot_y));
    b.set_slot(row);
    b.rect(Key::of("grad"), Rect::new(120.0, 36.0, 206.0, 48.0), &RectStyle::paint(Paint::Gradient { from: ink(ColourRole::Accent), to: ink(ColourRole::Positive), horizontal: true }).radius(6.0));
    b.set_slot(SlotId::NONE);
    for i in 0..6 {
        let x = 120.0 + i as f32 * 14.0;
        b.rect(Key::of(("heat", i)), Rect::new(x, 54.0, x + 12.0, 66.0), &RectStyle::paint(Paint::Ramp { ramp: RampId(0), t: Tween::new(i as f32 / 5.0, 1.0 - i as f32 / 5.0), alpha: 1.0 }).radius(3.0));
    }
    b.hatch(Key::of("missing"), Rect::new(120.0, 70.0, 206.0, 82.0), &Hatch { pitch: 5.0, width: 1.0, radius: 3.0, line: ink(ColourRole::MissingHatch), ground: ink(ColourRole::MissingFill) });
    let ring: Color = t.series.slot(2).expect("slot").into();
    b.sector(Key::of("sector"), Point::new(40.0, 104.0), (8.0, 16.0), Tween::new((-1.5, 1.0), (-1.5, 2.5)), 1.5, ring);
    let line: Color = t.series.slot(0).expect("slot").into();
    b.area(
        Key::of("area"),
        Area { x0: 70.0, x1: 110.0, top0: 112.0, top1: 92.0, bottom: 120.0 },
        &AreaPaint::Gradient { top: line.with_alpha(0.4), bottom: line.with_alpha(0.0), y_top: 92.0, y_bottom: 120.0 },
    );
    b.line(Key::of("line"), (Point::new(70.0, 112.0), Point::new(110.0, 92.0)), 1.75, line);
    b.art(Key::of("flag"), Rect::new(120.0, 90.0, 140.0, 103.0), ArtId(0), 2.0, Color::hex(0xffffff));
    b.finish()
}

fn flag() -> Vec<u8> {
    (0..26 * 40).flat_map(|i| if (i % 40) < 13 { [40, 90, 200, 255] } else if (i % 40) < 27 { [250, 250, 250, 255] } else { [210, 40, 50, 255] }).collect()
}

fn offscreen(gpu: &Gpu, t: &Tokens, tier: GlassTier) -> Offscreen {
    let mut off = Offscreen::new(gpu, SIZE, RendererOptions::default());
    let l = look(t, tier);
    off.renderer.set_backdrop(l.backdrop);
    off.renderer.set_tier(l.tier);
    off.renderer.set_ramp(RampId(0), t.ramp(RampKind::Sequential));
    off.renderer.set_art(&gpu.queue, ArtId(0), 40, 26, &flag());
    off
}

#[test]
fn the_mark_sampler_matches_its_goldens_in_both_themes_and_both_tiers() {
    let gpu = gpu();
    let text = TextSystem::bundled_only();
    for (mode, name) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
        let t = tokens(mode);
        for (tier, tier_name) in [(GlassTier::Full, "full"), (GlassTier::Flat, "flat")] {
            let mut off = offscreen(&gpu, &t, tier);
            let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), layer: Layer::Page });
            let mut scene = Scene::new();
            scene.reconcile(sampler(&t, &text, 20.0, &[0, 1, 2, 3, 4], 0.0), Fades::NONE);
            scene.set_fraction(0.5);
            off.renderer.apply(id, &scene.patch(), &text);
            golden(&format!("sampler_{name}_{tier_name}"), &off.shot(&gpu));
        }
    }
}

#[test]
fn patching_a_presented_page_draws_exactly_what_a_fresh_page_draws() {
    let gpu = gpu();
    let text = TextSystem::bundled_only();
    let t = tokens(Mode::Dark);
    let placement = Placement { rect: Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), layer: Layer::Page };
    let mut live = offscreen(&gpu, &t, GlassTier::Full);
    let id = live.renderer.add_widget(placement);
    let mut scene = Scene::new();
    scene.reconcile(sampler(&t, &text, 10.0, &[0, 1, 2, 3, 4], 0.0), Fades::NONE);
    live.renderer.apply(id, &scene.patch(), &text);
    let _ = live.shot(&gpu);
    let steps: [(f32, &[u32], f32, f32); 3] = [(30.0, &[4, 3, 2, 1, 0], 6.0, 0.25), (5.0, &[1, 3], 12.0, 1.0), (25.0, &[0, 1, 2, 3, 4, 5, 6], 0.0, 0.75)];
    for (value, order, y, fraction) in steps {
        scene.reconcile(sampler(&t, &text, value, order, y), Fades::NONE);
        scene.set_fraction(fraction);
        live.renderer.apply(id, &scene.patch(), &text);
        let patched = live.shot(&gpu);
        let mut fresh = offscreen(&gpu, &t, GlassTier::Full);
        let fid = fresh.renderer.add_widget(placement);
        let mut s = Scene::new();
        s.reconcile(sampler(&t, &text, value, order, y), Fades::NONE);
        s.set_fraction(fraction);
        fresh.renderer.apply(fid, &s.patch(), &text);
        assert_eq!(patched, fresh.shot(&gpu));
    }
}

#[test]
fn an_overlay_samples_a_live_blur_of_what_is_under_it_and_flat_tier_does_not() {
    let gpu = gpu();
    let text = TextSystem::bundled_only();
    let t = tokens(Mode::Dark);
    let shots: Vec<Shot> = [GlassTier::Full, GlassTier::Flat]
        .into_iter()
        .map(|tier| {
            let mut off = offscreen(&gpu, &t, tier);
            let page = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), layer: Layer::Page });
            let mut s = Scene::new();
            s.reconcile(sampler(&t, &text, 20.0, &[0, 1, 2, 3, 4], 0.0), Fades::NONE);
            off.renderer.apply(page, &s.patch(), &text);
            let o = t.glass(GlassTier::Full, GlassSurface::Overlay);
            let of = t.glass(GlassTier::Flat, GlassSurface::Overlay);
            let mut b = SceneBuilder::new();
            b.glass(
                Key::of("pop"),
                Rect::new(0.0, 0.0, 80.0, 60.0),
                o.radius,
                &Glass { tint: o.tint.into(), flat_tint: of.tint.into(), highlight: o.highlight.into(), edge: o.edge.into(), edge_width: o.edge_width, source: GlassSource::Live },
            );
            let id = off.renderer.add_widget(Placement { rect: Rect::new(10.0, 30.0, 90.0, 90.0), layer: Layer::Overlay });
            let mut o = Scene::new();
            o.reconcile(b.finish(), Fades::NONE);
            off.renderer.apply(id, &o.patch(), &text);
            off.shot(&gpu)
        })
        .collect();
    golden("overlay_live", &shots[0]);
    let inside = |s: &Shot| s.crop(30, 50, 40, 30);
    let spread = |s: &Shot| {
        let px: Vec<i32> = s.rgba.chunks_exact(4).map(|p| i32::from(p[0]) + i32::from(p[1]) + i32::from(p[2])).collect();
        px.iter().max().copied().unwrap_or(0) - px.iter().min().copied().unwrap_or(0)
    };
    assert!(spread(&inside(&shots[1])) < 40, "flat overlay is a near-solid plate");
    assert!(spread(&inside(&shots[0])) > spread(&inside(&shots[1])), "live glass shows the blurred bars under it");
}

fn full() -> Placement {
    Placement { rect: Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), layer: Layer::Page }
}

fn word(text: &TextSystem, s: &str) -> Build {
    let mut b = SceneBuilder::new();
    b.text(Key::of("word"), Point::new(20.0, 40.0), &text.shape(s, &scene_style::TypeStyle { size: 12.0, line_height: 16.0, weight: 400, tracking: 0.0, tabular: false }, None), Color::hex(0x161a21));
    b.finish()
}

#[test]
fn a_widget_holds_atlas_references_for_exactly_the_glyphs_it_draws() {
    let gpu = gpu();
    let text = TextSystem::bundled_only();
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full);
    let id = off.renderer.add_widget(full());
    let mut scene = Scene::new();
    scene.reconcile(word(&text, "AB"), Fades::NONE);
    off.renderer.apply(id, &scene.patch(), &text);
    assert_eq!(off.renderer.atlas_stats().referenced, 2);
    scene.reconcile(SceneBuilder::new().finish(), Fades::NONE);
    off.renderer.apply(id, &scene.patch(), &text);
    assert_eq!(off.renderer.atlas_stats().referenced, 0, "glyphs that left the draw order are still held");

    let one_cell = RendererOptions { glyph_page: 16, glyph_budget: 16 * 16, ..RendererOptions::default() };
    let mut small = Offscreen::new(&gpu, SIZE, one_cell);
    let id = small.renderer.add_widget(full());
    let mut scene = Scene::new();
    scene.reconcile(word(&text, "A"), Fades::NONE);
    small.renderer.apply(id, &scene.patch(), &text);
    scene.reconcile(word(&text, "B"), Fades::NONE);
    small.renderer.apply(id, &scene.patch(), &text);
    let s = small.renderer.atlas_stats();
    assert_eq!((s.refused, s.referenced), (0, 1), "B was refused while A, which it replaces, was still held");
}

#[test]
fn glyph_references_stay_exact_when_a_patch_writes_one_order_position_twice() {
    use scene_marks::{Patch, Run};
    let gpu = gpu();
    let text = TextSystem::bundled_only();
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full);
    let id = off.renderer.add_widget(full());
    let mut scene = Scene::new();
    scene.reconcile(word(&text, "ABC"), Fades::NONE);
    let mut first = scene.patch();
    assert_eq!(first.records.len(), 4, "the blank record and three glyphs");
    assert_ne!(first.records[0].kind, scene_marks::record::kind::GLYPH, "record 0 is the blank");
    first.order_len = Some(2);
    first.order_runs = vec![Run { first: 0, count: 2 }];
    first.order = vec![1, 1];
    off.renderer.apply(id, &first, &text);
    assert_eq!(off.renderer.atlas_stats().referenced, 1);
    let twice = Patch { order_runs: vec![Run { first: 0, count: 1 }, Run { first: 0, count: 1 }], order: vec![2, 3], ..Patch::default() };
    off.renderer.apply(id, &twice, &text);
    assert_eq!(off.renderer.atlas_stats().referenced, 2);
    off.renderer.apply(id, &Patch { order_len: Some(0), ..Patch::default() }, &text);
    assert_eq!(off.renderer.atlas_stats().referenced, 0, "a glyph that was never left in the draw order is still held");

    let mut grown = Offscreen::new(&gpu, SIZE, RendererOptions::default());
    let id = grown.renderer.add_widget(full());
    let mut scene = Scene::new();
    scene.reconcile(word(&text, "ABC"), Fades::NONE);
    let mut unwritten = scene.patch();
    unwritten.order_len = Some(2);
    unwritten.order_runs = vec![Run { first: 1, count: 1 }];
    unwritten.order = vec![3];
    grown.renderer.apply(id, &unwritten, &text);
    assert_eq!(grown.renderer.atlas_stats().referenced, 1, "a grown order position nobody wrote draws record 0, the blank, which holds no glyph");
}

fn paint(c: u32) -> Build {
    let mut b = SceneBuilder::new();
    b.rect(Key::of("fill"), Rect::new(10.0, 10.0, 100.0, 100.0), &RectStyle::fill(Color::hex(c)));
    b.finish()
}

#[test]
fn widgets_paint_in_the_order_they_were_added_whichever_slot_they_reuse() {
    let gpu = gpu();
    let text = TextSystem::bundled_only();
    let t = tokens(Mode::Dark);
    let shoot = |steps: &[(char, u32)]| {
        let mut off = offscreen(&gpu, &t, GlassTier::Full);
        let mut held = Vec::new();
        for &(op, c) in steps {
            match op {
                '+' => {
                    let id = off.renderer.add_widget(full());
                    let mut s = Scene::new();
                    s.reconcile(paint(c), Fades::NONE);
                    off.renderer.apply(id, &s.patch(), &text);
                    held.push((c, id));
                }
                '-' => {
                    let k = held.iter().position(|h| h.0 == c).expect("held");
                    off.renderer.remove_widget(held.remove(k).1);
                }
                _ => off.renderer.raise(held.iter().find(|h| h.0 == c).expect("held").1),
            }
        }
        off.shot(&gpu)
    };
    let (a, b, c) = (0xd23c3c, 0x3cd25a, 0x3c5ad2);
    assert!(shoot(&[('+', a), ('+', b), ('-', a), ('+', c)]) == shoot(&[('+', b), ('+', c)]), "a widget added into a reused slot painted under an older one");
    assert!(shoot(&[('+', b), ('+', c), ('^', b)]) == shoot(&[('+', c), ('+', b)]), "a raised widget did not paint on top");
}

fn hand_patch(record: scene_marks::record::Record, clips: Vec<Rect>) -> scene_marks::Patch {
    use scene_marks::{Run, WidgetState, record::SlotRecord};
    scene_marks::Patch {
        pool_len: Some(1),
        record_runs: vec![Run { first: 0, count: 1 }],
        records: vec![record],
        order_len: Some(1),
        order_runs: vec![Run { first: 0, count: 1 }],
        order: vec![0],
        slot_len: Some(1),
        slot_runs: vec![Run { first: 0, count: 1 }],
        slots: vec![SlotRecord::IDENTITY],
        clips: Some(clips),
        widget: Some(WidgetState { fraction: 1.0, opacity: 1.0 }),
    }
}

#[test]
fn an_order_that_grows_without_being_written_draws_the_blank_record_there() {
    use scene_marks::record::{Record, SlotRecord, kind};
    use scene_marks::{Patch, Run, WidgetState};
    let gpu = gpu();
    let text = TextSystem::bundled_only();
    let t = tokens(Mode::Dark);
    let square = |x: f32, c: u32| Record { a: [x, 10.0, x + 60.0, 70.0], kind: kind::RECT, color: Color::hex(c).0, ..Record::default() };
    let both = |order: Vec<u32>| Patch {
        pool_len: Some(3),
        record_runs: vec![Run { first: 0, count: 3 }],
        records: vec![Record::default(), square(10.0, 0xd23c3c), square(90.0, 0x3c6cd2)],
        order_len: Some(order.len() as u32),
        order_runs: vec![Run { first: 0, count: order.len() as u32 }],
        order,
        slot_len: Some(1),
        slot_runs: vec![Run { first: 0, count: 1 }],
        slots: vec![SlotRecord::IDENTITY],
        clips: Some(Vec::new()),
        widget: Some(WidgetState { fraction: 1.0, opacity: 1.0 }),
    };
    let mut off = offscreen(&gpu, &t, GlassTier::Full);
    let id = off.renderer.add_widget(full());
    off.renderer.apply(id, &both(vec![1, 2]), &text);
    let _ = off.shot(&gpu);
    off.renderer.apply(id, &Patch { order_len: Some(1), ..Patch::default() }, &text);
    let _ = off.shot(&gpu);
    off.renderer.apply(id, &Patch { order_len: Some(2), ..Patch::default() }, &text);
    let grown = off.shot(&gpu);
    let mut fresh = offscreen(&gpu, &t, GlassTier::Full);
    let id = fresh.renderer.add_widget(full());
    fresh.renderer.apply(id, &both(vec![1, 0]), &text);
    assert!(grown == fresh.shot(&gpu), "a grown order position nobody wrote still draws what was there before");
}

fn empty_page(gpu: &Gpu, t: &Tokens) -> Shot {
    let mut off = offscreen(gpu, t, GlassTier::Full);
    off.renderer.add_widget(full());
    off.shot(gpu)
}

#[test]
fn a_record_whose_clip_is_past_the_widget_clips_draws_nothing() {
    use scene_marks::record::{Record, kind};
    let gpu = gpu();
    let text = TextSystem::bundled_only();
    let t = tokens(Mode::Dark);
    let red = Record { a: [10.0, 10.0, 100.0, 100.0], kind: kind::RECT, color: Color::hex(0xd23c3c).0, clip: 2, ..Record::default() };
    let mut off = offscreen(&gpu, &t, GlassTier::Full);
    let id = off.renderer.add_widget(full());
    let whole = Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32);
    off.renderer.apply(id, &hand_patch(red, vec![whole, Rect::new(1.0, 1.0, 200.0, 120.0)]), &text);
    let _ = off.shot(&gpu);
    off.renderer.apply(id, &scene_marks::Patch { clips: Some(vec![whole]), ..scene_marks::Patch::default() }, &text);
    assert!(off.shot(&gpu) == empty_page(&gpu, &t), "a clip index past the widget's clips drew under a stale clip");
}

#[test]
fn the_flat_tier_bakes_no_blur_until_the_full_tier_needs_it() {
    let gpu = gpu();
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Flat);
    off.renderer.add_widget(full());
    let _ = off.shot(&gpu);
    let sharp = u64::from(SIZE.0 / 2) * u64::from(SIZE.1 / 2) * 4;
    assert_eq!(off.renderer.memory().backdrop, sharp);
    off.renderer.set_tier(GlassTier::Full);
    let _ = off.shot(&gpu);
    assert!(off.renderer.memory().backdrop > sharp);
}
