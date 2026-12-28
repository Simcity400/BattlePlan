use draw_reference::Random;
use scene_marks::*;
use scene_render::{BackdropImage, BackdropSpec, GlassTier, Layer, Light, MainGround, Placement, Renderer, RendererOptions, Target, WidgetId, tape};
use scene_style::{Mode, RampKind, Scale, Theme, Tokens, TypeFamily, TypeStyle};
use scene_text::TextSystem;
use std::sync::Arc;

struct Card {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

struct Thing {
    id: WidgetId,
    layer: Layer,
    rect: Rect,
    scene: Scene,
    builder: SceneBuilder,
    rows: Vec<(u64, u64)>,
    glass: Option<f32>,
    fades: Fades,
    seed: u64,
    slides: bool,
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;
const WORDS: [&str; 10] = ["Production", "1,204", "0.25", "Málaga–Córdoba", "Τάγμα", "Дивизия 12", "W", "fjord office", "38%", "−7.5 k"];

fn colour(r: &mut Random) -> Color {
    let bits = r.next() as u32;
    Color(if r.below(3) == 0 { bits } else { bits | 0xff00_0000 })
}

fn place(r: &mut Random, size: (f32, f32)) -> Point {
    let (x, y) = (r.between(-10.0, size.0), r.between(-10.0, size.1));
    if r.below(2) == 0 { Point::new(x.round(), y.round()) } else { Point::new(x, y) }
}

fn area(r: &mut Random, size: (f32, f32)) -> Rect {
    let p = place(r, size);
    Rect::new(p.x, p.y, p.x + r.between(0.0, 90.0), p.y + r.between(0.5, 50.0))
}

fn tween<T: Clone>(r: &mut Random, make: impl Fn(&mut Random) -> T) -> Tween<T> {
    let from = make(r);
    let to = if r.below(3) == 0 { make(r) } else { from.clone() };
    Tween { from, to }
}

fn letters(r: &mut Random, text: &TextSystem) -> ShapedText {
    let style = TypeStyle {
        size: r.pick(&[9.0, 11.0, 12.0, 13.0, 16.5, 24.0, 47.0]),
        line_height: 16.0,
        weight: r.pick(&[400, 500, 600, 700]),
        tracking: r.pick(&[0.0, 0.0, 0.4]),
        tabular: r.below(2) == 0,
        family: r.pick(&[TypeFamily::Interface, TypeFamily::Figures]),
    };
    if r.below(3) == 0 { text.shape(&r.below(1_000_000).to_string(), &style, None) } else { text.shape(r.pick(&WORDS), &style, None) }
}

fn mark(b: &mut SceneBuilder, r: &mut Random, key: Key, size: (f32, f32), text: &TextSystem, live: bool, slides: bool) {
    let thick = |r: &mut Random| r.pick(&[0.5, 1.0, 1.75, 3.0, 9.0]);
    let hatch = |r: &mut Random| Hatch { pitch: r.pick(&[4.0, 6.5, 11.0]), width: r.pick(&[1.0, 2.5]), radius: r.pick(&[0.0, 4.0]), line: colour(r), ground: colour(r) };
    match r.below(if live { 21 } else { 17 }) {
        0..=2 => {
            let rect = tween(r, |r| area(r, size));
            let mut style = if r.below(3) == 0 { RectStyle::paint(Paint::Ramp { ramp: RampId(r.below(4) as u8), t: tween(r, |r| r.unit()), alpha: r.unit() }) } else { RectStyle::fill(colour(r)) };
            style = style.radius(r.pick(&[0.0, 3.0, 7.5, 60.0])).corners(r.pick(&[Corners::ROUND, Corners::SQUARE, Corners::ROUND_RIGHT, Corners::ROUND_LEFT, Corners::ROUND_TOP]));
            if r.below(2) == 0 {
                style = style.stroke(thick(r), colour(r));
            }
            b.rect(key, rect, &style);
        }
        3 => {
            let rect = tween(r, |r| area(r, size));
            b.gradient(key, rect, &GradientStyle::new(colour(r), colour(r), r.below(2) == 0).radius(r.pick(&[0.0, 6.0])));
        }
        4 => {
            let rect = area(r, size);
            b.radial(key, rect, &RadialStyle::new(colour(r), colour(r), [r.unit(), r.unit()], r.between(10.0, 90.0)).middle(r.unit(), r.unit()).blur(r.pick(&[0.0, 0.2])).radius(5.0));
        }
        5..=7 => {
            let line = letters(r, text);
            let origin = tween(r, |r| place(r, size));
            b.text(key, origin, &line, colour(r));
        }
        8 => {
            let line = letters(r, text);
            let at = place(r, size);
            if slides { b.sliding_text(key, at, &line, colour(r)) } else { b.text(key, Tween { from: at, to: at }, &line, colour(r)) }
        }
        9 => {
            let rect = area(r, size);
            b.art_toned(key, rect, ArtId(r.below(12) as u32), r.pick(&[0.0, 4.0]), colour(r), r.pick(&[0.0, 1.0, 1.6]), r.pick(&[0.0, 0.0, 1.0]));
        }
        10 => {
            let ends = tween(r, |r| (place(r, size), place(r, size)));
            if r.below(2) == 0 { b.line(key, ends, thick(r), colour(r)) } else { b.dashed(key, ends, thick(r), colour(r), (r.between(1.0, 9.0), r.between(1.0, 6.0)), r.between(0.0, 5.0)) }
        }
        11 => {
            let (x0, width) = (r.between(0.0, size.0), r.between(4.0, 80.0));
            let shape = tween(r, |r| Area { x0, x1: x0 + width, top0: r.between(0.0, size.1), top1: r.between(0.0, size.1), bottom: size.1 });
            let paint = if r.below(2) == 0 { AreaPaint::Solid(colour(r)) } else { AreaPaint::Gradient { top: colour(r), bottom: colour(r), y_top: 0.0, y_bottom: size.1 } };
            let shape = Tween { from: Area { bottom: shape.to.bottom, ..shape.from }, to: shape.to };
            if r.below(2) == 0 { b.tiled_area(key, shape, &paint) } else { b.area(key, shape, &paint) }
        }
        12 => {
            let (x0, top) = (r.between(0.0, size.0), r.between(0.0, size.1 * 0.5));
            let edges = tween(r, |r| { let (a, c) = (r.between(5.0, 30.0), r.between(5.0, 30.0)); BandEdges { a0: top, a1: top + 6.0, b0: top + a, b1: top + 6.0 + c } });
            let mut style = if r.below(2) == 0 { BandStyle::hatch(hatch(r)) } else { BandStyle::solid(colour(r)) }.curvature(r.pick(&[0.0, 0.4, 0.8]));
            if r.below(2) == 0 {
                style = style.tiled();
            }
            b.band(key, (x0, x0 + r.between(8.0, 120.0)), edges, &style);
        }
        13 => {
            let centre = place(r, size);
            let (inner, outer) = (r.between(0.0, 14.0), r.between(16.0, 40.0));
            if r.below(3) == 0 {
                b.turning_arc(key, centre, (inner, outer), r.between(1.0, 5.0), r.between(0.5, 3.0), colour(r));
            } else {
                let angles = tween(r, |r| { let from = r.between(-3.0, 3.0); (from, from + r.between(0.1, 3.0)) });
                b.sector(key, centre, (inner, outer), angles, r.pick(&[0.0, 1.0, 3.0]), colour(r));
            }
        }
        14 => {
            let rect = tween(r, |r| area(r, size));
            b.hatch(key, rect, &hatch(r));
        }
        15 => {
            let rect = area(r, size);
            b.shadow(key, rect, r.pick(&[0.0, 8.0]), &Shadow { dx: 0.0, dy: r.between(0.0, 8.0), blur: r.pick(&[0.0, 6.0, 22.0]), spread: r.pick(&[0.0, 2.0]), color: colour(r) });
        }
        _ => {
            let rect = area(r, size);
            let source = if live && r.below(2) == 0 { GlassSource::Live } else { GlassSource::Backdrop };
            b.glass(key, rect, r.pick(&[0.0, 6.0, 14.0]), &Glass { tint: colour(r).with_alpha(0.5), flat_tint: colour(r), highlight: colour(r), edge: colour(r), edge_width: 1.0, blur: r.pick(&[2.0, 9.0, 18.0]), source });
        }
    }
}

fn build(thing: &mut Thing, text: &TextSystem, tokens: &Tokens) {
    let size = (thing.rect.width(), thing.rect.height());
    let b = &mut thing.builder;
    b.bind(&thing.scene);
    let live = matches!(thing.layer, Layer::Chrome | Layer::Window | Layer::Overlay);
    if let Some(inset) = thing.glass {
        let surface = if live { scene_style::GlassSurface::Overlay } else { scene_style::GlassSurface::Panel };
        let mut material = tokens.material(surface);
        if thing.seed % 3 > 0 {
            material.tint.alpha *= 0.4;
            material.rim = 0.6;
        }
        let rect = Rect::new(inset, inset, size.0 - inset, size.1 - inset);
        b.glass_surface_on(Key(1), rect, &material, if live { GlassSource::Live } else { GlassSource::Backdrop });
    }
    for &(row, version) in &thing.rows {
        let mut r = Random(thing.seed ^ (row << 20) ^ (version << 40) | 1);
        for _ in 0..4 {
            r.next();
        }
        let slot = Key(1000 + row);
        let at = Transform { translate: Point::new((row % 4) as f32 * 40.0, (row / 4) as f32 * 30.0), scale: Point::new(1.0, 1.0), opacity: r.pick(&[1.0, 1.0, 0.6]) };
        if row % 5 == 4 { b.ride(slot, Key(1000 + row - 1), at) } else { b.slot(slot, at) };
        if !b.group(Key(10_000 + row), Stamp::of(version)) {
            b.select_slot(slot);
            if r.below(4) == 0 {
                let clip = area(&mut r, size);
                let clip = b.clip(clip);
                b.set_clip(clip);
            }
            for i in 0..1 + r.below(6) {
                mark(b, &mut r, Key((row + 1) * 100_000 + i), size, text, live, thing.slides);
            }
            b.end_group();
        }
    }
    thing.scene.reconcile_from(&mut thing.builder, thing.fades);
}

fn picture(r: &mut Random, width: u32, height: u32) -> Vec<u8> {
    let tint = r.next();
    (0..width * height).flat_map(|i| {
        let (x, y) = (i % width, i / width);
        [(x * 7 + tint as u32) as u8, (y * 5) as u8 ^ (tint >> 8) as u8, (x * y) as u8, if (x / 5 + y / 5) % 3 == 0 { 120 } else { 255 }]
    }).collect()
}

fn ground(r: &mut Random, tokens: &Tokens, size: [u32; 2]) -> BackdropSpec {
    let mut backdrop = tokens.backdrop();
    backdrop.pattern = r.pick(&[scene_style::Pattern::None, scene_style::Pattern::Grid, scene_style::Pattern::Grain, scene_style::Pattern::Contours, scene_style::Pattern::Scanlines]);
    let mut spec = BackdropSpec::ambient(&backdrop, tokens.glass_saturation);
    if r.below(3) == 0 {
        spec.lights.push(Light { rect: [0.2, 0.1, 0.7, 0.8], color: colour(r) });
    }
    spec.lit = r.below(4) > 0;
    let image = |name: &str, r: &mut Random| {
        let [w, h] = [40 + r.below(90) as u32, 30 + r.below(60) as u32];
        let tag = r.next();
        BackdropImage { name: format!("{name}{tag}"), size: [w, h], rgba: picture(r, w, h).into(), dim: r.unit(), blur: r.pick(&[0.0, 5.0, 40.0]) }
    };
    if r.below(3) == 0 {
        spec.image = Some(image("page", r));
    }
    if r.below(3) == 0 {
        let rect = [size[0] as f32 * 0.25, 40.0, size[0] as f32, size[1] as f32 - 30.0];
        spec.main = Some(MainGround { rect, lit: r.below(2) == 0, image: (r.below(2) == 0).then(|| image("main", r)) });
    }
    spec
}

fn target(card: &Card, size: [u32; 2]) -> wgpu::Texture {
    card.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn session(card: &Card, seed: u64, frames: u64) {
    let mut r = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..8 {
        r.next();
    }
    let text = Arc::new(TextSystem::bundled_only());
    let mode = if seed % 2 == 0 { Mode::Dark } else { Mode::Light };
    let tokens = Tokens::resolve(Theme::built_in(mode), Scale::new(r.pick(&[1.0, 1.25, 1.5])).expect("a scale"));
    let mut size = [420 + 8 * r.below(40) as u32, 300 + 8 * r.below(30) as u32];
    let mut renderer = Renderer::new(&card.device, FORMAT, RendererOptions::default(), Arc::clone(&text)).expect("a renderer");
    renderer.set_backdrop(ground(&mut r, &tokens, size));
    for (i, kind) in [RampKind::Sequential, RampKind::Diverging, RampKind::Sequential, RampKind::Diverging].into_iter().enumerate() {
        let of = Tokens::resolve(Theme::built_in(if i < 2 { mode } else { Mode::Light }), Scale::ONE);
        renderer.set_ramp(RampId(i as u8), of.ramp(kind));
    }
    let art = |renderer: &mut Renderer, r: &mut Random, id: u32| {
        let [w, h] = match r.below(12) { 0 => [0, 0], 1 => [1200, 10], 2 => [600, 700], 3 => [500, 420], 4 => [330, 610], _ => [4 + r.below(90) as u32, 4 + r.below(70) as u32] };
        let pixels = picture(r, w.max(1), h.max(1));
        let _ = renderer.set_art(&card.queue, ArtId(id), &format!("art {id}"), w, h, &pixels[..(w * h * 4) as usize]);
    };
    for id in 0..12 {
        art(&mut renderer, &mut r, id);
    }
    let mut things: Vec<Thing> = Vec::new();
    let mut texture = target(card, size);
    let mut clock = 0.0;
    let mut next = 0u64;
    let calm = seed >= 1000;
    let paint = calm.then(|| r.next() as u32 | 0xff00_0000);
    for frame in 0..frames {
        let wanted = if frame == 0 { 9 } else { usize::from(r.below(if calm { 12 } else { 4 }) == 0) };
        for _ in 0..wanted {
            let first = things.is_empty();
            let layer = if first { Layer::Page } else { r.pick(&[Layer::Page, Layer::Page, Layer::Page, Layer::Chrome, Layer::Window, Layer::Overlay, Layer::Detached]) };
            let (x, y) = (r.between(-20.0, size[0] as f32 * 0.8), r.between(-20.0, size[1] as f32 * 0.8));
            let (x, y) = if r.below(3) == 0 { (x, y) } else { (x.round(), y.round()) };
            let rect = Rect::new(x, y, x + r.between(60.0, 260.0), y + r.between(50.0, 220.0));
            let id = renderer.add_widget(Placement { rect, layer }).expect("a widget");
            next += 1;
            let rows = (0..3 + r.below(9)).map(|row| (row, 0)).collect();
            let glass = (first || r.below(4) > 0).then(|| r.pick(&[0.0, 2.0]));
            let fades = r.pick(&[Fades::NONE, Fades { enter: 0.2, exit: 0.3 }]);
            things.push(Thing { id, layer, rect, scene: Scene::new(), builder: SceneBuilder::new(), rows, glass, fades, seed: r.next() ^ next, slides: true });
            build(things.last_mut().expect("one"), &text, &tokens);
        }
        if frame > 0 {
            for _ in 0..if calm { 1 } else { 1 + r.below(4) } {
                let at = r.below(things.len() as u64) as usize;
                let what = r.below(if calm { 17 } else { 20 });
                let thing = &mut things[at];
                let slot = Key(1000 + r.below(8));
                match what {
                    0..=4 => {
                        let row = r.below(thing.rows.len() as u64) as usize;
                        thing.rows[row].1 += 1;
                        build(thing, &text, &tokens);
                    }
                    5 => {
                        if thing.rows.len() > 1 && r.below(2) == 0 { thing.rows.remove(0); } else { let row = 20 + frame; thing.rows.push((row, 0)); }
                        build(thing, &text, &tokens);
                    }
                    6 => {
                        thing.rows.reverse();
                        build(thing, &text, &tokens);
                    }
                    7 => drop(thing.scene.set_transform(slot, Transform::translate(r.between(-9.0, 60.0), r.between(-9.0, 60.0)))),
                    8 => drop(thing.scene.set_nudge(slot, Nudge { by: [r.between(-4.0, 4.0), 0.0, r.between(-4.0, 4.0), 0.0], shade: r.between(-0.2, 0.2), tint: [r.between(-0.2, 0.2), 0.0, 0.1] })),
                    9 => {
                        let wave = (r.below(3) > 0).then(|| Wave::between(0.2, 1.0, 1.5).phased(r.unit()));
                        thing.scene.set_wave(slot, wave);
                    }
                    10 => thing.scene.set_fraction(r.pick(&[0.0, 0.3, 0.5, 1.0])),
                    11 => thing.scene.set_opacity(r.pick(&[0.0, 0.5, 1.0])),
                    12 => {
                        let by = r.pick(&[1.0, -17.0, 0.5]);
                        thing.rect = Rect::new(thing.rect.x0 + by, thing.rect.y0 + 3.0, thing.rect.x1 + by, thing.rect.y1 + 3.0);
                        let layer = if at > 0 && r.below(4) == 0 { r.pick(&[Layer::Page, Layer::Overlay, Layer::Window]) } else { thing.layer };
                        renderer.set_placement(thing.id, Placement { rect: thing.rect, layer }).expect("a widget");
                        if layer != thing.layer {
                            thing.layer = layer;
                            thing.builder.forget();
                            build(thing, &text, &tokens);
                        }
                    }
                    13 => renderer.set_fade(thing.id, r.pick(&[0.0, 0.4, 1.0])).expect("a widget"),
                    14 => {
                        let clip = (r.below(3) > 0).then(|| Rect::new(thing.rect.x0 + 9.5, thing.rect.y0 + 4.0, thing.rect.x1 - 20.0, thing.rect.y1 - 11.0));
                        renderer.set_clip(thing.id, clip).expect("a widget");
                    }
                    15 => renderer.raise(thing.id).expect("a widget"),
                    16 => {
                        if at == 0 {
                            continue;
                        }
                        let gone = things.remove(at);
                        renderer.remove_widget(gone.id).expect("a widget");
                    }
                    17 => {
                        let id = r.below(12) as u32;
                        art(&mut renderer, &mut r, id);
                    }
                    18 => match r.below(4) {
                        0 => renderer.set_backdrop(ground(&mut r, &tokens, size)),
                        1 => renderer.set_tier(r.pick(&[GlassTier::Full, GlassTier::Solid])),
                        2 => {
                            size = [420 + 8 * r.below(40) as u32, 300 + 8 * r.below(30) as u32];
                            texture = target(card, size);
                        }
                        _ => {
                            for id in renderer.release_art(&(0..12).map(ArtId).collect::<Vec<_>>()) {
                                art(&mut renderer, &mut r, id.0);
                            }
                        }
                    },
                    _ => {}
                }
                if things.is_empty() {
                    break;
                }
            }
        }
        if r.below(if calm { 9 } else { 2 }) == 0 {
            clock += 0.1;
            renderer.set_clock(clock);
        }
        for thing in &mut things {
            if r.below(3) == 0 {
                thing.scene.advance(0.08);
            }
            let patch = thing.scene.patch();
            if !patch.is_empty() {
                renderer.apply(thing.id, &patch).expect("a patch that fits");
            }
        }
        draw(card, &mut renderer, &texture, size, &things, &mut r, seed % 6 == 0, paint);
    }
}

const LARGE: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUV";
const FIVE: [f32; 5] = [2.0, 4.0, 7.0, 11.0, 16.0];

fn large(thing: &mut Thing, text: &TextSystem, count: usize, colour: Color) {
    let style = TypeStyle { size: 400.0, line_height: 400.0, weight: 400, tracking: 0.0, tabular: false, family: TypeFamily::Interface };
    let b = &mut thing.builder;
    b.bind(&thing.scene);
    b.slot(Key(1000), Transform::translate(0.0, 0.0));
    b.select_slot(Key(1000));
    if count > 0 {
        b.text(Key(7), Tween { from: Point::new(-300.0, 290.0), to: Point::new(-300.0, 290.0) }, &text.shape(&LARGE[..count], &style, None), colour);
    }
    thing.scene.reconcile_from(&mut thing.builder, Fades::NONE);
}

fn panes(thing: &mut Thing, r: &mut Random) {
    let b = &mut thing.builder;
    b.bind(&thing.scene);
    for (i, blur) in FIVE.into_iter().enumerate() {
        let at = r.between(0.0, 12.0);
        let rect = Rect::new(4.0 + 84.0 * i as f32 + at, at, 44.0 + 84.0 * i as f32 + at, 40.0 + at);
        b.glass(Key(1 + i as u64), rect, 6.0, &Glass { tint: colour(r).with_alpha(0.3), flat_tint: colour(r), highlight: colour(r), edge: colour(r), edge_width: 1.0, blur, source: GlassSource::Live });
    }
    thing.scene.reconcile_from(&mut thing.builder, Fades::NONE);
}

fn full(card: &Card, seed: u64, frames: u64) {
    let mut r = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..8 {
        r.next();
    }
    let text = Arc::new(TextSystem::bundled_only());
    let tokens = Tokens::resolve(Theme::built_in(if seed % 2 == 0 { Mode::Dark } else { Mode::Light }), Scale::ONE);
    let size = [480, 360];
    let mut renderer = Renderer::new(&card.device, FORMAT, RendererOptions::default(), Arc::clone(&text)).expect("a renderer");
    renderer.set_backdrop(ground(&mut r, &tokens, size));
    for (i, kind) in [RampKind::Sequential, RampKind::Diverging, RampKind::Sequential, RampKind::Diverging].into_iter().enumerate() {
        renderer.set_ramp(RampId(i as u8), tokens.ramp(kind));
    }
    for id in 0..12 {
        let pixels = picture(&mut r, 40, 30);
        renderer.set_art(&card.queue, ArtId(id), &format!("art {id}"), 40, 30, &pixels).expect("room");
    }
    let add = |renderer: &mut Renderer, layer: Layer, rect: Rect, seed: u64| Thing {
        id: renderer.add_widget(Placement { rect, layer }).expect("a widget"),
        layer,
        rect,
        scene: Scene::new(),
        builder: SceneBuilder::new(),
        rows: (0..6).map(|row| (row, 0)).collect(),
        glass: None,
        fades: Fades::NONE,
        seed,
        slides: false,
    };
    let ink = colour(&mut r);
    let mut things = vec![add(&mut renderer, Layer::Page, Rect::new(0.0, 0.0, 480.0, 360.0), 0)];
    large(&mut things[0], &text, LARGE.len(), ink);
    let texture = target(card, size);
    let freed = 3 + r.below(4);
    let mut here = true;
    for frame in 0..frames {
        if frame == 1 {
            for layer in [Layer::Page, Layer::Page, Layer::Chrome, Layer::Overlay] {
                let (x, y) = (r.between(0.0, 220.0), r.between(0.0, 160.0));
                let seed = r.next();
                things.push(add(&mut renderer, layer, Rect::new(x, y, x + r.between(120.0, 250.0), y + r.between(100.0, 190.0)), seed));
                if things.len() == 2 {
                    things[1].glass = Some(2.0);
                }
                build(things.last_mut().expect("one"), &text, &tokens);
            }
            things.push(add(&mut renderer, Layer::Window, Rect::new(20.0, 150.0, 460.0, 210.0), 0));
            panes(things.last_mut().expect("one"), &mut r);
        }
        if frame > 1 {
            let at = 1 + r.below(4) as usize;
            if r.below(3) == 0 {
                things[at].scene = Scene::new();
                things[at].builder.forget();
                things[at].seed = r.next();
                things[at].rows = (0..1 + r.below(9)).map(|row| (row, 0)).collect();
            } else {
                let row = r.below(things[at].rows.len() as u64) as usize;
                things[at].rows[row].1 += 1;
            }
            build(&mut things[at], &text, &tokens);
            if r.below(6) == 0 {
                panes(&mut things[5], &mut r);
            }
        }
        if frame == freed {
            match seed % 3 {
                0 => {
                    renderer.remove_widget(things[0].id).expect("a widget");
                    here = false;
                }
                1 => large(&mut things[0], &text, 0, ink),
                _ => {
                    things[0].scene = Scene::new();
                    things[0].builder.forget();
                    large(&mut things[0], &text, 3, ink);
                }
            }
        }
        if frame > freed && here && r.below(6) == 0 {
            large(&mut things[0], &text, r.below(9) as usize, ink);
        }
        for thing in &mut things[usize::from(!here)..] {
            let patch = thing.scene.patch();
            if !patch.is_empty() {
                renderer.apply(thing.id, &patch).expect("a patch that fits");
            }
        }
        draw(card, &mut renderer, &texture, size, &things, &mut r, seed % 2 == 0, None);
    }
}

fn draw(card: &Card, renderer: &mut Renderer, texture: &wgpu::Texture, size: [u32; 2], things: &[Thing], r: &mut Random, exports: bool, paint: Option<u32>) {
    renderer.prepare(&card.device, &card.queue);
    let mut encoder = card.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let on = |backdrop: bool| Target { view: &view, texture: Some(texture), size: (size[0], size[1]), backdrop };
    let id = renderer.tape_id();
    let whole = [0, 0, size[0], size[1]];
    let clip = if paint.is_none() && r.below(5) == 0 { [30, 20, size[0] - 44, size[1] - 31] } else { whole };
    let detached: Vec<WidgetId> = things.iter().filter(|thing| thing.layer == Layer::Detached).map(|thing| thing.id).collect();
    if exports {
        renderer.render(&card.device, &card.queue, &mut encoder, &on(true));
        tape::frame(size, None, &[tape::Step::Scene(id, true)]);
    } else {
        let mut steps = vec![tape::Step::Backdrop(id), tape::Step::Page(id, clip)];
        renderer.render_backdrop_and_page(&card.device, &card.queue, &mut encoder, &on(true), clip);
        if paint.is_some() || r.below(3) > 0 {
            let foreign = [60, 50, size[0] - 150, size[1] - 100];
            let colour = paint.unwrap_or_else(|| r.next() as u32 | 0xff00_0000);
            renderer.mark_external_dirty(foreign);
            fill(card, &mut encoder, texture, foreign, colour);
            steps.push(tape::Step::Foreign(foreign, colour));
        }
        renderer.render_above_page(&card.device, &card.queue, &mut encoder, &on(false));
        steps.push(tape::Step::Above(id));
        if !detached.is_empty() {
            renderer.render_widgets(&card.device, &card.queue, &mut encoder, &on(false), &detached, Some(clip));
            steps.push(tape::Step::Widgets(id, clip, &detached));
        }
        renderer.render_overlay(&card.device, &card.queue, &mut encoder, &on(false));
        steps.push(tape::Step::Overlay(id));
        tape::frame(size, None, &steps);
    }
    card.queue.submit([encoder.finish()]);
    tape::pixels(&card.device, &card.queue, texture);
}

fn fill(card: &Card, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture, area: [u32; 4], colour: u32) {
    let size = [area[2] - area[0], area[3] - area[1]];
    let from = target(card, size);
    let texels: Vec<u8> = colour.to_le_bytes().repeat((size[0] * size[1]) as usize);
    let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
    card.queue.write_texture(from.as_image_copy(), &texels, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size[0] * 4), rows_per_image: None }, extent);
    let to = wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d { x: area[0], y: area[1], z: 0 }, aspect: wgpu::TextureAspect::All };
    encoder.copy_texture_to_texture(from.as_image_copy(), to, extent);
}

