
use content_reader_gui::gui::native;
use std::io;
use super::{
    ABILITY_WINDOW, AbilityGrid, Child, ColumnLayout, GUN_WINDOW, GunCounter, LAND_WINDOW,
    LandCounter, STACK_WINDOW, TextChild, ZOOMED_IN_OFFSET, invalid,
};
use viewer_native_gui::text;
use viewer_native_gui::native_gui;

pub fn window<'a>(guis: &'a native::Guis, name: &str) -> io::Result<&'a native::Element> {
    guis.template(name)
        .filter(|element| element.kind == native::Kind::Container)
        .ok_or_else(|| {
            invalid(format!(
                "no .gui file declares {name} as a containerWindowType"
            ))
        })
}

fn supported(element: &native::Element) -> io::Result<()> {
    if let Some(refusal) = element.subtree_refusals().first() {
        return Err(invalid(format!("{}: {refusal}", element.path)));
    }
    Ok(())
}

pub fn window_size(element: &native::Element, owner: &str) -> io::Result<[f32; 2]> {
    supported(element)?;
    native_gui::container_frame(element, None)
        .map(|frame| frame.size.map(|value| value as f32))
        .map_err(|why| invalid(format!("{owner}: {why}")))
}

fn placement(
    root: &native::Element,
    target: &native::Element,
) -> io::Result<(u32, [f32; 2], [i32; 2])> {
    let frame = native_gui::container_frame(root, None).map_err(invalid)?;
    if let Some(order) = root
        .children
        .iter()
        .position(|element| std::ptr::eq(element, target))
    {
        return Ok((
            order as u32,
            frame.content_at.map(|value| value as f32),
            frame.content_size,
        ));
    }
    Err(invalid(format!(
        "{} is not attached to {}",
        target.path, root.path
    )))
}

pub fn child(
    root: &native::Element,
    kind: native::Kind,
    name: &str,
    owner: &str,
    missing: &mut Vec<String>,
) -> io::Result<Child> {
    let Some(element) = root.find(kind, name) else {
        missing.push(format!("{owner}.{name}"));
        return Ok(Child {
            sprite: String::new(),
            at: [0.0; 2],
            scale: 1.0,
            frame: 0,
            rotation: 0.0,
            centered: false,
            order: u32::MAX,
        });
    };
    supported(element)?;
    let (sprite, position, orientation, scale, frame, rotation) = match &element.fields {
        native::Fields::Icon(icon) => (
            &icon.sprite,
            icon.position,
            icon.orientation,
            icon.scale,
            icon.frame,
            icon.rotation,
        ),
        native::Fields::Button(button) => {
            for (unsupported, field) in [
                (button.center_position, "centerPosition"),
                (button.rotation != 0.0, "rotation"),
                (!button.enabled, "enabled=no"),
                (!button.font.is_empty(), "font"),
                (button.sprite.is_empty(), "empty sprite"),
            ] {
                if unsupported {
                    return Err(invalid(format!(
                        "{}: counter batch cannot draw button {field}",
                        element.path
                    )));
                }
            }
            (
                &button.sprite,
                button.position.map(|value| value as f32),
                button.orientation.unwrap_or_default(),
                button.scale,
                button.frame,
                button.rotation,
            )
        }
        _ => unreachable!("counter sprite lookup"),
    };
    let (order, base, parent) = placement(root, element)?;
    let anchor =
        native_gui::compute_anchor(orientation, native::Orientation::UpperLeft, parent, [0; 2]);
    Ok(Child {
        sprite: String::from_utf8(sprite.clone())
            .map_err(|why| invalid(format!("{}: {why}", element.path)))?,
        at: [
            base[0] + position[0] + anchor[0] as f32,
            base[1] + position[1] + anchor[1] as f32,
        ],
        scale,
        frame: frame.max(0) as u32,
        rotation,
        centered: element.icon().is_some_and(|icon| icon.center_position),
        order,
    })
}

