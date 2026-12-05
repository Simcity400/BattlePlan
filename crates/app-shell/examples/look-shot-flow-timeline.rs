use std::path::{Path, PathBuf};
use std::sync::Arc;

use app_harness::{FORMAT, Gpu, Offscreen, Shot};
use app_shell::components::{Kit, tooltip};
use scene_marks::{ArtId, Fades, Point, Rect};
use scene_render::{GlassTier, Layer, Placement, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use serde::Deserialize;
use widget_core::art::ArtAtlas;
use widget_core::body::Subject;
use widget_core::model::{Darkness, Paint};
use widget_core::value::Reason;
use widget_core::{Art, Body, Clock, Ctx, Family, Fixed, Format, FrameContent, Panel, Target, Text, TextValue, TimeChip, Value, ViewSwitch};
use widget_flow::{End, Flow, FlowBuilder, FlowTarget, Side};
use widget_timeline::{Since, Timeline, TimelineBuilder, TimelineTarget, run_key};

const USAGE: &str = "usage: look-shot-flow-timeline <spec.json> <out folder>

Renders a flow or timeline panel off-screen from the spec, in each theme and state the spec lists,
with the tooltip drawn by the chrome on top, and writes <name>_<theme>_<state>.png into the out
folder. When the spec names an old capture folder, each picture is also written beside the old
capture of the same name as <name>_<theme>_<state>.compare.png (old on the left, native on the right).";

const DAY: i32 = 24;
const ICON: u32 = 9000;
const ART_BASE: u32 = 9100;

#[derive(Deserialize)]
struct Spec {
    kind: Kind,
    name: String,
    title: String,
    size: (u32, u32),
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    views: Vec<String>,
    #[serde(default)]
    old: Option<PathBuf>,
    #[serde(default)]
    flow: Option<FlowSpec>,
    #[serde(default)]
    timeline: Option<TimelineSpec>,
    states: Vec<State>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Flow,
    Timeline,
}

#[derive(Deserialize)]
struct State {
    name: String,
    #[serde(default)]
    hover: Option<String>,
    #[serde(default)]
    missing: bool,
}

#[derive(Deserialize, Clone)]
struct Flag {
    stripes: Vec<String>,
    #[serde(default)]
    across: bool,
    #[serde(default)]
    disc: Option<String>,
    #[serde(default)]
    cross: Option<String>,
}

#[derive(Deserialize)]
struct FlowSpec {
    left_header: String,
    right_header: String,
    unit: String,
    parts: Vec<PartSpec>,
    centre: NodeSpec,
    left: Vec<NodeSpec>,
    right: Vec<NodeSpec>,
}

#[derive(Deserialize)]
struct PartSpec {
    key: String,
    label: String,
    slot: u8,
}

#[derive(Deserialize)]
struct NodeSpec {
    key: String,
    name: String,
    #[serde(default)]
    flag: Option<Flag>,
    #[serde(default)]
    parts: Vec<i64>,
    #[serde(default)]
    missing: bool,
}

#[derive(Deserialize)]
struct TimelineSpec {
    days: i32,
    lanes: Vec<LaneSpec>,
    #[serde(default)]
    gap: Option<(i32, i32)>,
}

#[derive(Deserialize)]
struct LaneSpec {
    key: String,
    name: String,
    sub: String,
    slot: u8,
    icon: String,
    runs: Vec<RunSpec>,
}

#[derive(Deserialize)]
struct RunSpec {
    id: String,
    label: String,
    start: i32,
    #[serde(default)]
    end: Option<i32>,
    #[serde(default)]
    before: bool,
}

struct Atlas;

impl ArtAtlas for Atlas {
    fn sprite(&self, handle: &str, _: scene_marks::ArtSize) -> Option<ArtId> {
        if handle == "look:icon" {
            return Some(ArtId(ICON));
        }
        handle.strip_prefix("look:").and_then(|i| i.parse::<u32>().ok()).map(|i| ArtId(i + ART_BASE))
    }
}

fn hex(s: &str) -> Result<[u8; 3], String> {
    let s = s.trim_start_matches('#');
    let v = u32::from_str_radix(s, 16).map_err(|e| format!("colour {s}: {e}"))?;
    let [_, r, g, b] = v.to_be_bytes();
    Ok([r, g, b])
}

fn flag_pixels(f: &Flag, w: u32, h: u32) -> Result<Vec<u8>, String> {
    let stripes = f.stripes.iter().map(|s| hex(s)).collect::<Result<Vec<_>, _>>()?;
    let disc = f.disc.as_deref().map(hex).transpose()?;
    let cross = f.cross.as_deref().map(hex).transpose()?;
    let n = stripes.len().max(1) as u32;
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let band = if f.across { y * n / h } else { x * n / w };
            let mut c = stripes.get(band as usize).copied().unwrap_or([0, 0, 0]);
            if let Some(d) = disc {
                let (dx, dy) = (x as f32 + 0.5 - w as f32 / 2.0, y as f32 + 0.5 - h as f32 / 2.0);
                if (dx * dx + dy * dy).sqrt() < h as f32 * 0.3 {
                    c = d;
                }
            }
            if let Some(cr) = cross {
                let (cx, cy) = (w as f32 * 0.35, h as f32 * 0.5);
                let (bw, bh) = (w as f32 * 0.08, h as f32 * 0.12);
                if ((x as f32 + 0.5 - cx).abs() < bw) || ((y as f32 + 0.5 - cy).abs() < bh) {
                    c = cr;
                }
            }
            px.extend_from_slice(&[c[0], c[1], c[2], u8::MAX]);
        }
    }
    Ok(px)
}

