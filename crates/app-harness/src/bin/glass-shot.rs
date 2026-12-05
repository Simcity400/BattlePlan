use app_harness::{FORMAT, Gpu, Shot};
use scene_marks::{ArtId, Build, Color, Fades, Glass, GlassSource, Key, Point, Rect, RectStyle, Scene, SceneBuilder, TextMeasure};
use scene_render::{BackdropSpec, GlassTier, Layer, Placement, Renderer, RendererOptions, Target, WidgetId};
use scene_style::{ColourRole, GlassSurface, Material, Mode, Scale, Theme, Tokens, TypeRole};
use scene_text::TextSystem;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const LOGICAL: (f32, f32) = (960.0, 600.0);
const MAP: (u32, u32) = (1024, 640);
const MAP_ART: ArtId = ArtId(1);
const TEXT_ROLES: [ColourRole; 7] = [
    ColourRole::TextPrimary,
    ColourRole::TextSecondary,
    ColourRole::TextTertiary,
    ColourRole::AccentInk,
    ColourRole::TextNegative,
    ColourRole::TextPositive,
    ColourRole::TextWarning,
];
const LEVELS: [GlassSurface; 4] = [GlassSurface::Chrome, GlassSurface::Panel, GlassSurface::Overlay, GlassSurface::Window];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Content {
    White,
    Black,
    Chart,
    Map,
    Gradient,
}

impl Content {
    const ALL: [Content; 4] = [Content::White, Content::Black, Content::Chart, Content::Map];

    fn name(self) -> &'static str {
        match self {
            Content::White => "white",
            Content::Black => "black",
            Content::Chart => "chart",
            Content::Map => "map",
            Content::Gradient => "gradient",
        }
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("FAILED {e}");
        std::process::exit(1);
    }
}

fn gpu() -> Result<Gpu, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let low = std::env::var("BATTLEPLAN_GLASS_GPU").is_ok_and(|v| v == "low");
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: if low { wgpu::PowerPreference::LowPower } else { wgpu::PowerPreference::HighPerformance },
        ..Default::default()
    }))
    .map_err(|e| format!("no GPU adapter: {e}"))?;
    let info = adapter.get_info();
    let wanted = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    let features = adapter.features() & wanted;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_features: features, ..Default::default() }))
        .map_err(|e| format!("no GPU device on {}: {e}", info.name))?;
    Ok(Gpu { device, queue, adapter: info })
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let what = args.next().ok_or("glass-shot captures|bench --out <path>")?;
    let mut out = PathBuf::from("glass");
    let mut runs = 3usize;
    let mut frames = 240usize;
    while let Some(a) = args.next() {
        let mut v = || args.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--out" => out = PathBuf::from(v()?),
            "--runs" => runs = v()?.parse().map_err(|_| "runs")?,
            "--frames" => frames = v()?.parse().map_err(|_| "frames")?,
            x => return Err(format!("unknown argument {x}")),
        }
    }
    let gpu = gpu()?;
    eprintln!("adapter: {} ({:?})", gpu.adapter.name, gpu.adapter.backend);
    let text = Arc::new(TextSystem::bundled_only());
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    match what.as_str() {
        "captures" => captures(&gpu, &text, &out),
        "bench" => bench(&gpu, &text, &out, runs, frames),
        x => Err(format!("unknown mode {x}")),
    }
}

struct Frame {
    renderer: Renderer,
    texture: wgpu::Texture,
    readback: wgpu::Buffer,
    size: (u32, u32),
    widgets: Vec<(WidgetId, Scene)>,
}

impl Frame {
    fn new(gpu: &Gpu, text: &Arc<TextSystem>, t: &Tokens, size: (u32, u32), tier: GlassTier) -> Self {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glass target"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let stride = (size.0 * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("glass readback"),
            size: u64::from(stride * size.1),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let options = RendererOptions { art_page: 2048, art_budget: 2048 * 2048 * 4, ..RendererOptions::default() };
        let mut renderer = Renderer::new(&gpu.device, FORMAT, options, text.clone()).expect("renderer options the device supports");
        let blur = t.blur.get(scene_style::BlurRole::Overlay);
        renderer.set_backdrop(BackdropSpec::ambient(&t.backdrop(), t.glass_saturation, blur * 2.0));
        renderer.set_tier(tier);
        renderer.set_art(&gpu.queue, MAP_ART, "map", MAP.0, MAP.1, &map_image(t.mode)).expect("the map uploads");
        Frame { renderer, texture, readback, size, widgets: Vec::new() }
    }

