use std::path::{Path, PathBuf};
use std::sync::Arc;

use app_harness::{Gpu, Offscreen, Shot};
use scene_marks::{ArtId, Fades, Point, Rect};
use scene_render::{Layer, Placement, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use serde::Deserialize;
use widget_card::{ArtShape, Card, CardBuilder, CardModel};
use widget_core::art::ArtAtlas;
use widget_core::body::Subject;
use widget_core::value::Reason;
use widget_core::{Art, Body, Clock, Ctx, Fixed, Format, FrameContent, Nav, NumberFormat, Panel, Percent, Text, TextValue, TimeChip, Value};
use widget_card::meter::{MeterBuilder, MeterModel, Meters, Who as MeterWho};

const USAGE: &str = "usage: look-shot-card-meter <spec.json> <out folder>";

const ICON: u32 = 9000;
const BADGE_BASE: u32 = 9200;

struct Atlas;

impl ArtAtlas for Atlas {
    fn sprite(&self, handle: &str, _: scene_marks::ArtSize) -> Option<ArtId> {
        if handle == "look:icon" {
            return Some(ArtId(ICON));
        }
        handle.strip_prefix("badge:").and_then(|i| i.parse::<u32>().ok()).map(|i| ArtId(BADGE_BASE + i))
    }
}

#[derive(Deserialize)]
struct Spec {
    kind: String,
    name: String,
    title: String,
    size: (u32, u32),
    hour: i32,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    old: Option<PathBuf>,
    #[serde(default)]
    card: Option<CardSpecJson>,
    #[serde(default)]
    meter: Option<MeterSpecJson>,
    states: Vec<State>,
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

#[derive(Deserialize)]
struct CardSpecJson {
    #[serde(default)]
    art_shape: Option<String>,
    #[serde(default)]
    strong_titles: bool,
    rows: Vec<CardRowJson>,
}

#[derive(Deserialize)]
struct CardRowJson {
    key: String,
    name: String,
    #[serde(default)]
    badge: Option<u32>,
    #[serde(default)]
    figure_label: Option<String>,
    #[serde(default)]
    figure: Option<String>,
    #[serde(default)]
    missing_name: bool,
    #[serde(default)]
    missing_art: bool,
}

#[derive(Deserialize)]
struct MeterSpecJson {
    label: String,
    #[serde(default)]
    note_label: Option<String>,
    #[serde(default)]
    pictures: bool,
    rows: Vec<MeterRowJson>,
}

#[derive(Deserialize)]
struct MeterRowJson {
    key: String,
    #[serde(default)]
    section: Option<String>,
    #[serde(default)]
    count: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    sub: Option<String>,
    #[serde(default)]
    badge: Option<u32>,
    #[serde(default)]
    thousandths: Option<i64>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    missing_progress: bool,
    #[serde(default)]
    missing_note: Option<String>,
}

fn hsl_to_rgb(h_deg: f32, s: f32, l: f32) -> [u8; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let h = (h_deg % 360.0) / 60.0;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r1, g1, b1) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let to_u8 = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    [to_u8(r1), to_u8(g1), to_u8(b1)]
}

fn badge_pixels(index: u32, w: u32, h: u32) -> Vec<u8> {
    let hues = [190.0f32, 42.0, 104.0, 231.0, 319.0, 26.0, 159.0];
    let hue = hues[(index as usize) % hues.len()];
    let c0 = hsl_to_rgb(hue, 0.26, 0.47);
    let c1 = hsl_to_rgb(hue, 0.39, 0.20);
    let cream = [0xe9u8, 0xdf, 0xc4];
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let fx = (x as f32 + 0.5) / w as f32;
            let fy = (y as f32 + 0.5) / h as f32;
            let t = ((fx + fy) * 0.5).clamp(0.0, 1.0);
            let mut c = [
                (f32::from(c0[0]) + (f32::from(c1[0]) - f32::from(c0[0])) * t).round() as u8,
                (f32::from(c0[1]) + (f32::from(c1[1]) - f32::from(c0[1])) * t).round() as u8,
                (f32::from(c0[2]) + (f32::from(c1[2]) - f32::from(c0[2])) * t).round() as u8,
            ];
            let sx = fx * 32.0;
            let sy = fy * 32.0;
            let dist = ((sx - 16.0).powi(2) + (sy - 16.0).powi(2)).sqrt();
            if (dist - 11.0).abs() <= 0.9 {
                c = cream;
            }
            let shape = match index % 3 {
                0 => ((14.0..=18.0).contains(&sx) && (7.0..=25.0).contains(&sy)) || ((7.0..=25.0).contains(&sx) && (14.0..=18.0).contains(&sy)),
                1 => {
                    let dx = (sx - 16.0).abs() / 8.0;
                    let dy = (sy - 16.5).abs() / 9.0;
                    dx + dy <= 1.0
                }
                _ => ((9.0..=23.0).contains(&sx) && (16.0..=23.0).contains(&sy)) || ((12.0..=20.0).contains(&sx) && (10.0..=15.0).contains(&sy)),
            };
            if shape {
                c = cream;
            }
            px.extend_from_slice(&[c[0], c[1], c[2], u8::MAX]);
        }
    }
    px
}

