use std::path::{Path, PathBuf};
use std::sync::Arc;

use app_harness::{FORMAT, Gpu, Offscreen, Shot};
use app_shell::components::{Kit, tooltip};
use scene_marks::{ArtId, Color, Fades, Point, Rect};
use scene_render::{Layer, Placement, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use serde::Deserialize;
use widget_bars::{AxisChoice, Bars, BarsBuilder, BarsModel, PartSpec, Readout, Who as BarsWho};
use widget_core::art::ArtAtlas;
use widget_core::body::Subject;
use widget_core::model::Paint;
use widget_core::value::{Bound, Direction, Reason};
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
    kind: Kind,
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
    summary: Option<String>,
    #[serde(default)]
    summary_missing: Option<String>,
    #[serde(default)]
    old: Option<PathBuf>,
    #[serde(default)]
    bars: Option<BarsSpecJson>,
    states: Vec<State>,
}

#[derive(Default, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    #[default]
    Table,
    Bars,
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
    #[serde(default)]
    cross: Option<String>,
}

#[derive(Deserialize)]
struct State {
    name: String,
    #[serde(default)]
    hover: Option<usize>,
    #[serde(default)]
    hover_x: Option<f32>,
    #[serde(default)]
    pin: Option<usize>,
    #[serde(default)]
    missing: bool,
    #[serde(default)]
    empty: bool,
}

pub(crate) struct Atlas;

pub(crate) const ICON: u32 = 9000;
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

fn frame(spec: &Spec, state: &State) -> FrameContent {
    let summary = if state.empty {
        None
    } else if state.missing {
        spec.summary_missing.clone().or_else(|| spec.summary.clone())
    } else {
        spec.summary.clone()
    };
    let current = spec.view_current.unwrap_or_else(|| 1.min(u16::try_from(spec.views.len()).unwrap_or(u16::MAX).saturating_sub(1)));
    FrameContent {
        title: spec.title.clone(),
        summary,
        icon: spec.icon.as_ref().map(|_| Art::new("look:icon", spec.title.chars().next().map(String::from).unwrap_or_default())),
        views: (!spec.views.is_empty()).then(|| ViewSwitch { icon: widget_core::Icon::ChartBars, label: format!("{} view", spec.title), choices: spec.views.clone(), current }),
        time: Some(TimeChip::Live { playing: false }),
        ..FrameContent::default()
    }
}