    fn add(&mut self, layer: Layer, build: Build) -> usize {
        let rect = Rect::new(0.0, 0.0, self.size.0 as f32, self.size.1 as f32);
        let id = self.renderer.add_widget(Placement { rect, layer }).expect("a widget handle");
        let mut scene = Scene::new();
        scene.reconcile(build, Fades::NONE);
        self.renderer.apply(id, &scene.patch()).expect("the patch applies");
        self.widgets.push((id, scene));
        self.widgets.len() - 1
    }

    fn replace(&mut self, i: usize, build: Build) {
        let (id, scene) = &mut self.widgets[i];
        scene.reconcile(build, Fades::NONE);
        self.renderer.apply(*id, &scene.patch()).expect("the patch applies");
    }

    fn encode(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder) {
        self.renderer.prepare(&gpu.device, &gpu.queue);
        let view = self.texture.create_view(&Default::default());
        let target = Target { view: &view, texture: Some(&self.texture), size: self.size, backdrop: true };
        self.renderer.render(&gpu.device, &gpu.queue, encoder, &target);
    }

    fn shot(&mut self, gpu: &Gpu) -> Shot {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        self.encode(gpu, &mut encoder);
        let (w, h) = self.size;
        let stride = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &self.readback, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        gpu.queue.submit([encoder.finish()]);
        let slice = self.readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU poll");
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        {
            let data = slice.get_mapped_range().expect("mapped readback");
            for row in 0..h {
                let a = (row * stride) as usize;
                rgba.extend_from_slice(&data[a..a + (w * 4) as usize]);
            }
        }
        self.readback.unmap();
        for p in rgba.chunks_exact_mut(4) {
            p[3] = 255;
        }
        Shot { width: w, height: h, rgba }
    }
}

fn tokens(mode: Mode, scale: f32) -> Tokens {
    Tokens::resolve(Theme::built_in(mode), Scale::new(scale).expect("a positive scale"))
}

fn map_image(mode: Mode) -> Vec<u8> {
    let (w, h) = MAP;
    let hash = |x: i32, y: i32, s: u32| -> f32 {
        let mut n = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263) ^ s.wrapping_mul(2_246_822_519);
        n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
        ((n ^ (n >> 16)) & 0xffff) as f32 / 65535.0
    };
    let value = |x: f32, y: f32, s: u32| {
        let (xi, yi) = (x.floor() as i32, y.floor() as i32);
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
        let a = hash(xi, yi, s) + (hash(xi + 1, yi, s) - hash(xi, yi, s)) * sx;
        let b = hash(xi, yi + 1, s) + (hash(xi + 1, yi + 1, s) - hash(xi, yi + 1, s)) * sx;
        a + (b - a) * sy
    };
    let fbm = |x: f32, y: f32| (0..5).map(|o| value(x * (1 << o) as f32, y * (1 << o) as f32, o) / (1 << o) as f32).sum::<f32>() / 1.9375;
    let sites: Vec<(f32, f32, [u8; 3])> = (0..36)
        .map(|i| {
            let palette: [[u8; 3]; 9] = [[196, 92, 78], [86, 140, 196], [214, 190, 92], [112, 168, 98], [168, 108, 178], [236, 236, 228], [92, 178, 170], [206, 132, 64], [250, 250, 250]];
            (hash(i, 7, 11) * w as f32, hash(i, 3, 13) * h as f32, palette[i as usize % palette.len()])
        })
        .collect();
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32, y as f32);
            let height = fbm(fx / 160.0, fy / 160.0);
            let mut d = [(f32::MAX, 0usize), (f32::MAX, 0usize)];
            for (i, s) in sites.iter().enumerate() {
                let dd = (s.0 - fx).powi(2) + (s.1 - fy).powi(2);
                if dd < d[0].0 {
                    d[1] = d[0];
                    d[0] = (dd, i);
                } else if dd < d[1].0 {
                    d[1] = (dd, i);
                }
            }
            let border = d[1].0.sqrt() - d[0].0.sqrt() < 1.6;
            let rgb: [u8; 3] = if height < 0.47 {
                let deep = ((0.47 - height) * 4.0).clamp(0.0, 1.0);
                let sea = if mode == Mode::Dark { [16.0, 36.0, 64.0] } else { [118.0, 162.0, 204.0] };
                sea.map(|c| (c * (1.0 - 0.55 * deep)) as u8)
            } else if fy < 110.0 + 40.0 * value(fx / 90.0, 0.5, 3) {
                [252, 252, 252]
            } else if border {
                [24, 24, 28]
            } else {
                let c = sites[d[0].1].2;
                let shade = 0.82 + 0.3 * (height - 0.47);
                c.map(|v| (f32::from(v) * shade).clamp(0.0, 255.0) as u8)
            };
            out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    out
}