fn reason(s: &str) -> Reason {
    Reason::new(s).expect("a reason")
}

fn known_text(s: &str) -> Result<TextValue, String> {
    Ok(TextValue::Known(Text::new(s).map_err(|e| format!("{e:?}"))?))
}

fn frame(spec: &Spec) -> FrameContent {
    FrameContent {
        title: spec.title.clone(),
        icon: spec.icon.as_ref().map(|_| Art::new("look:icon", spec.title.chars().next().map(String::from).unwrap_or_default())),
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

fn card_model(spec: &Spec, cfg: &CardSpecJson, missing: bool, empty: bool) -> Result<widget_core::model::Valid<CardModel>, String> {
    let mut b = CardBuilder::new(spec.hour, "Progress", Format::Number(NumberFormat::new(0).percent(Percent::Fraction)));
    if let Some(shape) = &cfg.art_shape {
        let s = match shape.as_str() {
            "icon" => ArtShape::Icon,
            "square" => ArtShape::Square,
            "wide" => ArtShape::Wide,
            "portrait" => ArtShape::Portrait,
            other => return Err(format!("unknown art_shape: {other}")),
        };
        b.art_shape(s);
    }
    if cfg.strong_titles {
        b.strong_titles();
    }
    if !empty {
        for (i, r) in cfg.rows.iter().enumerate() {
            let unread_name = missing && r.missing_name;
            let unread_art = missing && r.missing_art;
            let title = if unread_name { TextValue::NotRecorded(reason("This reading was not recorded.")) } else { known_text(&r.name)? };
            let mut item = b.item(&r.key, title);
            if let Some(badge) = r.badge {
                if unread_art {
                    item = item.art(Art::new(format!("missing:{i}"), "?"));
                } else {
                    let short: String = r.name.chars().take(2).collect();
                    item = item.art(Art::new(format!("badge:{badge}"), short));
                }
            }
            if let (Some(label), Some(fig)) = (&r.figure_label, &r.figure) {
                let _ = item.figure(label, known_text(fig)?);
            }
        }
    }
    b.build().map_err(|e| format!("{e:?}"))
}

fn shoot_card(gpu: &Gpu, text: &Arc<TextSystem>, spec: &Spec, mode: Mode, state: &State) -> Result<Shot, String> {
    let cfg = spec.card.as_ref().ok_or_else(|| "missing card section in spec".to_owned())?;
    let scale = Scale::new(1.0).map_err(|e| format!("{e:?}"))?;
    let tokens = Tokens::resolve(Theme::built_in(mode), scale);
    let styles = FamilyStyles::at(scale);
    let cx = Ctx::new(&tokens, &styles, text.as_ref(), app_harness::ctx_revision(mode, 1.0)).with_art(&Atlas);
    let size = (spec.size.0 as f32, spec.size.1 as f32);
    let subject = Subject { subject: "this card".into(), things: "rows".into(), loading_label: None, pinned: true };
    let mut panel: Panel<Card> = Panel::new(frame(spec), subject, size);
    let built = card_model(spec, cfg, state.missing, state.empty)?;
    panel.set_body(if state.empty { Body::Empty { reason: widget_core::body::EmptyReason::Nothing { message: None, partial: false } } } else { Body::Picture });
    panel.set_model(built, None);
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    let pointer = state.hover.and_then(|i| {
        let l = panel.layout()?;
        let r = l.row_rect(i);
        let x = match state.hover_x {
            Some(f) => r.x0 + r.width() * f,
            None => r.x0 + r.width() * 0.25,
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
    for i in 0..8u32 {
        off.renderer.set_art(&gpu.queue, ArtId(BADGE_BASE + i), &format!("badge {i}"), 32, 32, &badge_pixels(i, 32, 32)).map_err(|e| format!("{e:?}"))?;
    }
    if let Some(icon) = &spec.icon {
        let path = if mode == Mode::Dark { icon.replace("{theme}", "dark") } else { icon.replace("{theme}", "light") };
        let (w, h, px) = icon_pixels(Path::new(&path))?;
        off.renderer.set_art(&gpu.queue, ArtId(ICON), "icon", w, h, &px).map_err(|e| format!("{e:?}"))?;
    }
    let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, size.0, size.1), layer: Layer::Page }).map_err(|e| format!("{e:?}"))?;
    off.renderer.apply(id, &panel.patch()).map_err(|e| format!("{e:?}"))?;
    if let Some(tip) = panel.tooltip() {
        let build = app_shell::components::tooltip_scene(&cx, &tip, pointer.map(|p| (p.x, p.y)), spec.size);
        let over_id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, size.0, size.1), layer: Layer::Overlay }).map_err(|e| format!("{e:?}"))?;
        let mut scene = scene_marks::Scene::new();
        scene.reconcile(build, Fades::NONE);
        off.renderer.apply(over_id, &scene.patch()).map_err(|e| format!("{e:?}"))?;
    }
    let shot = off.shot(gpu);
    Ok(shot)
}

