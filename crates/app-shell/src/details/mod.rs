pub mod aircraft;
pub mod battle;
pub mod flow;
pub mod game;
pub mod host;
pub mod land_battle;
pub mod layout;
pub mod leaders;
pub mod naval_battle;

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

pub const SPECS: &[Spec] = &[flow::SPEC, battle::LAND_SPEC, battle::NAVAL_SPEC, battle::SINKING_SPEC, leaders::SPEC];

pub fn spec(endpoint: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|spec| spec.endpoint == endpoint).or_else(|| game::spec(endpoint))
}

pub fn not_built(endpoint: &str, subject: &str) -> String {
    format!("The detail view “{endpoint}” for “{subject}” isn’t built in the native app yet.")
}

pub fn layers<'a>(
    analytics: bool,
    map: Option<(&'a mut dyn crate::headless::draw::PreparedPass, Option<crate::headless::draw::PixelClip>)>,
    windows: Vec<(app_state::details::DetailId, scene_render::WidgetId, crate::headless::draw::PixelClip)>,
    chrome: Option<&'a mut dyn crate::headless::draw::PreparedPass>,
) -> Vec<crate::headless::draw::Layer<'a>> {
    use crate::headless::draw::Layer;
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
    Rows(scene_render::WidgetId, crate::headless::draw::PixelClip),
    Body { widget: scene_render::WidgetId, clip: crate::headless::draw::PixelClip, body: Option<(&'a mut dyn crate::headless::draw::PreparedPass, crate::headless::draw::PixelClip, bool)> },
    Layered { widget: scene_render::WidgetId, clip: crate::headless::draw::PixelClip, body: Option<(&'a mut dyn crate::headless::draw::PreparedPass, crate::headless::draw::PixelClip)>, front: Option<(scene_render::WidgetId, crate::headless::draw::PixelClip)> },
}

pub fn stacked<'a>(
    analytics: bool,
    map: Option<(&'a mut dyn crate::headless::draw::PreparedPass, Option<crate::headless::draw::PixelClip>)>,
    panes: Vec<Pane<'a>>,
    chrome: Option<&'a mut dyn crate::headless::draw::PreparedPass>,
) -> Vec<crate::headless::draw::Layer<'a>> {
    use crate::headless::draw::Layer;
    let mut layers = layers(analytics, map, Vec::new(), None);
    for pane in panes {
        match pane {
            Pane::Rows(widget, clip) => layers.push(Layer::Scene { renderer: 0, backdrop: false, only: Some(vec![widget]), clip: Some(clip) }),
            Pane::Body { widget, clip, body } => {
                layers.push(Layer::Scene { renderer: 0, backdrop: false, only: Some(vec![widget]), clip: Some(clip) });
                match body {
                    Some((pass, clip, true)) => layers.push(Layer::Map { pass, clip: Some(clip) }),
                    Some((pass, clip, false)) => layers.push(Layer::Sprite { pass, clip: Some(clip) }),
                    None => {}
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
