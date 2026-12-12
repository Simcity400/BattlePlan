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