fn icon_tile(colour: &str, size: u32) -> Result<Vec<u8>, String> {
    let c = hex(colour)?;
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    let mid = size as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f32 + 0.5 - mid, y as f32 + 0.5 - mid);
            let r = (dx * dx + dy * dy).sqrt();
            let p = if r < size as f32 * 0.32 && r > size as f32 * 0.22 { [235, 235, 225] } else if r <= size as f32 * 0.22 { [c[0] / 2, c[1] / 2, c[2] / 2] } else { c };
            px.extend_from_slice(&[p[0], p[1], p[2], u8::MAX]);
        }
    }
    Ok(px)
}

fn reason(s: &str) -> Reason {
    Reason::new(s).expect("a reason")
}

fn text(s: &str) -> Result<TextValue, String> {
    Ok(TextValue::Known(Text::new(s).map_err(|e| format!("{e:?}"))?))
}

fn read_png(path: &Path) -> Result<Shot, String> {
    let d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?));
    let mut r = d.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; r.output_buffer_size().unwrap_or(0)];
    let info = r.next_frame(&mut buf).map_err(|e| e.to_string())?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], u8::MAX]).collect(),
        other => return Err(format!("{}: {other:?} is not RGB or RGBA", path.display())),
    };
    Ok(Shot { width: info.width, height: info.height, rgba })
}

fn egui_layer(gpu: &Gpu, size: (u32, u32), tokens: &Tokens, styles: &FamilyStyles, tip: &widget_core::Tooltip, pointer: Option<Point>) -> Shot {
    let ctx = egui::Context::default();
    ctx.set_fonts(app_shell::style::fonts());
    let style = app_shell::style::egui_style(tokens, styles, false);
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.set_style_of(theme, style.clone());
    }
    ctx.set_theme(if tokens.mode == Mode::Dark { egui::Theme::Dark } else { egui::Theme::Light });
    let kit = Kit::new(tokens, styles, false);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0 as f32, size.1 as f32));
    let anchor = egui::Rect::from_min_max(egui::pos2(tip.anchor.x0, tip.anchor.y0), egui::pos2(tip.anchor.x1, tip.anchor.y1));
    let mut textures = egui::TexturesDelta::default();
    let mut last = None;
    for frame in 0..4 {
        let events = pointer.map(|p| egui::Event::PointerMoved(egui::pos2(p.x, p.y))).into_iter().collect();
        let mut raw = egui::RawInput { screen_rect: Some(screen), time: Some(f64::from(frame)), events, ..Default::default() };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(1.0);
        let out = ctx.run_ui(raw, |ui| {
            let c = ui.ctx().clone();
            tooltip(&c, &kit, egui::Id::new("look tooltip"), tip, anchor, &|_, _| None);
        });
        textures.append(out.textures_delta);
        last = Some((ctx.tessellate(out.shapes, out.pixels_per_point), out.pixels_per_point));
    }
    let (primitives, ppp) = last.expect("a frame");
    let mut renderer = egui_wgpu::Renderer::new(&gpu.device, FORMAT, egui_wgpu::RendererOptions::default());
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("look tooltip"),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    for (id, deltas) in textures.set.drain() {
        for delta in deltas {
            renderer.update_texture(&gpu.device, &gpu.queue, id, &delta);
        }
    }
    textures.clear();
    let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [size.0, size.1], pixels_per_point: ppp };
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    let extra = renderer.update_buffers(&gpu.device, &gpu.queue, &mut encoder, &primitives, &screen);
    {
        let view = texture.create_view(&Default::default());
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("look tooltip"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        renderer.render(&mut pass.forget_lifetime(), &primitives, &screen);
    }
    gpu.queue.submit(extra.into_iter().chain([encoder.finish()]));
    readback(gpu, &texture)
}