fn meter_model(spec: &Spec, cfg: &MeterSpecJson, missing: bool, empty: bool) -> Result<widget_core::model::Valid<MeterModel>, String> {
    let mut b = MeterBuilder::new(spec.hour, &cfg.label, Format::Number(NumberFormat::new(0).percent(Percent::Fraction)));
    if cfg.pictures {
        b.pictures();
    }
    if let Some(nl) = &cfg.note_label {
        b.note_label(nl);
    }
    if !empty {
        for r in &cfg.rows {
            if let Some(sec) = &r.section {
                let s = b.section(&r.key, known_text(sec)?);
                if let Some(c) = &r.count {
                    let _ = s.count(known_text(c)?);
                }
                continue;
            }
            let mut who = MeterWho::new(known_text(&r.name)?);
            if let Some(badge) = r.badge {
                let short: String = r.name.chars().take(3).collect();
                who = who.art(Art::new(format!("badge:{badge}"), short));
            }
            let unread = missing && r.missing_progress;
            let val = if unread {
                Value::NotRecorded(reason("Progress was not recorded at this hour."))
            } else {
                let t = r.thousandths.unwrap_or(0);
                Value::known(Fixed::new(i128::from(t), 3).map_err(|e| format!("{e:?}"))?)
            };
            let max = Value::known(Fixed::integer(1));
            let mut row = b.meter(&r.key, who, val, max);
            if let Some(sub) = &r.sub {
                row = row.sub(known_text(sub)?);
            }
            let note = if unread { r.missing_note.as_deref() } else { r.note.as_deref() };
            if let Some(n) = note {
                let _ = row.note(known_text(n)?);
            }
        }
    }
    b.build().map_err(|e| format!("{e:?}"))
}

