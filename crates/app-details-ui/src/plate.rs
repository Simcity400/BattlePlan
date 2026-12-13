pub fn plate(b: &mut scene_marks::SceneBuilder, key: scene_marks::Key, rect: scene_marks::Rect, tokens: &scene_style::Tokens, radius: f32, elevated: bool) {
    let styles = tokens.styles();
    let c = &styles.chrome;
    let paint = chrome_controls::scene::Paint { c, tokens, scale: 1.0, opacity: 1.0 };
    chrome_controls::scene::floating_surface(b, &paint, key, rect, scene_style::GlassSurface::Overlay, radius, elevated.then_some(c.modal_elevation));
}
