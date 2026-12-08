pub mod controls;
pub mod army;
pub mod battle;
pub mod battle_layout;
pub mod battle_pane;
pub mod battle_rows;
pub mod drill;
pub mod flow;
pub mod factory_parts;
pub mod game;
pub mod game_text;
pub mod host;
pub mod land_battle;
pub use app_base::details_layout as layout;
pub mod leaders;
pub mod naval_battle;
pub mod navy;
pub mod production;
pub mod projects;
pub mod reader;
pub mod reading;
pub mod research;
pub mod table_windows;
pub mod war_windows;

pub use host::{Census, Host};
pub use layout::Part;

use app_state::details::Fit;

pub const NOTHING_TO_SHOW: &str = "That item has nothing to show in a window at this date.";

pub struct Spec {
    pub endpoint: &'static str,
    pub size: (f32, f32),
    pub fit: Fit,
    pub pauses: bool,
    pub facts: bool,
}

pub const SPECS: &[Spec] = &[flow::SPEC, battle::LAND_SPEC, battle::NAVAL_SPEC, battle::SINKING_SPEC, leaders::SPEC, research::SLOT_SPEC, research::DOCTRINE_SPEC, production::PRODUCED_SPEC, production::LINE_SPEC, army::SIZE_SPEC, factory_parts::SPEC];

pub fn spec(endpoint: &str) -> Option<&'static Spec> {
    SPECS.iter().chain(&reader::SPECS).chain(&drill::SPECS).chain(&projects::SPECS).find(|spec| spec.endpoint == endpoint).or_else(|| game::spec(endpoint))
}

pub const NATIVE_ONLY: [&str; 21] = [
    game::ENDPOINTS[0],
    game::ENDPOINTS[1],
    game::ENDPOINTS[2],
    research::ENDPOINTS[0],
    research::ENDPOINTS[1],
    production::ENDPOINTS[0],
    production::ENDPOINTS[1],
    reader::ENDPOINTS[0],
    reader::ENDPOINTS[1],
    reader::ENDPOINTS[2],
    reader::ENDPOINTS[3],
    reader::ENDPOINTS[4],
    reader::ENDPOINTS[5],
    reader::ENDPOINTS[6],
    reader::ENDPOINTS[7],
    drill::ENDPOINTS[0],
    drill::ENDPOINTS[1],
    drill::ENDPOINTS[2],
    drill::ENDPOINTS[3],
    projects::PROJECT,
    factory_parts::DETAIL,
];

pub fn withheld(native: bool) -> &'static [&'static str] {
    if native { &[] } else { &game::ENDPOINTS }
}

pub fn withheld_from_rows(native: bool) -> &'static [&'static str] {
    if native { &[] } else { &NATIVE_ONLY }
}

pub fn panel(b: &mut scene_marks::SceneBuilder, key: scene_marks::Key, rect: scene_marks::Rect, radius: f32, stroke: f32, tokens: &scene_style::Tokens) {
    use scene_marks::{Color, RectStyle};
    use scene_style::ColourRole;
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    b.rect(key.child("ground"), rect, &RectStyle::fill(ink(ColourRole::SurfaceCanvas)).radius(radius));
    b.rect(key, rect, &RectStyle::fill(ink(ColourRole::GlassPanelFlat)).radius(radius).stroke(stroke, ink(ColourRole::HairlineStrong)));
}

pub fn plate(b: &mut scene_marks::SceneBuilder, key: scene_marks::Key, rect: scene_marks::Rect, tokens: &scene_style::Tokens, radius: f32, elevated: bool) {
    let styles = tokens.styles();
    let c = &styles.chrome;
    let mut material = tokens.material(scene_style::GlassSurface::Overlay);
    material.tint = tokens.colour(c.overlay_plate);
    material.flat_tint = material.tint;
    material.edge = tokens.colour(c.overlay_edge);
    material.highlight = tokens.colour(c.overlay_highlight);
    material.radius = radius;
    if elevated {
        material.shadow = tokens.elevation.get(c.modal_elevation);
    }
    b.glass_surface(key, rect, &material);
}

pub fn on_page(local: scene_marks::Rect, widget: scene_marks::Rect) -> scene_marks::Rect {
    scene_marks::Rect::new(local.x0 + widget.x0, local.y0 + widget.y0, local.x1 + widget.x0, local.y1 + widget.y0)
}

pub fn child_opening(parent: app_state::details::DetailId, row: usize, link: &projects::Link, spec: &Spec, shown: app_state::details::Shown, stamp: u64) -> app_state::details::Opening {
    child_opening_from(parent, layout::key(Part::Row(row)), link, spec, shown, stamp)
}

