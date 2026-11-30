use app_harness::page::PageConfig;
use app_harness::{Gpu, Look, Offscreen};
use scene_marks::{Color, Key, Point, Rect, RectStyle, SceneBuilder, TextMeasure};
use scene_render::{BackdropSpec, Layer, Placement};
use scene_style::TypeStyle;
use scene_render::{GlassTier, RendererOptions};
use scene_style::Mode;
use scene_text::TextSystem;
use std::path::PathBuf;
use std::sync::Arc;

fn main() {
    let mut cfg = PageConfig::default();
    let mut out = PathBuf::from("scene.png");
    let mut seconds = 0.5f64;
    let mut tier = GlassTier::Full;
    let mut crop: Option<[u32; 4]> = None;
    let mut gamma: Option<(f32, f32)> = None;
    let mut sample: Option<Mode> = None;
    let mut darken: Option<(f32, f32)> = None;
    let mut bench: Option<usize> = None;
    let mut every: Option<usize> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut v = || args.next().unwrap_or_else(|| panic!("{a} needs a value"));
        match a.as_str() {
            "--theme" => cfg.mode = if v() == "light" { Mode::Light } else { Mode::Dark },
            "--scale" => cfg.scale = v().parse().expect("scale"),
            "--size" => {
                let s = v();
                let (w, h) = s.split_once('x').expect("WxH");
                cfg.size = (w.parse().expect("width"), h.parse().expect("height"));
            }
            "--out" => out = PathBuf::from(v()),
            "--seconds" => seconds = v().parse().expect("seconds"),
            "--speed" => cfg.hours_per_second = v().parse().expect("hours per second"),
            "--tier" => tier = if v() == "flat" { GlassTier::Flat } else { GlassTier::Full },
            "--no-overlay" => cfg.overlay = false,
            "--page" => cfg.family = v() == "family",
            "--darken" => {
                let s = v();
                let (d, l) = s.split_once(',').expect("dark,light");
                darken = Some((d.parse().expect("darkening"), l.parse().expect("darkening")));
            }
            "--bench" => bench = Some(v().parse().expect("batches")),
            "--every" => every = Some(v().parse().expect("frames between pictures")),
            "--text-sample" => sample = Some(if v() == "light" { Mode::Light } else { Mode::Dark }),
            "--crop" => {
                let p: Vec<u32> = v().split(',').map(|x| x.parse().expect("crop")).collect();
                crop = Some([p[0], p[1], p[2], p[3]]);
            }
            "--gamma" => {
                let s = v();
                let (d, l) = s.split_once(',').expect("dark,light");
                gamma = Some((d.parse().expect("gamma"), l.parse().expect("gamma")));
            }
            x => panic!("unknown argument {x}"),
        }
    }
    let gpu = Gpu::new().expect("GPU");
    let (dd, dl) = darken.unwrap_or(app_harness::page::STEM_DARKENING);
    let text = Arc::new(TextSystem::new().with_stem_darkening(dd, dl));
    if let Some(sample) = sample {
        text_sample(&gpu, &text, sample, cfg.scale, gamma.unwrap_or(app_harness::page::text_gamma()), &out);
        return;
    }
    let mut page = app_harness::open_page(cfg);
    if let Some(batches) = bench {
        for _ in 0..60 {
            page.step(1.0 / 60.0, &text, &mut |_, _, _| {});
        }
        let mut best = [f64::MAX; 5];
        for _ in 0..batches {
            let mut phases = [0.0f64; 4];
            let t = std::time::Instant::now();
            for _ in 0..60 {
                let s = page.step(1.0 / 60.0, &text, &mut |_, _, _| {});
                for (a, b) in phases.iter_mut().zip(s.phases.unwrap_or_default()) {
                    *a += b;
                }
            }
            let total = t.elapsed().as_secs_f64();
            let row = [total, phases[0], phases[1], phases[2], phases[3]];
            if row[0] < best[0] {
                best = row;
            }
        }
        let ms = best.map(|v| v * 1000.0 / 60.0);
        println!("best step ms/frame {:.3} (layout+build {:.3}, reconcile {:.3}, pose {:.3}, advance+patch {:.3})", ms[0], ms[1], ms[2], ms[3], ms[4]);
        return;
    }
    let mut off = Offscreen::new(&gpu, cfg.size, RendererOptions::default(), text.clone());
    let look = page.look();
    off.renderer.set_backdrop(look.backdrop);
    off.renderer.set_tier(tier);
    let g = gamma.unwrap_or(look.text_gamma);
    off.renderer.set_text_gamma(g.0, g.1);
    for (id, r) in page.ramps() {
        off.renderer.set_ramp(id, r);
    }
    for (id, w, h, px) in page.flags() {
        if let Err(e) = off.renderer.set_art(&gpu.queue, id, &format!("art {}", id.0), w, h, &px) {
            eprintln!("warning: art {} ({w}x{h}) shows the placeholder: {e}", id.0);
        }
    }
    let ids: Vec<_> = page.placements().into_iter().map(|p| off.renderer.add_widget(p).expect("a widget handle")).collect();
    let frames = (seconds * 60.0).round().max(1.0) as usize;
    for f in 0..frames {
        page.step(1.0 / 60.0, &text, &mut |i, _, p| off.renderer.apply(ids[i], &p).expect("a widget patch applies"));
        if let Some(n) = every.filter(|n| *n > 0 && (f + 1) % n == 0) {
            let stem = out.file_stem().and_then(|s| s.to_str()).unwrap_or("frame");
            let path = out.with_file_name(format!("{stem}-{:05}.png", (f + 1) / n));
            let shot = off.shot(&gpu);
            let shot = match crop {
                Some([x, y, w, h]) => shot.crop(x, y, w, h),
                None => shot,
            };
            shot.write_png(&path).expect("write frame");
        }
    }
    let shot = off.shot(&gpu);
    let shot = match crop {
        Some([x, y, w, h]) => shot.crop(x, y, w, h),
        None => shot,
    };
    shot.write_png(&out).expect("write PNG");
    let m = off.renderer.memory();
    println!("wrote {} ({}x{}) on {}; instances {}; atlas {:?}; memory {:?}", out.display(), shot.width, shot.height, gpu.adapter.name, off.renderer.instance_count(), off.renderer.atlas_stats(), m);
}

