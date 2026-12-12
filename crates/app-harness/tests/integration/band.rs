use app_harness::{Gpu, Offscreen, Shot, golden};
use scene_marks::{Area, AreaPaint, BandEdges, BandStyle, Build, Color, Fades, Hatch, Key, Rect, RectStyle, Scene, SceneBuilder, Tween};
use scene_render::{Layer, Placement, RendererOptions};
use scene_text::TextSystem;
use std::sync::{Arc, Mutex, OnceLock};

const SIZE: (u32, u32) = (240, 120);
const GROUND: u32 = 0x1b1f27;
const FILL: u32 = 0x3d8bf0;

fn gpu() -> std::sync::MutexGuard<'static, Gpu> {
    static GPU: OnceLock<Mutex<Gpu>> = OnceLock::new();
    GPU.get_or_init(|| Mutex::new(Gpu::new().expect("a GPU adapter for offscreen rendering"))).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn render(off: &mut Offscreen, gpu: &Gpu, size: (u32, u32), build: Build, fraction: f32) -> Shot {
    off.resize(gpu, size);
    let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32), layer: Layer::Page }).expect("a widget handle");
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    scene.set_fraction(fraction);
    off.renderer.apply(id, &scene.patch()).expect("the patch applies");
    let shot = off.shot(gpu);
    off.renderer.remove_widget(id).expect("the widget removes");
    shot
}

fn ground(b: &mut SceneBuilder, size: (u32, u32)) {
    b.rect(Key::of("ground"), Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32), &RectStyle::fill(Color::hex(GROUND)));
}

fn block(s: &Shot, x0: u32, y0: u32, w: u32, h: u32) -> Vec<u8> {
    (y0..y0 + h).flat_map(|y| {
        let at = ((y * s.width + x0) * 4) as usize;
        s.rgba[at..at + (w * 4) as usize].to_vec()
    }).collect()
}

fn checked(name: &str, shot: &Shot) {
    if let Some(dir) = std::env::var_os("BATTLEPLAN_CAPTURES") {
        shot.write_png(&std::path::PathBuf::from(dir).join(format!("{name}.png"))).expect("write capture");
    }
    golden(name, shot);
}

fn hatch() -> Hatch {
    Hatch { pitch: 5.0, width: 1.0, radius: 0.0, line: Color::hex(0x9aa3b0).with_alpha(0.6), ground: Color::hex(0x9aa3b0).with_alpha(0.08) }
}

fn curved(b: &mut SceneBuilder, k: f32) {
    let s = |v: f32| v * k;
    let fill = Color::hex(FILL).with_alpha(0.55);
    let style = BandStyle::solid(fill).curvature(0.5);
    b.band(Key::of("wide"), (s(12.0), s(228.0)), BandEdges { a0: s(8.0), a1: s(40.0), b0: s(60.0), b1: s(92.0) }, &style);
    b.band(Key::of("thin"), (s(12.0), s(228.0)), BandEdges { a0: s(100.0), a1: s(103.0), b0: s(14.0), b1: s(17.0) }, &style);
    let tween = Tween::new(BandEdges { a0: s(50.0), a1: s(58.0), b0: s(98.0), b1: s(112.0) }, BandEdges { a0: s(70.0), a1: s(80.0), b0: s(20.0), b1: s(24.0) });
    b.band(Key::of("moving"), (s(12.0), s(228.0)), tween, &BandStyle::solid(Color::hex(0xe0794a).with_alpha(0.7)).curvature(0.5));
    let h = Hatch { pitch: s(5.0), width: s(1.0), ..hatch() };
    b.band(Key::of("hatched"), (s(60.0), s(180.0)), BandEdges { a0: s(64.0), a1: s(74.0), b0: s(100.0), b1: s(110.0) }, &BandStyle::hatch(h).curvature(0.5));
}

fn pixel(s: &Shot, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * s.width + x) * 4) as usize;
    [s.rgba[at], s.rgba[at + 1], s.rgba[at + 2], s.rgba[at + 3]]
}

