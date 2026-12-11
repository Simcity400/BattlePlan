use std::sync::{Arc, Mutex, OnceLock};

use app_harness::family_page::{JAN_1936, flags, look};
use app_harness::heat_page::{HEAT, HeatKind, ramps, single};
use app_harness::{Gpu, Offscreen, Shot, golden};
use scene_marks::Rect;
use scene_render::{Layer, Placement, RendererOptions};
use scene_style::{FamilyStyles, Mode, RampKind, Scale, Theme, Tokens};
use scene_text::TextSystem;

fn gpu() -> std::sync::MutexGuard<'static, Gpu> {
    static GPU: OnceLock<Mutex<Gpu>> = OnceLock::new();
    GPU.get_or_init(|| Mutex::new(Gpu::new().expect("a GPU adapter for offscreen rendering"))).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn name(k: HeatKind) -> &'static str {
    match k {
        HeatKind::TradeFlows => "matrix_sequential",
        HeatKind::Relations => "matrix_diverging",
        HeatKind::Coverage => "matrix_missing_partial",
        HeatKind::Spies => "matrix_legend",
        HeatKind::Air => "lanes_ramp",
        HeatKind::Weather => "lanes_categorical",
        HeatKind::Convoys => "lanes_gap",
        HeatKind::AirDrill => "lanes_air_drill",
        HeatKind::NavalDrill => "lanes_naval_drill",
    }
}

fn size(k: HeatKind) -> (f32, f32) {
    match k {
        HeatKind::TradeFlows | HeatKind::Relations | HeatKind::Coverage | HeatKind::Spies => (560.0, 340.0),
        HeatKind::AirDrill | HeatKind::NavalDrill => (560.0, 320.0),
        _ => (560.0, 240.0),
    }
}

fn shot(off: &mut Offscreen, gpu: &Gpu, text: &Arc<TextSystem>, kind: HeatKind, mode: Mode, scale: f32) -> Shot {
    let base = size(kind);
    let px = ((base.0 * scale).round(), (base.1 * scale).round());
    off.resize(gpu, (px.0 as u32, px.1 as u32));
    let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, px.0, px.1), layer: Layer::Page }).expect("a widget handle");
    let patch = single(kind, JAN_1936 + 24 * 50 + 7, px, mode, scale, text);
    off.renderer.apply(id, &patch).expect("the widget patch applies");
    let shot = off.shot(gpu);
    off.renderer.remove_widget(id).expect("the widget removes");
    shot
}

#[test]
fn the_heat_ramps_are_the_renderer_ramps_the_page_registers() {
    assert_eq!(widget_core::paint::ramp_id(RampKind::Sequential), app_harness::page::SEQUENTIAL);
    assert_eq!(widget_core::paint::ramp_id(RampKind::Diverging), app_harness::page::DIVERGING);
}

#[test]
fn every_heat_form_matches_its_goldens_in_both_themes_and_both_scales() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let mut off = Offscreen::new(&gpu, (560, 340), RendererOptions::default(), text.clone());
    let captures = std::env::var_os("BATTLEPLAN_CAPTURES").map(std::path::PathBuf::from);
    for (mode, m) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
        for (scale, s) in [(1.0, "1"), (1.5, "1.5")] {
            let sc = Scale::new(scale).expect("scale");
            let tokens = Tokens::resolve(Theme::built_in(mode), sc);
            let styles = FamilyStyles::at(sc);
            look(&tokens).dress(&mut off.renderer);
            for (id, ramp) in ramps(&tokens) {
                off.renderer.set_ramp(id, ramp);
            }
            for (id, w, h, pixels) in flags(&styles, &tokens) {
                off.renderer.set_art(&gpu.queue, id, &format!("flag {}", id.0), w, h, &pixels).expect("the flag uploads");
            }
            for kind in HEAT {
                let shot = shot(&mut off, &gpu, &text, kind, mode, scale);
                let label = format!("heat_{}_{m}_{s}", name(kind));
                if let Some(dir) = &captures {
                    shot.write_png(&dir.join(format!("{label}.png"))).expect("write capture");
                }
                golden(&label, &shot);
            }
        }
    }
}
