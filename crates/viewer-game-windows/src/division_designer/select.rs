use super::{Art, DecodedFrame, Edit, Element, GameWindowError, Instance, Localisation, Menu, Recorded, Template, country_tag, display_name, hide_by_name, loc_or, read_template, set_sprite_by_name, tables, template_sprite};
use crate::designer_menu::Action::Choose;
use crate::designer_menu::{Item, Menu as Window};
use content_reader_parser::parser;
use dashboard_text::{scripted_text::ScriptedText, triggers::Evaluator};
use viewer_native_gui::native_gui::Assets;
use viewer_window_host::SharedInterface;

const SYMBOLS: &str = "div_templ_custom_icon_view";
const SYMBOL: &str = "div_templ_custom_icon_button";
const GROUP: &str = "designer_div_name_group_entry";
const TEMPLATE: &str = "designer_division_entry";
const MODELS: &str = "div_template_select_model";
const MODEL: &str = "div_template_3d_model_entry";

#[derive(Default)]
pub(super) struct Choices {
    pub niches: crate::designer_menu::Niches,
    pub active: Option<Menu>,
    entries: Vec<Item>,
    sprites: Vec<String>,
    warnings: Vec<String>,
    categories: Vec<Item>,
    category_label: String,
}

fn groups(art: &Art, frame: &DecodedFrame, owner: u32, loc: &Localisation, edit: &Edit, choices: &mut Choices) -> Result<(), String> {
    let tag = country_tag(frame, owner);
    let scripted = crate::industrial_organisation::cached_scripted_content(&art.layers, &art.content, &art.language)?;
    let text = ScriptedText::new(frame, loc, &scripted, 0);
    let world = text.trigger_world()?;
    let evaluator = Evaluator::new(world, None);
    let links = frame.complete::<tables::CountryLinks>().map_err(|why| why.to_string())?;
    let country = dashboard_text::metadata::link_slot(links, owner).ok_or_else(|| format!("Unknown country {owner}"))?;
    let scope = evaluator.fresh_country_scope(Some(country), None).map_err(|why| why.to_string())?;
    let mut add = |id: &str, name: String| {
        let next = Edit { names: Some(id.to_owned()), ..edit.closed() };
        choices.entries.push(Item { name, action: Choose(next.view()), model: None });
    };
    add("", loc.get("NONE").unwrap_or("None").to_owned());
    let assigned: std::collections::BTreeSet<_> = frame.complete::<tables::DivisionTemplateIcons>().unwrap_or_default().iter()
        .filter(|icon| icon.country as u32 == owner)
        .filter_map(|icon| match &icon.settings {
            Recorded::Value(Some(settings)) if settings.obsolete == 0 => settings.names_group.as_deref(),
            _ => None,
        })
        .map(<[u8]>::to_ascii_lowercase)
        .collect();
    let mut seen = std::collections::BTreeSet::new();
    for file in art.layers.directory_files("common/units/names_divisions", ".txt").map_err(|why| why.to_string())? {
        let bytes = file.read(&art.layers).map_err(|why| why.to_string())?;
        let doc = match parser::parse(&bytes) {
            Ok(doc) => doc,
            Err(why) => {
                choices.warnings.push(format!("Name group file {}: {why}", file.text()));
                continue;
            }
        };
        for group in &doc.items {
            let (Ok(id), Some(fields)) = (group.key_str(), group.value.items()) else { continue };
            if assigned.contains(&id.as_bytes().to_ascii_lowercase()) {
                continue;
            }
            let field = |key: &str| fields.iter().find(|field| field.keyword_is(key)).map(|field| &field.value);
            if let Some(tags) = field("for_countries").and_then(parser::Value::items)
                && !tags.is_empty() && !tags.iter().any(|item| item.value.read_string().is_some_and(|value| value.eq_ignore_ascii_case(tag.as_bytes()))) {
                continue;
            }
            if let Some(trigger) = field("can_use").and_then(parser::Value::items) {
                match evaluator.evaluate(trigger, scope).decided() {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(why) => {
                        choices.warnings.push(format!("Name group {id}: {why}"));
                        continue;
                    }
                }
            }
            if let Some(name) = field("name").and_then(parser::Value::read_string).and_then(|name| std::str::from_utf8(name).ok())
                && seen.insert(id.to_ascii_lowercase()) {
                add(id, loc_or(loc, name));
            }
        }
    }
    Ok(())
}

