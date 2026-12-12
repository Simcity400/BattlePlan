use app_harness::family_page::{CHARTS, Chart, GAP, JAN_1936, Kind, STATES, flags, look, single};
use app_harness::table_page::{self, TableKind};
use app_harness::{Gpu, Offscreen, Shot, ctx_revision, golden};
use scene_marks::Rect;
use scene_render::{Layer, Placement, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use std::sync::Arc;
use std::sync::{Mutex, OnceLock};

const SIZE: (f32, f32) = (300.0, 200.0);

const FORMS: [(Kind, &str); 8] = [
    (Kind::Race, "race"),
    (Kind::Need, "need"),
    (Kind::Shares, "shares"),
    (Kind::Stacked, "stacked"),
    (Kind::Butterfly, "butterfly"),
    (Kind::Opponents, "opponents"),
    (Kind::Net, "net"),
    (Kind::Pair, "pair"),
];

fn gpu() -> std::sync::MutexGuard<'static, Gpu> {
    static GPU: OnceLock<Mutex<Gpu>> = OnceLock::new();
    GPU.get_or_init(|| Mutex::new(Gpu::new().expect("a GPU adapter for offscreen rendering")))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn dress_and_flags(off: &mut Offscreen, gpu: &Gpu, mode: Mode, scale: f32) {
    let s = Scale::new(scale).expect("scale");
    let tokens = Tokens::resolve(Theme::built_in(mode), s);
    let styles = FamilyStyles::at(s);
    look(&tokens).dress(&mut off.renderer);
    for (id, w, h, px) in flags(&styles, &tokens) {
        off.renderer.set_art(&gpu.queue, id, &format!("flag {}", id.0), w, h, &px).expect("the flag uploads");
    }
}

fn render_on(off: &mut Offscreen, gpu: &Gpu, base: (f32, f32), scale: f32, patch: impl FnOnce((f32, f32)) -> scene_marks::Patch) -> Shot {
    let size = ((base.0 * scale).round(), (base.1 * scale).round());
    off.resize(gpu, (size.0 as u32, size.1 as u32));
    let id = off.renderer.add_widget(Placement { rect: Rect::new(0.0, 0.0, size.0, size.1), layer: Layer::Page }).expect("a widget handle");
    let patch = patch(size);
    off.renderer.apply(id, &patch).expect("the widget patch applies");
    let shot = off.shot(gpu);
    off.renderer.remove_widget(id).expect("the widget removes");
    shot
}

#[test]
fn contexts_for_different_themes_or_scales_have_different_revisions() {
    let built = [(Mode::Dark, 1.0), (Mode::Light, 1.0), (Mode::Dark, 1.5), (Mode::Light, 1.5)].map(|(mode, scale)| ctx_revision(mode, scale));
    let distinct: std::collections::HashSet<u64> = built.into_iter().collect();
    assert_eq!(distinct.len(), built.len());
    assert_eq!(ctx_revision(Mode::Light, 1.5), built[3], "the same theme and scale promise the same drawing inputs");
}

#[test]
fn every_bars_form_matches_its_goldens_in_both_themes_and_both_scales() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let mut off = Offscreen::new(&gpu, (SIZE.0 as u32, SIZE.1 as u32), RendererOptions::default(), text.clone());
    for (mode, m) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
        for (scale, s) in [(1.0, "1"), (1.5, "1.5")] {
            dress_and_flags(&mut off, &gpu, mode, scale);
            for (kind, name) in FORMS {
                let shot = render_on(&mut off, &gpu, SIZE, scale, |size| single(kind, JAN_1936 + 2000, size, mode, scale, &text));
                golden(&format!("bars_{name}_{m}_{s}"), &shot);
            }
        }
    }
}

#[test]
fn every_body_state_matches_its_golden() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let mut off = Offscreen::new(&gpu, (SIZE.0 as u32, SIZE.1 as u32), RendererOptions::default(), text.clone());
    dress_and_flags(&mut off, &gpu, Mode::Dark, 1.0);
    let mut kinds: Vec<(Kind, String, i32)> = STATES.iter().map(|&s| (Kind::State(s), format!("{s:?}").to_lowercase(), JAN_1936 + 2000)).collect();
    kinds.push((Kind::Waiting, "waiting".into(), JAN_1936 + 2000));
    kinds.push((Kind::Gap, "held".into(), GAP.0 + 10));
    for (kind, name, hour) in kinds {
        let shot = render_on(&mut off, &gpu, SIZE, 1.0, |size| single(kind, hour, size, Mode::Dark, 1.0, &text));
        golden(&format!("state_{name}"), &shot);
    }
}

const TABLE_SIZE: (f32, f32) = (520.0, 340.0);

const TABLE_SHAPES: [(TableKind, &str); 5] =
    [(TableKind::Ranked, "ranked"), (TableKind::Flags, "flags"), (TableKind::Grouped, "grouped"), (TableKind::Log, "log"), (TableKind::Panes, "panes")];

#[test]
fn every_table_shape_matches_its_goldens_in_both_themes_and_both_scales() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let mut off = Offscreen::new(&gpu, (TABLE_SIZE.0 as u32, TABLE_SIZE.1 as u32), RendererOptions::default(), text.clone());
    let captures = std::env::var_os("BATTLEPLAN_CAPTURES").map(std::path::PathBuf::from);
    for (mode, m) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
        for (scale, s) in [(1.0, "1"), (1.5, "1.5")] {
            dress_and_flags(&mut off, &gpu, mode, scale);
            for (kind, name) in TABLE_SHAPES {
                let shot = render_on(&mut off, &gpu, TABLE_SIZE, scale, |size| table_page::single(kind, JAN_1936 + 2000, size, mode, scale, &text));
                if let Some(dir) = &captures {
                    shot.write_png(&dir.join(format!("table_{name}_{m}_{s}.png"))).expect("write capture");
                }
                golden(&format!("table_{name}_{m}_{s}"), &shot);
            }
        }
    }
}

fn chart_name(c: Chart) -> &'static str {
    match c {
        Chart::Lines => "lines",
        Chart::Stacked => "stacked",
        Chart::Share => "share",
        Chart::Gaps => "gaps",
        Chart::Labels => "labels",
        Chart::Zoom => "zoom",
        Chart::Campaign => "campaign",
        Chart::Parts => "parts",
        Chart::Split => "split",
    }
}

pub const CHART_SIZE: (f32, f32) = (520.0, 300.0);

pub fn chart_hour(c: Chart) -> i32 {
    match c {
        Chart::Gaps => GAP.1 + 600,
        _ => JAN_1936 + 24 * 365 * 2,
    }
}

#[test]
fn every_time_chart_view_matches_its_goldens_in_both_themes_and_both_scales() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let mut off = Offscreen::new(&gpu, (CHART_SIZE.0 as u32, CHART_SIZE.1 as u32), RendererOptions::default(), text.clone());
    for (mode, m) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
        for (scale, s) in [(1.0, "1"), (1.5, "1.5")] {
            dress_and_flags(&mut off, &gpu, mode, scale);
            for c in CHARTS {
                let shot = render_on(&mut off, &gpu, CHART_SIZE, scale, |size| single(Kind::Chart(c), chart_hour(c), size, mode, scale, &text));
                golden(&format!("chart_{}_{m}_{s}", chart_name(c)), &shot);
            }
        }
    }
}