fn text_sample(gpu: &Gpu, text: &Arc<TextSystem>, mode: Mode, scale: f32, gamma: (f32, f32), out: &std::path::Path) {
    let (bg, zebra, ink) = match mode {
        Mode::Dark => (Color::hex(0x171a21), Color::hex(0x1d212a), Color::hex(0xe6e8ee)),
        Mode::Light => (Color::hex(0xffffff), Color::hex(0xf3f4f7), Color::hex(0x161a21)),
    };
    let size = ((360.0 * scale).round() as u32, (150.0 * scale).round() as u32);
    let names = ["Valbel", "Sendra", "Keszelzel", "Kesprais Union", "Isostost"];
    let figures = ["3,177,878", "7,740,974", "2,734,624", "6,358,066", "3,315,580"];
    let row = (29.0 * scale).round();
    let name_style = TypeStyle { size: 12.0 * scale, line_height: 18.0 * scale, weight: 400, tracking: 0.0, tabular: false };
    let fig_style = TypeStyle { size: 13.0 * scale, line_height: 18.0 * scale, weight: 400, tracking: 0.0, tabular: true };
    let mut b = SceneBuilder::new();
    let mut layout = String::from("[");
    let hex = |c: Color| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    for i in 0..5 {
        let y0 = i as f32 * row;
        if i % 2 == 1 {
            b.rect(Key::of(("zebra", i)), Rect::new(0.0, y0, size.0 as f32, y0 + row), &RectStyle::fill(zebra));
        }
        let base = (y0 + row * 0.68).round();
        let nx = (40.0 * scale).round();
        let n = text.shape(names[i], &name_style, None);
        b.text(Key::of(("n", i)), Point::new(nx, base), &n, ink);
        layout.push_str(&format!("{{\"s\":\"{}\",\"x\":{},\"y\":{},\"px\":{},\"c\":\"{}\"}},", names[i], nx, base, name_style.size, hex(ink)));
        let f = text.shape(figures[i], &fig_style, None);
        let fx = ((300.0 * scale) - f.width).round();
        b.text(Key::of(("f", i)), Point::new(fx, base), &f, ink);
        for (ch, g) in figures[i].chars().zip(&f.glyphs) {
            layout.push_str(&format!("{{\"s\":\"{}\",\"x\":{},\"y\":{},\"px\":{},\"c\":\"{}\"}},", ch, fx + g.x as f32, base, fig_style.size, hex(ink)));
        }
    }
    layout.pop();
    layout.push(']');
    let look = Look {
        backdrop: BackdropSpec { canvas: bg, lights: Vec::new(), light_blur: 1.0, saturation: 1.0, live_margin: 0.0 },
        tier: scene_render::GlassTier::Full,
        text_gamma: gamma,
    };
    let placement = Placement { rect: Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32), layer: Layer::Page };
    let shot = app_harness::render_scenes(gpu, text, size, &look, &[], vec![(placement, b.finish())]);
    shot.write_png(out).expect("write PNG");
    std::fs::write(out.with_extension("json"), format!("{{\"w\":{},\"h\":{},\"bg\":\"{}\",\"zebra\":\"{}\",\"row\":{},\"items\":{}}}", size.0, size.1, hex(bg), hex(zebra), row, layout)).expect("write layout");
    println!("wrote {}", out.display());
}
