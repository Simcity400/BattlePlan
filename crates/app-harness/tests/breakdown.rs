use app_harness::breakdown_page::{self, SHAPES};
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

fn render(gpu: &Gpu, text: &Arc<TextSystem>, shape: breakdown_page::Shape, mode: Mode, scale: f32) -> Shot {
    let s = Scale::new(scale).expect("scale");
    let tokens = Tokens::resolve(Theme::built_in(mode), s);
    let styles = FamilyStyles::at(s);
    let base = shape.size();
    let size = ((base.0 * scale).round(), (base.1 * scale).round());
    let mut off = Offscreen::new(gpu, (size.0 as u32, size.1 as u32), RendererOptions::default(), text.clone());
    let l = look(&tokens);
    off.renderer.set_backdrop(l.backdrop);
    off.renderer.set_tier(l.tier);
    off.renderer.set_text_gamma(l.text_gamma.0, l.text_gamma.1);
    for (id, w, h, px) in flags(&styles, &tokens) {
        off.renderer.set_art(&gpu.queue, id, &format!("flag {}", id.0), w, h, &px).expect("the flag uploads");
    }
    let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, size.0, size.1), layer: Layer::Page }).expect("a widget handle");
    let patch = breakdown_page::single(shape, breakdown_page::hour(), size, mode, scale, text);
    off.renderer.apply(id, &patch).expect("the widget patch applies");
    off.shot(gpu)
}

#[test]
fn every_breakdown_form_matches_its_goldens_in_both_themes_and_both_scales() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let captures = std::env::var_os("BATTLEPLAN_CAPTURES").map(std::path::PathBuf::from);
    for shape in SHAPES {
        for (mode, m) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
            for (scale, s) in [(1.0, "1"), (1.5, "1.5")] {
                let name = format!("breakdown_{}_{m}_{s}", shape.name());
                let shot = render(&gpu, &text, shape, mode, scale);
                if let Some(dir) = &captures {
                    shot.write_png(&dir.join(format!("{name}.png"))).expect("write capture");
                }
                golden(&name, &shot);
            }
        }
    }
}
