use scene_style::FloatingSurface;

pub fn plate(b: &mut scene_marks::SceneBuilder, key: scene_marks::Key, rect: scene_marks::Rect, tokens: &scene_style::Tokens, radius: f32, surface: FloatingSurface, elevated: bool) {
    let styles = tokens.styles();
    let c = &styles.chrome;
    let paint = chrome_controls::scene::Paint { c, tokens, scale: 1.0, opacity: 1.0 };
    let elevation = match surface {
        FloatingSurface::Hover => Some(c.tooltip_elevation),
        FloatingSurface::Menu => None,
        FloatingSurface::Popup | FloatingSurface::Dialog => elevated.then_some(c.modal_elevation),
    };
    chrome_controls::scene::floating_surface(b, &paint, key, rect, surface, radius, elevation);
}
