use super::GameWindowError;
use content_reader_gui::gui::native::{self, Element, Fields};
use content_reader_localisation::localisation::Localisation;
use content_reader_parser::parser::c_string;
use replay_data::rows::LexicalTokenRow;
use viewer_native_gui::native_gui::{self, Assets, lifecycle::Instance};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct DesignButtons {
    pub draft: bool,
    pub edited: bool,
    pub choosing: bool,
}

impl DesignButtons {
    fn actions(self) -> [(&'static str, &'static str, bool); 3] {
        use viewer_window_host::facts::{DUPLICATE_DESIGN, RESET_DESIGN, SAVE_DESIGN};
        [
            ("duplicate_button", DUPLICATE_DESIGN, !self.draft && !self.choosing),
            ("reset_button", RESET_DESIGN, self.draft || self.edited),
            ("save_button", SAVE_DESIGN, self.draft && !self.choosing),
        ]
    }

    pub fn configure(self, root: &Element, instance: &mut Instance, tips: &mut std::collections::BTreeMap<String, viewer_window_host::GameWindowTooltip>) {
        for (name, _, enabled) in self.actions() {
            if !enabled {
                disable_by_name(instance, root, name);
            }
            if let Some(button) = find_direct(root, name) {
                let (title, body) = match name {
                    "duplicate_button" => ("Duplicate", Some("Create a custom draft from this design.")),
                    "reset_button" => ("Reset", Some("Discard the current edits.")),
                    _ if !self.draft => ("Save as a new custom design", Some("Duplicate this design first.")),
                    _ => ("Save as a new custom design", None),
                };
                tips.insert(button.path.clone(), viewer_window_host::GameWindowTooltip {
                    title: title.to_owned(), body: body.map(str::to_owned), detail: None, missing: Vec::new(),
                });
            }
        }
    }

    pub fn name_field(self, root: &Element, layout: &native_gui::Layout, plan: &mut viewer_window_host::ComposedPlan, path: &str, name: String) {
        if !self.draft || self.choosing {
            return;
        }
        let Some(element) = find_direct(root, path) else { return };
        let Fields::EditBox(field) = &element.fields else { return };
        let parent = path.rsplit_once('/').map_or(Some(root), |(path, _)| find_direct(root, path));
        let Some(parent) = parent else { return };
        let holder = |at: &Element| viewer_window_host::container_holder(layout, &at.path);
        let Some(panel) = holder(parent).or_else(|| match &parent.fields {
            Fields::DropDown(drop) => holder(&drop.inner),
            _ => None,
        }) else { return };
        let [x, y] = field.position();
        let [w, h] = field.size();
        plan.extra_regions.push(viewer_window_host::GameWindowRegion {
            label: Some(name),
            path: element.path.clone(),
            rect: [panel.origin[0] + x as f32, panel.origin[1] + y as f32, w as f32, h as f32],
            clip: None,
            disabled: false,
            close: false,
            passthrough: false,
            view: Some(viewer_window_host::facts::RENAME_DESIGN.to_owned()),
            preview: None,
            modified_views: Vec::new(),
            tooltip: None,
            alpha_mask: None,
            scroll: None,
        });
    }

    pub fn link(self, root: &Element, plan: &mut viewer_window_host::ComposedPlan) {
        plan.design_edited = self.edited;
        plan.own_design_row = find_direct(root, "duplicate_button").is_none();
        plan.needs_design_button = !self.choosing && find_direct(root, if self.draft { "reset_button" } else { "duplicate_button" }).is_none();
        for (name, action, enabled) in self.actions() {
            if enabled && let Some(element) = find_direct(root, name) {
                plan.view_links.insert(element.path.clone(), action.to_owned());
                let label = match name {
                    "duplicate_button" => "Duplicate",
                    "reset_button" => "Reset",
                    _ => "Save as a new custom design",
                };
                plan.view_labels.insert(element.path.clone(), label.to_owned());
            }
        }
    }
}

