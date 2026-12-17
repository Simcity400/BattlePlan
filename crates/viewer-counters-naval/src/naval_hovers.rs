
use content_reader_gui::gui::native;
use std::collections::BTreeMap;
use std::sync::Arc;
use viewer_foundation::allegiance::Allegiance;
use viewer_native_gui::counter_hovers::gui_authored::Authored;
use viewer_native_gui::counter_hovers::task_force::{Control, Hover};
use viewer_native_gui::native_gui;

#[expect(clippy::too_many_arguments, reason = "the window, its layout and holder, its placement, the resources and the flotilla")]
pub fn presented(
    window: &native::Element,
    layout: &native_gui::Layout,
    holder: &native_gui::Holder,
    place: [i32; 2],
    origin: [i32; 2],
    resources: &dyn native_gui::Resources,
    flotilla: &viewer_counter_kit::flotilla::Flotilla,
    unit_hit: usize,
    notes: &mut BTreeMap<String, usize>,
) -> Vec<Hover> {
    let _observe_profile = viewer_runtime::profiling::span("dc_observe");
    let mut out = Vec::new();
    let placed = native_gui::Layout {
        size: layout.size,
        parts: holder.place(place, layout),
        regions: holder.place_regions(place, &layout.regions),
        holders: Vec::new(),
        diagnostics: Vec::new(),
        pointed: None,
        hovered: None,
        target: None,
        boxes: Vec::new(),
        read_flags: layout.read_flags,
    };
    for region in &placed.regions {
        let Some(element) = viewer_counter_kit::gui_windows::find_path(window, &region.path) else {
            continue;
        };
        let Some(hit) =
            viewer_counter_kit::gui_windows::native_hit_rectangle(element, &placed, origin, resources, notes)
        else {
            continue;
        };
        let control = [
            (native::Kind::Icon, "no_orders", Control::NoOrders),
            (native::Kind::Icon, "invalid_orders", Control::InvalidOrders),
            (native::Kind::Icon, "low_supply", Control::Supply),
            (native::Kind::Button, "air_base_icon", Control::Carrier),
            (
                native::Kind::Icon,
                "pride_of_the_fleet_icon",
                Control::Pride,
            ),
        ]
        .into_iter()
        .find_map(|(kind, name, control)| {
            window
                .find(kind, name)
                .filter(|bound| bound.path == element.path)
                .map(|_| control)
        })
        .unwrap_or(Control::Normal);
        out.push(Hover {
            control,
            unit_hit,
            rect: hit.rect,
            supported: hit.supported,
            hit: hit.geometry,
            authored: Authored::read(element, hit.disabled),
            ours: matches!(&flotilla.side, Ok(Allegiance::Ours)),
            coarse: flotilla.coarse,
            hidden: flotilla.hidden,
            members: Arc::clone(&flotilla.members),
        });
    }
    out
}