fn readback(gpu: &Gpu, texture: &wgpu::Texture) -> Shot {
    let (w, h) = (texture.width(), texture.height());
    let stride = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor { label: Some("look readback"), size: u64::from(stride * h), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None } },
        texture.size(),
    );
    gpu.queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU poll");
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    {
        let data = buffer.slice(..).get_mapped_range().expect("mapped readback");
        for row in data.chunks(stride as usize).take(h as usize) {
            rgba.extend_from_slice(&row[..(w * 4) as usize]);
        }
    }
    buffer.unmap();
    Shot { width: w, height: h, rgba }
}

fn over(base: &mut Shot, layer: &Shot) {
    for (b, l) in base.rgba.chunks_exact_mut(4).zip(layer.rgba.chunks_exact(4)) {
        let a = f32::from(l[3]) / 255.0;
        for i in 0..3 {
            b[i] = (f32::from(l[i]) + f32::from(b[i]) * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
        }
    }
}

fn beside(old: &Shot, new: &Shot, gap: u32, ground: [u8; 4]) -> Shot {
    let (w, h) = (old.width + gap + new.width, old.height.max(new.height));
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for (pic, pad) in [(old, gap), (new, 0)] {
            for x in 0..pic.width {
                if y < pic.height {
                    let i = ((y * pic.width + x) * 4) as usize;
                    rgba.extend_from_slice(&pic.rgba[i..i + 4]);
                } else {
                    rgba.extend_from_slice(&ground);
                }
            }
            for _ in 0..pad {
                rgba.extend_from_slice(&ground);
            }
        }
    }
    Shot { width: w, height: h, rgba }
}

fn frame(spec: &Spec) -> FrameContent {
    FrameContent {
        title: spec.title.clone(),
        icon: spec.icon.as_ref().map(|_| Art::new("look:icon", spec.title.chars().next().map(String::from).unwrap_or_default())),
        views: (!spec.views.is_empty()).then(|| ViewSwitch { label: format!("{} view", spec.title), choices: spec.views.clone(), current: 0 }),
        time: Some(TimeChip::Live { playing: false }),
        ..FrameContent::default()
    }
}

fn hours(v: i64) -> Value {
    if v == 0 { Value::Zero } else { Value::known(Fixed::integer(i128::from(v))) }
}

fn flow_model(spec: &FlowSpec, hour: i32, missing: bool) -> Result<widget_core::model::Valid<widget_flow::FlowModel>, String> {
    let mut b = FlowBuilder::centred(hour, "Resources a day", Format::Integer);
    b.headers(&spec.left_header, &spec.right_header).unit(&spec.unit).others("other partner", "other partners").none("No trade at this date.");
    for p in &spec.parts {
        b.part(&p.key, text(&p.label)?, Some(Paint::Series(p.slot)));
    }
    let unread = reason("This deal's daily delivery was not recorded at this hour.");
    b.node(&spec.centre.key, Side::Centre, widget_flow::Who::named(&spec.centre.name).paint(Paint::Series(0)));
    let mut art = 0usize;
    for (side, list) in [(Side::Left, &spec.left), (Side::Right, &spec.right)] {
        for n in list {
            let mut who = widget_flow::Who::named(&n.name).paint(Paint::Series(0));
            if n.flag.is_some() {
                who = who.art(Art::new(format!("look:{art}"), n.key.clone()));
                art += 1;
            }
            b.node(&n.key, side, who);
            let drop = missing && n.missing;
            let sum: i64 = n.parts.iter().sum();
            let amount = if drop { Value::NotRecorded(unread.clone()) } else { hours(sum) };
            let (from, to) = if side == Side::Left { (n.key.clone(), spec.centre.key.clone()) } else { (spec.centre.key.clone(), n.key.clone()) };
            let mut edge = b.edge(&from, &to, amount);
            for (p, &v) in spec.parts.iter().zip(&n.parts) {
                edge = edge.part(&p.key, if drop { Value::NotRecorded(unread.clone()) } else { hours(v) });
            }
        }
    }
    b.build().map_err(|e| format!("{e:?}"))
}

