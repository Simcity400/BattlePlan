use crate::native_gui::{self, Resources, lifecycle::Instance};
use content_reader_defines::defines::Defines;
use content_reader_gui::gui::native::Element;
use content_reader_parser::crt::truncate_f32;
use viewer_gpu::gradient_math::hsv_to_rgb;

pub const TEMPLATE: &str = "navalcombat_ship_entry";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavalLayout {
    Ship,
    Sunk,
    AirLeft,
    AirRight,
}

const CENTRED: [&str; 7] = ["bar_str", "bar_org", "icon_hidden", "pride", "escape_progress", "escape_icon_left", "escape_icon_right"];

pub fn rectangles(
    grid: &Element,
    parent: [i32; 2],
    viewport: [i32; 2],
    entries: &[(&Element, [i32; 2])],
) -> Result<Vec<([i32; 2], [i32; 2])>, String> {
    let mut height = 0_i32;
    let slots = entries
        .iter()
        .map(|&(template, size)| {
            let frame = native_gui::container_frame(template, Some(viewport))?;
            let slot = [size[0].wrapping_sub(frame.size[0]) / 2, height];
            height = height.wrapping_add(size[1]).wrapping_add(frame.size[1]);
            Ok((template, slot))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let placed = native_gui::finalize_grid_positions(grid, parent, viewport, slots, None)
        .map_err(|why| why.to_string())?;
    Ok(placed
        .items
        .into_iter()
        .zip(entries.iter().map(|(_, size)| *size))
        .collect())
}

fn label_offset(
    root: &Element,
    width: i32,
    layout: NavalLayout,
) -> Option<(&Element, i32)> {
    let right_control = root.path_named("desc_right")?;
    let right = right_control.text_box()?;
    let text_width = if right.max_width == 0 {
        200
    } else {
        right.max_width as i32
    };
    match layout {
        NavalLayout::AirLeft => {
            let left_control = root.path_named("desc_left")?;
            let left = left_control.text_box()?;
            Some((
                left_control,
                width
                    .wrapping_sub(right.position[0])
                    .wrapping_sub(left.position[0]),
            ))
        }
        NavalLayout::AirRight => {
            let left = root.path_named("desc_left")?.text_box()?;
            Some((
                right_control,
                left.position[0]
                    .wrapping_sub(text_width)
                    .wrapping_sub(right.position[0]),
            ))
        }
        NavalLayout::Ship | NavalLayout::Sunk => {
            Some((right_control, width.wrapping_sub(text_width)))
        }
    }
}

fn extent(instance: &Instance, root: &Element, element: &Element, resources: &dyn Resources) -> Option<[i32; 2]> {
    instance.drawable_extent(root, element, resources).ok().flatten()
}

fn centred(instance: &Instance, root: &Element, control: &Element, beside: Option<&Element>, width: i32, resources: &dyn Resources) -> Option<i32> {
    let Some(bar) = beside else {
        return extent(instance, root, control, resources).map(|size| width / 2 - size[0] / 2);
    };
    let from = bar.icon()?.position[0];
    extent(instance, root, bar, resources).map(|size| width / 2 - size[0] / 2 + truncate_f32(from))
}

#[expect(clippy::too_many_arguments, reason = "the entry's instance and template, its kind and size, what is shown, and where refusals go")]
pub fn fit(
    instance: &mut Instance,
    root: &Element,
    layout: NavalLayout,
    mut size: [i32; 2],
    escaping: bool,
    hidden: &dyn Fn(&str) -> bool,
    resources: &dyn Resources,
    refuse: &mut dyn FnMut(&str, String),
) -> [i32; 2] {
    if escaping {
        match root.path_named("escape_progress").map(|bar| instance.drawable_extent(root, bar, resources)) {
            Some(Ok(Some(bar))) => size[1] = size[1].wrapping_add(bar[1]),
            Some(Ok(None)) => refuse(&root.path, "escaping entry has no escape-bar drawable extent".into()),
            Some(Err(why)) => why.iter().for_each(|why| refuse(&root.path, why.to_string())),
            None => refuse(&root.path, "escaping entry has no native escape_progress control".into()),
        }
    }
    if let Err(why) = instance.set_size(root, root, size, resources) {
        why.iter().for_each(|why| refuse(&root.path, why.to_string()));
    }
    let constructed = native_gui::container_frame(root, Some(instance.viewport()));
    let (constructed, runtime) = match (constructed, instance.content_size(root, root)) {
        (Ok(constructed), Ok(runtime)) => (constructed, runtime),
        (Err(why), _) | (_, Err(why)) => {
            refuse(&root.path, why);
            return size;
        }
    };
    if let Some((control, offset)) = label_offset(root, runtime[0], layout)
        && let Ok(bound) = instance.control(root, control)
    {
        bound.offset = Some([offset, 0]);
    }
    for key in CENTRED {
        if hidden(key) || (key == "pride" && layout == NavalLayout::Sunk) {
            continue;
        }
        let Some((control, icon)) = root.path_named(key).and_then(|control| Some((control, control.icon()?))) else { continue };
        let from = native_gui::control_anchor(icon.orientation, constructed.content_size);
        let beside = if key.starts_with("escape_icon_") { root.path_named("escape_progress") } else { None };
        match centred(instance, root, control, beside, runtime[0], resources) {
            Some(x) => {
                if let Ok(bound) = instance.control(root, control) {
                    bound.offset = Some([x.wrapping_sub(from[0]), 0]);
                }
            }
            None => refuse(&control.path, "naval entry control has no drawable extent for centering".into()),
        }
    }
    size
}

pub fn pride_color(defines: &Defines) -> Result<[f32; 4], String> {
    let values = defines
        .numbers("NGraphics", "PRIDE_OF_THE_FLEET_MODULATE")
        .map_err(|error| error.to_string())?;
    let mut color = match values[..values.len().min(4)] {
        [h, s, v] => {
            let [r, g, b] = hsv_to_rgb([h as f32, s as f32, v as f32]);
            [r, g, b, 1.0]
        }
        [r, g, b, a] => [r as f32, g as f32, b as f32, a as f32],
        _ => return Err("NDefines.NGraphics.PRIDE_OF_THE_FLEET_MODULATE requires three HSV or four RGBA numbers".into()),
    };
    for channel in &mut color[..3] {
        *channel = channel.powf(2.2);
    }
    if !color.iter().all(|channel| channel.is_finite()) {
        return Err(
            "NDefines.NGraphics.PRIDE_OF_THE_FLEET_MODULATE produces nonfinite RGBA".into(),
        );
    }
    Ok(color)
}

pub fn picture_names(terrain: Option<&str>, night: bool, weather: &str, ongoing: bool) -> Vec<String> {
    let time = if night { "night" } else { "day" };
    let prefix = if ongoing {
        "GFX_terrain_ongoing_sea_battle_"
    } else {
        "GFX_terrain_"
    };
    let mut names = Vec::new();
    for terrain in terrain.into_iter().chain(std::iter::once("water")) {
        let stem = format!("{prefix}{terrain}");
        if !weather.is_empty() {
            names.push(format!("{stem}_{time}_{weather}"));
        }
        names.push(format!("{stem}_{time}"));
    }
    names
}
