use app_harness::{FORMAT, Gpu, Look, Offscreen, Shot, golden};
use scene_marks::{
    Area, AreaPaint, ArtId, Build, Color, Corners, Fades, Glass, GlassSource, GradientStyle, Hatch, Key, LensGlass, LensId, Paint, Point, RampId, Rect,
    RectStyle, Scene, SceneBuilder, Shadow, SlotId, TextMeasure, Through, Transform, Tween,
};
use scene_render::{ArtError, BackdropSpec, Buffer, GlassTier, Layer, OptionsError, PatchError, Placement, QueueWrites, RenderError, Renderer, RendererOptions, Target};
use scene_style::{ColourRole, GlassSurface, Mode, RampKind, Scale, Theme, Tokens, TypeRole};
use scene_text::TextSystem;
use std::sync::{Arc, Mutex, OnceLock};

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

const LIVE_BLUR: f32 = 4.0;

fn look(t: &Tokens, tier: GlassTier) -> Look {
    Look {
        backdrop: BackdropSpec::ambient(&t.backdrop(), t.glass_saturation),
        tier,
        text_gamma: (scene_render::TEXT_GAMMA[0], scene_render::TEXT_GAMMA[1]),
        glass: t.lens,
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
        &Glass { tint: g.tint.into(), flat_tint: flat.tint.into(), highlight: g.highlight.into(), edge: g.edge.into(), edge_width: g.edge_width, blur: g.blur, source: GlassSource::Backdrop },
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
    b.gradient(Key::of("grad"), Rect::new(120.0, 36.0, 206.0, 48.0), &GradientStyle::new(ink(ColourRole::Accent), ink(ColourRole::Positive), true).radius(6.0));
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

fn dress(off: &mut Offscreen, t: &Tokens, tier: GlassTier) {
    let l = look(t, tier);
    off.renderer.set_backdrop(l.backdrop);
    off.renderer.set_tier(l.tier);
    off.renderer.set_ramp(RampId(0), t.ramp(RampKind::Sequential));
}

fn offscreen(gpu: &Gpu, t: &Tokens, tier: GlassTier, text: &Arc<TextSystem>) -> Offscreen {
    let mut off = Offscreen::new(gpu, SIZE, RendererOptions::default(), text.clone());
    dress(&mut off, t, tier);
    off.renderer.set_art(&gpu.queue, ArtId(0), "flag", 40, 26, &flag()).expect("the flag uploads");
    off
}

fn the_mark_sampler_matches_its_goldens_in_both_themes_and_both_tiers() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let mut off = offscreen(&gpu, &tokens(Mode::Dark), GlassTier::Full, &text);
    for (mode, name) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
        let t = tokens(mode);
        for (tier, tier_name) in [(GlassTier::Full, "full"), (GlassTier::Flat, "flat")] {
            dress(&mut off, &t, tier);
            let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), layer: Layer::Page }).expect("a widget handle");
            let mut scene = Scene::new();
            scene.reconcile(sampler(&t, &text, 20.0, &[0, 1, 2, 3, 4], 0.0), Fades::NONE);
            scene.set_fraction(0.5);
            off.renderer.apply(id, &scene.patch()).expect("the patch applies");
            golden(&format!("sampler_{name}_{tier_name}"), &off.shot(&gpu));
            off.renderer.remove_widget(id).expect("a live handle");
        }
    }
}

fn patching_a_presented_page_draws_exactly_what_a_fresh_page_draws() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let placement = Placement { rect: Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), layer: Layer::Page };
    let mut live = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = live.renderer.add_widget(placement).expect("a widget handle");
    let mut scene = Scene::new();
    scene.reconcile(sampler(&t, &text, 10.0, &[0, 1, 2, 3, 4], 0.0), Fades::NONE);
    live.renderer.apply(id, &scene.patch()).expect("the patch applies");
    let _ = live.shot(&gpu);
    let mut fresh = offscreen(&gpu, &t, GlassTier::Full, &text);
    let steps: [(f32, &[u32], f32, f32); 3] = [(30.0, &[4, 3, 2, 1, 0], 6.0, 0.25), (5.0, &[1, 3], 12.0, 1.0), (25.0, &[0, 1, 2, 3, 4, 5, 6], 0.0, 0.75)];
    for (value, order, y, fraction) in steps {
        scene.reconcile(sampler(&t, &text, value, order, y), Fades::NONE);
        scene.set_fraction(fraction);
        live.renderer.apply(id, &scene.patch()).expect("the patch applies");
        let patched = live.shot(&gpu);
        let fid = fresh.renderer.add_widget(placement).expect("a widget handle");
        let mut s = Scene::new();
        s.reconcile(sampler(&t, &text, value, order, y), Fades::NONE);
        s.set_fraction(fraction);
        fresh.renderer.apply(fid, &s.patch()).expect("the patch applies");
        assert_eq!(patched, fresh.shot(&gpu));
        fresh.renderer.remove_widget(fid).expect("a live handle");
    }
}

fn an_overlay_samples_a_live_blur_of_what_is_under_it_and_flat_tier_does_not() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let page = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), layer: Layer::Page }).expect("a widget handle");
    let mut s = Scene::new();
    s.reconcile(sampler(&t, &text, 20.0, &[0, 1, 2, 3, 4], 0.0), Fades::NONE);
    off.renderer.apply(page, &s.patch()).expect("the patch applies");
    let o = t.glass(GlassTier::Full, GlassSurface::Overlay);
    let of = t.glass(GlassTier::Flat, GlassSurface::Overlay);
    let mut b = SceneBuilder::new();
    b.glass(
        Key::of("pop"),
        Rect::new(0.0, 0.0, 80.0, 60.0),
        o.radius,
        &Glass { tint: o.tint.into(), flat_tint: of.tint.into(), highlight: o.highlight.into(), edge: o.edge.into(), edge_width: o.edge_width, blur: LIVE_BLUR, source: GlassSource::Live },
    );
    let id = off.renderer.add_widget(Placement { rect: Rect::new(10.0, 30.0, 90.0, 90.0), layer: Layer::Overlay }).expect("a widget handle");
    let mut o = Scene::new();
    o.reconcile(b.finish(), Fades::NONE);
    off.renderer.apply(id, &o.patch()).expect("the patch applies");
    let shots: Vec<Shot> = [GlassTier::Full, GlassTier::Flat]
        .into_iter()
        .map(|tier| {
            off.renderer.set_tier(tier);
            off.shot(&gpu)
        })
        .collect();
    golden("overlay_live", &shots[0]);
    let inside = |s: &Shot| s.crop(30, 50, 40, 30).expect("the crop is inside the picture");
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
    b.text(Key::of("word"), Point::new(20.0, 40.0), &text.shape(s, &scene_style::TypeStyle { size: 12.0, line_height: 16.0, weight: 400, tracking: 0.0, tabular: false, family: scene_style::TypeFamily::Interface }, None), Color::hex(0x161a21));
    b.finish()
}

fn a_widget_holds_atlas_references_for_exactly_the_glyphs_it_draws() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    let mut scene = Scene::new();
    scene.reconcile(word(&text, "AB"), Fades::NONE);
    off.renderer.apply(id, &scene.patch()).expect("the patch applies");
    assert_eq!(off.renderer.atlas_stats().referenced, 2);
    scene.reconcile(SceneBuilder::new().finish(), Fades::NONE);
    off.renderer.apply(id, &scene.patch()).expect("the patch applies");
    assert_eq!(off.renderer.atlas_stats().referenced, 0, "glyphs that left the draw order are still held");

    let one_cell = RendererOptions { glyph_page: 16, glyph_budget: 16 * 16, ..RendererOptions::default() };
    let mut small = Offscreen::new(&gpu, SIZE, one_cell, text.clone());
    let id = small.renderer.add_widget(full()).expect("a widget handle");
    let mut scene = Scene::new();
    scene.reconcile(word(&text, "A"), Fades::NONE);
    small.renderer.apply(id, &scene.patch()).expect("the patch applies");
    scene.reconcile(word(&text, "B"), Fades::NONE);
    small.renderer.apply(id, &scene.patch()).expect("the patch applies");
    let s = small.renderer.atlas_stats();
    assert_eq!((s.refused, s.referenced), (0, 1), "B was refused while A, which it replaces, was still held");
}

fn glyph_references_stay_exact_when_a_patch_writes_one_order_position_twice() {
    use scene_marks::{Patch, Run};
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    let mut scene = Scene::new();
    scene.reconcile(word(&text, "ABC"), Fades::NONE);
    let mut first = scene.patch();
    assert_eq!(first.records.len(), 4, "the blank record and three glyphs");
    assert_ne!(first.records[0].kind, scene_marks::record::kind::GLYPH, "record 0 is the blank");
    first.order_len = Some(2);
    first.order_runs = vec![Run { first: 0, count: 2 }];
    first.order = vec![1, 1];
    off.renderer.apply(id, &first).expect("the patch applies");
    assert_eq!(off.renderer.atlas_stats().referenced, 1);
    let twice = Patch { order_runs: vec![Run { first: 0, count: 1 }, Run { first: 0, count: 1 }], order: vec![2, 3], ..Patch::default() };
    off.renderer.apply(id, &twice).expect("the patch applies");
    assert_eq!(off.renderer.atlas_stats().referenced, 2);
    off.renderer.apply(id, &Patch { order_len: Some(0), ..Patch::default() }).expect("the patch applies");
    assert_eq!(off.renderer.atlas_stats().referenced, 0, "a glyph that was never left in the draw order is still held");

    let mut grown = Offscreen::new(&gpu, SIZE, RendererOptions::default(), text.clone());
    let id = grown.renderer.add_widget(full()).expect("a widget handle");
    let mut scene = Scene::new();
    scene.reconcile(word(&text, "ABC"), Fades::NONE);
    let mut unwritten = scene.patch();
    unwritten.order_len = Some(2);
    unwritten.order_runs = vec![Run { first: 1, count: 1 }];
    unwritten.order = vec![3];
    grown.renderer.apply(id, &unwritten).expect("the patch applies");
    assert_eq!(grown.renderer.atlas_stats().referenced, 1, "a grown order position nobody wrote draws record 0, the blank, which holds no glyph");
}

fn paint(c: u32) -> Build {
    let mut b = SceneBuilder::new();
    b.rect(Key::of("fill"), Rect::new(10.0, 10.0, 100.0, 100.0), &RectStyle::fill(Color::hex(c)));
    b.finish()
}

fn widgets_paint_in_the_order_they_were_added_whichever_slot_they_reuse() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let mut shoot = |steps: &[(char, u32)]| {
        let mut held = Vec::new();
        for &(op, c) in steps {
            match op {
                '+' => {
                    let id = off.renderer.add_widget(full()).expect("a widget handle");
                    let mut s = Scene::new();
                    s.reconcile(paint(c), Fades::NONE);
                    off.renderer.apply(id, &s.patch()).expect("the patch applies");
                    held.push((c, id));
                }
                '-' => {
                    let k = held.iter().position(|h| h.0 == c).expect("held");
                    off.renderer.remove_widget(held.remove(k).1).expect("a live handle");
                }
                _ => off.renderer.raise(held.iter().find(|h| h.0 == c).expect("held").1).expect("a live handle"),
            }
        }
        let shot = off.shot(&gpu);
        for (_, id) in held {
            off.renderer.remove_widget(id).expect("a live handle");
        }
        shot
    };
    let (a, b, c) = (0xd23c3c, 0x3cd25a, 0x3c5ad2);
    assert!(shoot(&[('+', a), ('+', b), ('-', a), ('+', c)]) == shoot(&[('+', b), ('+', c)]), "a widget added into a reused slot painted under an older one");
    assert!(shoot(&[('+', b), ('+', c), ('^', b)]) == shoot(&[('+', c), ('+', b)]), "a raised widget did not paint on top");
}

fn hand_patch(record: scene_marks::record::Record, clips: Vec<Rect>) -> scene_marks::Patch {
    use scene_marks::{Run, WidgetState, record::SlotRecord};
    scene_marks::Patch {
        pool_len: Some(2),
        record_runs: vec![Run { first: 0, count: 2 }],
        records: vec![scene_marks::record::Record::default(), record],
        order_len: Some(1),
        order_runs: vec![Run { first: 0, count: 1 }],
        order: vec![1],
        slot_len: Some(1),
        slot_runs: vec![Run { first: 0, count: 1 }],
        slots: vec![SlotRecord::IDENTITY],
        clips: Some(clips),
        widget: Some(WidgetState { fraction: 1.0, opacity: 1.0 }),
    }
}

fn an_order_that_grows_without_being_written_draws_the_blank_record_there() {
    use scene_marks::record::{Record, SlotRecord, kind};
    use scene_marks::{Patch, Run, WidgetState};
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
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
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    off.renderer.apply(id, &both(vec![1, 2])).expect("the patch applies");
    let _ = off.shot(&gpu);
    off.renderer.apply(id, &Patch { order_len: Some(1), ..Patch::default() }).expect("the patch applies");
    let _ = off.shot(&gpu);
    off.renderer.apply(id, &Patch { order_len: Some(2), ..Patch::default() }).expect("the patch applies");
    let grown = off.shot(&gpu);
    let mut fresh = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = fresh.renderer.add_widget(full()).expect("a widget handle");
    fresh.renderer.apply(id, &both(vec![1, 0])).expect("the patch applies");
    assert!(grown == fresh.shot(&gpu), "a grown order position nobody wrote still draws what was there before");
}

fn empty_page(gpu: &Gpu, t: &Tokens) -> Shot {
    let mut off = offscreen(gpu, t, GlassTier::Full, &Arc::new(TextSystem::bundled_only()));
    off.renderer.add_widget(full()).expect("a widget handle");
    off.shot(gpu)
}