fn timeline_model(spec: &TimelineSpec, first: i32, missing: bool) -> Result<widget_core::model::Valid<widget_timeline::TimelineModel>, String> {
    let hour = first + spec.days * DAY;
    let mut b = TimelineBuilder::new(hour, first);
    b.trailing(u32::try_from(spec.days * DAY).map_err(|e| e.to_string())?);
    if missing && let Some((a, z)) = spec.gap {
        b.gap(first + a * DAY, Some(first + z * DAY - 1), Darkness::Gap, reason("The ideas were not read during these days."));
    }
    for (i, l) in spec.lanes.iter().enumerate() {
        b.lane(&l.key, text(&l.name)?).sub(text(&l.sub)?).icon(Art::new(format!("look:{i}"), l.key.clone()));
        for r in &l.runs {
            let run = b.run(&l.key, &r.id, first + r.start * DAY, r.end.map(|e| first + e * DAY)).label(text(&r.label)?).paint(Paint::Series(l.slot));
            if r.before {
                run.since(Since::HeldBefore);
            }
        }
    }
    b.build().map_err(|e| format!("{e:?}"))
}

fn hover_point<F: Family>(panel: &Panel<F>, target: &F::Target) -> Option<Point> {
    let mut points: Vec<Point> = panel.scene().owned_points().into_iter().map(|(at, _)| at).filter(|at| panel.over(*at) == Some(Target::Body(target.clone()))).collect();
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    points.get(points.len() / 2).copied()
}

struct Uploads {
    flags: Vec<(String, Flag)>,
    icons: Vec<(String, String)>,
}

fn shoot_panel<F: Family>(gpu: &Gpu, text: &Arc<TextSystem>, spec: &Spec, mode: Mode, state: &State, model: widget_core::model::Valid<F::Model>, hover: Option<F::Target>, uploads: &Uploads) -> Result<Shot, String>
where
    F::Target: PartialEq,
{
    let scale = Scale::new(1.0).map_err(|e| format!("{e:?}"))?;
    let tokens = Tokens::resolve(Theme::built_in(mode), scale);
    let styles = FamilyStyles::at(scale);
    let cx = Ctx::new(&tokens, &styles, text.as_ref(), app_harness::ctx_revision(mode, 1.0)).with_art(&Atlas);
    let size = (spec.size.0 as f32, spec.size.1 as f32);
    let subject = Subject { subject: "these readings".into(), things: "rows".into(), loading_label: None, pinned: true };
    let mut panel: Panel<F> = Panel::new(frame(spec), subject, size);
    panel.set_body(Body::Picture);
    panel.set_model(model, None);
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    let pointer = hover.as_ref().and_then(|t| hover_point(&panel, t));
    if hover.is_some() && pointer.is_none() {
        return Err(format!("{}: nothing to hover", state.name));
    }
    if let Some(at) = pointer {
        panel.pointer_move(&cx, at);
    }
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    let mut off = Offscreen::new(gpu, spec.size, RendererOptions::default(), text.clone());
    let look = app_harness::family_page::look(&tokens);
    off.renderer.set_backdrop(look.backdrop);
    off.renderer.set_tier(GlassTier::Full);
    off.renderer.set_text_gamma(look.text_gamma.0, look.text_gamma.1);
    let (fw, fh) = ((styles.flow.flag_w * 2.0).round() as u32, (styles.flow.flag_h * 2.0).round() as u32);
    for (i, (key, flag)) in uploads.flags.iter().enumerate() {
        let id = ArtId(ART_BASE + u32::try_from(i).map_err(|e| e.to_string())?);
        off.renderer.set_art(&gpu.queue, id, key, fw, fh, &flag_pixels(flag, fw, fh)?).map_err(|e| format!("{e:?}"))?;
    }
    let side = (styles.timeline.icon_size * 2.0).round() as u32;
    for (i, (key, colour)) in uploads.icons.iter().enumerate() {
        let id = ArtId(ART_BASE + u32::try_from(i).map_err(|e| e.to_string())?);
        off.renderer.set_art(&gpu.queue, id, key, side, side, &icon_tile(colour, side)?).map_err(|e| format!("{e:?}"))?;
    }
    if let Some(icon) = &spec.icon {
        let path = icon.replace("{theme}", if mode == Mode::Dark { "dark" } else { "light" });
        let s = read_png(Path::new(&path))?;
        off.renderer.set_art(&gpu.queue, ArtId(ICON), "icon", s.width, s.height, &s.rgba).map_err(|e| format!("{e:?}"))?;
    }
    let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, size.0, size.1), layer: Layer::Page }).map_err(|e| format!("{e:?}"))?;
    off.renderer.apply(id, &panel.patch()).map_err(|e| format!("{e:?}"))?;
    let mut shot = off.shot(gpu);
    if let Some(tip) = panel.tooltip() {
        over(&mut shot, &egui_layer(gpu, spec.size, &tokens, &styles, &tip, pointer));
    }
    Ok(shot)
}