pub(crate) fn read_png(path: &Path) -> Result<Shot, String> {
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

pub(crate) fn icon_pixels(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let s = read_png(path)?;
    Ok((s.width, s.height, s.rgba))
}

pub(crate) fn egui_layer(gpu: &Gpu, size: (u32, u32), tokens: &Tokens, styles: &FamilyStyles, tip: &widget_core::Tooltip, pointer: Option<Point>, flags: &[(String, u32, u32, Vec<u8>)]) -> Shot {
    let ctx = egui::Context::default();
    ctx.set_fonts(app_shell::style::fonts());
    let style = app_shell::style::egui_style(tokens, styles, false);
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.set_style_of(theme, style.clone());
    }
    ctx.set_theme(if tokens.mode == Mode::Dark { egui::Theme::Dark } else { egui::Theme::Light });
    let kit = Kit::new(tokens, styles, false);
    let shown: std::collections::HashMap<&str, egui::TextureHandle> = flags.iter().map(|(handle, w, h, px)| (handle.as_str(), ctx.load_texture(handle, egui::ColorImage::from_rgba_unmultiplied([*w as usize, *h as usize], px), egui::TextureOptions::LINEAR))).collect();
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
            tooltip(&c, &kit, egui::Id::new("look tooltip"), tip, anchor, &|art, _| shown.get(&*art.handle).map(egui::TextureHandle::id));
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

pub(crate) fn over(base: &mut Shot, layer: &Shot) {
    for (b, l) in base.rgba.chunks_exact_mut(4).zip(layer.rgba.chunks_exact(4)) {
        let a = f32::from(l[3]) / 255.0;
        for i in 0..3 {
            b[i] = (f32::from(l[i]) + f32::from(b[i]) * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
        }
    }
}

pub(crate) fn beside(old: &Shot, new: &Shot, gap: u32, ground: [u8; 4]) -> Shot {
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
    match spec.kind {
        Kind::Table => shoot_table(gpu, text, spec, mode, state),
        Kind::Bars => shoot_bars(gpu, text, spec, mode, state),
    }
}

fn shoot_table(gpu: &Gpu, text: &Arc<TextSystem>, spec: &Spec, mode: Mode, state: &State) -> Result<Shot, String> {
    let scale = Scale::new(1.0).map_err(|e| format!("{e:?}"))?;
    let tokens = Tokens::resolve(Theme::built_in(mode), scale);
    let styles = FamilyStyles::at(scale);
    let cx = Ctx::new(&tokens, &styles, text.as_ref(), app_harness::ctx_revision(mode, 1.0)).with_art(&Atlas);
    let size = (spec.size.0 as f32, spec.size.1 as f32);
    let subject = Subject { subject: "this table".into(), things: "rows".into(), loading_label: None, pinned: true };
    let mut panel: Panel<TableFamily> = Panel::new(frame(spec, state), subject, size);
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
    look.dress(&mut off.renderer);
    let mut flags = Vec::new();
    let (fw, fh) = ((styles.table.flag_w * 2.0).round() as u32, (styles.table.flag_h * 2.0).round() as u32);
    for (i, r) in spec.rows.iter().enumerate() {
        let id = ArtId(FLAG_BASE + u32::try_from(i).map_err(|e| e.to_string())?);
        let px = flag_pixels(&r.flag, fw, fh)?;
        off.renderer.set_art(&gpu.queue, id, &r.key, fw, fh, &px).map_err(|e| format!("{e:?}"))?;
        flags.push((format!("look:{i}"), fw, fh, px));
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
        over(&mut shot, &egui_layer(gpu, spec.size, &tokens, &styles, &tip, pointer, &flags));
    }
    Ok(shot)
}

#[derive(Deserialize)]
struct Probe {
    #[serde(default)]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct BarsSpecJson {
    form: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    axis: Option<String>,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    scale_max: Option<i64>,
    #[serde(default)]
    left_header: Option<String>,
    #[serde(default)]
    right_header: Option<String>,
    #[serde(default)]
    readout_header: Option<String>,
    #[serde(default)]
    parts: Vec<BarsPartJson>,
    #[serde(default)]
    rows: Vec<BarsRowJson>,
    #[serde(default)]
    empty_message: Option<String>,
}

#[derive(Deserialize)]
struct BarsPartJson {
    key: String,
    label: String,
    #[serde(default)]
    series: Option<u8>,
    #[serde(default)]
    colour: Option<String>,
}

#[derive(Deserialize)]
struct BarsRowJson {
    key: String,
    #[serde(default)]
    section: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    colour: Option<String>,
    #[serde(default)]
    series: Option<u8>,
    #[serde(default)]
    flag: Option<Flag>,
    #[serde(default)]
    value: Option<i64>,
    #[serde(default)]
    target: Option<i64>,
    #[serde(default)]
    left: Option<i64>,
    #[serde(default)]
    right: Option<i64>,
    #[serde(default)]
    whole: Option<i64>,
    #[serde(default)]
    parts: Vec<Option<i64>>,
    #[serde(default)]
    readout: Option<String>,
    #[serde(default)]
    readout_note: Option<String>,
    #[serde(default)]
    shortfall: Option<String>,
    #[serde(default)]
    missing_mode: Option<String>,
    #[serde(default)]
    missing_readout: Option<String>,
    #[serde(default)]
    missing_whole: Option<i64>,
}

fn bars_paint(colour: Option<&str>, series: Option<u8>) -> Result<Paint, String> {
    if let Some(c) = colour {
        let [r, g, b] = hex(c)?;
        return Ok(Paint::Recorded(Color::rgba(r, g, b, u8::MAX)));
    }
    Ok(Paint::Series(series.unwrap_or(0)))
}

fn bars_text(s: &str) -> Result<TextValue, String> {
    Ok(TextValue::Known(Text::new(s).map_err(|e| format!("{e:?}"))?))
}

fn bars_model(spec: &Spec, cfg: &BarsSpecJson, missing: bool, empty: bool) -> Result<widget_core::model::Valid<BarsModel>, String> {
    let parts: Vec<PartSpec> = cfg
        .parts
        .iter()
        .map(|p| Ok(PartSpec::new(p.key.as_str(), p.label.as_str(), bars_paint(p.colour.as_deref(), p.series)?)))
        .collect::<Result<_, String>>()?;
    let mut b = match cfg.form.as_str() {
        "race" => BarsBuilder::race(spec.hour, &cfg.label, Format::Integer),
        "shares" => BarsBuilder::shares(spec.hour, &cfg.label, Format::Integer, &parts),
        "stacked" => BarsBuilder::stacked(spec.hour, &cfg.label, Format::Integer, &parts),
        "butterfly" => BarsBuilder::butterfly(spec.hour, cfg.left_header.as_deref().unwrap_or("Left"), cfg.right_header.as_deref().unwrap_or("Right"), Format::Integer),
        other => return Err(format!("unknown bars form: {other}")),
    };
    match cfg.axis.as_deref() {
        Some("on") => {
            b.axis(AxisChoice::On);
        }
        Some("off") => {
            b.axis(AxisChoice::Off);
        }
        _ => {}
    }
    if let Some(u) = &cfg.unit {
        b.unit(u);
    }
    if let Some(m) = cfg.scale_max {
        b.scale_max(Fixed::integer(i128::from(m)));
    }
    if let Some(h) = &cfg.readout_header {
        b.readout_header(h);
    }
    let absent = || Value::NotRecorded(reason("This reading was not recorded."));
    let known = |v: i64| Value::known(Fixed::integer(i128::from(v)));
    let rows: &[BarsRowJson] = if empty { &[] } else { &cfg.rows };
    for (i, r) in rows.iter().enumerate() {
        if let Some(sec) = &r.section {
            b.section(&r.key, sec);
            continue;
        }
        let paint = bars_paint(r.colour.as_deref(), r.series)?;
        let mut who = BarsWho::new(bars_text(&r.name)?, paint);
        if r.flag.is_some() {
            who = who.art(Art::new(format!("look:{i}"), r.key.clone()));
        }
        let drop = missing && r.missing_mode.is_some();
        let mode = if drop { r.missing_mode.as_deref() } else { None };
        match cfg.form.as_str() {
            "race" => {
                let val = if mode == Some("value") { absent() } else { r.value.map_or_else(absent, known) };
                let mut row = b.row(&r.key, who, val);
                if let Some(t) = r.target {
                    row = row.target(known(t));
                }
                let primary = if drop { r.missing_readout.as_deref() } else { r.readout.as_deref() };
                if let Some(p) = primary {
                    let mut ro = Readout::of(bars_text(p)?);
                    if !drop {
                        if let Some(n) = &r.readout_note {
                            ro.note = Some(bars_text(n)?);
                        }
                        if let Some(s) = &r.shortfall {
                            ro.shortfall = Some(bars_text(s)?);
                        }
                    }
                    row.readout(ro);
                }
            }
            "butterfly" => {
                let lv = if mode == Some("left") { absent() } else { r.left.map_or_else(absent, known) };
                let rv = if mode == Some("right") { absent() } else { r.right.map_or_else(absent, known) };
                let row = b.sides_row(&r.key, who, lv, rv);
                if !drop
                    && let Some(p) = &r.readout
                {
                    row.readout(Readout::of(bars_text(p)?));
                }
            }
            "shares" | "stacked" => {
                let whole = if mode == Some("whole") {
                    absent()
                } else if mode == Some("part1") {
                    let known_total = r.missing_whole.unwrap_or_else(|| r.whole.unwrap_or(0));
                    Value::partial(Fixed::integer(i128::from(known_total)), reason("This reading was not recorded."), Bound::AtLeast)
                } else {
                    r.whole.map_or_else(absent, known)
                };
                let pvals: Vec<(Arc<str>, Value)> = cfg
                    .parts
                    .iter()
                    .enumerate()
                    .map(|(j, p)| {
                        let v = if mode == Some("whole") || (mode == Some("part1") && j == 1) {
                            absent()
                        } else {
                            r.parts.get(j).and_then(|x| *x).map_or_else(absent, known)
                        };
                        (Arc::from(p.key.as_str()), v)
                    })
                    .collect();
                let row = b.share_row(&r.key, who, whole, pvals);
                if mode == Some("part1") {
                    if let Some(p) = &r.missing_readout {
                        let text = Text::new(p.as_str()).map_err(|e| format!("{e:?}"))?;
                        row.readout(Readout::of(TextValue::Partial { text, reason: reason("This reading was not recorded."), bound: Bound::AtLeast }));
                    }
                } else if mode == Some("whole") {
                    if let Some(p) = &r.missing_readout {
                        row.readout(Readout::of(TextValue::NotRecorded(reason(p))));
                    }
                } else if let Some(p) = &r.readout {
                    row.readout(Readout::of(bars_text(p)?));
                }
            }
            _ => {}
        }
    }
    b.build().map_err(|e| format!("{e:?}"))
}

fn shoot_bars(gpu: &Gpu, text: &Arc<TextSystem>, spec: &Spec, mode: Mode, state: &State) -> Result<Shot, String> {
    let cfg = spec.bars.as_ref().ok_or_else(|| "missing bars section in spec".to_owned())?;
    let scale = Scale::new(1.0).map_err(|e| format!("{e:?}"))?;
    let tokens = Tokens::resolve(Theme::built_in(mode), scale);
    let styles = FamilyStyles::at(scale);
    let cx = Ctx::new(&tokens, &styles, text.as_ref(), app_harness::ctx_revision(mode, 1.0)).with_art(&Atlas);
    let size = (spec.size.0 as f32, spec.size.1 as f32);
    let subject = Subject { subject: "this chart".into(), things: "rows".into(), loading_label: None, pinned: true };
    let mut panel: Panel<Bars> = Panel::new(frame(spec, state), subject, size);
    let built = bars_model(spec, cfg, state.missing, state.empty)?;
    let body = if state.empty {
        Body::Empty { reason: widget_core::body::EmptyReason::Nothing { message: cfg.empty_message.clone(), partial: false } }
    } else {
        Body::Picture
    };
    panel.set_body(body);
    panel.set_model(built, None);
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    let pointer = state.hover.and_then(|i| {
        let l = panel.layout()?;
        let r = l.row_rect(i);
        let x = match state.hover_x {
            Some(f) => l.geo.plot_left + (l.geo.plot_right - l.geo.plot_left) * f,
            None => l.geo.plot_left + (l.geo.plot_right - l.geo.plot_left) * 0.23,
        };
        Some(Point::new(x, r.centre().y))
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
    look.dress(&mut off.renderer);
    let mut flags = Vec::new();
    let (fw, fh) = ((styles.bars.flag_w * 2.0).round() as u32, (styles.bars.flag_h * 2.0).round() as u32);
    for (i, r) in cfg.rows.iter().enumerate() {
        if let Some(flag) = &r.flag {
            let id = ArtId(FLAG_BASE + u32::try_from(i).map_err(|e| e.to_string())?);
            let px = flag_pixels(flag, fw, fh)?;
            off.renderer.set_art(&gpu.queue, id, &r.key, fw, fh, &px).map_err(|e| format!("{e:?}"))?;
            flags.push((format!("look:{i}"), fw, fh, px));
        }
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
        over(&mut shot, &egui_layer(gpu, spec.size, &tokens, &styles, &tip, pointer, &flags));
    }
    Ok(shot)
}

fn run(spec_path: &Path, out: &Path) -> Result<(), String> {
    let bytes = std::fs::read(spec_path).map_err(|e| format!("{}: {e}", spec_path.display()))?;
    let kind: Probe = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if kind.kind.as_deref() == Some("time-chart") {
        return time_chart::run(&bytes, out);
    }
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
        eprintln!("look-shot: {e}");
        std::process::exit(1);
    }
}

mod time_chart {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use app_harness::{Gpu, Offscreen, Shot};
    use scene_marks::{ArtId, Color, Fades, Point, Rect};
    use scene_render::{Layer, Placement, RendererOptions};
    use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
    use scene_text::TextSystem;
    use serde::Deserialize;
    use widget_core::body::Subject;
    use widget_core::model::Paint;
    use widget_core::model::series::{Exact, Summary, flag};
    use widget_core::value::Reason;
    use widget_core::{Art, Body, Clock, Ctx, Fixed, Format, FrameContent, Panel, TimeChip, Value, ViewSwitch};
    use widget_time_chart::{Darkness, TimeChart, TimeChartBuilder, Who};

    use super::{Atlas, FLAG_BASE, Flag, ICON, beside, egui_layer, flag_pixels, hex, icon_pixels, over, read_png};

    const DAY: i32 = 24;

    #[derive(Deserialize)]
    struct Spec {
        name: String,
        title: String,
        size: (u32, u32),
        origin: i32,
        days: i32,
        form: String,
        #[serde(default)]
        step: bool,
        #[serde(default)]
        percent: bool,
        #[serde(default)]
        hourly: bool,
        #[serde(default)]
        legend: Option<bool>,
        #[serde(default)]
        end_labels: Option<bool>,
        #[serde(default)]
        icon: Option<String>,
        #[serde(default)]
        views: Vec<String>,
        #[serde(default)]
        old: Option<PathBuf>,
        series: Vec<Series>,
        #[serde(default)]
        markers: Vec<Marker>,
        #[serde(default)]
        gap: Option<(i32, i32)>,
        #[serde(default)]
        held_shift: Option<u32>,
        states: Vec<State>,
    }

    #[derive(Deserialize)]
    struct Series {
        key: String,
        name: String,
        #[serde(default)]
        colour: Option<String>,
        #[serde(default)]
        slot: Option<u8>,
        #[serde(default)]
        flag: Option<Flag>,
        points: Vec<(i32, i64)>,
        #[serde(default)]
        holes: Vec<(i32, i32)>,
    }

    #[derive(Deserialize)]
    struct Marker {
        key: String,
        day: i32,
        title: String,
        flag: usize,
    }

    #[derive(Deserialize)]
    struct State {
        name: String,
        #[serde(default)]
        hover: Option<(f32, f32)>,
        #[serde(default)]
        missing: bool,
    }

    fn reason(s: &str) -> Reason {
        Reason::new(s).expect("a reason")
    }

    fn fixed(hundredths: i64) -> Fixed {
        Fixed::from_i64(hundredths, 2).expect("a fixture value")
    }

    type Held = (Vec<Summary>, Exact, Option<(i32, Value)>, Vec<(i32, Value)>);

    fn held(raw: &[(i32, i64)], origin: i32, hour: i32, shift: u32) -> Held {
        let size = 1i32 << shift;
        let edge = origin + (hour - origin) / size * size;
        let mut sorted = raw.to_vec();
        sorted.sort_by_key(|&(at, _)| at);
        let (mut next, mut now): (usize, Option<i64>) = (0, None);
        let mut value_at = |at: i32| {
            while let Some(&(_, v)) = sorted.get(next).filter(|&&(h, _)| h <= at) {
                now = Some(v);
                next += 1;
            }
            now
        };
        let (mut sums, mut units) = (Vec::new(), Vec::new());
        for start in (origin..edge).step_by(usize::try_from(size).unwrap_or(1)) {
            let hours: Vec<Option<i64>> = (start..start + size).map(&mut value_at).collect();
            let valued: Vec<i64> = hours.iter().flatten().copied().collect();
            let (Some(&first), Some(&last), Some(&lo), Some(&hi)) = (valued.first(), valued.last(), valued.iter().min(), valued.iter().max()) else {
                sums.push(Summary { flags: flag::ABSENT | flag::BREAK_BEFORE | flag::BREAK_AFTER, ..Summary::EMPTY });
                units.push((0, 0));
                continue;
            };
            let mut flags = flag::VALUE | flag::EXACT;
            if valued.len() < hours.len() {
                flags |= flag::ABSENT;
            }
            if hours.first().is_some_and(Option::is_none) {
                flags |= flag::BREAK_BEFORE;
            }
            if hours.last().is_some_and(Option::is_none) {
                flags |= flag::BREAK_AFTER;
            }
            let at = |v: i64| fixed(v).plotted();
            sums.push(Summary { first: at(first), last: at(last), min: at(lo), max: at(hi), flags, ..Summary::EMPTY });
            units.push((lo, hi));
        }
        let enter = (edge > origin).then(|| value_at(edge - 1).map(|v| (edge - 1, Value::known(fixed(v))))).flatten();
        let after = sorted.iter().filter(|&&(at, _)| at >= edge).map(|&(at, v)| (at, Value::known(fixed(v)))).collect();
        (sums, Exact::new(2, units), enter, after)
    }

    fn model(spec: &Spec, missing: bool) -> Result<widget_core::model::Valid<widget_time_chart::TimeChartModel>, String> {
        let hour = spec.origin + spec.days * DAY;
        let format = if spec.percent { Format::WholePercent } else { Format::Integer };
        let mut b = match spec.form.as_str() {
            "stacked" => TimeChartBuilder::stacked(spec.origin, hour, &spec.title, format),
            "share" => TimeChartBuilder::share(spec.origin, hour, &spec.title, format),
            _ => TimeChartBuilder::lines(spec.origin, hour, &spec.title, format),
        };
        if spec.step {
            b.step();
        }
        if let Some(on) = spec.legend {
            b.legend(on);
        }
        if let Some(on) = spec.end_labels {
            b.end_labels(on);
        }
        let gap = spec.gap.filter(|_| missing);
        if let Some((a, z)) = gap {
            b.gap(spec.origin + a * DAY, Some(spec.origin + z * DAY + DAY - 1), Darkness::Gap, "The game was not running");
        }
        for (i, s) in spec.series.iter().enumerate() {
            let paint = match (&s.colour, s.slot) {
                (Some(c), _) => {
                    let [r, g, bl] = hex(c)?;
                    Paint::Recorded(Color::rgba(r, g, bl, u8::MAX))
                }
                (None, slot) => Paint::Series(slot.unwrap_or(0)),
            };
            let mut who = Who::named(&s.name, paint);
            if s.flag.is_some() {
                who = who.art(Art::new(format!("look:{i}"), s.key.clone()));
            }
            let holes: &[(i32, i32)] = if missing { &s.holes } else { &[] };
            let mut readings: Vec<(i32, Value)> = holes.iter().map(|(a, _)| (spec.origin + a * DAY, Value::NotRecorded(reason("Not recorded for this country.")))).collect();
            let mut raw: Vec<(i32, i64)> = Vec::new();
            let hidden = |hour: i32| {
                let day = hour.div_euclid(DAY);
                gap.is_some_and(|(a, z)| (a..=z).contains(&day)) || holes.iter().any(|(a, z)| (*a..=*z).contains(&day))
            };
            let mut push = |hour: i32, hundredths: i64| {
                if !hidden(hour) {
                    readings.push((spec.origin + hour, Value::known(Fixed::from_i64(hundredths, 2).expect("a fixture value"))));
                    raw.push((spec.origin + hour, hundredths));
                }
            };
            for (i, &(day, v)) in s.points.iter().enumerate() {
                match s.points.get(i + 1).filter(|_| spec.hourly) {
                    Some(&(next, w)) => {
                        let span = (next - day) * DAY;
                        for h in 0..span {
                            push(day * DAY + h, (100.0 * (v as f64 + (w - v) as f64 * f64::from(h) / f64::from(span))).round() as i64);
                        }
                    }
                    None => push(day * DAY, v * 100),
                }
            }
            match spec.held_shift {
                Some(shift) if holes.is_empty() && gap.is_none() => {
                    let (sums, exact, enter, after) = held(&raw, spec.origin, hour, shift);
                    b.line(&s.key, who).window(shift, spec.origin, sums, Some(exact), enter).readings(after);
                }
                _ => {
                    b.line(&s.key, who).readings(readings);
                }
            }
        }
        for m in &spec.markers {
            b.marker(&m.key, spec.origin + m.day * DAY, &m.title).art(Art::new(format!("look:{}", m.flag), spec.series.get(m.flag).map(|s| s.key.clone()).unwrap_or_default()));
        }
        b.build().map_err(|e| format!("{e:?}"))
    }

    fn frame(spec: &Spec) -> FrameContent {
        FrameContent {
            title: spec.title.clone(),
            icon: spec.icon.as_ref().map(|_| Art::new("look:icon", spec.title.chars().next().map(String::from).unwrap_or_default())),
            views: (!spec.views.is_empty()).then(|| ViewSwitch { icon: widget_core::Icon::ChartBars, label: format!("{} view", spec.title), choices: spec.views.clone(), current: 1.min(u16::try_from(spec.views.len()).unwrap_or(u16::MAX) - 1) }),
            time: Some(TimeChip::Live { playing: false }),
            ..FrameContent::default()
        }
    }

    fn shoot(gpu: &Gpu, text: &Arc<TextSystem>, spec: &Spec, mode: Mode, state: &State) -> Result<Shot, String> {
        let scale = Scale::new(1.0).map_err(|e| format!("{e:?}"))?;
        let tokens = Tokens::resolve(Theme::built_in(mode), scale);
        let styles = FamilyStyles::at(scale);
        let cx = Ctx::new(&tokens, &styles, text.as_ref(), app_harness::ctx_revision(mode, 1.0)).with_art(&Atlas);
        let size = (spec.size.0 as f32, spec.size.1 as f32);
        let subject = Subject { subject: "this chart".into(), things: "readings".into(), loading_label: None, pinned: true };
        let mut panel: Panel<TimeChart> = Panel::new(frame(spec), subject, size);
        panel.set_body(Body::Picture);
        panel.set_model(model(spec, state.missing)?, None);
        panel.rebuild(&cx, Fades::NONE);
        panel.pose(&cx, &Clock::still(0.0));
        let pointer = state.hover.map(|(x, y)| Point::new(x, y));
        if let Some(at) = pointer {
            panel.pointer_move(&cx, at);
        }
        panel.rebuild(&cx, Fades::NONE);
        panel.pose(&cx, &Clock::still(0.0));
        let mut off = Offscreen::new(gpu, spec.size, RendererOptions::default(), text.clone());
        let look = app_harness::family_page::look(&tokens);
        look.dress(&mut off.renderer);
        let mut flags = Vec::new();
        let (fw, fh) = ((styles.bars.flag_w * 2.0).round() as u32, (styles.bars.flag_h * 2.0).round() as u32);
        for (i, s) in spec.series.iter().enumerate() {
            let Some(flag) = &s.flag else { continue };
            let id = ArtId(FLAG_BASE + u32::try_from(i).map_err(|e| e.to_string())?);
            let px = flag_pixels(flag, fw, fh)?;
            off.renderer.set_art(&gpu.queue, id, &s.key, fw, fh, &px).map_err(|e| format!("{e:?}"))?;
            flags.push((format!("look:{i}"), fw, fh, px));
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
            over(&mut shot, &egui_layer(gpu, spec.size, &tokens, &styles, &tip, pointer, &flags));
        }
        Ok(shot)
    }

    pub fn run(bytes: &[u8], out: &Path) -> Result<(), String> {
        let spec: Spec = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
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
}