fn a_dashed_line_leaves_its_gaps_unpainted_and_its_phase_moves_them() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let empty = off.shot(&gpu);
    let mut shoot = |dash: Option<((f32, f32), f32)>| {
        let mut b = SceneBuilder::new();
        let ends = (Point::new(20.0, 60.0), Point::new(200.0, 60.0));
        match dash {
            Some((pattern, phase)) => b.dashed(Key::of("line"), ends, 4.0, Color::hex(0xd23c3c), pattern, phase),
            None => b.line(Key::of("line"), ends, 4.0, Color::hex(0xd23c3c)),
        }
        let id = off.renderer.add_widget(full()).expect("a widget handle");
        let mut s = Scene::new();
        s.reconcile(b.finish(), Fades::NONE);
        off.renderer.apply(id, &s.patch()).expect("the patch applies");
        let shot = off.shot(&gpu);
        off.renderer.remove_widget(id).expect("a live handle");
        shot
    };
    let at = |shot: &Shot, x: usize| {
        let i = (60 * shot.width as usize + x) * 4;
        shot.rgba[i..i + 4].to_vec()
    };
    let (solid, dashed, moved) = (shoot(None), shoot(Some(((6.0, 4.0), 0.0))), shoot(Some(((6.0, 4.0), 5.0))));
    assert!(at(&solid, 22) != at(&empty, 22) && at(&solid, 27) != at(&empty, 27), "a solid line paints every pixel along it");
    assert!(at(&dashed, 22) != at(&empty, 22), "a dash paints its on length");
    assert_eq!(at(&dashed, 27), at(&empty, 27), "and leaves its gap unpainted");
    assert!(at(&moved, 27) != at(&empty, 27) && at(&moved, 22) == at(&empty, 22), "the phase moves the pattern along the line");
}

fn a_translucent_polyline_draws_each_joint_once_in_the_ink_of_its_runs() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let corners = [Point::new(20.0, 60.0), Point::new(100.0, 60.0), Point::new(100.0, 100.0), Point::new(180.0, 100.0)];
    let mut b = SceneBuilder::new();
    b.join(Key::of("line"));
    for (i, ends) in corners.windows(2).enumerate() {
        b.line(Key::of(("line", i)), (ends[0], ends[1]), 4.0, Color::rgba(210, 60, 60, 90));
    }
    b.end_join();
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    let mut s = Scene::new();
    s.reconcile(b.finish(), Fades::NONE);
    off.renderer.apply(id, &s.patch()).expect("the patch applies");
    let shot = off.shot(&gpu);
    let at = |x: usize, y: usize| {
        let i = (y * shot.width as usize + x) * 4;
        shot.rgba[i..i + 4].to_vec()
    };
    let near = |a: Vec<u8>, b: Vec<u8>| a.iter().zip(&b).all(|(a, b)| a.abs_diff(*b) <= 3);
    assert!(near(at(100, 60), at(60, 60)), "a step's first corner is drawn once, as dark as the run before it (the backdrop's glow moves a pixel a level or two): {:?} {:?}", at(100, 60), at(60, 60));
    assert!(near(at(100, 100), at(140, 100)), "and so is its second: {:?} {:?}", at(100, 100), at(140, 100));
    assert!(near(at(100, 80), at(60, 60)), "the upright between them is the same ink: {:?} {:?}", at(100, 80), at(60, 60));
}

fn a_record_whose_clip_is_past_the_widget_clips_draws_nothing() {
    use scene_marks::record::{Record, kind};
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let red = Record { a: [10.0, 10.0, 100.0, 100.0], kind: kind::RECT, color: Color::hex(0xd23c3c).0, clip: 2, ..Record::default() };
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    let whole = Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32);
    off.renderer.apply(id, &hand_patch(red, vec![whole, Rect::new(1.0, 1.0, 200.0, 120.0)])).expect("the patch applies");
    assert!(off.shot(&gpu) != empty_page(&gpu, &t), "the red rectangle is visible under its clip");
    off.renderer.apply(id, &scene_marks::Patch { clips: Some(vec![whole]), ..scene_marks::Patch::default() }).expect("the patch applies");
    assert!(off.shot(&gpu) == empty_page(&gpu, &t), "a clip index past the widget's clips drew under a stale clip");
}

fn a_waving_slot_dims_by_the_renderer_clock_with_no_patch_and_two_renderers_agree_at_the_same_clock() {
    use scene_marks::record::{Record, SlotRecord};
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let halo = Record { slot: 1, ..hand::square(10.0, Color::hex(0xf0f0f0)) };
    let drawn = |slot: SlotRecord| hand::whole(vec![Record::default(), halo], vec![1], vec![SlotRecord::IDENTITY, slot]);
    let waving = SlotRecord { wave: [0.0, 2.0], ..SlotRecord::IDENTITY };
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let empty = off.shot(&gpu);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    off.renderer.apply(id, &drawn(SlotRecord::IDENTITY)).expect("the patch applies");
    let still = off.shot(&gpu);
    off.renderer.apply(id, &drawn(waving)).expect("the patch applies");
    assert!(off.renderer.waving(), "the renderer knows a slot waves, so its host keeps drawing frames");
    assert!(off.shot(&gpu) == still, "a renderer whose clock was never set draws a wave at its high, the picture of a still slot");
    off.renderer.set_clock(2.0);
    assert!(off.shot(&gpu) == still, "a whole period on it is back at its high");
    off.renderer.set_clock(0.5);
    let quarter = off.shot(&gpu);
    assert!(quarter != still, "a quarter period on it has dimmed");
    {
        let mut second = offscreen(&gpu, &t, GlassTier::Full, &text);
        let id2 = second.renderer.add_widget(full()).expect("a widget handle");
        second.renderer.apply(id2, &drawn(waving)).expect("the patch applies");
        second.renderer.set_clock(0.5);
        assert!(quarter == second.shot(&gpu), "two renderers at the same clock value draw the same pixels");
    }
    off.renderer.set_clock(1.0);
    let low = off.shot(&gpu).compare(&empty, 1).expect("the same size");
    assert!(low.max <= 1, "half a period on, with no patch applied, a wave down to nothing draws nothing: {low:?}");
    off.renderer.set_clock(2.0);
    assert!(off.shot(&gpu) == still, "and the clock alone brings it back");
    off.renderer.apply(id, &scene_marks::Patch { slot_runs: vec![scene_marks::Run { first: 1, count: 1 }], slots: vec![SlotRecord::IDENTITY], ..scene_marks::Patch::default() }).expect("the patch applies");
    assert!(!off.renderer.waving(), "a slot written still no longer waves");
}

fn a_tinted_slot_draws_its_marks_in_their_colour_plus_the_tint() {
    use scene_marks::record::{Record, SlotRecord};
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let mut shoot = |colour: u32, slot: SlotRecord| {
        let square = Record { slot: 1, ..hand::square(10.0, Color::hex(colour)) };
        let id = off.renderer.add_widget(full()).expect("a widget handle");
        off.renderer.apply(id, &hand::whole(vec![Record::default(), square], vec![1], vec![SlotRecord::IDENTITY, slot])).expect("the patch applies");
        let shot = off.shot(&gpu);
        off.renderer.remove_widget(id).expect("a live handle");
        shot
    };
    let tinted = shoot(0x40_40_40, SlotRecord { tint: [0.25, 0.0, -0.25], ..SlotRecord::IDENTITY });
    let own = shoot(0x80_40_00, SlotRecord::IDENTITY);
    let diff = tinted.compare(&own, 1).expect("the same size");
    assert!(diff.max <= 1, "a grey square tinted towards red draws as the red-brown it is tinted to: {diff:?}");
    assert!(tinted != shoot(0x40_40_40, SlotRecord::IDENTITY), "and not in its own colour");
}

fn a_turning_arc_turns_by_the_renderer_clock_with_no_patch_and_keeps_its_host_drawing_while_shown() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let ink: Color = t.colour(ColourRole::TextPrimary).into();
    let arc = |turn: f32| {
        let mut b = SceneBuilder::new();
        b.turning_arc(Key::of("spinner"), Point::new(60.0, 60.0), (16.0, 22.0), std::f32::consts::PI, turn, ink);
        b.finish()
    };
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    let mut scene = Scene::new();
    scene.reconcile(arc(2.0), Fades::NONE);
    off.renderer.apply(id, &scene.patch()).expect("the patch applies");
    assert!(off.renderer.waving(), "the renderer knows a mark turns, so its host keeps drawing frames");
    off.renderer.set_clock(0.0);
    let start = off.shot(&gpu);
    off.renderer.set_clock(0.5);
    let quarter = off.shot(&gpu);
    assert!(quarter != start, "a quarter turn on, with no patch applied, the arc has turned");
    off.renderer.set_clock(1.0);
    let half = off.shot(&gpu);
    assert!(half != start && half != quarter, "and goes on turning");
    off.renderer.set_clock(2.0);
    assert!(off.shot(&gpu) == start, "a whole turn on it is back where it began");
    scene.reconcile(arc(0.0), Fades::NONE);
    off.renderer.apply(id, &scene.patch()).expect("the patch applies");
    assert!(!off.renderer.waving(), "an arc written still no longer turns");
    scene.reconcile(arc(2.0), Fades::NONE);
    off.renderer.apply(id, &scene.patch()).expect("the patch applies");
    scene.reconcile(SceneBuilder::new().finish(), Fades::NONE);
    off.renderer.apply(id, &scene.patch()).expect("the patch applies");
    assert!(!off.renderer.waving(), "an arc no longer drawn no longer keeps the host drawing");
}

fn the_flat_tier_bakes_no_blur_until_the_full_tier_needs_it() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let sharp = u64::from(SIZE.0 / 2) * u64::from(SIZE.1 / 2) * 4;
    let mut bare = offscreen(&gpu, &t, GlassTier::Full, &text);
    bare.renderer.add_widget(full()).expect("a widget handle");
    let _ = bare.shot(&gpu);
    assert_eq!(bare.renderer.memory().gpu.backdrop, sharp, "a page with no glass on it baked a blur");
    let mut off = offscreen(&gpu, &t, GlassTier::Flat, &text);
    add_build(&mut off, Layer::Page, sampler(&t, &text, 20.0, &[0, 1, 2], 0.0));
    let _ = off.shot(&gpu);
    assert_eq!(off.renderer.memory().gpu.backdrop, sharp);
    off.renderer.set_tier(GlassTier::Full);
    let _ = off.shot(&gpu);
    assert!(off.renderer.memory().gpu.backdrop > sharp);
}

mod hand {
    use scene_marks::record::{Record, SlotRecord, kind};
    use scene_marks::{Color, Patch, Run, WidgetState};

    pub fn square(x: f32, c: Color) -> Record {
        Record { a: [x, 10.0, x + 50.0, 60.0], kind: kind::RECT, color: c.0, ..Record::default() }
    }

    pub fn whole(records: Vec<Record>, order: Vec<u32>, slots: Vec<SlotRecord>) -> Patch {
        Patch {
            pool_len: Some(records.len() as u32),
            record_runs: vec![Run { first: 0, count: records.len() as u32 }],
            records,
            order_len: Some(order.len() as u32),
            order_runs: vec![Run { first: 0, count: order.len() as u32 }],
            order,
            slot_len: Some(slots.len() as u32),
            slot_runs: vec![Run { first: 0, count: slots.len() as u32 }],
            slots,
            clips: Some(Vec::new()),
            widget: Some(WidgetState { fraction: 1.0, opacity: 1.0 }),
        }
    }

    pub fn moved(x: f32, y: f32, opacity: f32) -> SlotRecord {
        SlotRecord { translate: [x, y], opacity, ..SlotRecord::IDENTITY }
    }
}

fn right_half() -> Placement {
    Placement { rect: Rect::new(100.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), layer: Layer::Page }
}

fn refused(e: PatchError) -> Result<(), RenderError> {
    Err(RenderError::Patch(e))
}

fn a_patch_naming_another_widgets_record_or_slot_is_refused_and_changes_nothing() {
    use scene_marks::record::{Record, SlotRecord};
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let red = Color::hex(0xd23c3c).with_alpha(0.5);
    let b_patch = hand::whole(vec![Record::default(), hand::square(10.0, red)], vec![1], vec![hand::moved(20.0, 40.0, 0.5)]);
    let only_b = {
        let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
        off.renderer.add_widget(full()).expect("a widget handle");
        let b = off.renderer.add_widget(right_half()).expect("a widget handle");
        off.renderer.apply(b, &b_patch).expect("the patch applies");
        off.shot(&gpu)
    };
    let into_b = hand::whole(vec![Record::default(); 2], vec![65], vec![SlotRecord::IDENTITY]);
    let through_b = hand::whole(vec![Record::default(), Record { slot: 64, ..hand::square(10.0, Color::hex(0x3cd25a)) }], vec![1], vec![SlotRecord::IDENTITY]);
    let cases = [
        ("order 65", into_b, PatchError::OrderEntryOutsidePool { position: 0, entry: 65, pool: 2 }),
        ("slot 64", through_b, PatchError::SlotOutsideSlots { record: 1, slot: 64, slots: 1 }),
    ];
    for (name, a_patch, why) in cases {
        let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
        let a = off.renderer.add_widget(full()).expect("a widget handle");
        let b = off.renderer.add_widget(right_half()).expect("a widget handle");
        off.renderer.apply(b, &b_patch).expect("the patch applies");
        assert_eq!(off.renderer.apply(a, &a_patch), refused(why), "{name}");
        assert!(off.shot(&gpu) == only_b, "{name}: widget A drew widget B's data");
    }
}

fn a_run_outside_its_length_or_with_the_wrong_payload_is_refused_instead_of_panicking() {
    use scene_marks::record::Record;
    use scene_marks::{Patch, Run};
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    let short = Patch { pool_len: Some(1), order_len: Some(1), order_runs: vec![Run { first: 0, count: 1 }], ..Patch::default() };
    assert_eq!(off.renderer.apply(id, &short), refused(PatchError::PayloadLength { buffer: Buffer::Order, runs: 1, payload: 0 }));
    let outside = Patch { pool_len: Some(1), record_runs: vec![Run { first: 1, count: 1 }], records: vec![Record::default()], ..Patch::default() };
    assert_eq!(off.renderer.apply(id, &outside), refused(PatchError::RunOutsideLength { buffer: Buffer::Records, first: 1, count: 1, len: 1 }));
    let wraps = Patch { slot_len: Some(1), slot_runs: vec![Run { first: u32::MAX, count: 2 }], ..Patch::default() };
    assert_eq!(off.renderer.apply(id, &wraps), refused(PatchError::RunOutsideLength { buffer: Buffer::Slots, first: u32::MAX, count: 2, len: 1 }));
    assert!(off.shot(&gpu) == empty_page(&gpu, &t));
}