fn shoot(gpu: &Gpu, text: &Arc<TextSystem>, spec: &Spec, mode: Mode, state: &State) -> Result<Shot, String> {
    let jan_1939 = app_harness::family_page::JAN_1936 + 3 * 365 * DAY;
    match spec.kind {
        Kind::Flow => {
            let f = spec.flow.as_ref().ok_or("a flow spec needs its flow section")?;
            let model = flow_model(f, jan_1939 + 365 * DAY, state.missing)?;
            let hover = state.hover.as_ref().map(|k| match k.split_once(':') {
                Some(("ribbon", n)) => FlowTarget::Ribbon(End::Node(n.into()), End::Node(f.centre.key.as_str().into())),
                Some(("out", n)) => FlowTarget::Ribbon(End::Node(f.centre.key.as_str().into()), End::Node(n.into())),
                _ => FlowTarget::Node(End::Node(k.as_str().into())),
            });
            let flags = f.left.iter().chain(&f.right).filter_map(|n| n.flag.clone().map(|fl| (n.key.clone(), fl))).collect();
            shoot_panel::<Flow>(gpu, text, spec, mode, state, model, hover, &Uploads { flags, icons: Vec::new() })
        }
        Kind::Timeline => {
            let t = spec.timeline.as_ref().ok_or("a timeline spec needs its timeline section")?;
            let model = timeline_model(t, jan_1939, state.missing)?;
            let hover = state.hover.as_ref().map(|k| match k.split_once(':') {
                Some((lane, run)) => TimelineTarget::Run(lane.into(), run_key(lane, run)),
                None => TimelineTarget::Lane(k.as_str().into()),
            });
            let icons = t.lanes.iter().map(|l| (l.key.clone(), l.icon.clone())).collect();
            shoot_panel::<Timeline>(gpu, text, spec, mode, state, model, hover, &Uploads { flags: Vec::new(), icons })
        }
    }
}

fn run(spec_path: &Path, out: &Path) -> Result<(), String> {
    let bytes = std::fs::read(spec_path).map_err(|e| format!("{}: {e}", spec_path.display()))?;
    let spec: Spec = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let gpu = Gpu::new()?;
    let text = Arc::new(TextSystem::bundled_only());
    for (mode, theme) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
        for state in &spec.states {
            let shot = shoot(&gpu, &text, &spec, mode, state)?;
            let name = format!("{}_{theme}_{}", spec.name, state.name);
            shot.write_png(&out.join(format!("{name}.png"))).map_err(|e| e.to_string())?;
            if let Some(dir) = &spec.old {
                let old = read_png(&dir.join(format!("{name}.png")))?;
                let ground = if mode == Mode::Dark { [40, 40, 40, 255] } else { [200, 200, 200, 255] };
                beside(&old, &shot, 12, ground).write_png(&out.join(format!("{name}.compare.png"))).map_err(|e| e.to_string())?;
            }
            println!("{name}");
        }
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [spec, out] = args.as_slice() else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    if let Err(e) = run(Path::new(spec), Path::new(out)) {
        eprintln!("look-shot-flow-timeline: {e}");
        std::process::exit(1);
    }
}
