use app_harness::family_page::{flags, look};
use app_harness::page::PageConfig;
use app_harness::timeline_page::{SHOWN_AT, TIMELINES, TimelineKind, TimelinePage, single};
use app_harness::{Gpu, Offscreen, Shot, golden};
use scene_marks::Rect;
use scene_render::{Layer, Placement, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use std::sync::Arc;
use std::sync::{Mutex, OnceLock};

const SIZE: (f32, f32) = (560.0, 300.0);

fn gpu() -> std::sync::MutexGuard<'static, Gpu> {
    static GPU: OnceLock<Mutex<Gpu>> = OnceLock::new();
    GPU.get_or_init(|| Mutex::new(Gpu::new().expect("a GPU adapter for offscreen rendering"))).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn name(kind: TimelineKind) -> &'static str {
    match kind {
        TimelineKind::Dense => "dense",
        TimelineKind::Compact => "compact",
        TimelineKind::Ongoing => "ongoing",
        TimelineKind::Gap => "gap",
        TimelineKind::LongLabels => "long_labels",
        TimelineKind::Zoomed => "zoomed",
    }
}

fn shot(off: &mut Offscreen, gpu: &Gpu, text: &Arc<TextSystem>, kind: TimelineKind, mode: Mode, scale: f32) -> Shot {
    let size = ((SIZE.0 * scale).round(), (SIZE.1 * scale).round());
    off.resize(gpu, (size.0 as u32, size.1 as u32));
    let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, size.0, size.1), layer: Layer::Page }).expect("a widget handle");
    off.renderer.apply(id, &single(kind, SHOWN_AT, size, mode, scale, text)).expect("the widget patch applies");
    let shot = off.shot(gpu);
    off.renderer.remove_widget(id).expect("the widget removes");
    shot
}

#[test]
fn every_timeline_form_matches_its_goldens_in_both_themes_and_both_scales() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let mut off = Offscreen::new(&gpu, (SIZE.0 as u32, SIZE.1 as u32), RendererOptions::default(), text.clone());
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
            for kind in TIMELINES {
                let shot = shot(&mut off, &gpu, &text, kind, mode, scale);
                if let Some(dir) = &captures {
                    shot.write_png(&dir.join(format!("timeline_{}_{m}_{s}.png", name(kind)))).expect("write capture");
                }
                golden(&format!("timeline_{}_{m}_{s}", name(kind)), &shot);
            }
        }
    }
}

#[test]
fn the_timeline_page_steps_every_view_and_keeps_its_lanes_between_frames() {
    let text = TextSystem::bundled_only();
    let mut page = TimelinePage::new(PageConfig { size: (1500, 700), scale: 1.0, hours_per_second: 0.25, ..PageConfig::default() });
    let mut first = 0;
    let stats = page.step(1.0 / 60.0, &text, |_, _, p| first += p.bytes());
    assert_eq!(stats.rebuilt, TIMELINES.len());
    assert!(first > 0);
    let mut later = 0;
    let _ = page.step(1.0 / 60.0, &text, |_, _, p| later += p.bytes());
    assert!(later < first / 4, "a frame inside the same reading patches little: {later} of {first}");
}