fn an_order_entry_that_survives_a_pool_shrink_is_refused() {
    use scene_marks::record::{Record, SlotRecord};
    use scene_marks::{Patch, Run};
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let glyph = |s: &str| {
        let mut scene = Scene::new();
        scene.reconcile(word(&text, s), Fades::NONE);
        scene.patch().records[1]
    };
    let (a, b) = (glyph("A"), glyph("B"));
    let fresh = {
        let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
        let id = off.renderer.add_widget(full()).expect("a widget handle");
        off.renderer.apply(id, &hand::whole(vec![Record::default(), b], vec![1], vec![SlotRecord::IDENTITY])).expect("the patch applies");
        off.shot(&gpu)
    };
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    off.renderer.apply(id, &hand::whole(vec![Record::default(), a], vec![1], vec![SlotRecord::IDENTITY])).expect("the patch applies");
    let shrink = Patch { pool_len: Some(1), ..Patch::default() };
    assert_eq!(off.renderer.apply(id, &shrink), refused(PatchError::OrderEntryOutsidePool { position: 0, entry: 1, pool: 1 }));
    off.renderer.apply(id, &Patch { pool_len: Some(2), record_runs: vec![Run { first: 1, count: 1 }], records: vec![b], ..Patch::default() }).expect("the patch applies");
    assert!(off.shot(&gpu) == fresh, "the order names B but B was never acquired");
}

fn every_length_that_grows_uploads_the_grown_range() {
    use scene_marks::record::{Record, SlotRecord};
    use scene_marks::{Patch, Run};
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let red = Color::hex(0xd23c3c);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    off.renderer.apply(id, &hand::whole(vec![Record::default(), hand::square(10.0, red)], vec![1], vec![SlotRecord::IDENTITY])).expect("the patch applies");
    let _ = off.shot(&gpu);
    off.renderer.apply(id, &Patch { pool_len: Some(1), order_len: Some(0), ..Patch::default() }).expect("the patch applies");
    off.renderer.apply(id, &Patch { pool_len: Some(2), order_len: Some(1), order_runs: vec![Run { first: 0, count: 1 }], order: vec![1], ..Patch::default() }).expect("the patch applies");
    let records_ok = off.shot(&gpu) == empty_page(&gpu, &t);

    let on_slot = Record { slot: 1, ..hand::square(10.0, red) };
    let fresh = {
        let mut f = offscreen(&gpu, &t, GlassTier::Full, &text);
        let id = f.renderer.add_widget(full()).expect("a widget handle");
        f.renderer.apply(id, &hand::whole(vec![Record::default(), on_slot], vec![1], vec![SlotRecord::IDENTITY, SlotRecord::IDENTITY])).expect("the patch applies");
        f.shot(&gpu)
    };
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    off.renderer.apply(id, &hand::whole(vec![Record::default(), on_slot], vec![1], vec![SlotRecord::IDENTITY, hand::moved(60.0, 40.0, 1.0)])).expect("the patch applies");
    let _ = off.shot(&gpu);
    off.renderer.apply(id, &Patch { slot_len: Some(1), record_runs: vec![Run { first: 1, count: 1 }], records: vec![hand::square(10.0, red)], ..Patch::default() }).expect("the patch applies");
    off.renderer.apply(id, &Patch { slot_len: Some(2), record_runs: vec![Run { first: 1, count: 1 }], records: vec![on_slot], ..Patch::default() }).expect("the patch applies");
    let slots_ok = off.shot(&gpu) == fresh;
    assert!(records_ok && slots_ok, "a regrown range still holds what the GPU held before: records {records_ok}, slots {slots_ok}");
}

fn a_patch_may_not_write_record_zero_as_anything_but_the_blank() {
    use scene_marks::record::SlotRecord;
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    let red_blank = hand::whole(vec![hand::square(10.0, Color::hex(0xd23c3c))], vec![0], vec![SlotRecord::IDENTITY]);
    assert_eq!(off.renderer.apply(id, &red_blank), refused(PatchError::BlankRecordWritten));
    assert!(off.shot(&gpu) == empty_page(&gpu, &t), "record 0 drew");
}

fn a_reference_nothing_installed_is_refused() {
    use scene_marks::record::{Record, SlotRecord, flag, kind};
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    let heat = Record { flags: flag::RAMP, color: 7 | (255 << 24), ..hand::square(10.0, Color::TRANSPARENT) };
    let flag_art = Record { kind: kind::ART, color: Color::hex(0xffffff).0, color2: 3, ..hand::square(10.0, Color::TRANSPARENT) };
    let glyph = Record { kind: kind::GLYPH, color: Color::hex(0xffffff).0, color2: 0x8000_0000, ..Record::default() };
    let cases = [
        (heat, PatchError::UnknownRamp { record: 1, ramp: 7 }),
        (flag_art, PatchError::UnknownArt { record: 1, art: 3 }),
        (glyph, PatchError::UnknownGlyph { record: 1, glyph: 0x8000_0000 }),
    ];
    for (record, why) in cases {
        assert_eq!(off.renderer.apply(id, &hand::whole(vec![Record::default(), record], vec![1], vec![SlotRecord::IDENTITY])), refused(why));
    }
    assert!(off.shot(&gpu) == empty_page(&gpu, &t), "a heat cell with no ramp drew a plausible fill");
}

fn a_late_call_with_a_removed_widgets_handle_is_refused_and_leaves_the_widget_in_its_slot_alone() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let shot_of = |late: bool| {
        let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
        let a = off.renderer.add_widget(full()).expect("a widget handle");
        off.renderer.remove_widget(a).expect("a live handle");
        let b = off.renderer.add_widget(full()).expect("a widget handle");
        let mut s = Scene::new();
        s.reconcile(paint(0xd23c3c), Fades::NONE);
        off.renderer.apply(b, &s.patch()).expect("the patch applies");
        if late {
            let mut g = Scene::new();
            g.reconcile(paint(0x3cd25a), Fades::NONE);
            let stale = Err(RenderError::StaleWidget(a));
            assert_eq!(off.renderer.apply(a, &g.patch()), stale);
            assert_eq!(off.renderer.set_placement(a, right_half()), stale);
            assert_eq!(off.renderer.raise(a), stale);
            assert_eq!(off.renderer.remove_widget(a), stale);
        }
        off.shot(&gpu)
    };
    assert!(shot_of(true) == shot_of(false), "a stale handle changed the widget that took its slot");
}

fn a_widget_index_past_sixteen_bits_is_refused() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let first = off.renderer.add_widget(full()).expect("a widget handle");
    off.renderer.apply(first, &Scene::new().patch()).expect("the patch applies");
    for _ in 1..scene_render::MAX_WIDGETS {
        off.renderer.add_widget(right_half()).expect("a widget handle");
    }
    assert_eq!(off.renderer.add_widget(right_half()), Err(RenderError::TooManyWidgets { limit: 65_536 }));
}

fn an_unknown_glyph_id_is_refused_and_caches_no_blank_for_the_id_assigned_later() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let other = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let _ = text.shape("A", &scene_style::TypeStyle { size: 12.0, line_height: 16.0, weight: 400, tracking: 0.0, tabular: false, family: scene_style::TypeFamily::Interface }, None);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let early = off.renderer.add_widget(full()).expect("a widget handle");
    let mut s = Scene::new();
    s.reconcile(word(&other, "ABCD"), Fades::NONE);
    assert!(matches!(off.renderer.apply(early, &s.patch()), Err(RenderError::Patch(PatchError::UnknownGlyph { record: 1, .. }))));
    off.renderer.remove_widget(early).expect("a live handle");
    let later = off.renderer.add_widget(full()).expect("a widget handle");
    let mut s = Scene::new();
    s.reconcile(word(&text, "ABCD"), Fades::NONE);
    off.renderer.apply(later, &s.patch()).expect("the patch applies");
    let shot = off.shot(&gpu);
    let mut fresh = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = fresh.renderer.add_widget(full()).expect("a widget handle");
    let mut s = Scene::new();
    s.reconcile(word(&text, "ABCD"), Fades::NONE);
    fresh.renderer.apply(id, &s.patch()).expect("the patch applies");
    assert!(shot == fresh.shot(&gpu), "a glyph id applied before its text system assigned it stays blank");
}

fn a_refused_glyph_is_placed_when_a_release_makes_room() {
    use scene_marks::{Patch, Run};
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let one_cell = RendererOptions { glyph_page: 16, glyph_budget: 16 * 16, ..RendererOptions::default() };
    let mut off = Offscreen::new(&gpu, SIZE, one_cell, text.clone());
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    let mut scene = Scene::new();
    scene.reconcile(word(&text, "AB"), Fades::NONE);
    off.renderer.apply(id, &scene.patch()).expect("the patch applies");
    let s = off.renderer.atlas_stats();
    assert_eq!((s.referenced, s.refused), (1, 1));
    off.renderer.apply(id, &Patch { order_len: Some(1), order_runs: vec![Run { first: 0, count: 1 }], order: vec![2], ..Patch::default() }).expect("the patch applies");
    assert_eq!(off.renderer.atlas_stats().referenced, 1, "B was not placed when the release of A made room");
    off.renderer.apply(id, &Patch { order_len: Some(0), ..Patch::default() }).expect("the patch applies");
    assert_eq!(off.renderer.atlas_stats().referenced, 0, "the reference to B was counted twice");
    off.renderer.apply(id, &Patch { order_len: Some(1), order_runs: vec![Run { first: 0, count: 1 }], order: vec![1], ..Patch::default() }).expect("the patch applies");
    assert_eq!(off.renderer.atlas_stats().referenced, 1, "A could not evict B once nothing drew it");
}

fn art_is_validated_before_it_is_placed_and_a_same_size_replacement_reuses_its_entry() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let small = RendererOptions { art_page: 16, art_budget: 16 * 16 * 4, ..RendererOptions::default() };
    let mut off = Offscreen::new(&gpu, SIZE, small, text);
    let q = &gpu.queue;
    assert_eq!(off.renderer.set_art(q, ArtId(0), "a", 0, 1, &[]), Err(ArtError::EmptyImage { width: 0, height: 1 }));
    assert_eq!(off.renderer.set_art(q, ArtId(0), "a", 1, 1, &[1, 2]), Err(ArtError::PixelBytes { expected: 4, got: 2 }));
    assert_eq!(off.renderer.set_art(q, ArtId(0), "a", 15, 15, &[0; 900]), Err(ArtError::LargerThanPage { width: 15, height: 15, page: 16 }));
    assert_eq!(off.renderer.set_art(q, ArtId(0), "a", 1, 1, &[1, 2, 3, 255]), Ok(()));
    assert_eq!(off.renderer.set_art(q, ArtId(0), "a", 1, 1, &[4, 5, 6, 255]), Ok(()), "replacing an image with one of the same size exhausted the atlas");
    assert_eq!(off.renderer.set_art(q, ArtId(1), "b", 14, 14, &[4; 784]), Err(ArtError::AtlasFull));
}

fn every_queue_write_is_counted_and_a_frame_with_nothing_new_makes_none() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    let mut scene = Scene::new();
    scene.reconcile(sampler(&t, &text, 20.0, &[0, 1, 2], 0.0), Fades::NONE);
    off.renderer.apply(id, &scene.patch()).expect("the patch applies");
    let _ = off.shot(&gpu);
    let _ = off.renderer.take_queue_writes();
    let _ = off.shot(&gpu);
    assert_eq!(off.renderer.take_queue_writes(), QueueWrites::default(), "a frame with nothing new wrote to the queue");
    off.renderer.set_text_gamma(1.3, 1.0);
    let _ = off.shot(&gpu);
    assert_eq!(off.renderer.take_queue_writes(), QueueWrites { calls: 1, bytes: 32 }, "the new text gamma is one uniform write");
    let m = off.renderer.memory();
    assert_eq!((m.gpu.ramps, m.gpu.uniforms), (256 * 17 * 16, 32));
    assert!(m.gpu.widget_table > 0 && m.gpu.art_table > 0 && m.cpu.mirrors > 0 && m.cpu.shadows > 0, "{m:?}");
}

fn overlay(glass: bool, t: &Tokens) -> Build {
    let mut b = SceneBuilder::new();
    if glass {
        let o = t.glass(GlassTier::Full, GlassSurface::Overlay);
        let f = t.glass(GlassTier::Flat, GlassSurface::Overlay);
        let g = Glass { tint: o.tint.into(), flat_tint: f.tint.into(), highlight: o.highlight.into(), edge: o.edge.into(), edge_width: o.edge_width, blur: LIVE_BLUR, source: GlassSource::Live };
        b.glass(Key::of("pop"), Rect::new(0.0, 0.0, 80.0, 60.0), o.radius, &g);
    } else {
        b.rect(Key::of("pop"), Rect::new(0.0, 0.0, 80.0, 60.0), &RectStyle::fill(Color::hex(0x2a2f3a)));
    }
    b.finish()
}

fn only_live_glass_captures_and_an_unchanged_frame_reuses_its_blur() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let per_frame = |glass: bool| {
        let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
        let page = off.renderer.add_widget(full()).expect("a widget handle");
        let mut s = Scene::new();
        s.reconcile(sampler(&t, &text, 20.0, &[0, 1, 2], 0.0), Fades::NONE);
        off.renderer.apply(page, &s.patch()).expect("the patch applies");
        let pop = off.renderer.add_widget(Placement { rect: Rect::new(10.0, 30.0, 90.0, 90.0), layer: Layer::Overlay }).expect("a widget handle");
        let mut o = Scene::new();
        o.reconcile(overlay(glass, &t), Fades::NONE);
        off.renderer.apply(pop, &o.patch()).expect("the patch applies");
        let _ = off.shot(&gpu);
        let _ = off.shot(&gpu);
        let a = off.renderer.blur_stats().live;
        let _ = off.shot(&gpu);
        let b = off.renderer.blur_stats().live;
        (b.passes - a.passes, b.allocations - a.allocations)
    };
    assert_eq!(per_frame(false), (0, 0), "an overlay without live glass ran the live blur");
    assert_eq!(per_frame(true), (0, 0), "an unchanged frame blurred or allocated again");
}

