
use content_reader_gui::gui::native;
use std::collections::BTreeMap;
use std::sync::Arc;
use viewer_native_gui::counter_hovers::gui_authored::Authored;
use viewer_native_gui::counter_hovers::task_force_port::{Control, Hover, Metadata};
use viewer_native_gui::native_gui;

fn control(window: &native::Element, element: &native::Element) -> Option<Control> {
    use native::Kind::{Button, Container, Icon};
    [
        (Button, "count_bg", Control::Normal),
        (Icon, "count_selected", Control::Normal),
        (Icon, "bar_str", Control::Normal),
        (Icon, "bar_org", Control::Normal),
        (Icon, "type", Control::Normal),
        (Icon, "flag", Control::Normal),
        (Icon, "no_orders", Control::NoOrders),
        (Icon, "invalid_orders", Control::InvalidOrders),
        (Icon, "mission_type", Control::Normal),
        (Button, "air_base_icon", Control::Carrier),
        (Icon, "pride_of_the_fleet_icon", Control::Pride),
    ]
    .into_iter()
    .find_map(|(kind, name, control)| {
        window
            .find(kind, name)
            .filter(|bound| std::ptr::eq(*bound, element))
            .map(|_| control)
    })
    .or_else(|| {
        let spotting = window.find(Container, "spotting_bar_container")?;
        let foreground = spotting
            .find(Container, "spotting_bar_fg_container")
            .and_then(|container| container.find(Icon, "spotting_bar_fg"));
        let background = spotting.find(Icon, "spotting_bar_bg");
        if std::ptr::eq(spotting, element)
            || foreground.is_some_and(|bound| std::ptr::eq(bound, element))
            || background.is_some_and(|bound| std::ptr::eq(bound, element))
        {
            return Some(Control::Spotting);
        }
        let mut pending: Vec<_> = spotting.children.iter().collect();
        while let Some(child) = pending.pop() {
            if std::ptr::eq(child, element) {
                return Some(Control::Normal);
            }
            pending.extend(&child.children);
        }
        None
    })
}

#[expect(clippy::too_many_arguments, reason = "the window, its layout and holder, its placement, the resources and the port's members")]
pub fn presented(
    window: &native::Element,
    layout: &native_gui::Layout,
    holder: &native_gui::Holder,
    place: [i32; 2],
    origin: [i32; 2],
    resources: &dyn native_gui::Resources,
    unit_hit: usize,
    members: &Arc<[u64]>,
    metadata: &Metadata,
    notes: &mut BTreeMap<String, usize>,
) -> Vec<Hover> {
    let _observe_profile = viewer_runtime::profiling::span("dc_observe");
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
    placed
        .regions
        .iter()
        .filter_map(|region| {
            let element = viewer_counter_kit::gui_windows::find_path(window, &region.path)?;
            let bound = control(window, element);
            let hit =
                viewer_counter_kit::gui_windows::native_hit_rectangle(element, &placed, origin, resources, notes)?;
            Some(Hover {
                control: bound.unwrap_or(Control::Unbound),
                unit_hit,
                rect: hit.rect,
                supported: hit.supported,
                hit: hit.geometry,
                authored: Authored::read(element, hit.disabled),
                members: Arc::clone(members),
                metadata: metadata.clone(),
            })
        })
        .collect()
}