pub(super) struct Source<'a> {
    pub shared: &'a SharedInterface,
    pub art: &'a Art,
    pub frame: &'a DecodedFrame,
    pub raw: &'a super::Raw,
    pub template: &'a Template,
    pub layout: Option<&'a super::TemplateLayout>,
}

impl Source<'_> {
    fn models(&self, edit: &Edit, choices: &mut Choices) -> Result<(), String> {
        let db = super::EquipmentDatabase::shared(&self.art.layers, content_reader_defines::defines::read).map_err(|why| why.to_string())?;
        let sheets = self.art.layers.derived::<super::CachedResult<super::SubUnitSheets>>()
            .get_or_init(|| super::SubUnitSheets::load(&self.art.layers)).map_err(|why| why.to_string())?;
        let loc = &self.shared.localisation;
        let rows = super::rows(self.frame)?;
        let layout = self.layout.ok_or(super::NOT_READ)?;
        let excluded = edit.excluded.as_ref().unwrap_or(&self.raw.excluded);
        let variants: Vec<_> = rows.rosters.iter().filter(|row| row.country == self.raw.owner && row.roster_kind != 2)
            .filter_map(|entry| rows.variants.binary_search_by_key(&entry.variant, |row| row.id).ok().map(|at| &rows.variants[at]))
            .filter(|variant| !excluded.contains(&variant.id))
            .collect();

        // CollectCompatibleEquipmentVariants groups by the battalion's category.
        // An equipment type can carry several extra tags (e.g. support gear).
        let priority = sheets.subunit(&self.template.unit).map_or(0, |unit| unit.category);
        let mut categories = std::collections::BTreeMap::new();
        for unit in super::template_stats::grouped(layout) {
            let key = super::spell(rows.lexical, unit.token).ok_or_else(|| format!("Unknown sub-unit token {}", unit.token))?;
            let sheet = sheets.subunit(&key).ok_or_else(|| format!("Unknown sub-unit {key}"))?;
            for (archetype, amount) in super::template_stats::needs(&rows, self.raw.scope, &[unit])? {
                if amount <= 0 || !variants.iter().any(|variant| variant.archetype_token == archetype) {
                    continue;
                }
                let mut remaining = sheet.category as u32;
                while remaining != 0 {
                    let mask = u64::from(remaining & remaining.wrapping_neg());
                    remaining &= remaining - 1;
                    let (rank, required) = categories.entry(mask).or_insert((sheet.model_priority, std::collections::BTreeSet::new()));
                    *rank = (*rank).max(sheet.model_priority);
                    required.insert(archetype);
                }
            }
        }
        let category = self.template.model_category.filter(|mask| categories.contains_key(mask));
        let mut ordered: Vec<_> = categories.keys().copied().collect();
        ordered.sort_by_key(|mask| (priority & mask == 0, std::cmp::Reverse(categories[mask].0)));
        for &mask in &ordered {
            let names = content_reader_script::equipment_stats::category_names(mask).map_err(|_| format!("Unknown equipment category {mask}"))?;
            let key = names.iter().find(|key| content_reader_script::equipment_stats::category_mask(key).ok().flatten() == Some(mask))
                .ok_or_else(|| format!("Unknown equipment category {mask}"))?;
            let name = loc_or(loc, &format!("EQUIPMENT_{}", key.to_ascii_uppercase()));
            if category == Some(mask) {
                choices.category_label = name.clone();
            } else if category.is_none() && choices.categories.is_empty() {
                choices.category_label = loc.get("EQUIPMENT_CATEGORIES_AUTO").unwrap_or("Auto ($EQUIPMENT_CATEGORY$)")
                    .replace("$EQUIPMENT_CATEGORY$", &name).replace('§', &super::COLOR.to_string());
            }
            let next = Edit { model_category: Some(mask), model: Some(String::new()), menu: Some(Menu::Models { expanded: false }), ..edit.clone() };
            choices.categories.push(Item { name, action: Choose(next.view()), model: None });
        }
        let Some(selected) = category.or_else(|| ordered.first().copied()) else { return Ok(()) };
        let Some((_, required)) = categories.get(&selected) else { return Ok(()) };
        let content = self.shared.icon_content(&self.art.layers, &db, || dashboard_effects::read_scripted_content(self.art.content.clone(), self.art.language.clone()))?;
        let hour = content_art::equipment_icon::IconHour::read(self.frame, &content).map_err(|why| why.to_string())?;
        let roster = super::preview::roster(&self.art.layers).map_err(|why| why.to_string())?;
        let mut seen = std::collections::BTreeSet::new();
        for variant in variants.into_iter().filter(|v| required.contains(&v.archetype_token)) {
            let Some(key) = super::spell(rows.lexical, variant.equipment_token) else { continue };
            let models = hour.models(&content, variant.creator_link, &key, |model| roster.has_entity(model))?;
            let explicit = String::from_utf8_lossy(&variant.explicit_entity);
            let title = String::from_utf8_lossy(&variant.display_name);
            let name = loc_or(loc, if title.is_empty() { &key } else { &title });
            let candidates = std::iter::once(explicit.into_owned()).chain(models);
            let available: Vec<_> = candidates.filter(|model| !model.is_empty() && roster.has_entity(model) && seen.insert(model.clone())).collect();
            for (index, model) in available.iter().enumerate() {
                let next = Edit { model: Some(model.clone()), ..edit.clone() };
                let name = if available.len() == 1 { name.clone() } else { format!("{name} {}", index + 1) };
                choices.entries.push(Item { name, action: Choose(next.view()), model: Some(model.clone()) });
            }
        }
        Ok(())
    }
}

