use std::path::{Path, PathBuf};
use std::sync::Arc;

use app_harness::{FORMAT, Gpu, Offscreen, Shot};
use app_shell::components::{Kit, tooltip};
use scene_marks::{ArtId, Color, Fades, Point, Rect};
use scene_render::{GlassTier, Layer, Placement, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use serde::Deserialize;
use widget_core::art::ArtAtlas;
use widget_core::body::Subject;
use widget_core::model::Paint;
use widget_core::value::{Direction, Reason};
use widget_core::{Art, Body, Clock, Ctx, Fixed, Format, FrameContent, Nav, Panel, Text, TextValue, TimeChip, Value, ViewSwitch};
use widget_table::{TableBuilder, TableFamily, Who};

const USAGE: &str = "usage: look-shot <spec.json> <out folder>

Renders a table panel off-screen from the spec, in each theme and state the spec lists, with the
tooltip drawn by the chrome on top, and writes <name>_<theme>_<state>.png into the out folder.
When the spec names an old capture folder, each picture is also written beside the old capture
of the same name as <name>_<theme>_<state>.compare.png (old on the left, native on the right).";

#[derive(Deserialize)]
struct Spec {
    #[serde(default)]
    kind: Option<String>,
    name: String,
    title: String,
    size: (u32, u32),
    hour: i32,
    #[serde(default)]
    columns: (String, String, String),
    #[serde(default)]
    rows: Vec<Row>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    views: Vec<String>,
    #[serde(default)]
    view_current: Option<u16>,
    #[serde(default)]
    old: Option<PathBuf>,
    #[serde(default)]
    breakdown: Option<breakdown_shot::Spec>,
    states: Vec<State>,
}

#[derive(Deserialize)]
struct Row {
    key: String,
    name: String,
    colour: String,
    flag: Flag,
    first: Option<i64>,
    second: Option<i64>,
}

#[derive(Deserialize)]
struct Flag {
    stripes: Vec<String>,
    #[serde(default)]
    across: bool,
    #[serde(default)]
    disc: Option<String>,
}

#[derive(Deserialize)]
struct State {
    name: String,
    #[serde(default)]
    hover: Option<usize>,
    #[serde(default)]
    hover_point: Option<(f32, f32)>,
    #[serde(default)]
    pin: Option<usize>,
    #[serde(default)]
    missing: bool,
    #[serde(default)]
    empty: bool,
}

struct Atlas;

const ICON: u32 = 9000;
const FLAG_BASE: u32 = 9100;

impl ArtAtlas for Atlas {
    fn sprite(&self, handle: &str) -> Option<ArtId> {
        if handle == "look:icon" {
            return Some(ArtId(ICON));
        }
        handle.strip_prefix("look:").and_then(|i| i.parse::<u32>().ok()).map(|i| ArtId(i + FLAG_BASE))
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
            px.extend_from_slice(&[c[0], c[1], c[2], u8::MAX]);
        }
    }
    Ok(px)
}

fn reason(s: &str) -> Reason {
    Reason::new(s).expect("a reason")
}

fn model(spec: &Spec, missing: bool, empty: bool) -> Result<widget_core::model::Valid<widget_table::TableModel>, String> {
    let mut t = TableBuilder::new(spec.hour);
    let who = t.who("who", &spec.columns.0).pinned().id();
    let first = t.figure("first", &spec.columns.1, Format::Integer).bars().id();
    let second = t.figure("second", &spec.columns.2, Format::Integer).bars().id();
    t.sort(first, Direction::Descending).title(&spec.title);
    let rows: &[Row] = if empty { &[] } else { &spec.rows };
    for (i, r) in rows.iter().enumerate() {
        let [cr, cg, cb] = hex(&r.colour)?;
        let name = TextValue::Known(Text::new(r.name.as_str()).map_err(|e| format!("{e:?}"))?);
        let w = Who::new(name).paint(Paint::Recorded(Color::rgba(cr, cg, cb, u8::MAX))).art(Art::new(format!("look:{i}"), r.key.clone()));
        let value = |v: Option<i64>, drop: bool| match v {
            Some(v) if !drop => Value::known(Fixed::integer(i128::from(v))),
            _ => Value::NotRecorded(reason("Not recorded for this country.")),
        };
        t.row(&r.key).who(who, w).value(first, value(r.first, false)).value(second, value(r.second, missing && i == 2));
    }
    t.build().map_err(|e| format!("{e:?}"))
}