fn a_refused_glyph_draws_a_missing_glyph_mark_until_it_is_placed() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let one_cell = RendererOptions { glyph_page: 16, glyph_budget: 16 * 16, ..RendererOptions::default() };
    let draw = |s: &str| {
        let mut off = Offscreen::new(&gpu, SIZE, one_cell, text.clone());
        let id = off.renderer.add_widget(full()).expect("a widget handle");
        let mut scene = Scene::new();
        scene.reconcile(word(&text, s), Fades::NONE);
        off.renderer.apply(id, &scene.patch()).expect("the patch applies");
        off.shot(&gpu)
    };
    assert!(draw("12") != draw("1"), "a refused 2 drew nothing, so 12 reads 1");
}

fn a_sprite_edge_never_samples_its_neighbour_in_the_atlas() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let opts = RendererOptions { art_page: 64, art_budget: 64 * 64 * 4, ..RendererOptions::default() };
    let solid = |c: [u8; 4]| -> Vec<u8> { (0..16 * 16).flat_map(|_| c).collect() };
    let draw = |neighbour: [u8; 4]| {
        let mut off = Offscreen::new(&gpu, SIZE, opts, text.clone());
        off.renderer.set_art(&gpu.queue, ArtId(0), "red", 16, 16, &solid([255, 0, 0, 255])).expect("red uploads");
        off.renderer.set_art(&gpu.queue, ArtId(1), "neighbour", 16, 16, &solid(neighbour)).expect("the neighbour uploads");
        let id = off.renderer.add_widget(full()).expect("a widget handle");
        let mut b = SceneBuilder::new();
        b.art(Key::of("sprite"), Rect::new(10.2, 10.0, 12.2, 26.0), ArtId(0), 0.0, Color::hex(0xffffff));
        let mut scene = Scene::new();
        scene.reconcile(b.finish(), Fades::NONE);
        off.renderer.apply(id, &scene.patch()).expect("the patch applies");
        off.shot(&gpu)
    };
    assert!(draw([0, 255, 0, 255]) == draw([255, 0, 0, 255]), "the sprite's edge sampled its green neighbour");
}

fn a_patch_shaped_by_another_text_system_is_refused() {
    let gpu = gpu();
    let bound = Arc::new(TextSystem::bundled_only());
    let other = Arc::new(TextSystem::bundled_only());
    let body = scene_style::TypeStyle { size: 12.0, line_height: 16.0, weight: 400, tracking: 0.0, tabular: false, family: scene_style::TypeFamily::Interface };
    let a = bound.shape("A", &body, None).glyphs[0].id;
    let b = other.shape("B", &body, None).glyphs[0].id;
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &bound);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    let mut scene = Scene::new();
    scene.reconcile(word(&other, "B"), Fades::NONE);
    let applied = off.renderer.apply(id, &scene.patch());
    assert!(applied.is_err(), "a B shaped elsewhere (glyph {b:?}) was accepted by a renderer whose glyph {a:?} is A");
}

fn a_hatch_composites_at_authored_alpha_then_takes_the_widget_opacity_once() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let mut off = Offscreen::new(&gpu, SIZE, RendererOptions::default(), text);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    let mut b = SceneBuilder::new();
    b.hatch(Key::of("hatch"), Rect::new(10.0, 10.0, 110.0, 110.0), &Hatch { pitch: 12.0, width: 9.0, radius: 0.0, line: Color::hex(0xff0000), ground: Color::hex(0x0000ff) });
    let mut scene = Scene::new();
    scene.reconcile(b.finish(), Fades::NONE);
    let mut patch = scene.patch();
    patch.widget = Some(scene_marks::WidgetState { fraction: 1.0, opacity: 0.5 });
    off.renderer.apply(id, &patch).expect("the patch applies");
    let shot = off.shot(&gpu);
    let px: Vec<&[u8]> = shot.rgba.chunks_exact(4).collect();
    assert!(px.iter().any(|p| p[0] > 100), "the stripe is visible");
    assert!(!px.iter().any(|p| p[0] > 100 && p[2] > 30), "a covered stripe let its ground show through");
}

fn what_a_patch_requires_beyond_the_binding_limit_is_refused_by_name_and_what_fits_draws() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    let big = |n: u32| scene_marks::Patch { pool_len: Some(n), ..scene_marks::Patch::default() };
    off.renderer.apply(id, &big(900_000)).expect("900,000 records fit the binding limit");
    let _ = off.shot(&gpu);
    let dl = gpu.device.limits();
    let limit = u64::from(dl.max_storage_buffer_binding_size).min(dl.max_buffer_size);
    let n = (limit / 64 + 1) as u32;
    let want = refused(PatchError::BeyondDevice { buffer: Buffer::Records, required: u64::from(n) * 64, limit });
    assert_eq!(off.renderer.apply(id, &big(n)), want, "a pool past the device's binding limit was accepted");
    let _ = off.shot(&gpu);
}

fn renderer_options_are_checked_against_the_device() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let dl = gpu.device.limits();
    let many = RendererOptions { glyph_page: 128, ..RendererOptions::default() };
    let mut off = Offscreen::new(&gpu, SIZE, many, text.clone());
    let _ = off.shot(&gpu);
    assert_eq!(off.renderer.memory().gpu.glyph_atlas, 128 * 128 * u64::from(dl.max_texture_array_layers).min(512));
    let one = RendererOptions { glyph_page: 64, glyph_budget: 64 * 64, ..RendererOptions::default() };
    let off = Offscreen::new(&gpu, SIZE, one, text.clone());
    assert_eq!(off.renderer.memory().gpu.glyph_atlas, 64 * 64, "a one-page budget allocated more than one page");
    let max = dl.max_texture_dimension_2d.min(u32::from(u16::MAX));
    let zero = RendererOptions { glyph_page: 0, ..RendererOptions::default() };
    assert_eq!(Renderer::new(&gpu.device, FORMAT, zero, text.clone()).err(), Some(OptionsError::GlyphPage { page: 0, max }));
    let tiny_art = RendererOptions { art_page: 2, ..RendererOptions::default() };
    assert_eq!(Renderer::new(&gpu.device, FORMAT, tiny_art, text).err(), Some(OptionsError::ArtPage { page: 2, min: 3, max }));
}

fn art_dimensions_are_checked_before_their_size_is_computed() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let mut off = Offscreen::new(&gpu, SIZE, RendererOptions::default(), text);
    assert!(matches!(off.renderer.set_art(&gpu.queue, ArtId(0), "huge", 1 << 31, 1 << 31, &[]), Err(ArtError::LargerThanPage { .. })));
    assert!(matches!(off.renderer.set_art(&gpu.queue, ArtId(u32::MAX), "far", 1, 1, &[1; 4]), Err(ArtError::IdBeyondTable { .. })));
}

fn a_size_changing_art_replacement_reclaims_its_old_space_and_a_failed_one_keeps_the_old_image() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let small = RendererOptions { art_page: 16, art_budget: 16 * 16 * 4, ..RendererOptions::default() };
    let mut off = Offscreen::new(&gpu, SIZE, small, text);
    let q = &gpu.queue;
    off.renderer.set_art(q, ArtId(0), "a", 4, 4, &[9; 64]).expect("4 by 4 fits beside the placeholder");
    off.renderer.set_art(q, ArtId(1), "b", 12, 4, &[9; 192]).expect("12 by 4 fits below");
    assert_eq!(off.renderer.set_art(q, ArtId(0), "a", 4, 6, &[9; 96]), Ok(()), "the replaced image's space was stranded");
    assert_eq!(off.renderer.set_art(q, ArtId(0), "a", 14, 14, &[9; 784]), Err(ArtError::AtlasFull));
    assert!(!off.renderer.art_is_placeholder(ArtId(0)), "a failed replacement dropped the image it was replacing");
}

fn a_failed_art_upload_names_a_placeholder_that_patches_may_use() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let small = RendererOptions { art_page: 16, art_budget: 16 * 16 * 4, ..RendererOptions::default() };
    let mut off = Offscreen::new(&gpu, SIZE, small, text);
    let l = look(&t, GlassTier::Full);
    off.renderer.set_backdrop(l.backdrop);
    off.renderer.set_art(&gpu.queue, ArtId(6), "flag:ARV", 1, 1, &[200; 4]).expect("one pixel fits");
    assert_eq!(off.renderer.set_art(&gpu.queue, ArtId(7), "flag:KES", 14, 14, &[200; 784]), Err(ArtError::AtlasFull));
    assert!(off.renderer.art_is_placeholder(ArtId(7)));
    assert_eq!(off.renderer.art_name(ArtId(7)), Some("flag:KES"));
    let blank = empty_page(&gpu, &t);
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    let mut b = SceneBuilder::new();
    b.art(Key::of("flag"), Rect::new(10.0, 10.0, 60.0, 40.0), ArtId(7), 0.0, Color::hex(0xffffff));
    let mut scene = Scene::new();
    scene.reconcile(b.finish(), Fades::NONE);
    assert_eq!(off.renderer.apply(id, &scene.patch()), Ok(()), "a patch naming art whose upload failed was refused");
    assert!(off.shot(&gpu) != blank, "the placeholder drew nothing");
}

fn a_handle_from_another_renderer_is_refused() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let mut first = Offscreen::new(&gpu, SIZE, RendererOptions::default(), text.clone());
    let mut second = Offscreen::new(&gpu, SIZE, RendererOptions::default(), text);
    let mine = first.renderer.add_widget(full()).expect("a widget handle");
    let theirs = second.renderer.add_widget(full()).expect("a widget handle");
    assert_eq!(second.renderer.remove_widget(mine), Err(RenderError::ForeignWidget(mine)), "the first renderer's handle removed the second's widget");
    assert_eq!(second.renderer.remove_widget(theirs), Ok(()));
}

fn live_glass(t: &Tokens, source: GlassSource, slot_opacity: f32, clip: Option<Rect>) -> Build {
    let o = t.glass(GlassTier::Full, GlassSurface::Overlay);
    let f = t.glass(GlassTier::Flat, GlassSurface::Overlay);
    let g = Glass { tint: o.tint.into(), flat_tint: f.tint.into(), highlight: o.highlight.into(), edge: o.edge.into(), edge_width: o.edge_width, blur: LIVE_BLUR, source };
    let mut b = SceneBuilder::new();
    let slot = b.slot(Key::of("slot"), Transform { opacity: slot_opacity, ..Transform::IDENTITY });
    b.set_slot(slot);
    if let Some(c) = clip {
        let c = b.clip(c);
        b.set_clip(c);
    }
    b.glass(Key::of("pop"), Rect::new(0.0, 0.0, 80.0, 60.0), o.radius, &g);
    b.finish()
}

fn a_widget_fade_multiplies_its_scene_opacity_and_outlasts_the_scene_s_patches() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let mut shoot = |opacity: f32, fade: f32, repatched: bool| {
        let id = off.renderer.add_widget(full()).expect("a widget handle");
        let mut s = Scene::new();
        s.reconcile(paint(0xd23c3c), Fades::NONE);
        let mut p = s.patch();
        p.widget = Some(scene_marks::WidgetState { fraction: 1.0, opacity });
        off.renderer.apply(id, &p).expect("the patch applies");
        off.renderer.set_fade(id, fade).expect("a live handle");
        if repatched {
            s.reconcile(paint(0xd23c3c), Fades::NONE);
            let mut p = s.patch();
            p.widget = Some(scene_marks::WidgetState { fraction: 1.0, opacity });
            off.renderer.apply(id, &p).expect("the patch applies");
        }
        let shot = off.shot(&gpu);
        off.renderer.remove_widget(id).expect("a live handle");
        shot
    };
    let half = shoot(0.5, 1.0, false);
    assert!(shoot(1.0, 1.0, false) != half, "half opacity drew like full");
    assert!(shoot(1.0, 0.5, false) == half, "a half fade drew unlike half the scene's own opacity");
    assert!(shoot(1.0, 0.5, true) == half, "the scene's next patch undid the fade");
    assert!(shoot(1.0, 0.0, false) == shoot(0.0, 1.0, false), "a widget faded out still drew");
}

fn a_widget_clip_hides_what_lies_outside_it_on_every_layer_until_it_is_cleared() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let empty = off.shot(&gpu);
    let at = |shot: &Shot, x: usize, y: usize| {
        let i = (y * shot.width as usize + x) * 4;
        shot.rgba[i..i + 4].to_vec()
    };
    for layer in [Layer::Page, Layer::Overlay] {
        let id = off.renderer.add_widget(Placement { layer, ..full() }).expect("a widget handle");
        let mut s = Scene::new();
        s.reconcile(paint(0xd23c3c), Fades::NONE);
        off.renderer.apply(id, &s.patch()).expect("the patch applies");
        off.renderer.set_clip(id, Some(Rect::new(0.0, 40.0, SIZE.0 as f32, 60.0))).expect("a live handle");
        let clipped = off.shot(&gpu);
        assert!(at(&clipped, 50, 50) != at(&empty, 50, 50), "{layer:?}: the widget still draws inside its clip");
        assert_eq!(at(&clipped, 50, 30), at(&empty, 50, 30), "{layer:?}: the widget drew above its clip");
        assert_eq!(at(&clipped, 50, 70), at(&empty, 50, 70), "{layer:?}: the widget drew below its clip");
        off.renderer.set_clip(id, None).expect("a live handle");
        let whole = off.shot(&gpu);
        assert!(at(&whole, 50, 30) != at(&empty, 50, 30) && at(&whole, 50, 70) != at(&empty, 50, 70), "{layer:?}: clearing the clip left part of the widget hidden");
        off.renderer.remove_widget(id).expect("a live handle");
    }
}

