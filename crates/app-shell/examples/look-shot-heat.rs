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
use widget_core::model::{Paint, RowKey, Valid};
use widget_core::value::Reason;
use widget_core::{Art, Body, Clock, Ctx, Fixed, Format, FrameContent, Panel, Text, TextValue, TimeChip, Value, ViewSwitch};
use widget_heat::{Category, Entry, Head, HeatLanes, HeatMatrix, LaneHead, LanesBuilder, LanesModel, MatrixBuilder, MatrixModel, Scale as HeatScale, Tile};

const USAGE: &str = "usage: look-shot-heat <spec.json> <out folder>";

#[derive(Deserialize)]
struct Spec {
    kind: Kind,
    name: String,
    title: String,
    size: (u32, u32),
    hour: i32,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    views: Vec<String>,
    #[serde(default)]
    view_current: Option<u16>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    old: Option<PathBuf>,
    #[serde(default)]
    matrix: Option<MatrixSpecJson>,
    #[serde(default)]
    lanes: Option<LanesSpecJson>,
    states: Vec<State>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Kind {
    HeatMatrix,
    HeatLanes,
}

#[derive(Deserialize)]
struct State {
    name: String,
    #[serde(default)]
    hover_cell: Option<(String, String)>,
    #[serde(default)]
    hover_lane: Option<(String, i32)>,
    #[serde(default)]
    missing: bool,
    #[serde(default)]
    empty: bool,
}

#[derive(Deserialize)]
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
struct MatrixEntityJson {
    key: String,
    name: String,
    #[serde(default)]
    short: Option<String>,
    #[serde(default)]
    colour: Option<String>,
    #[serde(default)]
    flag: Option<Flag>,
}

#[derive(Deserialize)]
struct MatrixCellJson {
    row: String,
    col: String,
    #[serde(default)]
    value: Option<i64>,
    #[serde(default)]
    word: Option<String>,
    #[serde(default)]
    missing_when_missing: bool,
}

#[derive(Deserialize)]
struct MatrixMarginJson {
    row: String,
    value: i64,
    #[serde(default)]
    missing_when_missing: bool,
}

#[derive(Deserialize)]
struct MatrixSpecJson {
    #[serde(default)]
    wide: bool,
    #[serde(default)]
    diverging: bool,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    corner: Option<String>,
    #[serde(default)]
    margin_header: Option<String>,
    #[serde(default)]
    absent_word: Option<String>,
    #[serde(default)]
    diagonal_word: Option<String>,
    entities: Vec<MatrixEntityJson>,
    cells: Vec<MatrixCellJson>,
    #[serde(default)]
    margins: Vec<MatrixMarginJson>,
}

#[derive(Deserialize)]
struct CategoryJson {
    key: String,
    label: String,
    #[serde(default)]
    colour: Option<String>,
    #[serde(default)]
    series: Option<u8>,
}

#[derive(Deserialize)]
struct GapJson {
    first: i32,
    last: i32,
    reason: String,
    #[serde(default)]
    only_when_missing: bool,
}

#[derive(Deserialize)]
struct LaneRunJson {
    start: i32,
    #[serde(default)]
    end: Option<i32>,
    #[serde(default)]
    level: Option<i64>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    parts: Vec<(String, i64)>,
    #[serde(default)]
    missing: bool,
    #[serde(default)]
    missing_when_missing: bool,
}

#[derive(Deserialize)]
struct LaneJson {
    key: String,
    name: String,
    #[serde(default)]
    section: bool,
    #[serde(default)]
    runs: Vec<LaneRunJson>,
}

#[derive(Deserialize)]
struct LanesSpecJson {
    start: i32,
    end: i32,
    #[serde(default)]
    diverging: bool,
    #[serde(default)]
    fixed_range: Option<(i64, i64)>,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    categories: Vec<CategoryJson>,
    #[serde(default)]
    gaps: Vec<GapJson>,
    lanes: Vec<LaneJson>,
}

struct Atlas;

const ICON: u32 = 9000;
const FLAG_BASE: u32 = 9100;

impl ArtAtlas for Atlas {
    fn sprite(&self, handle: &str, _: scene_marks::ArtSize) -> Option<ArtId> {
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

fn reason(s: &str) -> Reason {
    Reason::new(s).expect("a reason")
}

fn frame(spec: &Spec) -> FrameContent {
    let current = spec.view_current.unwrap_or(0);
    FrameContent {
        title: spec.title.clone(),
        summary: spec.summary.clone(),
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
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("look readback"),
        size: u64::from(stride * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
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

fn make_head(e: &MatrixEntityJson, i: usize) -> Result<Head, String> {
    let name = TextValue::Known(Text::new(e.name.as_str()).map_err(|err| format!("{err:?}"))?);
    let mut h = Head::new(name);
    if e.flag.is_some() {
        h = h.art(Art::new(format!("look:{i}"), e.key.clone()));
    }
    if let Some(c) = &e.colour {
        let [r, g, b] = hex(c)?;
        h = h.paint(Paint::Recorded(Color::rgba(r, g, b, u8::MAX)));
    }
    if let Some(s) = &e.short {
        h = h.short(s);
    }
    Ok(h)
}

fn build_matrix(spec: &Spec, m: &MatrixSpecJson, missing: bool, empty: bool) -> Result<Valid<MatrixModel>, String> {
    let mut scale = if m.diverging { HeatScale::diverging(Format::Integer) } else { HeatScale::sequential(Format::Integer) };
    if let Some(u) = &m.unit {
        scale = scale.unit(u);
    }
    let mut b = MatrixBuilder::new(spec.hour, scale);
    if m.wide {
        b.wide();
    }
    if let Some(c) = &m.corner {
        b.corner(c);
    }
    if let Some(mh) = &m.margin_header {
        b.margin(mh, Format::Integer);
    }
    if empty {
        return b.build().map_err(|e| format!("{e:?}"));
    }
    for (i, e) in m.entities.iter().enumerate() {
        b.column(&e.key, make_head(e, i)?);
    }
    let absent_word = m.absent_word.as_deref().unwrap_or("No casualties");
    let diag_word = m.diagonal_word.as_deref().unwrap_or("—");
    for (i, e) in m.entities.iter().enumerate() {
        let mut r = b.row(&e.key, make_head(e, i)?).absent(Entry::word(absent_word));
        let mut diag_set = false;
        for c in m.cells.iter().filter(|c| c.row == e.key) {
            if c.col == e.key {
                diag_set = true;
            }
            let entry = if missing && c.missing_when_missing {
                Entry::value(Value::NotRecorded(reason("Not recorded for this pair.")))
            } else if let Some(w) = &c.word {
                Entry::word(w)
            } else if let Some(v) = c.value {
                Entry::value(if v == 0 { Value::Zero } else { Value::known(Fixed::integer(i128::from(v))) })
            } else {
                Entry::value(Value::NotRecorded(reason("Not recorded for this pair.")))
            };
            r = r.cell(&c.col, entry);
        }
        if !diag_set {
            r = r.cell(&e.key, Entry::word(diag_word));
        }
        if let Some(mg) = m.margins.iter().find(|x| x.row == e.key) {
            let val = if missing && mg.missing_when_missing {
                Value::NotRecorded(reason("Row total not recorded."))
            } else if mg.value == 0 {
                Value::Zero
            } else {
                Value::known(Fixed::integer(i128::from(mg.value)))
            };
            r.margin(val);
        }
    }
    b.build().map_err(|e| format!("{e:?}"))
}

fn build_lanes(spec: &Spec, l: &LanesSpecJson, missing: bool, empty: bool) -> Result<Valid<LanesModel>, String> {
    let mut scale = if l.diverging { HeatScale::diverging(Format::Integer) } else { HeatScale::sequential(Format::Integer) };
    if let Some((lo, hi)) = l.fixed_range {
        scale = scale.fixed(Fixed::integer(i128::from(lo)), Fixed::integer(i128::from(hi)));
    }
    if let Some(u) = &l.unit {
        scale = scale.unit(u);
    }
    let mut b = LanesBuilder::new(spec.hour, (l.start, l.end), scale);
    for c in &l.categories {
        let paint = if let Some(hex_str) = &c.colour {
            let [r, g, b] = hex(hex_str)?;
            Some(Paint::Recorded(Color::rgba(r, g, b, u8::MAX)))
        } else {
            c.series.map(Paint::Series)
        };
        b.category(Category::new(&c.key, &c.label, paint));
    }
    for g in &l.gaps {
        if g.only_when_missing && !missing {
            continue;
        }
        b.gap(g.first, g.last, reason(&g.reason));
    }
    if empty {
        return b.build().map_err(|e| format!("{e:?}"));
    }
    let mut all_runs: Vec<(i32, &str, Option<i32>, Tile)> = Vec::new();
    for lane in &l.lanes {
        if lane.section {
            b.section(&lane.key, &lane.name);
        } else {
            b.lane(&lane.key, LaneHead::named(&lane.name));
            for run in &lane.runs {
                if missing && run.missing_when_missing {
                    continue;
                }
                let tile = if run.missing {
                    Tile::Level(Value::NotRecorded(reason("Not recorded at this hour.")))
                } else if !run.parts.is_empty() {
                    let parts: Vec<(Arc<str>, Value)> = run
                        .parts
                        .iter()
                        .map(|(k, pct)| (Arc::from(k.as_str()), Value::known(Fixed::new(i128::from(*pct), 2).expect("share"))))
                        .collect();
                    Tile::Parts(parts.into())
                } else if let Some(cat) = &run.category {
                    Tile::Category(Arc::from(cat.as_str()))
                } else if let Some(v) = run.level {
                    Tile::Level(if v == 0 { Value::Zero } else { Value::known(Fixed::integer(i128::from(v))) })
                } else {
                    Tile::Level(Value::NotRecorded(reason("Not recorded at this hour.")))
                };
                all_runs.push((run.start, &lane.key, run.end, tile));
            }
        }
    }
    all_runs.sort_by_key(|r| r.0);
    for (start, key, end, tile) in all_runs {
        b.run(key, start, end, tile);
    }
    b.build().map_err(|e| format!("{e:?}"))
}

fn shoot_matrix(gpu: &Gpu, text: &Arc<TextSystem>, spec: &Spec, m: &MatrixSpecJson, mode: Mode, state: &State) -> Result<Shot, String> {
    let scale = Scale::new(1.0).map_err(|e| format!("{e:?}"))?;
    let tokens = Tokens::resolve(Theme::built_in(mode), scale);
    let styles = FamilyStyles::at(scale);
    let cx = Ctx::new(&tokens, &styles, text.as_ref(), app_harness::ctx_revision(mode, 1.0)).with_art(&Atlas);
    let size = (spec.size.0 as f32, spec.size.1 as f32);
    let subject = Subject { subject: "this matrix".into(), things: "cells".into(), loading_label: None, pinned: true };
    let mut panel: Panel<HeatMatrix> = Panel::new(frame(spec), subject, size);
    let built = build_matrix(spec, m, state.missing, state.empty)?;
    panel.set_body(if state.empty { Body::Empty { reason: widget_core::body::EmptyReason::Nothing { message: None, partial: false } } } else { Body::Picture });
    panel.set_model(built, None);
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    let pointer = state.hover_cell.as_ref().and_then(|(row, col)| {
        let l = panel.layout()?;
        let model = panel.model()?;
        let rect = l.cell_rect(model, &RowKey::from(row.as_str()), col)?;
        Some(rect.centre())
    });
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
    for (id, ramp) in app_harness::heat_page::ramps(&tokens) {
        off.renderer.set_ramp(id, ramp);
    }
    let (fw, fh) = ((styles.heat_matrix.flag_w * 2.0).round() as u32, (styles.heat_matrix.flag_h * 2.0).round() as u32);
    for (i, e) in m.entities.iter().enumerate() {
        let Some(flag) = &e.flag else { continue };
        let id = ArtId(FLAG_BASE + u32::try_from(i).map_err(|err| err.to_string())?);
        off.renderer.set_art(&gpu.queue, id, &e.key, fw, fh, &flag_pixels(flag, fw, fh)?).map_err(|err| format!("{err:?}"))?;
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

fn shoot_lanes(gpu: &Gpu, text: &Arc<TextSystem>, spec: &Spec, l: &LanesSpecJson, mode: Mode, state: &State) -> Result<Shot, String> {
    let scale = Scale::new(1.0).map_err(|e| format!("{e:?}"))?;
    let tokens = Tokens::resolve(Theme::built_in(mode), scale);
    let styles = FamilyStyles::at(scale);
    let cx = Ctx::new(&tokens, &styles, text.as_ref(), app_harness::ctx_revision(mode, 1.0)).with_art(&Atlas);
    let size = (spec.size.0 as f32, spec.size.1 as f32);
    let subject = Subject { subject: "these lanes".into(), things: "regions".into(), loading_label: None, pinned: true };
    let mut panel: Panel<HeatLanes> = Panel::new(frame(spec), subject, size);
    let built = build_lanes(spec, l, state.missing, state.empty)?;
    panel.set_body(if state.empty { Body::Empty { reason: widget_core::body::EmptyReason::Nothing { message: None, partial: false } } } else { Body::Picture });
    panel.set_model(built, None);
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    let pointer = state.hover_lane.as_ref().and_then(|(key, at_hour)| {
        let lay = panel.layout()?;
        let row = lay.placed(&RowKey::from(key.as_str()))?;
        let x = lay.geo.x(*at_hour).min(lay.geo.plot.x1 - 2.0).max(lay.geo.plot.x0 + 2.0);
        let y = lay.geo.rows_top - lay.scroll + row.track.centre().y;
        Some(Point::new(x, y))
    });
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
    for (id, ramp) in app_harness::heat_page::ramps(&tokens) {
        off.renderer.set_ramp(id, ramp);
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

fn run(bytes: &[u8], out: &Path) -> Result<(), String> {
    let spec: Spec = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let gpu = Gpu::new()?;
    let text = Arc::new(TextSystem::bundled_only());
    for (mode, theme) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
        for state in &spec.states {
            let shot = match spec.kind {
                Kind::HeatMatrix => shoot_matrix(&gpu, &text, &spec, spec.matrix.as_ref().ok_or("missing matrix spec")?, mode, state)?,
                Kind::HeatLanes => shoot_lanes(&gpu, &text, &spec, spec.lanes.as_ref().ok_or("missing lanes spec")?, mode, state)?,
            };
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
    let mut args = std::env::args().skip(1);
    let (Some(spec), Some(out)) = (args.next(), args.next()) else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    let bytes = std::fs::read(&spec).unwrap_or_else(|e| {
        eprintln!("{spec}: {e}");
        std::process::exit(1);
    });
    if let Err(e) = run(&bytes, Path::new(&out)) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
