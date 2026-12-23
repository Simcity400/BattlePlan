use std::io;

use super as native;
use content_reader_parser::fields::invalid;

fn window_button<'a>(
    guis: &'a native::Guis,
    window: &str,
    button: &str,
    warnings: &mut Vec<String>,
) -> io::Result<&'a native::Element> {
    let (_, element) = kept_container_window(guis, window, warnings)?;
    let child = element
        .find(native::Kind::Button, button)
        .or_else(|| element.find_recursive(native::Kind::Button, button))
        .ok_or_else(|| invalid(format!("{window} has no {button} button")))?;
    let refusals: Vec<_> = element
        .refusals()
        .iter()
        .chain(child.refusals())
        .map(ToString::to_string)
        .collect();
    if !refusals.is_empty() {
        return Err(invalid(format!(
            "{window}.{button}: {} GUI refusals: {}",
            refusals.len(),
            refusals.join("; ")
        )));
    }
    Ok(child)
}

pub fn window_button_tooltip(
    guis: &native::Guis,
    window: &str,
    button: &str,
    warnings: &mut Vec<String>,
) -> io::Result<String> {
    let child = window_button(guis, window, button, warnings)?;
    let key = content_reader_parser::parser::text(&child.common.tooltip_key)
        .map_err(|why| invalid(format!("{window}.{button}: tooltip is {why}")))?;
    if key.is_empty() {
        return Err(invalid(format!("{button} in {window} has no tooltip")));
    }
    Ok(key.to_owned())
}

pub(crate) fn window_button_sprite(
    guis: &native::Guis,
    window: &str,
    button: &str,
    warnings: &mut Vec<String>,
) -> io::Result<String> {
    let child = window_button(guis, window, button, warnings)?;
    let bytes = &child
        .button()
        .ok_or_else(|| invalid(format!("{window}.{button}: button fields unavailable")))?
        .sprite;
    let name = content_reader_parser::parser::text(bytes)
        .map_err(|why| invalid(format!("{window}.{button}: sprite is {why}")))?;
    if name.is_empty() {
        return Err(invalid(format!("{button} in {window} names no sprite")));
    }
    Ok(name.to_owned())
}

pub fn window_button_sprite_in_layers(
    layers: &content_reader_layers::ResolvedLayers,
    window: &str,
    button: &str,
    warnings: &mut Vec<String>,
) -> io::Result<String> {
    let mut local_warnings = Vec::new();
    if let Ok(narrow) = native::read_window_layers(layers, window)
        && let Ok(name) = window_button_sprite(&narrow, window, button, &mut local_warnings)
    {
        warnings.extend(local_warnings);
        return Ok(name);
    }
    let full = native::read_layers(layers)?;
    window_button_sprite(&full, window, button, warnings)
}

pub fn window_icon_sprite(
    guis: &native::Guis,
    window: &str,
    icon: &str,
    warnings: &mut Vec<String>,
) -> io::Result<String> {
    window_icon_frame(guis, window, &[], icon, warnings).map(|(sprite, _)| sprite)
}

pub fn window_icon_frame(
    guis: &native::Guis,
    window: &str,
    containers: &[&str],
    icon: &str,
    warnings: &mut Vec<String>,
) -> io::Result<(String, i32)> {
    let (_, mut element) = kept_container_window(guis, window, warnings)?;
    let mut refusals: Vec<_> = element.refusals().iter().map(ToString::to_string).collect();
    for &container in containers {
        element = element
            .find_recursive(native::Kind::Container, container)
            .ok_or_else(|| invalid(format!("{window} has no {container} container")))?;
        refusals.extend(element.refusals().iter().map(ToString::to_string));
    }
    let child = element
        .find_recursive(native::Kind::Icon, icon)
        .ok_or_else(|| invalid(format!("{window} has no {icon} icon")))?;
    refusals.extend(child.refusals().iter().map(ToString::to_string));
    if !refusals.is_empty() {
        return Err(invalid(format!(
            "{window}.{icon}: {} GUI refusals: {}",
            refusals.len(),
            refusals.join("; ")
        )));
    }
    let fields = child
        .icon()
        .ok_or_else(|| invalid(format!("{window}.{icon}: icon fields unavailable")))?;
    let name = content_reader_parser::parser::text(&fields.sprite)
        .map_err(|why| invalid(format!("{window}.{icon}: sprite is {why}")))?;
    if name.is_empty() {
        return Err(invalid(format!("{icon} in {window} names no sprite")));
    }
    Ok((name.to_owned(), fields.frame))
}

pub(crate) fn kept_container_window<'a>(
    guis: &'a native::Guis,
    window: &str,
    warnings: &mut Vec<String>,
) -> io::Result<(&'a str, &'a native::Element)> {
    let declarations: Vec<_> = guis
        .files
        .iter()
        .flat_map(|(path, gui)| {
            gui.templates()
                .iter()
                .filter(move |template| template.is_named(window))
                .map(move |template| (path, template))
        })
        .collect();
    if declarations.len() > 1 {
        warnings.push(format!(
            "{window} is declared {} times ({}); the native registry selects the kept declaration.",
            declarations.len(),
            declarations
                .iter()
                .map(|(path, _)| path.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let kept = guis
        .files
        .iter()
        .rposition(|(_, gui)| gui.template(window).is_some());
    for (path, gui) in &guis.files[kept.unwrap_or(0)..] {
        if let Some(why) = gui
            .refusals()
            .iter()
            .find(|why| why.cause == native::Cause::Unaligned)
        {
            return Err(invalid(format!(
                "{window}: GUI file {path} may register the window in its unread suffix: {why}"
            )));
        }
    }
    let (path, gui) = kept
        .map(|index| &guis.files[index])
        .ok_or_else(|| invalid(format!("no interface file declares a {window} window")))?;
    let element = gui
        .template(window)
        .ok_or_else(|| invalid(format!("no interface file declares a {window} window")))?;
    if element.kind != native::Kind::Container {
        return Err(invalid(format!(
            "{window} is {}, not the containerWindowType the game opens",
            element.kind.keyword()
        )));
    }
    Ok((path, element))
}