fn culled_live_glass_asks_for_no_capture() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let page = off.renderer.add_widget(full()).expect("a widget handle");
    let mut s = Scene::new();
    s.reconcile(sampler(&t, &text, 20.0, &[0, 1, 2], 0.0), Fades::NONE);
    off.renderer.apply(page, &s.patch()).expect("the patch applies");
    let mut passes = |build: Build, opacity: f32| {
        let pop = off.renderer.add_widget(Placement { rect: Rect::new(10.0, 30.0, 90.0, 90.0), layer: Layer::Overlay }).expect("a widget handle");
        let mut o = Scene::new();
        o.reconcile(build, Fades::NONE);
        let mut p = o.patch();
        p.widget = Some(scene_marks::WidgetState { fraction: 1.0, opacity });
        off.renderer.apply(pop, &p).expect("the patch applies");
        let a = off.renderer.blur_stats().live.passes;
        let _ = off.shot(&gpu);
        let delta = off.renderer.blur_stats().live.passes - a;
        off.renderer.remove_widget(pop).expect("a live handle");
        delta
    };
    assert!(passes(live_glass(&t, GlassSource::Live, 1.0, None), 1.0) > 0, "visible live glass is blurred");
    let culled = [
        ("widget opacity 0", passes(live_glass(&t, GlassSource::Live, 1.0, None), 0.0)),
        ("slot opacity 0", passes(live_glass(&t, GlassSource::Live, 0.0, None), 1.0)),
        ("an empty clip", passes(live_glass(&t, GlassSource::Live, 1.0, Some(Rect::new(5.0, 5.0, 5.0, 5.0))), 1.0)),
    ];
    let blurred: Vec<&str> = culled.iter().filter(|c| c.1 != 0).map(|c| c.0).collect();
    assert!(blurred.is_empty(), "culled live glass was captured and blurred under {blurred:?}");
}

fn live_glass_on_the_page_layer_draws_from_the_baked_backdrop() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let draw = |page_source: GlassSource| {
        let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
        let page = off.renderer.add_widget(Placement { rect: Rect::new(110.0, 20.0, 200.0, 100.0), layer: Layer::Page }).expect("a widget handle");
        let mut s = Scene::new();
        s.reconcile(live_glass(&t, page_source, 1.0, None), Fades::NONE);
        off.renderer.apply(page, &s.patch()).expect("the patch applies");
        let pop = off.renderer.add_widget(Placement { rect: Rect::new(10.0, 30.0, 90.0, 90.0), layer: Layer::Overlay }).expect("a widget handle");
        let mut o = Scene::new();
        o.reconcile(live_glass(&t, GlassSource::Live, 1.0, None), Fades::NONE);
        off.renderer.apply(pop, &o.patch()).expect("the patch applies");
        let _ = off.shot(&gpu);
        off.shot(&gpu)
    };
    assert!(draw(GlassSource::Live) == draw(GlassSource::Backdrop), "page-layer live glass sampled the overlay's capture");
}

fn missing_art_never_looks_like_real_art() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let distinct = |page: u32, tint: Color| {
        let opts = RendererOptions { art_page: page, art_budget: (page * page * 4) as usize, ..RendererOptions::default() };
        let mut off = Offscreen::new(&gpu, SIZE, opts, text.clone());
        off.renderer.set_backdrop(look(&t, GlassTier::Full).backdrop);
        let _ = off.renderer.set_art(&gpu.queue, ArtId(3), "flag:KES", 1, 1, &[1; 3]);
        let id = off.renderer.add_widget(full()).expect("a widget handle");
        let mut b = SceneBuilder::new();
        b.art(Key::of("flag"), Rect::new(20.0, 20.0, 100.0, 70.0), ArtId(3), 0.0, tint);
        let mut s = Scene::new();
        s.reconcile(b.finish(), Fades::NONE);
        off.renderer.apply(id, &s.patch()).expect("the patch applies");
        let inside = off.shot(&gpu).crop(24, 24, 72, 42).expect("inside the picture");
        inside.rgba.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect::<std::collections::HashSet<_>>().len()
    };
    let uniform: Vec<&str> = [("a black tint", distinct(16, Color::hex(0x000000))), ("the smallest art page", distinct(3, Color::hex(0xffffff)))]
        .into_iter()
        .filter(|c| c.1 < 2)
        .map(|c| c.0)
        .collect();
    assert!(uniform.is_empty(), "the placeholder drew one flat colour under {uniform:?}");
}

fn a_failed_art_placement_changes_nothing() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let small = RendererOptions { art_page: 16, art_budget: 16 * 16 * 4, ..RendererOptions::default() };
    let mut off = Offscreen::new(&gpu, SIZE, small, text);
    let q = &gpu.queue;
    off.renderer.set_art(q, ArtId(0), "a", 1, 1, &[9; 4]).expect("one pixel fits");
    assert_eq!(off.renderer.set_art(q, ArtId(1), "b", 14, 14, &[9; 784]), Err(ArtError::AtlasFull));
    assert_eq!(off.renderer.set_art(q, ArtId(2), "c", 12, 2, &[9; 96]), Ok(()), "the failed attempt advanced the shelf");
    assert_eq!(off.renderer.set_art(q, ArtId(0), "renamed", 14, 14, &[9; 784]), Err(ArtError::AtlasFull));
    assert_eq!(off.renderer.art_name(ArtId(0)), Some("a"), "a failed replacement renamed the old pixels");
}

fn the_art_atlas_grows_within_its_budget_and_releases_only_art_no_widget_draws() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let page = 16 * 16 * 4;
    let two = RendererOptions { art_page: 16, art_budget: 2 * page, ..RendererOptions::default() };
    let mut off = Offscreen::new(&gpu, SIZE, two, text);
    off.renderer.set_backdrop(look(&t, GlassTier::Full).backdrop);
    let q = &gpu.queue;
    assert_eq!(off.renderer.memory().gpu.art_atlas, page as u64, "the atlas starts with one layer");
    off.renderer.set_art(q, ArtId(0), "a", 14, 14, &[255; 784]).expect("a fills the first layer");
    off.renderer.set_art(q, ArtId(1), "b", 14, 14, &[255; 784]).expect("b takes a second layer within the budget");
    assert_eq!(off.renderer.set_art(q, ArtId(2), "c", 14, 14, &[255; 784]), Err(ArtError::AtlasFull), "the budget holds two layers");
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    let mut b = SceneBuilder::new();
    b.art(Key::of("b"), Rect::new(10.0, 10.0, 24.0, 24.0), ArtId(1), 0.0, Color::hex(0xffffff));
    let mut scene = Scene::new();
    scene.reconcile(b.finish(), Fades::NONE);
    off.renderer.apply(id, &scene.patch()).expect("the patch applies");
    let drawn = off.shot(&gpu);
    assert_eq!(off.renderer.memory().gpu.art_atlas, 2 * page as u64, "the second layer is made when the frame is drawn");
    assert_eq!(off.renderer.release_art(&[ArtId(0), ArtId(1), ArtId(2)]), [ArtId(0), ArtId(2)], "art a widget draws is kept");
    off.renderer.set_art(q, ArtId(2), "c", 14, 14, &[255; 784]).expect("c takes the space a gave back");
    assert!(off.shot(&gpu) == drawn, "the kept picture draws the same after the atlas repacks");
}

fn what_fits_is_rounded_down_and_fixed_bindings_are_checked_at_construction() {
    let text = Arc::new(TextSystem::bundled_only());
    let odd = Gpu::with_limits(wgpu::Limits { max_storage_buffer_binding_size: 100_003, ..wgpu::Limits::default() }).expect("a device with an odd binding limit");
    let mut off = Offscreen::new(&odd, SIZE, RendererOptions::default(), text.clone());
    let id = off.renderer.add_widget(full()).expect("a widget handle");
    off.renderer.apply(id, &scene_marks::Patch { pool_len: Some(1562), ..scene_marks::Patch::default() }).expect("1,562 records fit under 100,003 bytes");
    let _ = off.shot(&odd);
    let mut added = 1;
    let refused = loop {
        match off.renderer.add_widget(right_half()) {
            Ok(_) => added += 1,
            Err(e) => break e,
        }
        assert!(added <= 100_003 / 64, "the widget table grew past the binding limit");
    };
    assert_eq!(refused, RenderError::BeyondDevice { buffer: Buffer::WidgetTable, required: (added + 1) * 64, limit: 100_003 / 64 * 64 });
    let _ = off.shot(&odd);
    let small = Gpu::with_limits(wgpu::Limits { max_storage_buffer_binding_size: 69_000, ..wgpu::Limits::default() }).expect("a device with a small binding limit");
    let want = OptionsError::BindingBeyondDevice { binding: "ramps", required: 69_632, limit: 69_000 / 16 * 16 };
    assert_eq!(Renderer::new(&small.device, FORMAT, RendererOptions::default(), text).err(), Some(want), "a 69,632-byte ramp table was accepted under a 69,000-byte limit");
}

fn glass_outside_the_target_asks_for_no_capture() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let pop = off.renderer.add_widget(Placement { rect: Rect::new(150.0, 30.0, 350.0, 90.0), layer: Layer::Overlay }).expect("a widget handle");
    let o = t.glass(GlassTier::Full, GlassSurface::Overlay);
    let f = t.glass(GlassTier::Flat, GlassSurface::Overlay);
    let g = Glass { tint: o.tint.into(), flat_tint: f.tint.into(), highlight: o.highlight.into(), edge: o.edge.into(), edge_width: o.edge_width, blur: LIVE_BLUR, source: GlassSource::Live };
    let mut b = SceneBuilder::new();
    b.glass(Key::of("pop"), Rect::new(150.0, 0.0, 180.0, 60.0), o.radius, &g);
    let mut s = Scene::new();
    s.reconcile(b.finish(), Fades::NONE);
    off.renderer.apply(pop, &s.patch()).expect("the patch applies");
    let a = off.renderer.blur_stats().live.passes;
    let _ = off.shot(&gpu);
    assert_eq!(off.renderer.blur_stats().live.passes - a, 0, "glass wholly outside the target was captured and blurred");
}

fn a_missing_sprite_drawn_4_by_4_or_2_by_2_shows_both_mark_colours() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let colours = |side: f32| {
        let mut off = Offscreen::new(&gpu, SIZE, RendererOptions::default(), text.clone());
        let _ = off.renderer.set_art(&gpu.queue, ArtId(3), "flag:KES", 1, 1, &[1; 3]);
        let id = off.renderer.add_widget(full()).expect("a widget handle");
        let mut b = SceneBuilder::new();
        b.art(Key::of("flag"), Rect::new(20.0, 20.0, 20.0 + side, 20.0 + side), ArtId(3), 0.0, Color::hex(0xffffff));
        let mut s = Scene::new();
        s.reconcile(b.finish(), Fades::NONE);
        off.renderer.apply(id, &s.patch()).expect("the patch applies");
        let inside = off.shot(&gpu).crop(20, 20, side as u32, side as u32).expect("inside the picture");
        inside.rgba.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect::<std::collections::HashSet<_>>().len()
    };
    let solid: Vec<f32> = [4.0, 2.0].into_iter().filter(|&side| colours(side) < 2).collect();
    assert!(solid.is_empty(), "a missing sprite of side {solid:?} drew one flat colour");
}

fn live_glass_whose_quad_begins_at_x_223_75_on_a_224_pixel_target_asks_for_no_capture() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let pop = off.renderer.add_widget(Placement { rect: Rect::new(200.0, 30.0, 400.0, 90.0), layer: Layer::Overlay }).expect("a widget handle");
    let o = t.glass(GlassTier::Full, GlassSurface::Overlay);
    let f = t.glass(GlassTier::Flat, GlassSurface::Overlay);
    let g = Glass { tint: o.tint.into(), flat_tint: f.tint.into(), highlight: o.highlight.into(), edge: o.edge.into(), edge_width: o.edge_width, blur: LIVE_BLUR, source: GlassSource::Live };
    let mut b = SceneBuilder::new();
    b.glass(Key::of("pop"), Rect::new(24.75, 0.0, 60.0, 60.0), o.radius, &g);
    let mut s = Scene::new();
    s.reconcile(b.finish(), Fades::NONE);
    off.renderer.apply(pop, &s.patch()).expect("the patch applies");
    let a = off.renderer.blur_stats().live.passes;
    let _ = off.shot(&gpu);
    assert_eq!(off.renderer.blur_stats().live.passes - a, 0, "glass covering no pixel centre was captured and blurred");
}