pub fn child_opening_from(parent: app_state::details::DetailId, from: scene_marks::Key, link: &projects::Link, spec: &Spec, shown: app_state::details::Shown, stamp: u64) -> app_state::details::Opening {
    app_state::details::Opening {
        endpoint: link.endpoint.to_owned(),
        subject: link.subject.clone(),
        title: link.title.clone(),
        from: app_state::details::Origin::Detail { id: parent, key: from.0 },
        source: None,
        size: spec.size,
        fit: spec.fit,
        shown,
        hour: link.hour,
        stamp,
        parent: Some(parent),
        pauses: false,
        playing: false,
    }
}

pub fn not_built(endpoint: &str, subject: &str) -> String {
    format!("The detail view “{endpoint}” for “{subject}” isn’t built in the native app yet.")
}

pub fn layers<'a>(
    analytics: bool,
    map: Option<(&'a mut dyn app_base::draw_pass::PreparedPass, Option<app_base::draw_pass::PixelClip>)>,
    windows: Vec<(app_state::details::DetailId, scene_render::WidgetId, app_base::draw_pass::PixelClip)>,
    chrome: Option<&'a mut dyn app_base::draw_pass::PreparedPass>,
) -> Vec<app_base::draw_pass::Layer<'a>> {
    use app_base::draw_pass::Layer;
    let mut layers = Vec::with_capacity(windows.len() + 3);
    if analytics {
        layers.push(Layer::Scene { renderer: 0, backdrop: true, only: None, clip: None });
    }
    if let Some((pass, clip)) = map {
        layers.push(Layer::Map { pass, clip });
    }
    layers.extend(windows.into_iter().map(|(_, widget, clip)| Layer::Scene { renderer: 0, backdrop: false, only: Some(vec![widget]), clip: Some(clip) }));
    if let Some(chrome) = chrome {
        layers.push(Layer::Chrome(chrome));
    }
    layers
}

pub enum Pane<'a> {
    Rows(scene_render::WidgetId, app_base::draw_pass::PixelClip),
    Layered { widget: scene_render::WidgetId, clip: app_base::draw_pass::PixelClip, body: Option<(&'a mut dyn app_base::draw_pass::PreparedPass, app_base::draw_pass::PixelClip)>, front: Option<(scene_render::WidgetId, app_base::draw_pass::PixelClip)> },
    Battle {
        widget: scene_render::WidgetId,
        clip: app_base::draw_pass::PixelClip,
        map: Option<(&'a mut dyn app_base::draw_pass::PreparedPass, app_base::draw_pass::PixelClip)>,
        game: Option<(&'a mut dyn app_base::draw_pass::PreparedPass, app_base::draw_pass::PixelClip)>,
    },
}

pub fn stacked<'a>(
    page: Option<app_base::draw_pass::PixelClip>,
    map: Option<(&'a mut dyn app_base::draw_pass::PreparedPass, Option<app_base::draw_pass::PixelClip>)>,
    panes: Vec<Pane<'a>>,
    chrome: Option<&'a mut dyn app_base::draw_pass::PreparedPass>,
) -> Vec<app_base::draw_pass::Layer<'a>> {
    use app_base::draw_pass::Layer;
    let mut layers = vec![Layer::Backdrop { renderer: 0 }];
    if let Some(clip) = page {
        layers.push(Layer::Page { renderer: 0, clip });
    }
    if let Some((pass, clip)) = map {
        layers.push(Layer::Map { pass, clip });
    }
    layers.push(Layer::Above { renderer: 0 });
    for pane in panes {
        match pane {
            Pane::Rows(widget, clip) => layers.push(Layer::Scene { renderer: 0, backdrop: false, only: Some(vec![widget]), clip: Some(clip) }),
            Pane::Battle { widget, clip, map, game } => {
                layers.push(Layer::Scene { renderer: 0, backdrop: false, only: Some(vec![widget]), clip: Some(clip) });
                if let Some((pass, clip)) = map {
                    layers.push(Layer::Map { pass, clip: Some(clip) });
                }
                if let Some((pass, clip)) = game {
                    layers.push(Layer::Sprite { pass, clip: Some(clip) });
                }
            }
            Pane::Layered { widget, clip, body, front } => {
                layers.push(Layer::Scene { renderer: 0, backdrop: false, only: Some(vec![widget]), clip: Some(clip) });
                if let Some((pass, clip)) = body {
                    layers.push(Layer::Sprite { pass, clip: Some(clip) });
                }
                if let Some((front, clip)) = front {
                    layers.push(Layer::Scene { renderer: 0, backdrop: false, only: Some(vec![front]), clip: Some(clip) });
                }
            }
        }
    }
    if let Some(chrome) = chrome {
        layers.push(Layer::Chrome(chrome));
    }
    layers
}
