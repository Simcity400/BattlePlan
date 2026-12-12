use app_harness::card_page::{CARDS, CardKind, CardPage, focus_view, single, size};
use app_harness::family_page::{JAN_1936, flags, look};
use app_harness::page::PageConfig;
use app_harness::{Gpu, Offscreen, Shot, golden};
use scene_marks::Rect;
use scene_render::{Layer, Placement, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use std::sync::Arc;
use std::sync::{Mutex, OnceLock};

fn gpu() -> std::sync::MutexGuard<'static, Gpu> {
    static GPU: OnceLock<Mutex<Gpu>> = OnceLock::new();
    GPU.get_or_init(|| Mutex::new(Gpu::new().expect("a GPU adapter for offscreen rendering"))).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn name(kind: CardKind) -> &'static str {
    match kind {
        CardKind::Heroes => "heroes",
        CardKind::Sections => "sections",
        CardKind::MissingHero => "missing_hero",
        CardKind::LongText => "long_text",
        CardKind::Narrow => "narrow",
    }
}

fn shot(off: &mut Offscreen, gpu: &Gpu, text: &Arc<TextSystem>, kind: CardKind, mode: Mode, scale: f32) -> Shot {
    let base = size(kind);
    let px = ((base.0 * scale).round(), (base.1 * scale).round());
    off.resize(gpu, (px.0 as u32, px.1 as u32));
    let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, px.0, px.1), layer: Layer::Page }).expect("a widget handle");
    off.renderer.apply(id, &single(kind, JAN_1936 + 2000, px, mode, scale, text)).expect("the widget patch applies");
    let shot = off.shot(gpu);
    off.renderer.remove_widget(id).expect("the widget removes");
    shot
}

#[test]
fn every_card_form_matches_its_goldens_in_both_themes_and_both_scales() {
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
            for (id, w, h, pixels) in flags(&styles, &tokens) {
                off.renderer.set_art(&gpu.queue, id, &format!("flag {}", id.0), w, h, &pixels).expect("the flag uploads");
            }
            for kind in CARDS {
                let shot = shot(&mut off, &gpu, &text, kind, mode, scale);
                if let Some(dir) = &captures {
                    shot.write_png(&dir.join(format!("card_{}_{m}_{s}.png", name(kind)))).expect("write capture");
                }
                golden(&format!("card_{}_{m}_{s}", name(kind)), &shot);
            }
        }
    }
}

#[test]
fn the_card_page_steps_every_view_and_keeps_its_rows_between_frames() {
    let text = TextSystem::bundled_only();
    let mut page = CardPage::new(PageConfig { size: (1500, 700), scale: 1.0, hours_per_second: 0.25, ..PageConfig::default() });
    let mut first = 0;
    let stats = page.step(1.0 / 60.0, &text, |_, _, p| first += p.bytes());
    assert_eq!(stats.rebuilt, CARDS.len());
    assert!(first > 0);
    let mut later = 0;
    let _ = page.step(1.0 / 60.0, &text, |_, _, p| later += p.bytes());
    assert!(later < first / 4, "a frame inside the same reading patches little: {later} of {first}");
}

#[test]
fn the_national_focus_view_is_declared_with_the_builder() {
    let m = focus_view(JAN_1936 + 2000);
    assert_eq!(m.rows.len(), 4, "current focus, one dated completion, the undated heading and its completion");
}