pub(crate) fn text_child(
    root: &native::Element,
    name: &str,
    owner: &str,
    missing: &mut Vec<String>,
) -> io::Result<TextChild> {
    let Some(element) = root.find(native::Kind::TextBox, name) else {
        missing.push(format!("{owner}.{name}"));
        return Ok(TextChild {
            font: None,
            order: u32::MAX,
            at: [0.0; 2],
            max_width: 0.0,
            align: text::Align::Left,
            truncate: true,
        });
    };
    supported(element)?;
    let text = element.text_box().expect("text lookup");
    let (order, base, parent) = placement(root, element)?;
    let anchor = native_gui::compute_anchor(
        text.orientation,
        native::Orientation::UpperLeft,
        parent,
        [0; 2],
    );
    Ok(TextChild {
        font: (!text.font.is_empty())
            .then(|| String::from_utf8(text.font.clone()))
            .transpose()
            .map_err(|why| invalid(format!("{}: {why}", element.path)))?,
        order,
        at: [
            base[0] + text.position[0].wrapping_add(anchor[0]) as f32,
            base[1] + text.position[1].wrapping_add(anchor[1]) as f32,
        ],
        max_width: if text.max_width == 0 {
            200.0
        } else {
            text.max_width as i32 as f32
        },
        align: match text.format {
            native::TextFormat::Left => text::Align::Left,
            native::TextFormat::Center => text::Align::Centre,
            native::TextFormat::Right => text::Align::Right,
        },
        truncate: text.truncate,
    })
}

pub(crate) fn gun_counter(
    guis: &native::Guis,
    missing: &mut Vec<String>,
) -> io::Result<Option<GunCounter>> {
    use native::Kind::{Button, Icon};
    let Some(gun) = guis
        .template(GUN_WINDOW)
        .filter(|element| element.kind == native::Kind::Container)
    else {
        missing.push(GUN_WINDOW.to_owned());
        return Ok(None);
    };
    Ok(Some(GunCounter {
        size: window_size(gun, GUN_WINDOW)?,
        plate: child(gun, Button, "count_bg", GUN_WINDOW, missing)?,
        selected: child(gun, Icon, "count_selected", GUN_WINDOW, missing)?,
        group_marker: child(gun, Icon, "group_marker", GUN_WINDOW, missing)?,
        overlay: child(gun, Icon, "counter_overlay", GUN_WINDOW, missing)?,
        no_orders: child(gun, Icon, "no_orders", GUN_WINDOW, missing)?,
        type_icon: child(gun, Icon, "type", GUN_WINDOW, missing)?,
        count: text_child(gun, "count_txt", GUN_WINDOW, missing)?,
        bar_str: child(gun, Icon, "bar_str", GUN_WINDOW, missing)?,
        flag: child(gun, Icon, "flag", GUN_WINDOW, missing)?,
        large_flag: child(gun, Icon, "large_flag", GUN_WINDOW, missing)?,
        supply: child(gun, Icon, "low_supply", GUN_WINDOW, missing)?,
        action: child(gun, Icon, "onmap_action_icon", GUN_WINDOW, missing)?,
    }))
}

pub(crate) fn ability_grid(
    guis: &native::Guis,
    land: &native::Element,
    missing: &mut Vec<String>,
    unsupported: &mut Vec<String>,
) -> io::Result<Option<AbilityGrid>> {
    let Some(element) = land.find(native::Kind::Grid, "active_abilities") else {
        missing.push(format!("{LAND_WINDOW}.active_abilities"));
        return Ok(None);
    };
    let Some(item) = guis
        .template(ABILITY_WINDOW)
        .filter(|element| element.kind == native::Kind::Container)
    else {
        missing.push(ABILITY_WINDOW.to_owned());
        return Ok(None);
    };
    let Some(icon) = item
        .find(native::Kind::Icon, "active_ability")
        .and_then(native::Element::icon)
    else {
        missing.push(format!("{ABILITY_WINDOW}.active_ability"));
        return Ok(None);
    };
    supported(element)?;
    supported(item)?;
    let grid = element.grid().expect("grid lookup");
    let from_centre = icon.orientation == native::Orientation::Center;
    if grid.max_slots[1] != 1
        || native::GridFormat::from_value(grid.format) != native::GridFormat::UpperLeft
        || !grid.add_horizontal
        || !(from_centre || icon.orientation == native::Orientation::UpperLeft)
    {
        unsupported.push(format!("{LAND_WINDOW}.active_abilities: only one horizontal row from the upper left, with {ABILITY_WINDOW}.active_ability anchored at the item's upper left or centre, is drawn"));
        return Ok(None);
    }
    let (order, base, parent) = placement(land, element)?;
    let slots = native_gui::grid_slots(element, parent, 1, None).map_err(invalid)?;
    let [at] = slots.as_slice() else {
        unsupported.push(format!(
            "{}.active_abilities cannot place an item",
            LAND_WINDOW
        ));
        return Ok(None);
    };
    let (_, _, slot) = native_gui::grid_geometry(element, grid, parent).map_err(invalid)?;
    Ok(Some(AbilityGrid {
        at: [base[0] + at[0] as f32, base[1] + at[1] as f32],
        slot: slot.map(|value| value as f32),
        order,
        item_size: window_size(item, ABILITY_WINDOW)?,
        icon_at: icon.position,
        scale: icon.scale,
        from_centre,
        centred: icon.center_position,
    }))
}