fn vectors() {
    let mut r = Random(0x5eed_cafe_f00d_1234);
    for _ in 0..20_000 {
        let size = (64 + r.below(1900) as u32, 64 + r.below(1100) as u32);
        let count = r.below(12);
        let rects: Vec<(Rect, f32)> = (0..count).map(|_| {
            let (x, y) = (r.between(-60.0, size.0 as f32 + 20.0), r.between(-60.0, size.1 as f32 + 20.0));
            let (x, y) = if r.below(2) == 0 { (x.round(), y.round()) } else { (x, y) };
            (Rect::new(x, y, x + r.between(-3.0, 400.0), y + r.between(-3.0, 260.0)), r.pick(&[2.0, 9.0, 18.0, 18.0]))
        }).collect();
        let told: Vec<String> = rects.iter().map(|(rect, blur)| [rect.x0, rect.y0, rect.x1, rect.y1, *blur].map(|v| format!("{:08x}", v.to_bits())).join(" ")).collect();
        let found: Vec<String> = scene_render::reference_regions(rects, size).iter().map(|(area, blur)| format!("{} {} {} {} {:08x} {:08x}", area[0], area[1], area[2], area[3], blur[0].to_bits(), blur[1].to_bits())).collect();
        println!("regions\t{} {}\t{}\t{}", size.0, size.1, told.join(","), found.join(","));
    }
    for _ in 0..20_000 {
        let (sigma, texel) = (if r.below(9) == 0 { r.between(0.0, 400.0) } else { r.between(0.0, 60.0) }, r.pick(&[1.0, 2.0]));
        let words: Vec<String> = scene_render::reference_blur(sigma, texel).iter().map(|word| format!("{word:08x}")).collect();
        println!("blur\t{:08x} {:08x}\t{}", sigma.to_bits(), texel.to_bits(), words.join(" "));
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("vectors") {
        return vectors();
    }
    let mut words = std::env::args().skip(1).map(|word| word.parse::<u64>().expect("a number"));
    let (first, count, frames) = (words.next().unwrap_or(1), words.next().unwrap_or(1), words.next().unwrap_or(12));
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::VULKAN, ..wgpu::InstanceDescriptor::new_without_display_handle() });
    let options = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() };
    let adapter = pollster::block_on(instance.request_adapter(&options)).expect("a card");
    println!("{}", adapter.get_info().name);
    let asked = wgpu::DeviceDescriptor { required_limits: adapter.limits(), ..Default::default() };
    let (device, queue) = pollster::block_on(adapter.request_device(&asked)).expect("a device");
    let card = Card { device, queue };
    for seed in first..first + count {
        if seed >= 2000 { full(&card, seed, frames) } else { session(&card, seed, frames) }
    }
}