fn frame(spec: &Spec) -> FrameContent {
    let current = spec.view_current.unwrap_or_else(|| 1.min(u16::try_from(spec.views.len()).unwrap_or(u16::MAX).saturating_sub(1)));
    FrameContent {
        title: spec.title.clone(),
        icon: spec.icon.as_ref().map(|_| Art::new("look:icon", spec.title.chars().next().map(String::from).unwrap_or_default())),
        views: (!spec.views.is_empty()).then(|| ViewSwitch { label: format!("{} view", spec.title), choices: spec.views.clone(), current }),
        time: Some(TimeChip::Live { playing: false }),
        ..FrameContent::default()
    }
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

fn icon_pixels(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let s = read_png(path)?;
    Ok((s.width, s.height, s.rgba))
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
            tooltip(&c, &kit, egui::Id::new("look tooltip"), tip, anchor);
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

fn shoot(gpu: &Gpu, text: &Arc<TextSystem>, spec: &Spec, mode: Mode, state: &State) -> Result<Shot, String> {
    if spec.kind.as_deref() == Some("breakdown") {
        return breakdown_shot::shoot(gpu, text, spec, mode, state);
    }
    let scale = Scale::new(1.0).map_err(|e| format!("{e:?}"))?;
    let tokens = Tokens::resolve(Theme::built_in(mode), scale);
    let styles = FamilyStyles::at(scale);
    let cx = Ctx::new(&tokens, &styles, text.as_ref(), app_harness::ctx_revision(mode, 1.0)).with_art(&Atlas);
    let size = (spec.size.0 as f32, spec.size.1 as f32);
    let subject = Subject { subject: "this table".into(), things: "rows".into(), loading_label: None, pinned: true };
    let mut panel: Panel<TableFamily> = Panel::new(frame(spec), subject, size);
    let built = model(spec, state.missing, state.empty)?;
    panel.set_body(built.body().unwrap_or(Body::Picture));
    panel.set_model(built, None);
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    let row_y = |i: usize| -> Option<Point> {
        let body = panel.body_rect()?;
        let head = styles.table.column_head_height;
        let h = styles.table.row_height.get(scene_style::Density::Normal);
        Some(Point::new(body.x0 + 60.0, body.y0 + head + h * (i as f32 + 0.5)))
    };
    let pointer = state.hover.and_then(row_y);
    if let Some(at) = pointer {
        panel.pointer_move(&cx, at);
    }
    if let Some(row) = state.pin {
        panel.focus(&cx, true);
        panel.key(&cx, Nav::Home, widget_core::Mods::default(), 0);
        for _ in 0..row {
            panel.key(&cx, Nav::Down, widget_core::Mods::default(), 0);
        }
        panel.key(&cx, Nav::Pin, widget_core::Mods::default(), 0);
    }
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    let mut off = Offscreen::new(gpu, spec.size, RendererOptions::default(), text.clone());
    let look = app_harness::family_page::look(&tokens);
    off.renderer.set_backdrop(look.backdrop);
    off.renderer.set_tier(GlassTier::Full);
    off.renderer.set_text_gamma(look.text_gamma.0, look.text_gamma.1);
    let (fw, fh) = ((styles.table.flag_w * 2.0).round() as u32, (styles.table.flag_h * 2.0).round() as u32);
    for (i, r) in spec.rows.iter().enumerate() {
        let id = ArtId(FLAG_BASE + u32::try_from(i).map_err(|e| e.to_string())?);
        off.renderer.set_art(&gpu.queue, id, &r.key, fw, fh, &flag_pixels(&r.flag, fw, fh)?).map_err(|e| format!("{e:?}"))?;
    }
    if let Some(icon) = &spec.icon {
        let path = if mode == Mode::Dark { icon.replace("{theme}", "dark") } else { icon.replace("{theme}", "light") };
        let (w, h, px) = icon_pixels(Path::new(&path))?;
        off.renderer.set_art(&gpu.queue, ArtId(ICON), "icon", w, h, &px).map_err(|e| format!("{e:?}"))?;
    }
    let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, size.0, size.1), layer: Layer::Page }).map_err(|e| format!("{e:?}"))?;
    off.renderer.apply(id, &panel.patch()).map_err(|e| format!("{e:?}"))?;
    let mut shot = off.shot(gpu);
    if let Some(tip) = panel.tooltip() {
        over(&mut shot, &egui_layer(gpu, spec.size, &tokens, &styles, &tip, pointer));
    }
    Ok(shot)
}