fn content(t: &Tokens, text: &TextSystem, kind: Content, size: (u32, u32), pan: f32) -> Build {
    let (w, h) = (size.0 as f32, size.1 as f32);
    let s = t.scale.factor();
    let mut b = SceneBuilder::new();
    match kind {
        Content::White => b.rect(Key::of("bg"), Rect::new(0.0, 0.0, w, h), &RectStyle::fill(Color::hex(0xffffff))),
        Content::Black => b.rect(Key::of("bg"), Rect::new(0.0, 0.0, w, h), &RectStyle::fill(Color::hex(0x000000))),
        Content::Gradient => {
            let steps = 480;
            for i in 0..steps {
                let x0 = w * i as f32 / steps as f32;
                let x1 = w * (i + 1) as f32 / steps as f32;
                let v = (i as f32 / steps as f32 * 48.0) as u8;
                b.rect(Key::of(("g", i)), Rect::new(x0, 0.0, x1, h), &RectStyle::fill(Color::rgba(v, v, v.saturating_add(4), 255)));
            }
        }
        Content::Map => {
            let scale = (w / MAP.0 as f32).max(h / MAP.1 as f32) * 1.15;
            let (mw, mh) = (MAP.0 as f32 * scale, MAP.1 as f32 * scale);
            b.art(Key::of("map"), Rect::new(-pan, -pan * 0.4, mw - pan, mh - pan * 0.4), MAP_ART, 0.0, Color::hex(0xffffff));
        }
        Content::Chart => {
            b.rect(Key::of("bg"), Rect::new(0.0, 0.0, w, h), &RectStyle::fill(t.colour(ColourRole::SurfaceCanvas).into()));
            let n = 96;
            for i in 0..n {
                let x0 = w * i as f32 / n as f32 - pan;
                let x1 = x0 + w / n as f32 * 0.7;
                let v = 0.5 + 0.45 * ((i as f32 * 0.37).sin() * (i as f32 * 0.11).cos());
                let c: Color = t.series.slot(i % 8).expect("a series slot").into();
                b.rect(Key::of(("bar", i)), Rect::new(x0, h * (1.0 - v), x1, h), &RectStyle::fill(c));
            }
            for k in 0..6 {
                let c: Color = t.series.slot(k + 2).expect("a series slot").into();
                let mut prev: Option<Point> = None;
                for i in 0..120 {
                    let x = w * i as f32 / 119.0;
                    let y = h * (0.2 + 0.12 * k as f32) + 40.0 * s * ((i as f32 * 0.21 + k as f32 + pan * 0.02).sin());
                    let p = Point::new(x, y);
                    if let Some(q) = prev {
                        b.line(Key::of(("line", k, i)), (q, p), 2.0 * s, c);
                    }
                    prev = Some(p);
                }
            }
            for k in 0..12 {
                let y = h * k as f32 / 12.0;
                b.rect(Key::of(("stripe", k)), Rect::new(0.0, y, w, y + 6.0 * s), &RectStyle::fill(if k % 2 == 0 { Color::hex(0xffffff) } else { Color::hex(0x000000) }));
            }
            let style = t.type_scale.get(TypeRole::Body);
            for k in 0..14 {
                let label = text.shape(&format!("Divisions {}", 1200 + k * 37), &style, None);
                b.text(Key::of(("label", k)), Point::new(40.0 * s + (k % 4) as f32 * 230.0 * s - pan, 30.0 * s + k as f32 * 40.0 * s), &label, Color::hex(if k % 2 == 0 { 0xffffff } else { 0x101010 }));
            }
        }
    }
    b.finish()
}

fn material(t: &Tokens, level: GlassSurface, glass_chrome: bool) -> Material {
    let m = t.material(level);
    if glass_chrome && level == GlassSurface::Chrome { Material { solid: false, ..m } } else { m }
}