fn checked_target_and_layout_validation_refuses_invalid_dimensions_and_computes_exact_4k_bytes() {
    use app_harness::capture::{
        CaptureError, ExportOutputKind, NV12_4K_TIGHT_BYTES, Nv12Layout, RGBA8_4K_TIGHT_BYTES, RenderTarget, Rgba8Layout,
        STILL_4K_BASE_GPU_BYTES, UHD_4K_SIZE, VIDEO_4K_BASE_GPU_BYTES, estimate_export_base_bytes,
    };
    let gpu = gpu();
    let rgba_4k = Rgba8Layout::checked(UHD_4K_SIZE).expect("4K RGBA8 layout");
    assert_eq!(rgba_4k.tight_bytes, RGBA8_4K_TIGHT_BYTES);
    assert_eq!(rgba_4k.padded_bytes, RGBA8_4K_TIGHT_BYTES);
    let nv12_4k = Nv12Layout::checked(UHD_4K_SIZE).expect("4K NV12 layout");
    assert_eq!(nv12_4k.tight_bytes, NV12_4K_TIGHT_BYTES);
    assert_eq!(nv12_4k.padded_bytes, NV12_4K_TIGHT_BYTES);
    let video = estimate_export_base_bytes(UHD_4K_SIZE, ExportOutputKind::VideoNv12).expect("4K video base");
    assert_eq!(video.total_gpu_bytes, VIDEO_4K_BASE_GPU_BYTES);
    let still = estimate_export_base_bytes(UHD_4K_SIZE, ExportOutputKind::StillRgba8).expect("4K still base");
    assert_eq!(still.total_gpu_bytes, STILL_4K_BASE_GPU_BYTES);
    assert_eq!(still.host_shot_bytes, RGBA8_4K_TIGHT_BYTES);

    assert_eq!(Rgba8Layout::checked([0, 100]), Err(CaptureError::EmptyDimensions { width: 0, height: 100 }));
    assert_eq!(Nv12Layout::checked([1921, 1080]), Err(CaptureError::OddNv12Dimensions { width: 1921, height: 1080 }));
    let too_wide = gpu.device.limits().max_texture_dimension_2d + 1;
    assert!(matches!(
        RenderTarget::new(&gpu.device, [too_wide, 64], FORMAT, wgpu::TextureUsages::empty()),
        Err(CaptureError::DimensionBeyondDevice { .. })
    ));
    assert!(matches!(
        RenderTarget::new(&gpu.device, [64, 64], wgpu::TextureFormat::Depth24Plus, wgpu::TextureUsages::empty()),
        Err(CaptureError::UnsupportedTextureFormat(wgpu::TextureFormat::Depth24Plus))
    ));
    let target = RenderTarget::new(&gpu.device, [64, 32], FORMAT, wgpu::TextureUsages::empty()).expect("valid target");
    assert!(target.usage().contains(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING));
    assert_eq!(target.gpu_bytes(), 64 * 32 * 4);
}

fn one_slot_async_readback_cancels_held_mapping_retains_charge_until_retirement_and_accepts_zero_frames() {
    use app_harness::capture::{FrameKey, FrameKeyKind, Work, PollMode, ReadbackPoll, ReadbackSlot, ReadbackState, RenderTarget};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    let gpu = gpu();
    let target = RenderTarget::new(&gpu.device, [128, 64], FORMAT, wgpu::TextureUsages::empty()).expect("target");
    let wakes = Arc::new(AtomicU64::new(0));
    let wake_count = Arc::clone(&wakes);
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        wake_count.fetch_add(1, Ordering::SeqCst);
    });
    let mut slot = ReadbackSlot::for_rgba8(&gpu.device, target.size(), Arc::clone(&wake)).expect("slot");
    let staging_bytes = slot.capacity_bytes();
    assert_eq!(slot.charged_bytes(), staging_bytes);

    let hold = slot.hold_completions();
    let frame = FrameKey::new(Work { job: 7, generation: 1 }, 3, FrameKeyKind::Recorded, Some(10), 0.5);
    let token = slot.submit_texture_readback(&gpu.device, &gpu.queue, target.texture(), frame).expect("submit");
    assert_eq!(slot.state(), ReadbackState::InFlight { token, frame });

    let polled = slot.poll_shot(&gpu.device, PollMode::Finite(Duration::from_secs(5))).expect("poll");
    assert_eq!(polled, ReadbackPoll::Pending { token, frame });
    assert_eq!(hold.held_count(), 1);
    assert_eq!(slot.accepted_count(), 0);
    assert_eq!(slot.charged_bytes(), staging_bytes);

    assert_eq!(slot.cancel(), Some(token));
    assert_eq!(slot.state(), ReadbackState::Cancelling { token, frame });
    assert_eq!(slot.charged_bytes(), staging_bytes);
    assert_eq!(
        slot.poll_shot(&gpu.device, PollMode::NonBlocking).expect("poll while cancelling"),
        ReadbackPoll::Cancelling { token, frame }
    );
    assert_eq!(slot.accepted_count(), 0);

    assert_eq!(hold.release_all(), 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    let cancelled = slot.poll_shot(&gpu.device, PollMode::NonBlocking).expect("poll after late callback");
    assert_eq!(cancelled, ReadbackPoll::Cancelled { token, frame });
    assert_eq!(slot.accepted_count(), 0);
    assert_eq!(slot.cancelled_count(), 1);
    assert!(slot.late_callbacks_discarded() >= 1);
    assert_eq!(slot.state(), ReadbackState::Retired);
    assert_eq!(slot.charged_bytes(), 0);
    assert_eq!(slot.poll_shot(&gpu.device, PollMode::NonBlocking).expect("poll retired"), ReadbackPoll::Retired);

    let mut lost_slot = ReadbackSlot::for_rgba8(&gpu.device, target.size(), wake).expect("second slot");
    let lost_hold = lost_slot.hold_completions();
    let lost_frame = FrameKey::new(Work { job: 7, generation: 1 }, 4, FrameKeyKind::Recorded, Some(11), 0.0);
    let lost_token = lost_slot.submit_texture_readback(&gpu.device, &gpu.queue, target.texture(), lost_frame).expect("submit");
    assert_eq!(lost_slot.poll_shot(&gpu.device, PollMode::Finite(Duration::from_secs(5))).expect("poll"), ReadbackPoll::Pending { token: lost_token, frame: lost_frame });
    assert_eq!(lost_slot.cancel(), Some(lost_token));
    assert_eq!(lost_slot.charged_bytes(), staging_bytes);
    assert_eq!(lost_slot.on_device_lost("injected loss"), Some((lost_token, lost_frame)));
    assert_eq!(lost_slot.state(), ReadbackState::Retired);
    assert_eq!(lost_slot.charged_bytes(), 0);
    assert_eq!(lost_hold.release_all(), 1);
    assert_eq!(lost_slot.poll_shot(&gpu.device, PollMode::NonBlocking).expect("late after device loss"), ReadbackPoll::Retired);
    assert_eq!(lost_slot.accepted_count(), 0);
}

fn buffer_readback_slot_reuses_host_allocation_for_planar_nv12_payload() {
    use app_harness::capture::{FrameKey, FrameKeyKind, Work, Nv12Layout, PollMode, ReadbackLayout, ReadbackPoll, ReadbackSlot};
    use std::time::Duration;

    let gpu = gpu();
    let layout = Nv12Layout::checked_for_device(&gpu.device, [256, 128]).expect("nv12 layout");
    let expected: Vec<u8> = (0..layout.padded_bytes as usize).map(|i| ((i * 31 + 7) & 0xff) as u8).collect();
    let source = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("nv12 synthetic source"),
        size: layout.padded_bytes,
        usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    gpu.queue.write_buffer(&source, 0, &expected);

    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let mut slot = ReadbackSlot::for_nv12(&gpu.device, [256, 128], wake).expect("nv12 slot");
    let mut host = Vec::with_capacity(layout.padded_bytes as usize);
    let initial_cap = host.capacity();
    for index in 0..2u64 {
        let frame = FrameKey::new(Work { job: 9, generation: 1 }, index, FrameKeyKind::Recorded, Some(10 + index as i32), 0.0);
        let token = slot
            .submit_buffer_readback(&gpu.device, &gpu.queue, &source, 0, ReadbackLayout::Nv12 { layout }, frame)
            .expect("submit nv12");
        let ready = slot
            .poll_bytes_into(&gpu.device, PollMode::Finite(Duration::from_secs(5)), &mut host)
            .expect("poll nv12");
        assert_eq!(
            ready,
            ReadbackPoll::Ready(app_harness::capture::CapturedBuffer {
                token,
                frame,
                layout: ReadbackLayout::Nv12 { layout },
                bytes_len: expected.len(),
            })
        );
        assert_eq!(host, expected);
        assert_eq!(host.capacity(), initial_cap);
    }
    assert_eq!(slot.accepted_count(), 2);
    assert!(slot.retire());
    assert_eq!(slot.charged_bytes(), 0);
}

fn budget_ledger_separates_gpu_categories_tracks_phases_and_enforces_one_gb_admission() {
    use app_harness::capture::{
        AdmissionDecision, AdmissionEstimate, BudgetLedger, EXPORT_MEMORY_BUDGET_BYTES, ExportPhase, GpuResourceKind,
        PhaseEstimate, PhaseSample, UHD_4K_SIZE, check_admission, check_admission_with_fallback,
    };
    use std::collections::BTreeMap;

    let mut ledger = BudgetLedger::new("synthetic-4k", "test-adapter", UHD_4K_SIZE, EXPORT_MEMORY_BUDGET_BYTES, 64_000_000);
    let scene_mem = scene_render::GpuMemory {
        records: 1000,
        backdrop: 2000,
        live_blur: 3000,
        glyph_atlas: 4000,
        art_atlas: 5000,
        ..Default::default()
    };
    ledger.gpu.record_scene_renderer("compositor", &scene_mem);
    let depth_id = ledger.gpu.charge(GpuResourceKind::Depth, "map-depth", 10_000);
    let by_kind = ledger.gpu.by_kind();
    assert_eq!(by_kind.get(&GpuResourceKind::Blur), Some(&5000));
    assert_eq!(by_kind.get(&GpuResourceKind::Atlas), Some(&9000));
    assert_eq!(by_kind.get(&GpuResourceKind::Retained), Some(&1000));
    assert_eq!(by_kind.get(&GpuResourceKind::Depth), Some(&10_000));
    assert_eq!(ledger.gpu.tracked_total(), 25_000);
    assert_eq!(ledger.gpu.release(depth_id), 10_000);
    assert_eq!(ledger.gpu.tracked_total(), 15_000);
    assert_eq!(ledger.gpu.peak_tracked_bytes(), 25_000);

    let sample = |phase: ExportPhase, total: u64| PhaseSample {
        phase,
        label: phase.label().to_owned(),
        app_private_bytes: total / 2,
        app_peak_private_bytes: total / 2,
        app_working_set_bytes: total / 2,
        children_private_bytes: total / 4,
        children_working_set_bytes: total / 4,
        live_children: 1,
        gpu_tracked_bytes: total - total / 2 - total / 4,
        gpu_by_kind: BTreeMap::new(),
        gpu_allocator: None,
        gpu_effective_bytes: total - total / 2 - total / 4,
        host_staging_bytes: 0,
        simultaneous_total_bytes: total,
    };
    ledger.record_manual_sample(sample(ExportPhase::Probe, 200_000_000));
    ledger.record_manual_sample(sample(ExportPhase::Probe, 500_000_000));
    ledger.record_manual_sample(sample(ExportPhase::RenderEncode, 750_000_000));
    ledger.record_manual_sample(sample(ExportPhase::Finalise, 400_000_000));
    let report = ledger.report();
    assert_eq!(report.overall_peak_bytes, 750_000_000);
    assert_eq!(report.limiting_phase, Some(ExportPhase::RenderEncode));
    assert!(report.within_budget());
    let summary = report.format_summary();
    assert!(summary.contains("synthetic-4k") && summary.contains("3840x2160") && summary.contains("render/encode"));

    let tight = AdmissionEstimate {
        phases: vec![
            PhaseEstimate { phase: ExportPhase::Probe, app_private_bytes: 300_000_000, children_private_bytes: 250_000_000, gpu_bytes: 50_000_000, host_scratch_bytes: 0 },
            PhaseEstimate { phase: ExportPhase::RenderEncode, app_private_bytes: 400_000_000, children_private_bytes: 200_000_000, gpu_bytes: 380_000_000, host_scratch_bytes: 0 },
        ],
    };
    assert!(matches!(
        check_admission(&tight, EXPORT_MEMORY_BUDGET_BYTES, 64_000_000),
        AdmissionDecision::Refused { limiting_phase: ExportPhase::RenderEncode, suggested_size: None, .. }
    ));

    let decision = check_admission_with_fallback(
        [3840, 2160],
        &[[2560, 1440], [1920, 1080], [1280, 720]],
        EXPORT_MEMORY_BUDGET_BYTES,
        50_000_000,
        |size| {
            let gpu_bytes = u64::from(size[0]) * u64::from(size[1]) * 60;
            AdmissionEstimate {
                phases: vec![PhaseEstimate {
                    phase: ExportPhase::RenderEncode,
                    app_private_bytes: 500_000_000,
                    children_private_bytes: 100_000_000,
                    gpu_bytes,
                    host_scratch_bytes: 0,
                }],
            }
        },
    );
    assert!(matches!(
        decision,
        AdmissionDecision::Refused {
            limiting_phase: ExportPhase::RenderEncode,
            suggested_size: Some([2560, 1440]),
            ..
        }
    ));
}

const TEXT_RATIO: f64 = 4.5;

fn add_build(off: &mut Offscreen, layer: Layer, build: Build) -> (scene_render::WidgetId, Scene) {
    let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), layer }).expect("a widget handle");
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    off.renderer.apply(id, &scene.patch()).expect("the patch applies");
    (id, scene)
}

fn plate(t: &Tokens, surface: GlassSurface, rect: Rect) -> Build {
    let mut b = SceneBuilder::new();
    b.glass_surface(Key::of(("plate", surface as u8)), rect, &t.material(surface));
    b.finish()
}

fn solid(colour: u32) -> Build {
    let mut b = SceneBuilder::new();
    b.rect(Key::of("ground"), Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), &RectStyle::fill(Color::hex(colour)));
    b.finish()
}

fn pixel(s: &Shot, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * s.width + x) * 4) as usize;
    [s.rgba[i], s.rgba[i + 1], s.rgba[i + 2]]
}