mod breakdown_shot {
    use std::path::Path;
    use std::sync::Arc;

    use app_harness::{Gpu, Offscreen, Shot};
    use scene_marks::{ArtId, Fades, Point, Rect};
    use scene_render::{GlassTier, Layer, Placement, RendererOptions};
    use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
    use scene_text::TextSystem;
    use serde::Deserialize;
    use widget_breakdown::{Breakdown, BreakdownBuilder, BreakdownModel, Form, Tint, Who};
    use widget_core::body::Subject;
    use widget_core::model::{Paint, Valid};
    use widget_core::value::Bound;
    use widget_core::{Body, Clock, Ctx, Fixed, Format, Nav, Panel, Text, TextValue, Value};

    use super::{Atlas, ICON, Spec as RootSpec, State, egui_layer, frame, icon_pixels, over, reason};

    #[derive(Deserialize)]
    pub struct Spec {
        form: String,
        label: String,
        whole: i64,
        #[serde(default)]
        unit: Option<String>,
        #[serde(default)]
        period: Option<String>,
        #[serde(default)]
        comparison: Option<ComparisonSpec>,
        #[serde(default)]
        parts: Vec<PartSpec>,
        #[serde(default)]
        missing_parts: Vec<PartSpec>,
        #[serde(default)]
        missing_unrecorded: Option<String>,
        #[serde(default)]
        missing_reason: Option<String>,
    }

    #[derive(Deserialize)]
    struct ComparisonSpec {
        label: String,
        value: i64,
        #[serde(default)]
        note: Option<String>,
    }

    #[derive(Deserialize)]
    struct PartSpec {
        key: String,
        name: String,
        #[serde(default)]
        ordinal: Option<u8>,
        #[serde(default)]
        value: Option<i64>,
        #[serde(default)]
        children: Vec<ChildSpec>,
    }

    #[derive(Deserialize)]
    struct ChildSpec {
        key: String,
        name: String,
        tint: u8,
        value: i64,
    }

    fn text_value(s: &str) -> Result<TextValue, String> {
        Ok(TextValue::Known(Text::new(s).map_err(|e| format!("{e:?}"))?))
    }

    fn build_model(hour: i32, bspec: &Spec, missing: bool) -> Result<Valid<BreakdownModel>, String> {
        let form = match bspec.form.as_str() {
            "ring" => Form::Ring,
            "parts" => Form::Parts,
            "mosaic" => Form::Mosaic,
            other => return Err(format!("unknown breakdown form {other:?}")),
        };
        let mut b = BreakdownBuilder::new(hour, form, &bspec.label, Format::Integer);
        let whole = if missing {
            let why = bspec.missing_reason.as_deref().unwrap_or("Some parts were not recorded.");
            Value::partial(Fixed::integer(i128::from(bspec.whole)), reason(why), Bound::AtLeast)
        } else {
            Value::known(Fixed::integer(i128::from(bspec.whole)))
        };
        b.whole(whole);
        if let Some(u) = &bspec.unit {
            b.unit(u);
        }
        if let Some(p) = &bspec.period {
            b.period(text_value(p)?);
        }
        if missing && let Some(u) = &bspec.missing_unrecorded {
            b.unrecorded(u);
        }
        if let Some(c) = &bspec.comparison {
            b.comparison(&c.label, Value::known(Fixed::integer(i128::from(c.value))), c.note.as_deref());
        }
        let extra: &[PartSpec] = if missing { &bspec.missing_parts } else { &[] };
        for p in bspec.parts.iter().chain(extra.iter()) {
            let tv = text_value(&p.name)?;
            let who = match p.ordinal {
                Some(o) => Who::new(tv, Paint::Series(o)),
                None => Who::unpainted(tv),
            };
            let val = match p.value {
                Some(v) => Value::known(Fixed::integer(i128::from(v))),
                None => Value::NotRecorded(reason("Not recorded.")),
            };
            b.part(&p.key, who, val);
            for ch in &p.children {
                b.child(&p.key, &ch.key, Who::unpainted(text_value(&ch.name)?), Tint::Of(ch.tint), Value::known(Fixed::integer(i128::from(ch.value))));
            }
        }
        b.build().map_err(|e| format!("{e:?}"))
    }

