use app_harness::flow_page::{self, SHAPES};
use app_harness::family_page::{flags, look};
use app_harness::{Gpu, Offscreen, Shot, golden};
use scene_marks::Rect;
use scene_render::{Layer, Placement, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use std::sync::{Arc, Mutex, OnceLock};

fn gpu() -> std::sync::MutexGuard<'static, Gpu> {
    static GPU: OnceLock<Mutex<Gpu>> = OnceLock::new();
    GPU.get_or_init(|| Mutex::new(Gpu::new().expect("a GPU adapter for offscreen rendering"))).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn render(off: &mut Offscreen, gpu: &Gpu, text: &Arc<TextSystem>, shape: flow_page::Shape, mode: Mode, scale: f32) -> Shot {
    let base = shape.size();
    let size = ((base.0 * scale).round(), (base.1 * scale).round());
    off.resize(gpu, (size.0 as u32, size.1 as u32));
    let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, size.0, size.1), layer: Layer::Page }).expect("a widget handle");
    let patch = flow_page::single(shape, flow_page::hour(), size, mode, scale, text);
    off.renderer.apply(id, &patch).expect("the widget patch applies");
    let shot = off.shot(gpu);
    off.renderer.remove_widget(id).expect("the widget removes");
    shot
}

#[test]
fn every_flow_form_matches_its_goldens_in_both_themes_and_both_scales() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let mut off = Offscreen::new(&gpu, (400, 300), RendererOptions::default(), text.clone());
    let captures = std::env::var_os("BATTLEPLAN_CAPTURES").map(std::path::PathBuf::from);
    for (mode, m) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
        for (scale, s) in [(1.0, "1"), (1.5, "1.5")] {
            let sc = Scale::new(scale).expect("scale");
            let tokens = Tokens::resolve(Theme::built_in(mode), sc);
            let styles = FamilyStyles::at(sc);
            look(&tokens).dress(&mut off.renderer);
            for (id, w, h, px) in flags(&styles, &tokens) {
                off.renderer.set_art(&gpu.queue, id, &format!("flag {}", id.0), w, h, &px).expect("the flag uploads");
            }
            for shape in SHAPES {
                let name = format!("flow_{}_{m}_{s}", shape.name());
                let shot = render(&mut off, &gpu, &text, shape, mode, scale);
                if let Some(dir) = &captures {
                    shot.write_png(&dir.join(format!("{name}.png"))).expect("write capture");
                }
                golden(&name, &shot);
            }
        }
    }
}

#[test]
fn the_flow_page_steps_every_view_and_keeps_what_did_not_change() {
    let text = TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = widget_core::Ctx::new(&tokens, &styles, &text, app_harness::ctx_revision(Mode::Dark, 1.0)).with_art(&app_harness::family_page::Flags);
    for shape in SHAPES {
        let mut live = flow_page::FlowLive::new(shape, shape.size());
        let clock = widget_core::Clock::still(0.0);
        let h = f64::from(flow_page::hour());
        let (first, _) = live.step(&cx, h, &clock, scene_marks::Fades::NONE, false);
        let (again, rebuilt) = live.step(&cx, h, &clock, scene_marks::Fades::NONE, false);
        assert!(first.bytes() > 0, "{}", shape.name());
        assert!(!rebuilt && again.bytes() == 0, "{}: a frame inside the same reading patches nothing ({} bytes)", shape.name(), again.bytes());
        let (later, _) = live.step(&cx, h + 240.0, &clock, scene_marks::Fades::NONE, false);
        assert!(later.bytes() > 0, "{}: the next reading changes the picture", shape.name());
    }
}