pub(crate) fn land_counter(
    guis: &native::Guis,
    missing: &mut Vec<String>,
) -> io::Result<LandCounter> {
    use native::Kind::{Button, Icon};
    let land = window(guis, LAND_WINDOW)?;
    let hq_offset = match land
        .find_instance("unit_counter_hq_x_offset")
        .and_then(native::Element::position_type)
    {
        Some(offset) => offset.position.map(|value| value as f32),
        None => {
            missing.push(format!("{LAND_WINDOW}.unit_counter_hq_x_offset"));
            [0.0; 2]
        }
    };
    Ok(LandCounter {
        size: window_size(land, LAND_WINDOW)?,
        plate: child(land, Button, "count_bg", LAND_WINDOW, missing)?,
        selected: child(land, Icon, "count_selected", LAND_WINDOW, missing)?,
        overlay: child(land, Icon, "counter_overlay", LAND_WINDOW, missing)?,
        type_icon: child(land, Icon, "type", LAND_WINDOW, missing)?,
        bar_org: child(land, Icon, "bar_org", LAND_WINDOW, missing)?,
        bar_str: child(land, Icon, "bar_str", LAND_WINDOW, missing)?,
        supply: child(land, Icon, "low_supply", LAND_WINDOW, missing)?,
        attrition: child(land, Icon, "attrition", LAND_WINDOW, missing)?,
        digin: child(land, Icon, "onmap_digin_icon", LAND_WINDOW, missing)?,
        training: child(land, Icon, "onmap_training_icon", LAND_WINDOW, missing)?,
        action: child(land, Icon, "onmap_action_icon", LAND_WINDOW, missing)?,
        no_orders: child(land, Icon, "no_orders", LAND_WINDOW, missing)?,
        defending_area: child(land, Icon, "defending_area", LAND_WINDOW, missing)?,
        invalid_orders: child(land, Icon, "invalid_orders", LAND_WINDOW, missing)?,
        flag: child(land, Icon, "flag", LAND_WINDOW, missing)?,
        large_flag: child(land, Icon, "large_flag", LAND_WINDOW, missing)?,
        count: text_child(land, "count_txt", LAND_WINDOW, missing)?,
        hq_badge: child(land, Icon, "hq_badge", LAND_WINDOW, missing)?,
        portrait: child(land, Icon, "general_portrait", LAND_WINDOW, missing)?,
        group_marker: child(land, Icon, "group_marker", LAND_WINDOW, missing)?,
        leader_enroute: child(land, Icon, "leader_enroute", LAND_WINDOW, missing)?,
        hq_offset,
    })
}

pub(crate) fn column_layout(guis: &native::Guis) -> io::Result<ColumnLayout> {
    let stack = window(guis, STACK_WINDOW)?;
    stack
        .find(native::Kind::Grid, "units_box")
        .ok_or_else(|| invalid(format!("{STACK_WINDOW} has no units_box")))?;
    let offset = guis
        .template(ZOOMED_IN_OFFSET)
        .and_then(native::Element::position_type)
        .ok_or_else(|| invalid(format!("no .gui file declares {ZOOMED_IN_OFFSET}")))?;
    Ok(ColumnLayout {
        stack_size: window_size(stack, STACK_WINDOW)?,
        zoomed_in: offset.position.map(|value| value as f32),
    })
}