#[test]
fn bands_match_goldens_and_invariants() {
    let gpu = gpu();
    let mut off = Offscreen::new(&gpu, SIZE, RendererOptions::default(), Arc::new(TextSystem::bundled_only()));

    {
        let mut b = SceneBuilder::new();
        ground(&mut b, SIZE);
        let fill = Color::hex(FILL);
        b.area(Key::of("sloped top"), Area { x0: 10.0, x1: 100.0, top0: 12.5, top1: 47.25, bottom: 54.0 }, &AreaPaint::Solid(fill));
        b.band(Key::of("band, sloped top"), (130.0, 220.0), BandEdges { a0: 12.5, a1: 54.0, b0: 47.25, b1: 54.0 }, &BandStyle::solid(fill));
        b.area(Key::of("sloped bottom"), Area { x0: 10.0, x1: 100.0, top0: 110.5, top1: 76.75, bottom: 64.0 }, &AreaPaint::Solid(fill));
        b.band(Key::of("band, sloped bottom"), (130.0, 220.0), BandEdges { a0: 64.0, a1: 110.5, b0: 64.0, b1: 76.75 }, &BandStyle::solid(fill));
        let shot = render(&mut off, &gpu, SIZE, b.finish(), 0.0);
        checked("band_straight_beside_trapezoid", &shot);
        assert_eq!(block(&shot, 4, 4, 104, 112), block(&shot, 124, 4, 104, 112), "a straight band covers every pixel exactly as the trapezoid with the same edges");
    }

    for (k, name) in [(1.0, "1"), (1.5, "1.5")] {
        let size = ((SIZE.0 as f32 * k) as u32, (SIZE.1 as f32 * k) as u32);
        let mut b = SceneBuilder::new();
        ground(&mut b, size);
        curved(&mut b, k);
        checked(&format!("band_curved_{name}"), &render(&mut off, &gpu, size, b.finish(), 0.5));
    }

    {
        let (from, to) = (BandEdges { a0: 10.0, a1: 30.0, b0: 80.0, b1: 100.0 }, BandEdges { a0: 60.0, a1: 64.0, b0: 20.0, b1: 50.0 });
        let mut one = |edges: Tween<BandEdges>, fraction: f32| {
            let mut b = SceneBuilder::new();
            ground(&mut b, SIZE);
            b.band(Key::of("band"), (20.0, 220.0), edges, &BandStyle::solid(Color::hex(FILL)).curvature(0.5));
            render(&mut off, &gpu, SIZE, b.finish(), fraction)
        };
        assert!(one(Tween::new(from, to), 0.0) == one(Tween::from(from), 0.0), "at fraction 0 the band is its first reading");
        assert!(one(Tween::new(from, to), 1.0) == one(Tween::from(to), 0.0), "at fraction 1 it is its second");
        assert!(one(Tween::new(from, to), 0.5) == one(Tween::from(from.lerp(to, 0.5)), 0.0), "between, every edge is interpolated together");
    }

    {
        let clip = Rect::new(60.0, 30.0, 180.0, 90.0);
        let mut plain = SceneBuilder::new();
        ground(&mut plain, SIZE);
        let without = render(&mut off, &gpu, SIZE, plain.finish(), 0.0);
        let mut b = SceneBuilder::new();
        ground(&mut b, SIZE);
        let c = b.clip(clip);
        b.set_clip(c);
        b.band(Key::of("band"), (0.0, 240.0), BandEdges { a0: 0.0, a1: 120.0, b0: 0.0, b1: 120.0 }, &BandStyle::hatch(hatch()).curvature(0.5));
        let with = render(&mut off, &gpu, SIZE, b.finish(), 0.0);
        for y in 0..SIZE.1 {
            for x in 0..SIZE.0 {
                let inside = (x as f32) >= clip.x0 && (x as f32) < clip.x1 && (y as f32) >= clip.y0 && (y as f32) < clip.y1;
                let at = ((y * SIZE.0 + x) * 4) as usize;
                if !inside {
                    assert_eq!(with.rgba[at..at + 4], without.rgba[at..at + 4], "pixel ({x}, {y}) outside the clip changed");
                }
            }
        }
        assert!(with != without, "the band is drawn inside its clip");
    }

    {
        let mut page = |band: &dyn Fn(&mut SceneBuilder), fraction: f32| {
            let mut b = SceneBuilder::new();
            ground(&mut b, SIZE);
            band(&mut b);
            render(&mut off, &gpu, SIZE, b.finish(), fraction)
        };
        let without = page(&|_| {}, 0.0);
        let flat = BandEdges { a0: 20.5, a1: 20.5, b0: 20.5, b1: 20.5 };
        let fill = BandStyle::solid(Color::hex(FILL));
        let collapsed = page(&|b| b.band(Key::of("collapsed"), (0.0, 100.0), flat, &fill), 0.0);
        assert!(collapsed == without, "a band of zero area covers nothing; at (25, 20) it gave {:?} over {:?}", pixel(&collapsed, 25, 20), pixel(&without, 25, 20));
        let wide = BandEdges { a0: 10.5, a1: 30.5, b0: 10.5, b1: 30.5 };
        let vanishing = page(&|b| b.band(Key::of("vanishing"), (0.0, 100.0), Tween::new(wide, flat), &fill), 1.0);
        assert!(vanishing == without, "a tween posed where it collapses covers nothing; at (25, 20) it gave {:?}", pixel(&vanishing, 25, 20));
        let mut scene = Scene::new();
        let mut b = SceneBuilder::new();
        b.own(Some((Key::of("collapsed"), scene_marks::Reach::EXACT)));
        b.band(Key::of("collapsed"), (0.0, 100.0), flat, &fill);
        b.own(None);
        scene.reconcile(b.finish(), Fades::NONE);
        assert_eq!(scene.hit(scene_marks::Point::new(25.5, 20.5)), None, "and hits nothing");
        let thick = 128.0 / 255.0;
        let thin = BandEdges { a0: 40.5 - thick / 2.0, a1: 40.5 + thick / 2.0, b0: 40.5 - thick / 2.0, b1: 40.5 + thick / 2.0 };
        let sub = page(&|b| b.band(Key::of("thin"), (0.0, 100.0), thin, &fill), 0.0);
        let full = BandEdges { a0: 30.0, a1: 50.0, b0: 30.0, b1: 50.0 };
        let faint = page(&|b| b.band(Key::of("faint"), (0.0, 100.0), full, &BandStyle::solid(Color::hex(FILL).with_alpha(thick))), 0.0);
        let (a, f) = (pixel(&sub, 50, 40), pixel(&faint, 50, 40));
        assert!(a.iter().zip(&f).all(|(x, y)| x.abs_diff(*y) <= 1), "a band thinner than a pixel covers it in proportion to its thickness: {a:?} against {f:?} at {thick} coverage");
    }

    {
        let mut plain = SceneBuilder::new();
        ground(&mut plain, SIZE);
        let without = render(&mut off, &gpu, SIZE, plain.finish(), 0.0);
        let mut b = SceneBuilder::new();
        ground(&mut b, SIZE);
        b.band(Key::of("crossed"), (0.0, 100.0), BandEdges { a0: 10.0, a1: 30.0, b0: 30.0, b1: 10.0 }, &BandStyle::solid(Color::hex(FILL)));
        let with = render(&mut off, &gpu, SIZE, b.finish(), 0.0);
        assert!(with == without, "a crossed band draws nothing; at (25, 20) it gave {:?}", pixel(&with, 25, 20));
    }
}