fn reference(t: &Tokens, level: GlassSurface) -> Material {
    let s = t.scale.factor();
    let dark = t.mode == Mode::Dark;
    let m = t.material(level);
    let ink = t.colour(ColourRole::TextPrimary);
    let shadow = |y: f32, blur: f32, spread: f32, alpha: f32| scene_style::ShadowLayer { x: 0.0, y: y * s, blur: blur * s, spread: spread * s, colour: scene_style::Colour::opaque(scene_style::Srgb8::new(0, 0, 0)).with_alpha(alpha) };
    let none = scene_style::ShadowLayer { x: 0.0, y: 0.0, blur: 0.0, spread: 0.0, colour: scene_style::Colour::opaque(scene_style::Srgb8::new(0, 0, 0)).with_alpha(0.0) };
    let (alpha, radius, lift) = match (level, dark) {
        (GlassSurface::Window, true) => (0.80, 16.0, shadow(24.0, 72.0, -20.0, 0.90)),
        (GlassSurface::Window, false) => (0.80, 16.0, shadow(24.0, 64.0, -24.0, 0.65)),
        (_, true) => (0.836, 8.0, shadow(18.0, 44.0, -18.0, 0.80)),
        (_, false) => (0.836, 8.0, shadow(16.0, 40.0, -18.0, 0.55)),
    };
    Material {
        solid: false,
        tint: m.tint.with_alpha(alpha),
        blur: if dark { 16.0 } else { 12.0 } * s,
        saturation: if dark { 1.08 } else { 1.14 },
        window: [0.0, 1.0],
        edge: ink.with_alpha(0.10),
        highlight: if dark && level == GlassSurface::Window { scene_style::Colour::opaque(scene_style::Srgb8::new(255, 255, 255)).with_alpha(0.04) } else { m.highlight },
        radius: radius * s,
        shadow: [lift, none],
        ..m
    }
}

fn card_rects(t: &Tokens) -> Vec<(GlassSurface, Rect)> {
    let s = t.scale.factor();
    LEVELS
        .iter()
        .enumerate()
        .map(|(i, &level)| {
            let x = (24.0 + i as f32 * 234.0) * s;
            (level, Rect::new(x, 90.0 * s, x + 216.0 * s, 420.0 * s))
        })
        .collect()
}

fn card(b: &mut SceneBuilder, t: &Tokens, text: &TextSystem, key: u8, r: Rect, m: &Material, title: &str, with_text: bool) {
    let s = t.scale.factor();
    b.glass_surface(Key::of(("card", key)), r, m);
    if !with_text {
        return;
    }
    let shaped = text.shape(title, &t.type_scale.get(TypeRole::Title), None);
    b.text(Key::of(("title", key)), Point::new(r.x0 + 16.0 * s, r.y0 + 30.0 * s), &shaped, t.colour(ColourRole::TextPrimary).into());
    for (k, role) in TEXT_ROLES.iter().enumerate() {
        let line = text.shape(&format!("{} 1,204", role.name()), &t.type_scale.get(TypeRole::Body), None);
        b.text(Key::of(("role", key, k)), Point::new(r.x0 + 16.0 * s, r.y0 + (64.0 + 30.0 * k as f32) * s), &line, t.colour(*role).into());
    }
}

fn cards(t: &Tokens, text: &TextSystem, with_text: bool) -> Build {
    let mut b = SceneBuilder::new();
    for (level, r) in card_rects(t) {
        let title = if level == GlassSurface::Chrome { "Chrome, as glass".to_owned() } else { format!("{level:?}") };
        card(&mut b, t, text, level as u8, r, &material(t, level, true), &title, with_text);
    }
    b.finish()
}

struct Stack {
    chrome: Build,
    window: Build,
    popover: Build,
}

fn stack(t: &Tokens, text: &TextSystem, glass_chrome: bool) -> Stack {
    let s = t.scale.factor();
    let ui = t.type_scale.get(TypeRole::Ui);
    let mut chrome = SceneBuilder::new();
    let bar = Material { radius: 0.0, ..material(t, GlassSurface::Chrome, glass_chrome) };
    chrome.glass_surface(Key::of("sidebar"), Rect::new(0.0, 0.0, 220.0 * s, LOGICAL.1 * s), &bar);
    chrome.glass_surface(Key::of("header"), Rect::new(220.0 * s, 0.0, LOGICAL.0 * s, 48.0 * s), &bar);
    for (k, label) in ["Overview", "Armies", "Navies", "Industry", "Research"].iter().enumerate() {
        let l = text.shape(label, &ui, None);
        chrome.text(Key::of(("nav", k)), Point::new(24.0 * s, (80.0 + 34.0 * k as f32) * s), &l, t.colour(if k == 0 { ColourRole::TextPrimary } else { ColourRole::TextSecondary }).into());
    }
    let mut window = SceneBuilder::new();
    let w = Rect::new(280.0 * s, 100.0 * s, 900.0 * s, 540.0 * s);
    window.glass_surface(Key::of("window"), w, &t.material(GlassSurface::Window));
    let title = text.shape("Army Group North", &t.type_scale.get(TypeRole::Title), None);
    window.text(Key::of("wtitle"), Point::new(w.x0 + 20.0 * s, w.y0 + 32.0 * s), &title, t.colour(ColourRole::TextPrimary).into());
    for (k, (label, role)) in [("Divisions 48", ColourRole::TextSecondary), ("Losses 12,406", ColourRole::TextNegative), ("Supply 87%", ColourRole::TextPositive), ("Organisation low", ColourRole::TextWarning)].iter().enumerate() {
        let l = text.shape(label, &t.type_scale.get(TypeRole::Body), None);
        window.text(Key::of(("wline", k)), Point::new(w.x0 + 20.0 * s, w.y0 + (68.0 + 28.0 * k as f32) * s), &l, t.colour(*role).into());
    }
    let mut popover = SceneBuilder::new();
    let r = Rect::new(180.0 * s, 260.0 * s, 470.0 * s, 470.0 * s);
    popover.glass_surface(Key::of("popover"), r, &t.material(GlassSurface::Overlay));
    for (k, label) in ["Germany", "Soviet Union", "United Kingdom", "Japan", "Italy"].iter().enumerate() {
        let l = text.shape(label, &ui, None);
        popover.text(Key::of(("item", k)), Point::new(r.x0 + 18.0 * s, r.y0 + (34.0 + 34.0 * k as f32) * s), &l, t.colour(if k == 1 { ColourRole::TextPrimary } else { ColourRole::TextSecondary }).into());
    }
    Stack { chrome: chrome.finish(), window: window.finish(), popover: popover.finish() }
}

