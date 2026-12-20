use super::{Assets, Element, EquipmentDesignData, GameWindowError, Instance, Localisation, ResolvedLayers, VariantDefinitionRow, edit::{Edit, Menu}, find_direct, hide_by_name, loc_or};
use crate::{compose::{collect_template_assets, set_frame_by_name}, designer_menu::{Item, Menu as Window, Niches, add_icon, set_icon}, designer_preview};
use content_art::equipment_icon::{Icon, IconContent, IconHour};
use viewer_window_host::SharedInterface;
use super::edit::Picture;

pub(super) fn automatic(content: &IconContent, hour: &IconHour, variant: &VariantDefinitionRow, key: &str) -> Result<Option<Icon>, String> {
    // A single dot is the game's request for a match from the creator's equipment pool.
    let matched = VariantDefinitionRow { icon_kind: 1, icon: b".".to_vec(), ..variant.clone() };
    super::variant_icon(content, hour, &matched, key)
}

const MODELS: &str = "equipment_select_model";
const PICTURES: &str = "equipment_select_sprite";
const NICHES: &str = "niche_icon_selector";
const MODEL: &str = "equipment_designer_3d_model_entry";
const PICTURE: &str = "equipment_designer_sprite_entry";


#[derive(Default, Hash)]
pub(super) struct Gallery {
    explicit: String,
    models: Vec<String>,
    matched: Option<Icon>,
    pictures: Vec<Icon>,
    niches: Niches,
}

#[expect(clippy::too_many_arguments, reason = "resolve the current variant against the recorded content and installed interface")]
impl Gallery {
    pub(super) fn read(shared: &SharedInterface, layers: &ResolvedLayers, content: &IconContent, hour: &IconHour, variant: &VariantDefinitionRow, data: &EquipmentDesignData, assets: &mut Assets, warnings: &mut Vec<String>) -> Self {
        let mut gallery = Self::default();
        let key = &data.equipment_key;
        let edit = &data.editing.edit;
        if let Ok(roster) = designer_preview::roster(layers) {
            gallery.explicit = String::from_utf8_lossy(&variant.explicit_entity).into_owned();
            match hour.models(content, variant.creator_link, key, |name| roster.has_entity(name)) {
                Ok(names) => gallery.models = names,
                Err(why) => warnings.push(format!("Equipment models: {why}")),
            }
            if !gallery.explicit.is_empty() && roster.has_entity(&gallery.explicit) && !gallery.models.contains(&gallery.explicit) {
                gallery.models.push(gallery.explicit.clone());
            }
        }
        if edit.menu == Some(Menu::Pictures) {
            match automatic(content, hour, variant, key) {
                Ok(icon) => gallery.matched = icon,
                Err(why) => warnings.push(format!("Equipment match: {why}")),
            }
            match hour.pictures(content, variant.creator_link, key) {
                Ok(icons) => gallery.pictures = icons,
                Err(why) => warnings.push(format!("Equipment pictures: {why}")),
            }
            for icon in gallery.matched.iter().chain(&gallery.pictures) {
                add_icon(assets, icon);
            }
        }
        gallery.niches = Niches::load(shared, data.kind.window_name(), "niche_button", data.niche_frame, assets);
        if let Some(template) = match edit.menu {
            Some(Menu::Models) => Some(MODEL),
            Some(Menu::Pictures) => Some(PICTURE),
            _ => None,
        } {
            collect_template_assets(&shared.guis, &shared.localisation, &[template], assets);
        }
        gallery
    }

    pub(super) fn current<'a>(&'a self, data: &'a EquipmentDesignData) -> &'a str {
        let selected = data.editing.edit.model.as_deref().unwrap_or(&self.explicit);
        if selected.is_empty() { self.models.first().map_or("", String::as_str) } else { selected }
    }

    pub(super) fn configure(&self, root: &Element, instance: &mut Instance, data: &EquipmentDesignData) {
        if !data.kind.is_modular() { return }
        let edit = &data.editing.edit;
        for (which, panel) in [(Menu::Models, MODELS), (Menu::Pictures, PICTURES), (Menu::Niches, NICHES)] {
            if edit.menu != Some(which) {
                hide_by_name(instance, root, panel);
            }
        }
        if matches!(edit.menu, Some(Menu::Models | Menu::Pictures)) {
            for child in ["toggle_model_selector_button", "border_container", "select3d_button", "equipment_select_model/3d_view"] {
                hide_by_name(instance, root, child);
            }
        }
        if edit.menu == Some(Menu::Models) {
            let auto = edit.model.as_deref().unwrap_or(&self.explicit).is_empty();
            set_frame_by_name(instance, root, "equipment_select_model/best_match_window/best_match_button", 1 + i32::from(auto));
        }
    }

