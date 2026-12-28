
/// The small map at rest, open, as a still picture: written by the comparison with the port.
pub(crate) fn dump(document: &Document, options: &crate::Options, ui_scale: f32) -> Result<(viewer_combat::Drawn, Option<[i32; 4]>, Vec<viewer_combat::picker::Placed>, BTreeMap<String, usize>), String> {
    let extent = viewer_gpu::ui_scale::extent(options.size, ui_scale);
    let mut refused = BTreeMap::new();
    let localisation = &document.combat.localisation;
    let handle = text(localisation, "SEND_MINIMAP_HANDLE_TITLE", &mut refused);
    let offensive = [text(localisation, "SEND_OFFENSIVE_PING_MINIMAP_TITLE", &mut refused), text(localisation, "SEND_OFFENSIVE_PING_MINIMAP_DESCRIPTION", &mut refused)];
    let defensive = [text(localisation, "SEND_DEFENSIVE_PING_MINIMAP_TITLE", &mut refused), text(localisation, "SEND_DEFENSIVE_PING_MINIMAP_DESCRIPTION", &mut refused)];
    let footprint = options.camera.map(|placement| {
        let camera = placement.on(viewer_gpu::camera::MapSize::of(&document.map), document.map_defines);
        viewer_gpu::province_admission::water_footprint(camera, options.size)
    });
    let state = minimap::State {
        footprint,
        map: [document.map.width as i32, document.map.height as i32],
        slide: 0,
        handle_tooltip: handle.as_deref(),
        offensive_tooltip: offensive.each_ref().map(Option::as_deref),
        defensive_tooltip: defensive.each_ref().map(Option::as_deref),
        ping: None,
    };
    let mut under = viewer_combat::Drawn::default();
    let drawn = minimap::Minimap::default().draw(&document.combat, &state, extent, true, options.presentation_time, true, None, &mut under, &mut refused).map_err(|error| error.to_string())?;
    Ok((under, drawn.image, drawn.controls, refused))
}