fn wcag(a: [u8; 3], b: [u8; 3]) -> f64 {
    let l = |c: [u8; 3]| {
        let lin = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    };
    let (x, y) = (l(a), l(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

fn mean_difference(a: &Shot, b: &Shot) -> f64 {
    a.rgba.iter().zip(&b.rgba).map(|(x, y)| f64::from(x.abs_diff(*y))).sum::<f64>() / a.rgba.len() as f64
}

fn glass_on_glass_sees_the_glass_beneath_it() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let red = scene_style::Colour::opaque(scene_style::Srgb8::new(220, 40, 40)).with_alpha(0.9);
    let window = scene_style::Material { tint: red, ..t.material(GlassSurface::Window) };
    let thin = t.material(GlassSurface::Overlay);
    let thin = scene_style::Material { tint: thin.tint.with_alpha(0.5), window: [0.0, 1.0], ..thin };
    let draw = |under: bool| {
        let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
        add_build(&mut off, Layer::Page, sampler(&t, &text, 20.0, &[0, 1, 2, 3, 4], 0.0));
        if under {
            let mut b = SceneBuilder::new();
            b.glass_surface(Key::of("window"), Rect::new(0.0, 0.0, 100.0, 136.0), &window);
            add_build(&mut off, Layer::Window, b.finish());
        }
        let mut b = SceneBuilder::new();
        b.glass_surface(Key::of("popover"), Rect::new(60.0, 30.0, 180.0, 100.0), &thin);
        add_build(&mut off, Layer::Overlay, b.finish());
        off.shot(&gpu).crop(66, 44, 24, 40).expect("the popover over the window")
    };
    let redness = |s: &Shot| s.rgba.chunks_exact(4).map(|p| f64::from(p[0]) - f64::from(p[1])).sum::<f64>() / (s.rgba.len() / 4) as f64;
    let (over, alone) = (draw(true), draw(false));
    assert!(redness(&over) > redness(&alone) + 30.0, "the popover over a red glass window did not show it: {:.1} against {:.1}", redness(&over), redness(&alone));
    assert!(mean_difference(&over, &alone) > 10.0);
}

fn an_unchanged_frame_reuses_every_blur_and_a_change_beneath_reblurs_only_the_bands_above_it() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    let (page, mut page_scene) = add_build(&mut off, Layer::Page, sampler(&t, &text, 20.0, &[0, 1, 2, 3, 4], 0.0));
    let (window, mut window_scene) = add_build(&mut off, Layer::Window, plate(&t, GlassSurface::Window, Rect::new(0.0, 0.0, 100.0, 136.0)));
    add_build(&mut off, Layer::Overlay, plate(&t, GlassSurface::Overlay, Rect::new(60.0, 30.0, 180.0, 100.0)));
    let frame = |off: &mut Offscreen| {
        let before = off.renderer.blur_stats().live;
        let _ = off.shot(&gpu);
        let after = off.renderer.blur_stats().live;
        (after.passes - before.passes, after.allocations - before.allocations)
    };
    let first = frame(&mut off);
    assert!(first.0 > 0 && first.1 > 0, "the first frame blurs both bands: {first:?}");
    assert_eq!(frame(&mut off), (0, 0), "an unchanged frame blurred again");
    page_scene.reconcile(sampler(&t, &text, 30.0, &[0, 1, 2, 3, 4], 0.0), Fades::NONE);
    off.renderer.apply(page, &page_scene.patch()).expect("the patch applies");
    let both = frame(&mut off);
    assert_eq!(both, (first.0, 0), "a change on the page re-blurs both bands above it, allocating nothing");
    let mut b = SceneBuilder::new();
    b.glass_surface(Key::of(("plate", GlassSurface::Window as u8)), Rect::new(0.0, 0.0, 100.0, 136.0), &t.material(GlassSurface::Window));
    b.rect(Key::of("label"), Rect::new(10.0, 10.0, 40.0, 20.0), &RectStyle::fill(t.colour(ColourRole::TextPrimary).into()));
    window_scene.reconcile(b.finish(), Fades::NONE);
    off.renderer.apply(window, &window_scene.patch()).expect("the patch applies");
    let upper = frame(&mut off);
    assert!(upper.0 > 0 && upper.0 < both.0 && upper.1 == 0, "a change in the window re-blurs only the overlay above it: {upper:?} against {both:?}");
}

fn content_drawn_beneath_by_others_is_reblurred_each_frame_unless_the_host_says_it_is_still() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut renderer = Renderer::new(&gpu.device, FORMAT, RendererOptions::default(), text).expect("a renderer");
    renderer.set_backdrop(look(&t, GlassTier::Full).backdrop);
    let id = renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), layer: Layer::Overlay }).expect("a widget handle");
    let mut scene = Scene::new();
    scene.reconcile(plate(&t, GlassSurface::Overlay, Rect::new(40.0, 30.0, 180.0, 100.0)), Fades::NONE);
    renderer.apply(id, &scene.patch()).expect("the patch applies");
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: SIZE.0, height: SIZE.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let frame = |renderer: &mut Renderer, still: bool| {
        if still {
            renderer.beneath_unchanged();
        }
        let before = renderer.blur_stats().live.passes;
        renderer.prepare(&gpu.device, &gpu.queue);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        renderer.render(&gpu.device, &gpu.queue, &mut encoder, &Target { view: &view, texture: Some(&texture), size: SIZE, backdrop: false });
        gpu.queue.submit([encoder.finish()]);
        renderer.blur_stats().live.passes - before
    };
    let first = frame(&mut renderer, false);
    assert!(first > 0);
    assert_eq!(frame(&mut renderer, false), first, "what others drew beneath may have moved, so it is blurred again");
    assert_eq!(frame(&mut renderer, true), 0, "the host said it is still, so the blur is reused");
    assert_eq!(frame(&mut renderer, false), first, "the promise lasts one frame");
}

fn every_legible_role_stays_readable_on_material_glass_over_white_and_black_on_the_gpu() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let mut off = offscreen(&gpu, &tokens(Mode::Dark), GlassTier::Full, &text);
    for mode in [Mode::Dark, Mode::Light] {
        let t = tokens(mode);
        dress(&mut off, &t, GlassTier::Full);
        let roles = [ColourRole::TextPrimary, ColourRole::TextSecondary, ColourRole::TextTertiary, ColourRole::AccentInk, ColourRole::TextNegative, ColourRole::TextPositive, ColourRole::TextWarning];
        for surface in [GlassSurface::Overlay, GlassSurface::Window] {
            for ground in [0xffffff, 0x000000, 0xff2020, 0x20ff20] {
                let (p, _) = add_build(&mut off, Layer::Page, solid(ground));
                let (w, _) = add_build(&mut off, Layer::Window, plate(&t, surface, Rect::new(30.0, 20.0, 190.0, 116.0)));
                let shot = off.shot(&gpu);
                off.renderer.remove_widget(w).expect("a live handle");
                off.renderer.remove_widget(p).expect("a live handle");
                for y in (40..96).step_by(8) {
                    for x in (50..170).step_by(8) {
                        let glass = pixel(&shot, x, y);
                        for role in roles {
                            let ink = t.colour(role).srgb;
                            let ratio = wcag([ink.r, ink.g, ink.b], glass);
                            assert!(ratio >= TEXT_RATIO, "{mode:?} {surface:?} over #{ground:06x}: {} is {ratio:.3}:1 on {glass:?}", role.name());
                        }
                    }
                }
            }
        }
    }
}

fn material_glass_is_dithered_so_a_dark_gradient_beneath_it_shows_no_flat_bands() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let gradient = || {
        let mut b = SceneBuilder::new();
        for i in 0..SIZE.0 {
            let v = (i * 24 / SIZE.0) as u8;
            b.rect(Key::of(("g", i)), Rect::new(i as f32, 0.0, i as f32 + 1.0, SIZE.1 as f32), &RectStyle::fill(Color::rgba(v, v, v, 255)));
        }
        b.finish()
    };
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    add_build(&mut off, Layer::Page, gradient());
    let mut longest = |material: bool| {
        let r = Rect::new(4.0, 20.0, 220.0, 116.0);
        let build = if material {
            plate(&t, GlassSurface::Window, r)
        } else {
            let o = t.glass(GlassTier::Full, GlassSurface::Window);
            let f = t.glass(GlassTier::Flat, GlassSurface::Window);
            let mut b = SceneBuilder::new();
            b.glass(Key::of("legacy"), r, o.radius, &Glass { tint: o.tint.into(), flat_tint: f.tint.into(), highlight: o.highlight.into(), edge: o.edge.into(), edge_width: o.edge_width, blur: LIVE_BLUR, source: GlassSource::Live });
            b.finish()
        };
        let (w, _) = add_build(&mut off, Layer::Window, build);
        let shot = off.shot(&gpu);
        off.renderer.remove_widget(w).expect("a live handle");
        let column = |x: u32| (40..96).map(|y| u32::from(pixel(&shot, x, y)[1])).sum::<u32>();
        let (mut longest, mut run) = (1, 1);
        for x in 22..204 {
            run = if column(x) == column(x - 1) { run + 1 } else { 1 };
            longest = longest.max(run);
        }
        longest
    };
    let (dithered, plain) = (longest(true), longest(false));
    assert!(dithered * 4 <= plain, "the column means stair-step over {dithered} px with dithering against {plain} px without");
}

fn the_solid_tier_is_opaque_whatever_is_beneath_and_the_lite_tier_still_blurs_for_less() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let draw = |tier: GlassTier, ground: u32| {
        let mut off = offscreen(&gpu, &t, tier, &text);
        add_build(&mut off, Layer::Page, if ground == 0 { sampler(&t, &text, 20.0, &[0, 1, 2, 3, 4], 0.0) } else { solid(ground) });
        add_build(&mut off, Layer::Window, plate(&t, GlassSurface::Window, Rect::new(30.0, 20.0, 190.0, 116.0)));
        let shot = off.shot(&gpu).crop(60, 40, 100, 50).expect("inside the glass");
        (shot, off.renderer.memory().gpu.live_blur)
    };
    let (white, black) = (draw(GlassTier::Solid, 0xffffff).0, draw(GlassTier::Solid, 0x000000).0);
    assert_eq!(white, black, "solid glass let what is beneath show through");
    let flat = t.material(GlassSurface::Window).flat_tint.srgb;
    assert_eq!(pixel(&white, 50, 25), [flat.r, flat.g, flat.b], "solid glass is the flat tint, opaque");
    let ((full, full_bytes), (lite, lite_bytes)) = (draw(GlassTier::Full, 0), draw(GlassTier::Lite, 0));
    let plate_of = |s: &Shot| {
        let px: Vec<i32> = s.rgba.chunks_exact(4).map(|p| i32::from(p[0]) + i32::from(p[1]) + i32::from(p[2])).collect();
        px.iter().max().copied().unwrap_or(0) - px.iter().min().copied().unwrap_or(0)
    };
    assert!(plate_of(&lite) > 6 && plate_of(&full) > 6, "both tiers show what is beneath");
    assert!(lite_bytes < full_bytes, "the lite tier blurs in less memory: {lite_bytes} against {full_bytes}");
    let stacked = |tier: GlassTier| {
        let mut off = offscreen(&gpu, &t, tier, &text);
        add_build(&mut off, Layer::Page, sampler(&t, &text, 20.0, &[0, 1, 2, 3, 4], 0.0));
        add_build(&mut off, Layer::Window, plate(&t, GlassSurface::Window, Rect::new(0.0, 0.0, 100.0, 136.0)));
        add_build(&mut off, Layer::Overlay, plate(&t, GlassSurface::Overlay, Rect::new(60.0, 30.0, 180.0, 100.0)));
        let _ = off.shot(&gpu);
        (off.renderer.blur_stats().live.passes, off.renderer.blur_targets().live)
    };
    let ((full_passes, full_targets), (lite_passes, lite_targets)) = (stacked(GlassTier::Full), stacked(GlassTier::Lite));
    assert!(lite_passes < full_passes && lite_targets < full_targets, "the lite tier takes one capture for every layer: {lite_passes} passes and {lite_targets} targets against {full_passes} and {full_targets}");
}

fn a_lens_bends_what_is_under_its_rim_inward_and_the_solid_tier_drops_the_backdrop() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Light);
    let clear = Color::TRANSPARENT;
    let lens = scene_render::Lens {
        fill: scene_render::LensFill { inner: clear, outer: clear, shape: scene_style::Ellipse { centre: [0.5, 0.5], radii: [1.0, 1.0] }, stops: [0.0, 1.0] },
        specular: scene_render::Specular { lit: clear, shade: clear, offset: 0.0, spread: 0.0, blur: 0.0, ring: clear, ring_width: 0.0, glow: clear, glow_blur: 0.0 },
        sheen: scene_render::Sheen { color: clear, shape: scene_style::Ellipse { centre: [0.0, 0.0], radii: [1.0, 1.0] }, reach: 1.0 },
        bend: scene_render::Bend { bevel: 0.3, bevel_min: 4.0, strength: 0.42, strength_min: 6.0, strength_max: 22.0 },
    };
    let page = || {
        let mut b = SceneBuilder::new();
        b.rect(Key::of("ground"), Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), &RectStyle::fill(Color::hex(0xffffff)));
        b.rect(Key::of("line"), Rect::new(37.0, 0.0, 41.0, SIZE.1 as f32), &RectStyle::fill(Color::hex(0x000000)));
        b.finish()
    };
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    off.renderer.set_lens(LensId(0), &lens);
    add_build(&mut off, Layer::Page, page());
    let mut draw_through = |tier: GlassTier, refracts: bool, id: LensId, through: Through| {
        off.renderer.set_tier(tier);
        let mut b = SceneBuilder::new();
        b.lens(Key::of("lens"), Rect::new(30.0, 40.0, 130.0, 80.0), 20.0, &LensGlass { lens: id, flat_tint: Color::hex(0x808080), frost: 0.5, through, refracts, lift: 1.0, fade: 0.0, source: GlassSource::Live });
        let overlay = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), layer: Layer::Overlay }).expect("a widget handle");
        let mut scene = Scene::new();
        scene.reconcile(b.finish(), Fades::NONE);
        let applied = off.renderer.apply(overlay, &scene.patch());
        let shot = off.shot(&gpu);
        off.renderer.remove_widget(overlay).expect("a live handle");
        (applied, shot)
    };
    let luma = |s: &Shot, x: u32, y: u32| pixel(s, x, y).iter().map(|&v| i32::from(v)).sum::<i32>();
    let (_, straight) = draw_through(GlassTier::Full, false, LensId(0), Through::frosted(1.0, 1.0));
    let (_, bent) = draw_through(GlassTier::Full, true, LensId(0), Through::frosted(1.0, 1.0));
    assert!(luma(&bent, 33, 60) + 120 < luma(&straight, 33, 60), "the rim samples the line further in: {} against {}", luma(&bent, 33, 60), luma(&straight, 33, 60));
    assert!(luma(&bent, 125, 60) + 120 > luma(&straight, 125, 60) && luma(&straight, 125, 60) > 700, "a white rim stays white");
    assert_eq!(pixel(&bent, 80, 60), pixel(&straight, 80, 60), "the lens centre is not displaced");
    let (_, solid) = draw_through(GlassTier::Solid, true, LensId(0), Through::frosted(1.0, 1.0));
    let flat = |x: u32| pixel(&solid, x, 60).iter().all(|&v| v.abs_diff(0x80) <= 1);
    assert!(flat(39) && flat(33) && flat(80), "the solid tier is the flat tint everywhere, with no backdrop to bend: {:?}", [39, 33, 80].map(|x| pixel(&solid, x, 60)));
    let (refused, _) = draw_through(GlassTier::Full, true, LensId(7), Through::frosted(1.0, 1.0));
    assert!(matches!(refused, Err(RenderError::Patch(PatchError::UnknownLens { lens: 7, .. }))), "a lens the renderer was never given is refused: {refused:?}");
    let parent = Through::frosted(1.0, 0.5).then(1.0, 1.0, Color::rgba(255, 0, 0, 128));
    let (_, nested) = draw_through(GlassTier::Full, false, LensId(0), parent);
    let [r, g, b] = pixel(&nested, 80, 60);
    assert!(r.abs_diff(192) <= 3 && g.abs_diff(64) <= 3 && b.abs_diff(64) <= 3, "a nested lens sees its parent's frost and fill over the white ground: {:?}", [r, g, b]);
    let (_, flat_nested) = draw_through(GlassTier::Flat, false, LensId(0), parent);
    assert!(pixel(&flat_nested, 80, 60).iter().all(|&v| v.abs_diff(0x80) <= 1), "the flat tier still never samples: {:?}", pixel(&flat_nested, 80, 60));
}

