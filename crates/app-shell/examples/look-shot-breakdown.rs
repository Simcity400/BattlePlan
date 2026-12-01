use std::path::{Path, PathBuf};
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
use widget_core::value::{Bound, Reason};
use widget_core::{Art, Body, Clock, Ctx, Fixed, Format, FrameContent, Nav, Panel, Text, TextValue, TimeChip, Value, ViewSwitch};

#[path = "look-shot.rs"]
#[expect(dead_code, reason = "the breakdown shot borrows the panel, tooltip and comparison helpers of look-shot and none of its kinds")]
mod look;

use look::{Atlas, ICON, beside, egui_layer, icon_pixels, over, read_png};

const USAGE: &str = "usage: look-shot-breakdown <spec.json> <out folder>

Renders a breakdown panel off-screen from the spec, in each theme and state the spec lists, with
the tooltip drawn by the chrome on top, and writes <name>_<theme>_<state>.png into the out folder,
and <name>_<theme>_<state>.compare.png beside the old capture of the same name when the spec
names an old capture folder.";

#[derive(Deserialize)]
struct Spec {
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
    old: Option<PathBuf>,
    breakdown: Shape,
    states: Vec<State>,
}

#[derive(Deserialize)]
struct Shape {
    form: String,
    label: String,
    whole: i64,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    period: Option<String>,
    #[serde(default)]
    comparison: Option<Comparison>,
    #[serde(default)]
    parts: Vec<Part>,
    #[serde(default)]
    missing_parts: Vec<Part>,
    #[serde(default)]
    missing_unrecorded: Option<String>,
    #[serde(default)]
    missing_reason: Option<String>,
}

#[derive(Deserialize)]
struct Comparison {
    label: String,
    value: i64,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Deserialize)]
struct Part {
    key: String,
    name: String,
    #[serde(default)]
    ordinal: Option<u8>,
    #[serde(default)]
    value: Option<i64>,
    #[serde(default)]
    children: Vec<Child>,
}

#[derive(Deserialize)]
struct Child {
    key: String,
    name: String,
    tint: u8,
    value: i64,
}

#[derive(Deserialize)]
struct State {
    name: String,
    #[serde(default)]
    hover_point: Option<(f32, f32)>,
    #[serde(default)]
    pin: Option<usize>,
    #[serde(default)]
    missing: bool,
    #[serde(default)]
    empty: bool,
}

fn reason(s: &str) -> Reason {
    Reason::new(s).expect("a reason")
}

fn text_value(s: &str) -> Result<TextValue, String> {
    Ok(TextValue::Known(Text::new(s).map_err(|e| format!("{e:?}"))?))
}

fn whole(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

fn model(hour: i32, shape: &Shape, missing: bool) -> Result<Valid<BreakdownModel>, String> {
    let form = match shape.form.as_str() {
        "ring" => Form::Ring,
        "parts" => Form::Parts,
        "mosaic" => Form::Mosaic,
        other => return Err(format!("unknown breakdown form {other:?}")),
    };
    let mut b = BreakdownBuilder::new(hour, form, &shape.label, Format::Integer);
    b.whole(if missing {
        Value::partial(Fixed::integer(i128::from(shape.whole)), reason(shape.missing_reason.as_deref().unwrap_or("Some parts were not recorded.")), Bound::AtLeast)
    } else {
        whole(shape.whole)
    });
    if let Some(u) = &shape.unit {
        b.unit(u);
    }
    if let Some(p) = &shape.period {
        b.period(text_value(p)?);
    }
    if missing && let Some(u) = &shape.missing_unrecorded {
        b.unrecorded(u);
    }
    if let Some(c) = &shape.comparison {
        b.comparison(&c.label, whole(c.value), c.note.as_deref());
    }
    let extra: &[Part] = if missing { &shape.missing_parts } else { &[] };
    for p in shape.parts.iter().chain(extra) {
        let name = text_value(&p.name)?;
        let who = match p.ordinal {
            Some(o) => Who::new(name, Paint::Series(o)),
            None => Who::unpainted(name),
        };
        b.part(&p.key, who, p.value.map_or_else(|| Value::NotRecorded(reason("Not recorded.")), whole));
        for c in &p.children {
            b.child(&p.key, &c.key, Who::unpainted(text_value(&c.name)?), Tint::Of(c.tint), whole(c.value));
        }
    }
    b.build().map_err(|e| format!("{e:?}"))
}

fn frame(spec: &Spec) -> FrameContent {
    let current = spec.view_current.unwrap_or(0);
    FrameContent {
        title: spec.title.clone(),
        icon: spec.icon.as_ref().map(|_| Art::new("look:icon", spec.title.chars().next().map(String::from).unwrap_or_default())),
        views: (!spec.views.is_empty()).then(|| ViewSwitch { label: format!("{} view", spec.title), choices: spec.views.clone(), current }),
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
    let subject = Subject { subject: "this breakdown".into(), things: "spending".into(), loading_label: None, pinned: true };
    let mut panel: Panel<Breakdown> = Panel::new(frame(spec), subject, size);
    if state.empty {
        panel.set_body(Body::Empty { reason: widget_core::body::EmptyReason::Nothing { message: Some("No spending at this date.".into()), partial: false } });
    } else {
        panel.set_body(Body::Picture);
        panel.set_model(model(spec.hour, &spec.breakdown, state.missing)?, None);
    }
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    let pointer = state.hover_point.and_then(|(dx, dy)| panel.body_rect().map(|body| Point::new(body.x0 + dx, body.y0 + dy)));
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
        over(&mut shot, &egui_layer(gpu, spec.size, &tokens, &styles, &tip, pointer, &[]));
    }
    Ok(shot)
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
        eprintln!("look-shot-breakdown: {e}");
        std::process::exit(1);
    }
}
