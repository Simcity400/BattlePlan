pub mod battle;
pub mod battle_layout;
pub mod battle_pane;
pub mod battle_rows;
pub mod drill;
pub mod game;
pub mod game_text;
pub mod host;
pub mod land_battle;
pub use app_kit::details_layout as layout;
pub mod leaders;
pub mod naval_battle;
pub mod navy;
pub mod projects;
pub mod reader;
pub mod reading;
pub mod war_windows;
pub mod windows;

pub use host::Host;
pub use windows::Census;
pub use layout::Part;

use app_state::details::Fit;

pub struct Spec {
    pub endpoint: &'static str,
    pub size: (f32, f32),
    pub fit: Fit,
    pub pauses: bool,
}

pub fn clock_for(endpoint: &str, source: app_state::details::Clock) -> app_state::details::Clock {
    match endpoint {
        battle::LAND | battle::NAVAL | battle::SINKING | game::EVENT | game::DIVISION | game::DESIGNER => app_state::details::Clock::Fixed,
        _ => source,
    }
}

pub(crate) const SPECS: &[Spec] = &[battle::LAND_SPEC, battle::NAVAL_SPEC, battle::SINKING_SPEC, leaders::SPEC, reader::SPEC, drill::SPEC];

pub fn spec(endpoint: &str) -> Option<&'static Spec> {
    SPECS.iter().chain(&projects::SPECS).find(|spec| spec.endpoint == endpoint).or_else(|| game::spec(endpoint))
}

pub(crate) const NATIVE_ONLY: [&str; 7] = [game::ENDPOINTS[0], game::ENDPOINTS[1], game::ENDPOINTS[2], game::ENDPOINTS[3], reader::FACTION, drill::NAVY, projects::PROJECT];

pub fn withheld(native: bool) -> &'static [&'static str] {
    if native { &[] } else { &game::ENDPOINTS }
}

pub fn withheld_from_rows(native: bool) -> &'static [&'static str] {
    if native { &[] } else { &NATIVE_ONLY }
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
        clock: Default::default(),
    }
}

pub fn not_built(endpoint: &str, subject: &str) -> String {
    format!("The detail view “{endpoint}” for “{subject}” isn’t built in the native app yet.")
}

pub fn layers<'a>(
    analytics: bool,
    map: Option<(&'a mut dyn app_kit::draw_pass::PreparedPass, Option<app_kit::draw_pass::PixelClip>)>,
    windows: Vec<(app_state::details::DetailId, scene_render::WidgetId, app_kit::draw_pass::PixelClip)>,
    chrome: Option<&'a mut dyn app_kit::draw_pass::PreparedPass>,
) -> Vec<app_kit::draw_pass::Layer<'a>> {
    use app_kit::draw_pass::Layer;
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
    Rows(scene_render::WidgetId, app_kit::draw_pass::PixelClip),
    Tip(&'a mut dyn app_kit::draw_pass::PreparedPass, app_kit::draw_pass::PixelClip),
    Layered {
        widget: scene_render::WidgetId,
        clip: app_kit::draw_pass::PixelClip,
        body: Option<(&'a mut dyn app_kit::draw_pass::PreparedPass, app_kit::draw_pass::PixelClip)>,
        front: Option<(scene_render::WidgetId, app_kit::draw_pass::PixelClip)>,
        top: Option<(&'a mut dyn app_kit::draw_pass::PreparedPass, app_kit::draw_pass::PixelClip)>,
    },
    Battle {
        widget: scene_render::WidgetId,
        clip: app_kit::draw_pass::PixelClip,
        map: Option<(&'a mut dyn app_kit::draw_pass::PreparedPass, app_kit::draw_pass::PixelClip)>,
        game: Option<(&'a mut dyn app_kit::draw_pass::PreparedPass, app_kit::draw_pass::PixelClip)>,
    },
}

pub fn stacked<'a>(
    page: Option<app_kit::draw_pass::PixelClip>,
    map: Option<(&'a mut dyn app_kit::draw_pass::PreparedPass, Option<app_kit::draw_pass::PixelClip>)>,
    panes: Vec<Pane<'a>>,
    chrome: Option<&'a mut dyn app_kit::draw_pass::PreparedPass>,
) -> Vec<app_kit::draw_pass::Layer<'a>> {
    use app_kit::draw_pass::Layer;
    let mut layers = Vec::with_capacity(7);
    layers.push(Layer::Backdrop { renderer: 0 });
    if let Some(clip) = page {
        layers.push(Layer::Page { renderer: 0, clip });
    }
    if let Some((pass, clip)) = map {
        layers.push(Layer::Map { pass, clip });
    }
    layers.push(Layer::Above { renderer: 0 });
    if chrome.as_ref().is_some_and(|chrome| !panes.is_empty() || chrome.page_dimmed()) {
        layers.push(Layer::ChromeBase);
    }
    for pane in panes {
        match pane {
            Pane::Rows(widget, clip) => layers.push(Layer::Scene { renderer: 0, backdrop: false, only: Some(vec![widget]), clip: Some(clip) }),
            Pane::Tip(pass, clip) => layers.push(Layer::Sprite { pass, clip: Some(clip) }),
            Pane::Battle { widget, clip, map, game } => {
                layers.push(Layer::Scene { renderer: 0, backdrop: false, only: Some(vec![widget]), clip: Some(clip) });
                if let Some((pass, clip)) = map {
                    layers.push(Layer::Map { pass, clip: Some(clip) });
                }
                if let Some((pass, clip)) = game {
                    layers.push(Layer::Sprite { pass, clip: Some(clip) });
                }
            }
            Pane::Layered { widget, clip, body, front, top } => {
                layers.push(Layer::Scene { renderer: 0, backdrop: false, only: Some(vec![widget]), clip: Some(clip) });
                if let Some((pass, clip)) = body {
                    layers.push(Layer::Sprite { pass, clip: Some(clip) });
                }
                if let Some((front, clip)) = front {
                    layers.push(Layer::Scene { renderer: 0, backdrop: false, only: Some(vec![front]), clip: Some(clip) });
                }
                if let Some((pass, clip)) = top {
                    layers.push(Layer::Sprite { pass, clip: Some(clip) });
                }
            }
        }
    }
    layers.push(Layer::Overlay { renderer: 0 });
    if let Some(chrome) = chrome {
        layers.push(Layer::Chrome(chrome));
    }
    layers
}