fn glass_on_one_layer_blurs_each_region_by_its_own_frost() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Light);
    let clear = Color::TRANSPARENT;
    let lens = scene_render::Lens {
        fill: scene_render::LensFill { inner: clear, outer: clear, shape: scene_style::Ellipse { centre: [0.5, 0.5], radii: [1.0, 1.0] }, stops: [0.0, 1.0] },
        specular: scene_render::Specular { lit: clear, shade: clear, offset: 0.0, spread: 0.0, blur: 0.0, ring: clear, ring_width: 0.0, glow: clear, glow_blur: 0.0 },
        sheen: scene_render::Sheen { color: clear, shape: scene_style::Ellipse { centre: [0.0, 0.0], radii: [1.0, 1.0] }, reach: 1.0 },
        bend: scene_render::Bend::NONE,
    };
    let stripes = || {
        let mut b = SceneBuilder::new();
        b.rect(Key::of("ground"), Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), &RectStyle::fill(Color::hex(0xffffff)));
        for i in 0..SIZE.0 / 8 {
            let x = (i * 8) as f32;
            b.rect(Key::of(("stripe", i)), Rect::new(x, 0.0, x + 4.0, SIZE.1 as f32), &RectStyle::fill(Color::hex(0x000000)));
        }
        b.finish()
    };
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    off.renderer.set_lens(LensId(0), &lens);
    add_build(&mut off, Layer::Page, stripes());
    let mut draw = |frost: [f32; 2]| {
        let mut b = SceneBuilder::new();
        for (k, (x0, f)) in [(16.0, frost[0]), (128.0, frost[1])].into_iter().enumerate() {
            let glass = LensGlass { lens: LensId(0), flat_tint: Color::hex(0x808080), frost: f, through: Through::frosted(1.0, 1.0), refracts: false, lift: 1.0, fade: 0.0, source: GlassSource::Live };
            b.lens(Key::of(("lens", k)), Rect::new(x0, 24.0, x0 + 80.0, 112.0), 0.0, &glass);
        }
        let (o, _) = add_build(&mut off, Layer::Overlay, b.finish());
        let shot = off.shot(&gpu);
        off.renderer.remove_widget(o).expect("a live handle");
        shot
    };
    let swing = |s: &Shot, x0: u32| {
        let greens: Vec<u8> = (x0 + 24..x0 + 56).map(|x| pixel(s, x, 68)[1]).collect();
        greens.iter().max().unwrap_or(&0) - greens.iter().min().unwrap_or(&0)
    };
    let (sharp, mixed, soft) = (draw([1.0, 1.0]), draw([1.0, 12.0]), draw([12.0, 12.0]));
    assert!(swing(&mixed, 16).abs_diff(swing(&sharp, 16)) <= 4, "the lightly frosted lens keeps its own blur beside a heavier one: {} against {}", swing(&mixed, 16), swing(&sharp, 16));
    assert!(swing(&mixed, 128).abs_diff(swing(&soft, 128)) <= 4, "the heavily frosted lens blurs as it does alone: {} against {}", swing(&mixed, 128), swing(&soft, 128));
    assert!(swing(&mixed, 16) > swing(&mixed, 128) + 100, "the two regions are blurred apart: {} and {}", swing(&mixed, 16), swing(&mixed, 128));
}

fn the_material_levels_match_their_goldens_over_a_busy_page_in_both_themes() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let mut off = offscreen(&gpu, &tokens(Mode::Dark), GlassTier::Full, &text);
    for (mode, name) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
        let t = tokens(mode);
        dress(&mut off, &t, GlassTier::Full);
        let (p, _) = add_build(&mut off, Layer::Page, sampler(&t, &text, 20.0, &[0, 1, 2, 3, 4], 0.0));
        let (c, _) = add_build(&mut off, Layer::Chrome, plate(&t, GlassSurface::Chrome, Rect::new(0.0, 0.0, 224.0, 18.0)));
        let (w, _) = add_build(&mut off, Layer::Window, plate(&t, GlassSurface::Window, Rect::new(14.0, 30.0, 120.0, 126.0)));
        let (o, _) = add_build(&mut off, Layer::Overlay, plate(&t, GlassSurface::Overlay, Rect::new(90.0, 56.0, 210.0, 120.0)));
        golden(&format!("material_levels_{name}"), &off.shot(&gpu));
        for id in [o, w, c, p] {
            off.renderer.remove_widget(id).expect("a live handle");
        }
    }
}

fn shell_glass_lays_the_shell_s_plates_beneath_its_content_in_their_layers() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let t = tokens(Mode::Dark);
    let mut off = offscreen(&gpu, &t, GlassTier::Full, &text);
    add_build(&mut off, Layer::Page, sampler(&t, &text, 20.0, &[0, 1, 2, 3, 4], 0.0));
    let mut chrome = scene_render::ShellGlass::new(&mut off.renderer, Layer::Chrome).expect("a chrome surface");
    let mut popups = scene_render::ShellGlass::new(&mut off.renderer, Layer::Overlay).expect("a popup surface");
    let docked = scene_style::Material { radius: 0.0, ..t.material(GlassSurface::Chrome) };
    let sidebar = scene_render::Plate::from_points(1, [0.0, 0.0, 56.0, 136.0], 1.0, docked);
    let menu = scene_render::Plate::from_points(2, [40.0, 30.0, 170.0, 110.0], 1.0, t.material(GlassSurface::Overlay));
    chrome.show(&mut off.renderer, SIZE, &[sidebar]).expect("the chrome plates");
    popups.show(&mut off.renderer, SIZE, &[menu]).expect("the popup plates");
    let mut content = SceneBuilder::new();
    let label = text.shape("Germany", &t.type_scale.get(TypeRole::Ui), None);
    content.text(Key::of("item"), Point::new(56.0, 52.0), &label, t.colour(ColourRole::TextPrimary).into());
    add_build(&mut off, Layer::Overlay, content.finish());
    let shot = off.shot(&gpu);
    golden("shell_glass_dark", &shot);
    let flat = t.material(GlassSurface::Chrome).flat_tint.srgb;
    assert_eq!(pixel(&shot, 10, 120), [flat.r, flat.g, flat.b], "the chrome level is solid by default, as the reference keeps its sidebar");
    let writes = off.renderer.take_queue_writes();
    chrome.show(&mut off.renderer, SIZE, &[sidebar]).expect("the same plates");
    let _ = off.shot(&gpu);
    assert!(off.renderer.take_queue_writes().calls < writes.calls, "showing the same plates again patched nothing");
}

#[test]
fn sampler_patching_and_overlay_goldens() {
    the_mark_sampler_matches_its_goldens_in_both_themes_and_both_tiers();
    patching_a_presented_page_draws_exactly_what_a_fresh_page_draws();
    an_overlay_samples_a_live_blur_of_what_is_under_it_and_flat_tier_does_not();
    the_material_levels_match_their_goldens_over_a_busy_page_in_both_themes();
    shell_glass_lays_the_shell_s_plates_beneath_its_content_in_their_layers();
}

#[test]
fn glyph_atlas_and_text_system_invariants() {
    a_widget_holds_atlas_references_for_exactly_the_glyphs_it_draws();
    glyph_references_stay_exact_when_a_patch_writes_one_order_position_twice();
    an_unknown_glyph_id_is_refused_and_caches_no_blank_for_the_id_assigned_later();
    a_refused_glyph_is_placed_when_a_release_makes_room();
    a_refused_glyph_draws_a_missing_glyph_mark_until_it_is_placed();
    a_patch_shaped_by_another_text_system_is_refused();
}

#[test]
fn marks_order_clips_clocks_and_fades() {
    widgets_paint_in_the_order_they_were_added_whichever_slot_they_reuse();
    an_order_that_grows_without_being_written_draws_the_blank_record_there();
    a_dashed_line_leaves_its_gaps_unpainted_and_its_phase_moves_them();
    a_translucent_polyline_draws_each_joint_once_in_the_ink_of_its_runs();
    a_record_whose_clip_is_past_the_widget_clips_draws_nothing();
    a_waving_slot_dims_by_the_renderer_clock_with_no_patch_and_two_renderers_agree_at_the_same_clock();
    a_tinted_slot_draws_its_marks_in_their_colour_plus_the_tint();
    a_turning_arc_turns_by_the_renderer_clock_with_no_patch_and_keeps_its_host_drawing_while_shown();
    a_hatch_composites_at_authored_alpha_then_takes_the_widget_opacity_once();
    a_widget_fade_multiplies_its_scene_opacity_and_outlasts_the_scene_s_patches();
    a_widget_clip_hides_what_lies_outside_it_on_every_layer_until_it_is_cleared();
}

#[test]
fn patch_validation_and_handle_safety() {
    a_patch_naming_another_widgets_record_or_slot_is_refused_and_changes_nothing();
    a_run_outside_its_length_or_with_the_wrong_payload_is_refused_instead_of_panicking();
    an_order_entry_that_survives_a_pool_shrink_is_refused();
    every_length_that_grows_uploads_the_grown_range();
    a_patch_may_not_write_record_zero_as_anything_but_the_blank();
    a_reference_nothing_installed_is_refused();
    a_late_call_with_a_removed_widgets_handle_is_refused_and_leaves_the_widget_in_its_slot_alone();
    a_widget_index_past_sixteen_bits_is_refused();
    a_handle_from_another_renderer_is_refused();
}

#[test]
fn art_atlas_and_placeholder_invariants() {
    art_is_validated_before_it_is_placed_and_a_same_size_replacement_reuses_its_entry();
    a_sprite_edge_never_samples_its_neighbour_in_the_atlas();
    art_dimensions_are_checked_before_their_size_is_computed();
    a_size_changing_art_replacement_reclaims_its_old_space_and_a_failed_one_keeps_the_old_image();
    a_failed_art_upload_names_a_placeholder_that_patches_may_use();
    missing_art_never_looks_like_real_art();
    a_failed_art_placement_changes_nothing();
    the_art_atlas_grows_within_its_budget_and_releases_only_art_no_widget_draws();
    a_missing_sprite_drawn_4_by_4_or_2_by_2_shows_both_mark_colours();
}

#[test]
fn device_limits_queue_writes_and_options() {
    every_queue_write_is_counted_and_a_frame_with_nothing_new_makes_none();
    what_a_patch_requires_beyond_the_binding_limit_is_refused_by_name_and_what_fits_draws();
    renderer_options_are_checked_against_the_device();
    what_fits_is_rounded_down_and_fixed_bindings_are_checked_at_construction();
}

#[test]
fn capture_readback_and_budget_ledger() {
    checked_target_and_layout_validation_refuses_invalid_dimensions_and_computes_exact_4k_bytes();
    one_slot_async_readback_cancels_held_mapping_retains_charge_until_retirement_and_accepts_zero_frames();
    buffer_readback_slot_reuses_host_allocation_for_planar_nv12_payload();
    budget_ledger_separates_gpu_categories_tracks_phases_and_enforces_one_gb_admission();
}

#[test]
fn glass_tiers_blur_caching_and_lenses() {
    the_flat_tier_bakes_no_blur_until_the_full_tier_needs_it();
    only_live_glass_captures_and_an_unchanged_frame_reuses_its_blur();
    culled_live_glass_asks_for_no_capture();
    live_glass_on_the_page_layer_draws_from_the_baked_backdrop();
    glass_outside_the_target_asks_for_no_capture();
    live_glass_whose_quad_begins_at_x_223_75_on_a_224_pixel_target_asks_for_no_capture();
    glass_on_glass_sees_the_glass_beneath_it();
    an_unchanged_frame_reuses_every_blur_and_a_change_beneath_reblurs_only_the_bands_above_it();
    content_drawn_beneath_by_others_is_reblurred_each_frame_unless_the_host_says_it_is_still();
    every_legible_role_stays_readable_on_material_glass_over_white_and_black_on_the_gpu();
    material_glass_is_dithered_so_a_dark_gradient_beneath_it_shows_no_flat_bands();
    the_solid_tier_is_opaque_whatever_is_beneath_and_the_lite_tier_still_blurs_for_less();
    a_lens_bends_what_is_under_its_rim_inward_and_the_solid_tier_drops_the_backdrop();
    glass_on_one_layer_blurs_each_region_by_its_own_frost();
}