impl Source<'_> {
    pub(super) fn prepare(&self, edit: &Edit, armor: bool, assets: &mut Assets) -> Choices {
        let (shared, frame, art, owner) = (self.shared, self.frame, self.art, self.raw.owner);
        let mut out = Choices { active: edit.menu.clone(), ..Choices::default() };
        if armor && !self.template.hq {
            out.niches = crate::designer_menu::Niches::load(shared, super::WINDOW, "non_hq_view/niche_button", self.template.niche, assets);
        }
        let loc = &shared.localisation;
        let mut add = |sprite: String, item: Item| {
            if !sprite.is_empty() {
                assets.sprites.insert(sprite.as_bytes().to_vec());
            }
            out.sprites.push(sprite);
            out.entries.push(item);
        };
        let entry = match edit.menu {
            Some(Menu::Symbols) => {
                let mut ids = Vec::new();
                shared.registry.for_each_visible_sprite_summary(|name, _| {
                    if let Ok(name) = std::str::from_utf8(name)
                        && let Some(id) = name.strip_prefix("GFX_div_templ_").and_then(|s| s.strip_suffix("_large"))
                        && let Ok(index) = id.parse::<u16>() {
                        ids.push(index);
                    }
                });
                ids.sort_unstable();
                for id in ids {
                    let next = Edit { icon: Some(i32::from(id)), ..edit.closed() };
                    add(dataset::art::template_sprite(id), Item { name: format!("Symbol {id}"), action: Choose(next.view()), model: None });
                }
                SYMBOL
            }
            Some(Menu::Names) => {
                if let Err(why) = groups(art, frame, owner, loc, edit, &mut out) {
                    out.warnings.push(format!("Division name groups: {why}"));
                }
                GROUP
            }
            Some(Menu::Templates) => {
                let mut rows = Vec::new();
                if let Ok(icons) = frame.complete::<tables::DivisionTemplateIcons>() {
                    for icon in icons {
                        let Recorded::Value(Some(settings)) = &icon.settings else { continue };
                        if settings.obsolete != 0 || settings.fake_intel != 0 || settings.is_army_hq != 0 {
                            continue;
                        }
                        rows.push((settings.roster_ordinal, icon.template));
                    }
                }
                rows.sort_unstable();
                let available = frame.complete::<tables::DivisionTemplates>().unwrap_or_default();
                for (_, id) in rows {
                    let Ok(at) = available.binary_search_by_key(&id, |row| row.template) else { continue };
                    if available[at].owner != owner { continue }
                    let Ok((template, _)) = read_template(frame, id) else { continue };
                    let sprite = template_sprite(&template, &|sprite| shared.registry.sprite(sprite.as_bytes()).is_some());
                    let view = format!("{}{id}", viewer_window_host::facts::OPEN_TEMPLATE);
                    add(sprite, Item { name: display_name(&template, loc), action: Choose(view), model: None });
                }
                TEMPLATE
            }
            Some(Menu::Models { .. }) => {
                if let Err(why) = self.models(edit, &mut out) {
                    out.warnings.push(format!("Division models: {why}"));
                }
                super::collect_template_assets(&shared.guis, loc, &[GROUP], assets);
                MODEL
            }
            _ => return out,
        };
        super::collect_template_assets(&shared.guis, loc, &[entry], assets);
        out
    }
}

impl Choices {