fn add_stack(f: &mut Frame, st: Stack) {
    f.add(Layer::Chrome, st.chrome);
    f.add(Layer::Window, st.window);
    f.add(Layer::Overlay, st.popover);
}

fn luminance(c: [u8; 3]) -> f64 {
    let lin = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

fn contrast(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn worst_contrast(shot: &Shot, r: Rect, ink: [u8; 3], inset: f32) -> (f64, [u8; 3]) {
    let ink_l = luminance(ink);
    let mut worst = (f64::MAX, [0u8; 3]);
    for y in (r.y0 + inset) as u32..(r.y1 - inset) as u32 {
        for x in (r.x0 + inset) as u32..(r.x1 - inset) as u32 {
            let i = ((y * shot.width + x) * 4) as usize;
            let px = [shot.rgba[i], shot.rgba[i + 1], shot.rgba[i + 2]];
            let c = contrast(ink_l, luminance(px));
            if c < worst.0 {
                worst = (c, px);
            }
        }
    }
    worst
}

fn temporal_roughness(frames: &[Shot], r: Rect) -> f64 {
    let mut sum = 0.0;
    let mut n = 0u64;
    for w in frames.windows(3) {
        for y in r.y0 as u32..r.y1 as u32 {
            for x in r.x0 as u32..r.x1 as u32 {
                let i = ((y * w[0].width + x) * 4) as usize;
                for c in 0..3 {
                    let d = f64::from(w[0].rgba[i + c]) - 2.0 * f64::from(w[1].rgba[i + c]) + f64::from(w[2].rgba[i + c]);
                    sum += d.abs();
                    n += 1;
                }
            }
        }
    }
    sum / n.max(1) as f64
}

fn staircase(shot: &Shot, r: Rect) -> u32 {
    let column = |x: u32| (r.y0 as u32..r.y1 as u32).map(|y| u32::from(shot.rgba[((y * shot.width + x) * 4 + 1) as usize])).sum::<u32>();
    let (mut longest, mut run) = (1, 1);
    for x in r.x0 as u32 + 1..r.x1 as u32 {
        run = if column(x) == column(x - 1) { run + 1 } else { 1 };
        longest = longest.max(run);
    }
    longest
}

fn stretch(shot: &Shot, gain: f32) -> Shot {
    let lo = shot.rgba.chunks_exact(4).map(|p| p[0].min(p[1]).min(p[2])).min().unwrap_or(0);
    Shot { width: shot.width, height: shot.height, rgba: shot.rgba.iter().enumerate().map(|(i, &v)| if i % 4 == 3 { 255 } else { (f32::from(v.saturating_sub(lo)) * gain).min(255.0) as u8 }).collect() }
}

fn save(shot: &Shot, path: &Path) -> Result<(), String> {
    shot.write_png(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn contrast_rows(table: &mut String, label: &str, t: &Tokens, bare: &Shot, rects: &[(String, Rect)]) {
    for (level, r) in rects {
        for role in TEXT_ROLES {
            let ink = t.colour(role).srgb;
            let (ratio, ground) = worst_contrast(bare, *r, [ink.r, ink.g, ink.b], 14.0 * t.scale.factor());
            table.push_str(&format!("{label}\t{level}\t{}\t#{:02x}{:02x}{:02x}\t{ratio:.2}\t#{:02x}{:02x}{:02x}\n", role.name(), ink.r, ink.g, ink.b, ground[0], ground[1], ground[2]));
        }
    }
}

fn captures(gpu: &Gpu, text: &Arc<TextSystem>, out: &Path) -> Result<(), String> {
    let mut table = String::from("mode\tscale\tcontent\tlevel\trole\tink\tworst_ratio\tworst_ground\n");
    let mut sheet = String::from("mode\tcontent\tmaterial\tlevel\trole\tink\tworst_ratio\tworst_ground\n");
    for (mode, mname) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
        for scale in [1.0f32, 2.0] {
            let t = tokens(mode, scale);
            let size = ((LOGICAL.0 * scale) as u32, (LOGICAL.1 * scale) as u32);
            for kind in Content::ALL {
                let mut f = Frame::new(gpu, text, &t, size, GlassTier::Full);
                f.add(Layer::Page, content(&t, text, kind, size, 0.0));
                let at = f.add(Layer::Window, cards(&t, text, true));
                save(&f.shot(gpu), &out.join(format!("levels_{mname}_{}_s{scale}.png", kind.name())))?;
                f.replace(at, cards(&t, text, false));
                let bare = f.shot(gpu);
                let rects: Vec<(String, Rect)> = card_rects(&t).into_iter().map(|(l, r)| (format!("{l:?}"), r)).collect();
                contrast_rows(&mut table, &format!("{mname}\t{scale}\t{}", kind.name()), &t, &bare, &rects);
            }
            for (glass_chrome, name) in [(false, "stack"), (true, "stack_glass_chrome")] {
                let mut f = Frame::new(gpu, text, &t, size, GlassTier::Full);
                f.add(Layer::Page, content(&t, text, Content::Map, size, 0.0));
                add_stack(&mut f, stack(&t, text, glass_chrome));
                save(&f.shot(gpu), &out.join(format!("{name}_{mname}_s{scale}.png")))?;
            }
            for (tier, tname) in [(GlassTier::Lite, "lite"), (GlassTier::Flat, "flat"), (GlassTier::Solid, "solid")] {
                let mut f = Frame::new(gpu, text, &t, size, tier);
                f.add(Layer::Page, content(&t, text, Content::Map, size, 0.0));
                add_stack(&mut f, stack(&t, text, true));
                save(&f.shot(gpu), &out.join(format!("tier_{tname}_{mname}_s{scale}.png")))?;
            }
        }
        let t = tokens(mode, 1.0);
        let size = (LOGICAL.0 as u32, LOGICAL.1 as u32);
        let pair = |level: GlassSurface, k: usize| {
            let x = 24.0 + k as f32 * 234.0;
            (level, Rect::new(x, 90.0, x + 216.0, 420.0))
        };
        let slots = [pair(GlassSurface::Overlay, 0), pair(GlassSurface::Window, 1), pair(GlassSurface::Overlay, 2), pair(GlassSurface::Window, 3)];
        let build = |with_text: bool| {
            let mut b = SceneBuilder::new();
            for (k, (level, r)) in slots.iter().enumerate() {
                let (m, label) = if k < 2 { (t.material(*level), format!("{level:?}, ours")) } else { (reference(&t, *level), format!("{level:?}, reference")) };
                card(&mut b, &t, text, k as u8, *r, &m, &label, with_text);
            }
            b.finish()
        };
        for kind in Content::ALL {
            let mut f = Frame::new(gpu, text, &t, size, GlassTier::Full);
            f.add(Layer::Page, content(&t, text, kind, size, 0.0));
            let at = f.add(Layer::Window, build(true));
            save(&f.shot(gpu), &out.join(format!("reference_{mname}_{}.png", kind.name())))?;
            f.replace(at, build(false));
            let bare = f.shot(gpu);
            let rects: Vec<(String, Rect)> = slots.iter().enumerate().map(|(k, (l, r))| (format!("{}\t{l:?}", if k < 2 { "ours" } else { "reference" }), *r)).collect();
            contrast_rows(&mut sheet, &format!("{mname}\t{}", kind.name()), &t, &bare, &rects);
        }
    }
    std::fs::write(out.join("contrast.tsv"), table).map_err(|e| e.to_string())?;
    std::fs::write(out.join("reference_contrast.tsv"), sheet).map_err(|e| e.to_string())?;
    motion(gpu, text, out)?;
    banding(gpu, text, out)?;
    Ok(())
}

fn motion(gpu: &Gpu, text: &Arc<TextSystem>, out: &Path) -> Result<(), String> {
    let mut report = String::from("content\tregion\tmean_abs_second_difference\n");
    let t = tokens(Mode::Dark, 1.0);
    let size = (LOGICAL.0 as u32, LOGICAL.1 as u32);
    for kind in [Content::Map, Content::Chart] {
        let mut f = Frame::new(gpu, text, &t, size, GlassTier::Full);
        let page = f.add(Layer::Page, content(&t, text, kind, size, 0.0));
        f.add(Layer::Window, cards(&t, text, false));
        let mut frames = Vec::new();
        for i in 0..24 {
            f.replace(page, content(&t, text, kind, size, i as f32 * 0.37));
            frames.push(f.shot(gpu));
        }
        let glass = card_rects(&t)[2].1;
        let open = Rect::new(40.0, 450.0, 920.0, 580.0);
        report.push_str(&format!("{}\tglass\t{:.3}\n", kind.name(), temporal_roughness(&frames, Rect::new(glass.x0 + 8.0, glass.y0 + 8.0, glass.x1 - 8.0, glass.y1 - 8.0))));
        report.push_str(&format!("{}\tunder no glass\t{:.3}\n", kind.name(), temporal_roughness(&frames, open)));
        let crop = |s: &Shot| s.crop(glass.x0 as u32, glass.y0 as u32, 160, 160).expect("inside");
        let strip_w = 160 * 6;
        let mut strip = Shot { width: strip_w, height: 160, rgba: vec![0; (strip_w * 160 * 4) as usize] };
        for (k, fr) in frames.iter().step_by(4).take(6).enumerate() {
            let c = stretch(&crop(fr), 3.0);
            for y in 0..160u32 {
                let src = (y * 160 * 4) as usize;
                let dst = ((y * strip_w + k as u32 * 160) * 4) as usize;
                strip.rgba[dst..dst + 640].copy_from_slice(&c.rgba[src..src + 640]);
            }
        }
        save(&strip, &out.join(format!("motion_{}_strip.png", kind.name())))?;
        for (k, fr) in frames.iter().enumerate().take(8) {
            save(fr, &out.join(format!("motion_{}_{k:02}.png", kind.name())))?;
        }
    }
    std::fs::write(out.join("motion.tsv"), report).map_err(|e| e.to_string())
}

fn banding(gpu: &Gpu, text: &Arc<TextSystem>, out: &Path) -> Result<(), String> {
    let mut report = String::from("glass\tlongest_column_staircase_px\n");
    let t = tokens(Mode::Dark, 1.0);
    let size = (LOGICAL.0 as u32, LOGICAL.1 as u32);
    let wide = Rect::new(20.0, 120.0, 940.0, 300.0);
    for (dithered, name) in [(true, "material"), (false, "legacy, undithered")] {
        let mut f = Frame::new(gpu, text, &t, size, GlassTier::Full);
        f.add(Layer::Page, content(&t, text, Content::Gradient, size, 0.0));
        let mut b = SceneBuilder::new();
        if dithered {
            b.glass_surface(Key::of("wide"), wide, &t.material(GlassSurface::Window));
        } else {
            let full = t.glass(GlassTier::Full, GlassSurface::Window);
            let flat = t.glass(GlassTier::Flat, GlassSurface::Window);
            b.glass(Key::of("wide"), wide, full.radius, &Glass { tint: full.tint.into(), flat_tint: flat.tint.into(), highlight: full.highlight.into(), edge: full.edge.into(), edge_width: full.edge_width, source: GlassSource::Live });
        }
        f.add(Layer::Window, b.finish());
        let shot = f.shot(gpu);
        let inner = Rect::new(wide.x0 + 12.0, wide.y0 + 12.0, wide.x1 - 12.0, wide.y1 - 12.0);
        report.push_str(&format!("{name}\t{}\n", staircase(&shot, inner)));
        let file = if dithered { "banding" } else { "banding_undithered" };
        save(&shot, &out.join(format!("{file}.png")))?;
        save(&stretch(&shot.crop(20, 110, 920, 200).expect("inside"), 12.0), &out.join(format!("{file}_stretched.png")))?;
    }
    std::fs::write(out.join("banding.tsv"), report).map_err(|e| e.to_string())
}

struct Timer {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    n: u32,
}

#[derive(Clone, Copy)]
struct Case {
    name: &'static str,
    tier: Option<GlassTier>,
    glass_chrome: bool,
    moving: bool,
}

fn bench(gpu: &Gpu, text: &Arc<TextSystem>, out: &Path, runs: usize, frames: usize) -> Result<(), String> {
    let timed = gpu.device.features().contains(wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);
    let period = f64::from(gpu.queue.get_timestamp_period());
    let mut report = format!(
        "adapter\t{}\t{:?}\ntimestamps\t{timed}\nsize\tcase\trun\tgpu_ms_median\tgpu_ms_p95\twall_ms_per_frame\tlive_passes_per_frame\tblur_targets\tblur_bytes\tbackdrop_bytes\tlive_blur_bytes\n",
        gpu.adapter.name, gpu.adapter.backend
    );
    let cases = [
        Case { name: "no glass", tier: None, glass_chrome: false, moving: true },
        Case { name: "window and popover, full, map moving", tier: Some(GlassTier::Full), glass_chrome: false, moving: true },
        Case { name: "window and popover, full, map still", tier: Some(GlassTier::Full), glass_chrome: false, moving: false },
        Case { name: "window and popover, lite, map moving", tier: Some(GlassTier::Lite), glass_chrome: false, moving: true },
        Case { name: "window and popover, flat, map moving", tier: Some(GlassTier::Flat), glass_chrome: false, moving: true },
        Case { name: "window and popover, solid, map moving", tier: Some(GlassTier::Solid), glass_chrome: false, moving: true },
        Case { name: "glass chrome too, full, map moving", tier: Some(GlassTier::Full), glass_chrome: true, moving: true },
        Case { name: "glass chrome too, lite, map moving", tier: Some(GlassTier::Lite), glass_chrome: true, moving: true },
    ];
    for (size, scale) in [((1280u32, 800u32), 1.0f32), ((3840, 2160), 2.0)] {
        let t = tokens(Mode::Dark, scale);
        for case in cases {
            for run in 0..runs {
                let mut f = Frame::new(gpu, text, &t, size, case.tier.unwrap_or(GlassTier::Full));
                let page = f.add(Layer::Page, content(&t, text, Content::Map, size, 0.0));
                if case.tier.is_some() {
                    add_stack(&mut f, stack(&t, text, case.glass_chrome));
                }
                let _ = f.shot(gpu);
                let n = frames as u32;
                let timer = timed.then(|| Timer {
                    set: gpu.device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("glass timer"), ty: wgpu::QueryType::Timestamp, count: n * 2 }),
                    resolve: gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(n) * 16, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false }),
                    read: gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(n) * 16, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }),
                    n,
                });
                let passes_before = f.renderer.blur_stats().live.passes;
                let start = std::time::Instant::now();
                for i in 0..n {
                    if case.moving {
                        f.replace(page, content(&t, text, Content::Map, size, (i % 400) as f32 * 0.37));
                    }
                    let mut encoder = gpu.device.create_command_encoder(&Default::default());
                    if let Some(tm) = &timer {
                        encoder.write_timestamp(&tm.set, i * 2);
                    }
                    f.encode(gpu, &mut encoder);
                    if let Some(tm) = &timer {
                        encoder.write_timestamp(&tm.set, i * 2 + 1);
                    }
                    gpu.queue.submit([encoder.finish()]);
                    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU poll");
                }
                let wall = start.elapsed().as_secs_f64() * 1000.0 / f64::from(n);
                let passes = (f.renderer.blur_stats().live.passes - passes_before) as f64 / f64::from(n);
                let mut times: Vec<f64> = Vec::new();
                if let Some(tm) = &timer {
                    let mut encoder = gpu.device.create_command_encoder(&Default::default());
                    encoder.resolve_query_set(&tm.set, 0..tm.n * 2, &tm.resolve, 0);
                    encoder.copy_buffer_to_buffer(&tm.resolve, 0, &tm.read, 0, u64::from(tm.n) * 16);
                    gpu.queue.submit([encoder.finish()]);
                    let slice = tm.read.slice(..);
                    slice.map_async(wgpu::MapMode::Read, |_| {});
                    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU poll");
                    let data = slice.get_mapped_range().expect("mapped");
                    times = stamps(&data).chunks_exact(2).map(|p| p[1].saturating_sub(p[0]) as f64 * period / 1.0e6).collect();
                }
                times.sort_by(f64::total_cmp);
                let pick = |q: f64| times.get(((times.len() as f64 - 1.0) * q).round() as usize).copied().unwrap_or(f64::NAN);
                let m = f.renderer.memory().gpu;
                let bt = f.renderer.blur_targets();
                report.push_str(&format!(
                    "{}x{}\t{}\t{run}\t{:.3}\t{:.3}\t{wall:.3}\t{passes:.2}\t{}\t{}\t{}\t{}\n",
                    size.0,
                    size.1,
                    case.name,
                    pick(0.5),
                    pick(0.95),
                    bt.backdrop + bt.live,
                    bt.bytes,
                    m.backdrop,
                    m.live_blur
                ));
                eprintln!("{}x{} {} run {run}: gpu {:.3} ms median, wall {wall:.3} ms", size.0, size.1, case.name, pick(0.5));
            }
        }
    }
    std::fs::write(out.join("bench.tsv"), report).map_err(|e| e.to_string())
}

fn stamps(data: &[u8]) -> Vec<u64> {
    data.chunks_exact(8).map(|b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])).collect()
}