fn shoot_meter(gpu: &Gpu, text: &Arc<TextSystem>, spec: &Spec, mode: Mode, state: &State) -> Result<Shot, String> {
    let cfg = spec.meter.as_ref().ok_or_else(|| "missing meter section in spec".to_owned())?;
    let scale = Scale::new(1.0).map_err(|e| format!("{e:?}"))?;
    let tokens = Tokens::resolve(Theme::built_in(mode), scale);
    let styles = FamilyStyles::at(scale);
    let cx = Ctx::new(&tokens, &styles, text.as_ref(), app_harness::ctx_revision(mode, 1.0)).with_art(&Atlas);
    let size = (spec.size.0 as f32, spec.size.1 as f32);
    let subject = Subject { subject: "these meters".into(), things: "meters".into(), loading_label: None, pinned: true };
    let mut panel: Panel<Meters> = Panel::new(frame(spec), subject, size);
    let built = meter_model(spec, cfg, state.missing, state.empty)?;
    panel.set_body(if state.empty { Body::Empty { reason: widget_core::body::EmptyReason::Nothing { message: None, partial: false } } } else { Body::Picture });
    panel.set_model(built, None);
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    let pointer = state.hover.and_then(|i| {
        let l = panel.layout()?;
        let r = l.row_rect(i);
        let x = match state.hover_x {
            Some(f) => r.x0 + r.width() * f,
            None => r.x0 + r.width() * 0.56,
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
    for i in 0..8u32 {
        off.renderer.set_art(&gpu.queue, ArtId(BADGE_BASE + i), &format!("badge {i}"), 32, 32, &badge_pixels(i, 32, 32)).map_err(|e| format!("{e:?}"))?;
    }
    if let Some(icon) = &spec.icon {
        let path = if mode == Mode::Dark { icon.replace("{theme}", "dark") } else { icon.replace("{theme}", "light") };
        let (w, h, px) = icon_pixels(Path::new(&path))?;
        off.renderer.set_art(&gpu.queue, ArtId(ICON), "icon", w, h, &px).map_err(|e| format!("{e:?}"))?;
    }
    let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, size.0, size.1), layer: Layer::Page }).map_err(|e| format!("{e:?}"))?;
    off.renderer.apply(id, &panel.patch()).map_err(|e| format!("{e:?}"))?;
    if let Some(tip) = panel.tooltip() {
        let build = app_shell::components::tooltip_scene(&cx, &tip, pointer.map(|p| (p.x, p.y)), spec.size);
        let over_id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, size.0, size.1), layer: Layer::Overlay }).map_err(|e| format!("{e:?}"))?;
        let mut scene = scene_marks::Scene::new();
        scene.reconcile(build, Fades::NONE);
        off.renderer.apply(over_id, &scene.patch()).map_err(|e| format!("{e:?}"))?;
    }
    let shot = off.shot(gpu);
    Ok(shot)
}

fn run(spec_path: &Path, out: &Path) -> Result<(), String> {
    let bytes = std::fs::read(spec_path).map_err(|e| format!("{}: {e}", spec_path.display()))?;
    let spec: Spec = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let gpu = Gpu::new()?;
    let text = Arc::new(TextSystem::bundled_only());
    for (mode, theme) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
        for state in &spec.states {
            let shot = match spec.kind.as_str() {
                "card" => shoot_card(&gpu, &text, &spec, mode, state)?,
                "meter" => shoot_meter(&gpu, &text, &spec, mode, state)?,
                other => return Err(format!("unknown kind: {other}")),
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
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [spec, out] = args.as_slice() else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    if let Err(e) = run(Path::new(spec), Path::new(out)) {
        eprintln!("look-shot-card-meter: {e}");
        std::process::exit(1);
    }
}