fn find_child<'a>(parent: &'a Element, segment: &str) -> Option<&'a Element> {
    if let Some(found) = parent
        .children
        .iter()
        .find(|child| child.is_named(segment.as_bytes()))
    {
        return Some(found);
    }
    if let Fields::DropDown(dd) = &parent.fields {
        if let Some(expand) = dd.expand_button.as_deref()
            && expand.is_named(segment.as_bytes())
        {
            return Some(expand);
        }
        if let Some(found) = dd
            .inner
            .children
            .iter()
            .find(|child| child.is_named(segment.as_bytes()))
        {
            return Some(found);
        }
    }
    None
}

pub(super) fn find_direct<'a>(root: &'a Element, path: &str) -> Option<&'a Element> {
    let mut current = root;
    for segment in path.split('/') {
        current = find_child(current, segment)?;
    }
    Some(current)
}

pub(super) fn hide_by_name(instance: &mut Instance, root: &Element, name: &str) {
    if let Some(element) = find_direct(root, name) {
        let _ = instance.hide(root, element);
    }
}

pub(super) fn hide_every(instance: &mut Instance, root: &Element, names: &[&str]) {
    fn walk<'a>(element: &'a Element, names: &[&str], found: &mut Vec<&'a Element>) {
        for child in &element.children {
            if names.iter().any(|name| child.is_named(name.as_bytes())) {
                found.push(child);
            } else {
                walk(child, names, found);
            }
        }
    }
    let mut found = Vec::new();
    walk(root, names, &mut found);
    for element in found {
        let _ = instance.hide(root, element);
    }
}

pub(super) fn disable_by_name(instance: &mut Instance, root: &Element, name: &str) {
    if let Some(element) = find_direct(root, name)
        && let Ok(bound) = instance.control(root, element)
    {
        bound.enabled = Some(false);
    }
}

pub(super) fn set_text_by_name(instance: &mut Instance, root: &Element, name: &str, text: String) {
    if let Some(element) = find_direct(root, name)
        && let Ok(bound) = instance.control(root, element)
    {
        bound.text = Some(text);
    }
}

pub(super) fn set_sprite_by_name(instance: &mut Instance, root: &Element, name: &str, sprite: &str) {
    if let Some(element) = find_direct(root, name)
        && let Ok(bound) = instance.control(root, element)
    {
        bound.sprite = Some(sprite.as_bytes().to_vec());
    }
}

pub(super) fn set_frame_by_name(instance: &mut Instance, root: &Element, name: &str, frame: i32) {
    if let Some(element) = find_direct(root, name)
        && let Ok(bound) = instance.control(root, element)
    {
        bound.frame = Some(frame);
    }
}

pub(super) fn row_size(template: &Element, window: &str) -> Result<[i32; 2], GameWindowError> {
    template
        .container()
        .map(|container| [container.size.size[0].value, container.size.size[1].value])
        .filter(|&[_, height]| height > 0)
        .ok_or_else(|| {
            GameWindowError::refused(format!(
                "Template '{window}' declares no height, so its rows cannot be stacked."
            ))
        })
}

pub(super) fn collect_template_assets(
    guis: &native::Guis,
    localisation: &Localisation,
    names: &[&str],
    assets: &mut Assets,
) {
    for name in names {
        if let Some(template) = guis.template(name.as_bytes()) {
            let found = native_gui::assets_in(template, &|n| guis.template(n), localisation);
            assets.sprites.extend(found.sprites);
            assets.fonts.extend(found.fonts);
            assets.textures.extend(found.textures);
        }
    }
}

pub(super) fn spell(lexical: &[LexicalTokenRow], token: u32) -> Option<String> {
    if token == 0 {
        return None;
    }
    let index = lexical.binary_search_by_key(&token, |row| row.token).ok()?;
    let bytes = c_string(&lexical[index].literal);
    std::str::from_utf8(bytes)
        .ok()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}