    pub fn shoot(gpu: &Gpu, text: &Arc<TextSystem>, spec: &RootSpec, mode: Mode, state: &State) -> Result<Shot, String> {
        let bspec = spec.breakdown.as_ref().ok_or_else(|| "breakdown spec missing".to_owned())?;
        let scale = Scale::new(1.0).map_err(|e| format!("{e:?}"))?;
        let tokens = Tokens::resolve(Theme::built_in(mode), scale);
        let styles = FamilyStyles::at(scale);
        let cx = Ctx::new(&tokens, &styles, text.as_ref(), app_harness::ctx_revision(mode, 1.0)).with_art(&Atlas);
        let size = (spec.size.0 as f32, spec.size.1 as f32);
        let subject = Subject { subject: "this breakdown".into(), things: "spending".into(), loading_label: None, pinned: true };
        let mut panel: Panel<Breakdown> = Panel::new(frame(spec), subject, size);
        if state.empty {
            panel.set_body(Body::Empty { reason: widget_core::body::EmptyReason::Nothing { message: Some("No spending at this date.".into()), partial: false } });
        } else {
            let built = build_model(spec.hour, bspec, state.missing)?;
            panel.set_body(Body::Picture);
            panel.set_model(built, None);
        }
        panel.rebuild(&cx, Fades::NONE);
        panel.pose(&cx, &Clock::still(0.0));
        let pointer = state.hover_point.and_then(|(dx, dy)| {
            let body = panel.body_rect()?;
            Some(Point::new(body.x0 + dx, body.y0 + dy))
        });
        if let Some(at) = pointer {
            panel.pointer_move(&cx, at);
        }
        if let Some(row) = state.pin {
            panel.focus(&cx, true);
            panel.key(&cx, Nav::Home, widget_core::Mods::default(), 0);
            for _ in 0..row {
                panel.key(&cx, Nav::Down, widget_core::Mods::default(), 0);
            }
            panel.key(&cx, Nav::Pin, widget_core::Mods::default(), 0);
        }
        panel.rebuild(&cx, Fades::NONE);
        panel.pose(&cx, &Clock::still(0.0));
        let mut off = Offscreen::new(gpu, spec.size, RendererOptions::default(), text.clone());
        let look = app_harness::family_page::look(&tokens);
        off.renderer.set_backdrop(look.backdrop);
        off.renderer.set_tier(GlassTier::Full);
        off.renderer.set_text_gamma(look.text_gamma.0, look.text_gamma.1);
        if let Some(icon) = &spec.icon {
            let path = if mode == Mode::Dark { icon.replace("{theme}", "dark") } else { icon.replace("{theme}", "light") };
            let (w, h, px) = icon_pixels(Path::new(&path))?;
            off.renderer.set_art(&gpu.queue, ArtId(ICON), "icon", w, h, &px).map_err(|e| format!("{e:?}"))?;
        }
        let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, size.0, size.1), layer: Layer::Page }).map_err(|e| format!("{e:?}"))?;
        off.renderer.apply(id, &panel.patch()).map_err(|e| format!("{e:?}"))?;
        let mut shot = off.shot(gpu);
        if let Some(tip) = panel.tooltip() {
            over(&mut shot, &egui_layer(gpu, spec.size, &tokens, &styles, &tip, pointer));
        }
        Ok(shot)
    }
}

fn run(spec_path: &Path, out: &Path) -> Result<(), String> {
    let spec: Spec = serde_json::from_slice(&std::fs::read(spec_path).map_err(|e| format!("{}: {e}", spec_path.display()))?).map_err(|e| e.to_string())?;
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
        eprintln!("look-shot: {e}");
        std::process::exit(1);
    }
}