    pub(super) fn configure(&self, instance: &mut Instance, root: &Element, template: &Template, draft: bool) {
        if self.active != Some(Menu::Niches) {
            hide_by_name(instance, root, "niche_icon_selector");
        }
        if self.active != Some(Menu::Symbols) {
            hide_by_name(instance, root, SYMBOLS);
        }
        if let Some(Menu::Models { .. }) = self.active {
            for child in ["3d_view", "equipment_categories/expanded_window"] {
                hide_by_name(instance, root, &format!("{MODELS}/{child}"));
            }
            if template.model_category.is_none() {
                hide_by_name(instance, root, &format!("{MODELS}/reset_equipment_categories_filter_button"));
            }
            if self.entries.is_empty() {
                hide_by_name(instance, root, &format!("{MODELS}/best_match_window"));
            }
            super::set_text_by_name(instance, root, &format!("{MODELS}/equipment_categories/name"), self.category_label.clone());
            super::set_frame_by_name(instance, root, &format!("{MODELS}/best_match_window/best_match_button"), 1 + i32::from(template.model.as_deref() == Some("")));
        } else {
            hide_by_name(instance, root, MODELS);
        }
        if template.hq || draft {
            super::disable_by_name(instance, root, "non_hq_view/divisions/expand_button");
        }
    }

    pub(super) fn show(&self, menu: &mut Window<'_>, edit: &Edit, view: &str, draft: bool) -> Result<(), GameWindowError> {
        menu.plan.warnings.extend(self.warnings.iter().cloned());
        let open = |which: Menu| Edit { menu: Some(which), ..edit.closed() }.view();
        let templates = format!("{view}/divisions");
        let names = "division_names";
        if edit.open.is_none() && edit.menu.is_none() {
            if self.niches.available() {
                menu.link("non_hq_view/niche_button", open(Menu::Niches));
            }
            menu.link(&format!("{view}/div_templ_symbol_button"), open(Menu::Symbols));
            menu.link("toggle_model_selector_button", open(Menu::Models { expanded: false }));
        }
        if edit.open.is_none() && matches!(edit.menu, None | Some(Menu::Names | Menu::Templates)) {
            if !draft {
                menu.link(&format!("{templates}/expand_button"), if self.active == Some(Menu::Templates) { edit.closed().view() } else { open(Menu::Templates) });
            }
            menu.link(&format!("{names}/expand_button"), if self.active == Some(Menu::Names) { edit.closed().view() } else { open(Menu::Names) });
        }
        match &self.active {
            Some(Menu::Niches) => {
                menu.link("non_hq_view/niche_button", edit.closed().view());
                self.niches.show(menu, |frame| Edit { niche: Some(frame), ..edit.closed() }.view())
            }
            Some(Menu::Symbols) => {
                menu.cover(SYMBOLS);
                menu.link(&format!("{SYMBOLS}/back"), edit.closed().view());
                menu.link(&format!("{SYMBOLS}/default"), Edit { icon: Some(-1), ..edit.closed() }.view());
                menu.grid(&format!("{SYMBOLS}/symbols_grid"), SYMBOL, &self.entries, |instance, entry, i| set_sprite_by_name(instance, entry, "btn", &self.sprites[i]))
            }
            Some(Menu::Names) => menu.dropdown(names, "names_grid", GROUP, &self.entries, |_, _, _| {}),
            Some(Menu::Templates) => menu.dropdown(&templates, "divisions_grid", TEMPLATE, &self.entries, |instance, entry, i| set_sprite_by_name(instance, entry, "division", &self.sprites[i])),
            Some(Menu::Models { expanded }) => {
                menu.cover(MODELS);
                let categories = format!("{MODELS}/equipment_categories");
                let toggle = open(Menu::Models { expanded: !expanded });
                menu.link(&format!("{categories}/expand_button"), toggle.clone());
                let reset = Edit { model_category: Some(0), model: Some(String::new()), menu: Some(Menu::Models { expanded: false }), ..edit.clone() };
                menu.link(&format!("{MODELS}/reset_equipment_categories_filter_button"), reset.view());
                menu.link(&format!("{MODELS}/back_button"), edit.closed().view());
                menu.link(&format!("{MODELS}/best_match_window/best_match_button"), Edit { model: Some(String::new()), ..edit.clone() }.view());
                if *expanded {
                    menu.plan.back_view = Some(toggle);
                    menu.dropdown(&categories, "equipment_categories_grid", GROUP, &self.categories, |_, _, _| {})
                } else {
                    menu.grid(&format!("{MODELS}/grid_container/buttons_grid"), MODEL, &self.entries, |_, _, _| {})
                }
            }
            _ => Ok(()),
        }
    }
}
