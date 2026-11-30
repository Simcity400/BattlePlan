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

fn shot(gpu: &Gpu, text: &Arc<TextSystem>, kind: Kind, hour: i32, mode: Mode, scale: f32) -> Shot {
    shot_at(gpu, text, kind, hour, mode, scale, SIZE)
}

fn shot_at(gpu: &Gpu, text: &Arc<TextSystem>, kind: Kind, hour: i32, mode: Mode, scale: f32, base: (f32, f32)) -> Shot {
    render(gpu, text, base, mode, scale, |size| single(kind, hour, size, mode, scale, text))
}

fn render(gpu: &Gpu, text: &Arc<TextSystem>, base: (f32, f32), mode: Mode, scale: f32, patch: impl FnOnce((f32, f32)) -> scene_marks::Patch) -> Shot {
    let s = Scale::new(scale).expect("scale");
    let tokens = Tokens::resolve(Theme::built_in(mode), s);
    let styles = FamilyStyles::at(s);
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
    let patch = patch(size);
    off.renderer.apply(id, &patch).expect("the widget patch applies");
    off.shot(gpu)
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
    for (kind, name) in FORMS {
        for (mode, m) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
            for (scale, s) in [(1.0, "1"), (1.5, "1.5")] {
                golden(&format!("bars_{name}_{m}_{s}"), &shot(&gpu, &text, kind, JAN_1936 + 2000, mode, scale));
            }
        }
    }
}

#[test]
fn every_body_state_matches_its_golden() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let mut kinds: Vec<(Kind, String, i32)> = STATES.iter().map(|&s| (Kind::State(s), format!("{s:?}").to_lowercase(), JAN_1936 + 2000)).collect();
    kinds.push((Kind::Waiting, "waiting".into(), JAN_1936 + 2000));
    kinds.push((Kind::Gap, "held".into(), GAP.0 + 10));
    for (kind, name, hour) in kinds {
        golden(&format!("state_{name}"), &shot(&gpu, &text, kind, hour, Mode::Dark, 1.0));
    }
}

const TABLE_SIZE: (f32, f32) = (520.0, 340.0);

const TABLE_SHAPES: [(TableKind, &str); 5] =
    [(TableKind::Ranked, "ranked"), (TableKind::Flags, "flags"), (TableKind::Grouped, "grouped"), (TableKind::Log, "log"), (TableKind::Panes, "panes")];

#[test]
fn every_table_shape_matches_its_goldens_in_both_themes_and_both_scales() {
    let gpu = gpu();
    let text = Arc::new(TextSystem::bundled_only());
    let captures = std::env::var_os("BATTLEPLAN_CAPTURES").map(std::path::PathBuf::from);
    for (kind, name) in TABLE_SHAPES {
        for (mode, m) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
            for (scale, s) in [(1.0, "1"), (1.5, "1.5")] {
                let shot = render(&gpu, &text, TABLE_SIZE, mode, scale, |size| table_page::single(kind, JAN_1936 + 2000, size, mode, scale, &text));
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
    for c in CHARTS {
        for (mode, m) in [(Mode::Dark, "dark"), (Mode::Light, "light")] {
            for (scale, s) in [(1.0, "1"), (1.5, "1.5")] {
                golden(&format!("chart_{}_{m}_{s}", chart_name(c)), &shot_at(&gpu, &text, Kind::Chart(c), chart_hour(c), mode, scale, CHART_SIZE));
            }
        }
    }
}