    pub(super) fn compose(&self, window: &mut Window<'_>, data: &EquipmentDesignData, loc: &Localisation) -> Result<(), GameWindowError> {
        let edit = &data.editing.edit;
        if !data.kind.is_modular() || edit.pick.is_some() || edit.roles_open { return Ok(()) }
        let open = |menu| Edit { menu, ..edit.clone() }.view();
        let resources = window.resources;
        match edit.menu {
            Some(Menu::Teams { .. }) => {}
            None => {
                for button in ["select3d_button", "toggle_model_selector_button"] {
                    window.link(button, open(Some(Menu::Models)));
                }
                window.link("icon_selection_container", open(Some(Menu::Pictures)));
                window.link("icon_selection_container/btn_equipment_icon", open(Some(Menu::Pictures)));
                if let Some(bg) = window.root.path_named("icon_selection_container/background") {
                    window.plan.view_links.insert(bg.path.clone(), open(Some(Menu::Pictures)));
                }
                if self.niches.available() {
                    window.link("niche_button", open(Some(Menu::Niches)));
                }
                if !data.version_suffix.is_empty() {
                    window.link("dynamic_version_checkbox_button", Edit { version: Some(!data.append_version), ..edit.clone() }.view());
                }
                if let Some(auto) = data.auto_upgraded {
                    window.link("auto_upgraded_checkbox_button", Edit { automatic: Some(!auto), ..edit.clone() }.view());
                }
            }
            Some(Menu::Niches) => {
                window.link("niche_button", open(None));
                self.niches.show(window, |frame| Edit { niche: Some(frame), menu: None, ..edit.clone() }.view())?;
            }
            Some(Menu::Models) => {
                window.cover(MODELS);
                window.link(&format!("{MODELS}/back_button"), open(None));
                window.link(&format!("{MODELS}/best_match_window/best_match_button"), Edit { model: Some(String::new()), ..edit.clone() }.view());
                let items: Vec<_> = self.models.iter().enumerate().map(|(index, model)| {
                    let name = model.strip_suffix("_entity").unwrap_or(model);
                    let name = name.strip_prefix(&format!("{}_", data.tag)).unwrap_or(name);
                    let base = super::loc_for_tag(loc, &data.tag, name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('_'));
                    let title = if base.contains('_') { super::resolve_display_name(data, loc) } else { base };
                    let view = Edit { model: Some(model.clone()), ..edit.clone() }.view();
                    Item { name: format!("{title} {}", index + 1), model: Some(model.clone()), action: crate::designer_menu::Action::Choose(view) }
                }).collect();
                window.grid(&format!("{MODELS}/grid_container/buttons_grid"), MODEL, &items, |_, _, _| {})?;
            }
            Some(Menu::Pictures) => {
                window.cover(PICTURES);
                window.link(&format!("{PICTURES}/back_button"), open(None));
                let icons: Vec<_> = self.matched.iter().chain(&self.pictures).collect();
                let matched = |i| i == 0 && self.matched.is_some();
                let automatic = loc_or(loc, "USE_DEFAULT_MODEL");
                let items: Vec<_> = icons.iter().copied().enumerate().map(|(i, icon)| Item {
                    model: None,
                    name: if matched(i) { automatic.clone() } else { format!("{} {}", super::resolve_display_name(data, loc), i + 1 - usize::from(self.matched.is_some())) },
                    action: crate::designer_menu::Action::Choose(Edit { picture: Some(if matched(i) { Picture::Automatic } else { Picture::Artwork(icon.clone()) }), menu: None, ..edit.clone() }.view()),
                }).collect();
                window.grid(&format!("{PICTURES}/grid_container/buttons_grid"), PICTURE, &items, |instance, entry, i| {
                    hide_by_name(instance, entry, "priority");
                    if !matched(i) {
                        hide_by_name(instance, entry, "name");
                    }
                    let icon = icons[i];
                    set_icon(instance, entry, "icon", Some(icon), resources);
                    let size = match icon {
                        Icon::Sprite(sprite) => resources.sprite(sprite.as_bytes()).map(|sprite| sprite.extent()),
                        Icon::Path(path) => match resources.texture_file(path.as_bytes()) {
                            Some(viewer_native_gui::native_gui::TextureFile::Loaded(texture)) => Some(texture.size),
                            _ => None,
                        }
                    };
                    if let (Some(size), Some(container), Some(control)) = (size, entry.container(), find_direct(entry, "icon"))
                        && let Some(icon) = control.icon()
                        && let Ok(bound) = instance.control(entry, control) {
                        bound.offset = Some([0, 1].map(|axis| (container.size.size[axis].value - size[axis]) / 2 - icon.position[axis] as i32));
                    }
                })?;
            }
        }
        Ok(())
    }
}
