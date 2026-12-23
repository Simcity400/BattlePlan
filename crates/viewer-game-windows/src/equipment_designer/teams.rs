use super::{Assets, CompanyFacts, ComposedSubWindow, EquipmentDesignData, GameWindowError, IndustrialOrganisationRow, Localisation, ResolvedContent, ResolvedMio, add_sprite, company_terms, container_holder, edit::{Edit, Menu}, find_direct, hide_by_name, layout_window, loc_or, native, set_text_by_name, spell, stat_index, tables};
use crate::{compose::{collect_template_assets, set_sprite_by_name}, designer_menu::Menu as Window, industrial_organisation};
use content_reader_key_names::equipment::Groups;
use dashboard_text::{scripted_text::ScriptedText, triggers::{Evaluator, OrganisationCondition}};
use std::{collections::BTreeMap, sync::Arc};

const LIST: &str = "industrial_organisation_list_window";
const ENTRY: &str = "industrial_organisation_list_item";
const EMPTY: &str = "industrial_organisation_empty_list_item";

#[derive(Clone, Debug, Hash)]
pub(super) struct Team {
    id: u64,
    pub display: ResolvedMio,
    initial: Vec<String>,
    size: i32,
    pub stats: Vec<(usize, i64)>,
    pub change_xp: Result<i64, String>,
}

impl Team {
    pub(crate) fn matches_recorded(&self, state: &super::VariantDesignState, lexical: &[super::LexicalTokenRow]) -> bool {
        let mut held = BTreeMap::new();
        for entry in &state.design_team_bonus {
            let Some(name) = spell(lexical, entry.index) else { return false };
            let Some(index) = stat_index(name.to_ascii_lowercase().as_bytes()) else { return false };
            *held.entry(index).or_insert(0_i64) += entry.value;
        }
        held == self.stats.iter().copied().collect()
    }
}

pub(super) fn change_xp<'a>(
    facts: &CompanyFacts<'_>,
    details: &replay_data::rows::IndustrialOrganisationDetailsRow,
    modifiers: impl Iterator<Item = &'a content_reader_script::modifiers::Modifiers>,
) -> Result<i64, String> {
    const KEY: &str = "military_industrial_organization_design_team_change_cost";
    let rules = super::defines::for_layers(facts.layers).map_err(|why| why.to_string())?;
    if rules.int32("NIndustrialOrganisation", "DESIGN_TEAM_CHANGE_XP_COST").map_err(|why| why.to_string())? == 0 {
        return Ok(0);
    }
    let definitions = facts.frame.complete::<tables::ModifierDefinitions>().map_err(|why| why.to_string())?;
    let index = definitions.iter().find(|row| super::spells(facts.lexical, row.token, KEY))
        .ok_or_else(|| format!("Missing organisation modifier {KEY}"))?.index;
    let local = modifiers.map(|group| {
        dashboard_text::organisation_quote::organisation_modifier_value(facts.frame, group, KEY, index)
    }).sum::<Result<i64, String>>()?;
    let country = super::country_modifier(facts.frame, facts.lexical, details.country, KEY, false)?;
    let raw = i64::from(details.state.design_team_change_cost) * (100_000 + country + local);
    Ok((raw + raw.signum() * 50_000) / 100_000 * 100_000)
}

pub(super) fn selected(data: &EquipmentDesignData, id: u64) -> Result<&Team, String> {
    data.teams.iter().flatten().find(|team| team.id == id)
        .ok_or_else(|| format!("MIO {id} is unavailable for this equipment at the recorded hour"))
}

pub(super) fn choices(facts: &CompanyFacts<'_>, owner: u32, tag: &str, content: &Arc<ResolvedContent>, language: &str, warnings: &mut Vec<String>) -> Vec<Team> {
    let mut choices = Vec::new();
    let mut read = || -> Result<(), String> {
        let CompanyFacts { frame, layers, database, lexical, equipment_key } = *facts;
        let rows = frame.complete::<tables::IndustrialOrganisations>().map_err(|why| why.to_string())?;
        let details = frame.complete::<tables::IndustrialOrganisationDetails>().map_err(|why| why.to_string())?;
        let catalog = industrial_organisation::trait_catalog(layers)?;
        let scripted = industrial_organisation::cached_scripted_content(layers, content, language)?;
        let loc = Localisation::default();
        let text = ScriptedText::new(frame, &loc, &scripted, 0);
        let evaluator = Evaluator::new(text.trigger_world()?, None);
        let groups = Groups::load(layers).map_err(|why| why.to_string())?;
        let at = database.get(equipment_key).ok_or_else(|| format!("Unknown equipment {equipment_key}"))?;
        let candidate = |row: &IndustrialOrganisationRow| -> Result<Option<Team>, String> {
            let id = row.organisation;
            let token = spell(lexical, row.token).ok_or_else(|| format!("MIO {id} has no recorded token"))?;
            let tree = catalog.tree(&token)?.ok_or_else(|| format!("Unknown MIO {token}"))?;
            if !database.group_admits(&groups.expand(tree.equipment_types)?, at) {
                return Ok(None);
            }
            let tests = [(OrganisationCondition::Visible, tree.visible), (OrganisationCondition::Available, tree.available)];
            if !evaluator.organisation_conditions(id, &tests).map_err(String::from)? {
                return Ok(None);
            }
            let state = details.iter().find(|detail| detail.organisation == id).ok_or_else(|| format!("Missing traits of {token}"))?;
            let current = company_terms(facts, id, |_, _, _| Ok(true))?;
            let stats = current.bonuses.iter().map(|(key, &value)| {
                stat_index(key.as_bytes()).map(|index| (index, value)).ok_or_else(|| format!("Unknown MIO equipment bonus {key}"))
            }).collect::<Result<_, _>>()?;
            let initial = tree.initial.map(|initial| initial.name_candidates(&token, &initial.token, Some(tag))).unwrap_or_default();
            let display = super::mio_display(row, lexical, i32::try_from(state.unlocked.len()).ok());
            Ok(Some(Team { id, display, initial, size: state.state.size, stats, change_xp: current.change_xp }))
        };
        let mut own: Vec<_> = rows.iter().filter(|row| row.country == owner).collect();
        own.sort_by_key(|row| row.ordinal);
        for row in own {
            match candidate(row) {
                Ok(Some(team)) => choices.push(team),
                Ok(None) => {}
                Err(why) => warnings.push(format!("MIO {}: {why}", row.organisation)),
            }
        }
        Ok(())
    };
    if let Err(why) = read() {
        warnings.push(format!("Design teams: {why}"));
    }
    choices
}

pub(super) fn assets(guis: &native::Guis, loc: &Localisation, data: &EquipmentDesignData, assets: &mut Assets) {
    collect_template_assets(guis, loc, &[LIST, ENTRY, EMPTY], assets);
    for team in data.teams.iter().flatten() {
        if let Some(icon) = &team.display.sprite {
            add_sprite(assets, icon);
        }
    }
}

fn upgrade_path(data: &EquipmentDesignData) -> &'static str {
    if data.kind.is_modular() { "upgrade_assigned_industrial_org" } else { "change_design_team/upgrade_assigned_industrial_org" }
}

pub(super) fn configure_upgrade(
    root: &native::Element,
    instance: &mut super::Instance,
    data: &EquipmentDesignData,
    loc: &Localisation,
    tips: &mut BTreeMap<String, super::GameWindowTooltip>,
) {
    let path = upgrade_path(data);
    let Some(button) = find_direct(root, path) else { return };
    if data.teams.is_none() || !matches!(data.mio, super::RecordedMio::Resolved(_)) {
        hide_by_name(instance, root, path);
        return;
    }
    let body = match &data.team_upgrade {
        Ok(Some(_)) => Some("INDUSTRIAL_ORG_TOOLTIP_UPGRADE_ALREADY_ASSIGNED_MIO"),
        Ok(None) => Some("INDUSTRIAL_ORG_TOOLTIP_NO_UPGRADE_ALREADY_ASSIGNED_MIO"),
        Err(_) => None,
    };
    if !matches!(data.team_upgrade, Ok(Some(_))) {
        super::disable_by_name(instance, root, path);
    }
    tips.insert(button.path.clone(), super::GameWindowTooltip {
        title: loc_or(loc, "INDUSTRIAL_ORG_TOOLTIP_UPGRADE_ALREADY_ASSIGNED_MIO_HEADER"),
        body: body.map(|key| loc_or(loc, key)), detail: None, missing: data.team_upgrade.as_ref().err().cloned().into_iter().collect(),
    });
}

pub(super) fn show(window: &mut Window<'_>, data: &EquipmentDesignData, loc: &Localisation) -> Result<bool, GameWindowError> {
    let Some(teams) = &data.teams else { return Ok(false) };
    let edit = &data.editing.edit;
    let sorted = |sort| Edit { menu: Some(Menu::Teams { sort }), ..edit.clone() }.view();
    let Some(Menu::Teams { sort }) = edit.menu else {
        if edit.menu.is_none() && edit.pick.is_none() && !edit.roles_open {
            let path = if data.kind.is_modular() { "design_team_button" } else { "change_design_team/open_roster" };
            window.link(path, sorted(None));
            if let Ok(Some(id)) = data.team_upgrade {
                window.link(upgrade_path(data), Edit { team: Some(id), ..edit.clone() }.view());
            }
        }
        return Ok(false);
    };
    let get = |key: &str| window.guis.template(key.as_bytes()).ok_or_else(|| GameWindowError::refused(format!("Missing MIO window {key}")));
    let root = get(LIST)?;
    let entry = get(ENTRY)?;
    let empty = get(EMPTY)?;
    let mut panel = container_holder(window.layout, &window.root.path).ok_or_else(|| GameWindowError::failed("No equipment designer surface"))?;
    let size = |element: &native::Element| element.container().map(|container| container.size.size.map(|axis| axis.value))
        .ok_or_else(|| GameWindowError::refused(format!("Missing MIO container {}", element.path)));
    let [w, h] = size(root)?;
    let h = h.min(panel.content[1]);
    let viewport = [w, h];
    let form = layout_window(root, window.resources, viewport, |instance| {
        let _ = instance.set_size(root, root, viewport, window.resources);
        for path in ["filter_options", "sorting_options/sort_cost", "sorting_options/sort_capacity", "organisations/organisation_list"] {
            hide_by_name(instance, root, path);
        }
    })?;
    let offset = [(panel.content[0] - w) / 2, (panel.content[1] - h) / 2];
    panel.before = window.layout.parts.len();
    panel.origin = offset.map(|axis| axis as f32);
    panel.logical = offset;
    let mut views = BTreeMap::new();
    let actions = [
        ("close_button", Edit { menu: None, ..edit.clone() }.view()),
        ("sorting_options/sort_name", sorted(Some(false))),
        ("sorting_options/sort_size", sorted(Some(true))),
    ];
    for (path, action) in actions {
        if let Some(button) = find_direct(root, path) {
            views.insert(button.path.clone(), action);
        }
    }
    window.plan.covers.push((panel.before, [0.0, 0.0, panel.content[0] as f32, panel.content[1] as f32]));
    window.plan.sub_windows.push(ComposedSubWindow {
        views, labels: BTreeMap::new(), before_part: panel.before, parts: panel.place([0, 0], &form),
        regions: panel.place_regions([0, 0], &form.regions), diagnostics: form.diagnostics, root_window: LIST.to_owned(),
        path_prefix: "teams/".to_owned(), close_paths: Vec::new(), tooltip_overrides: BTreeMap::new(),
    });
    let Some(list) = find_direct(root, "organisations/organisation_list") else { return Ok(true) };
    let native::Fields::ListBox(fields) = &list.fields else { return Ok(true) };
    let Some(top) = find_direct(root, "organisations").and_then(native::Element::container) else { return Ok(true) };
    let [x, y] = [top.position.x.value + fields.position[0], top.position.y.value + fields.position[1]];
    let [width, height] = size(entry)?;
    let page = ((h - y) / height.max(1)).max(1) as usize;
    let area = [panel.origin[0] + x as f32, panel.origin[1] + y as f32, width as f32, height as f32 * page as f32];
    let start = window.plan.scroll_steps(&list.path, area, (teams.len() + 1).saturating_sub(page), page);
    let mut rows: Vec<_> = teams.iter().collect();
    match sort {
        Some(true) => rows.sort_by_key(|team| std::cmp::Reverse(team.size)),
        Some(false) => rows.sort_by_cached_key(|team| loc_or(loc, &team.display.name)),
        None => {}
    }
    for (slot, team) in std::iter::once(None).chain(rows.into_iter().map(Some)).skip(start).take(page).enumerate() {
        let (template, item, id, name) = match team {
            Some(team) => (ENTRY, entry, team.id, loc_or(loc, &team.display.name)),
            None => (EMPTY, empty, 0, loc_or(loc, "INDUSTRIAL_ORG_EMPTY_GENERIC").replace('§', &super::COLOR.to_string())),
        };
        let row = layout_window(item, window.resources, viewport, |instance| {
            let Some(team) = team else {
                set_text_by_name(instance, item, "empty_text", name.clone());
                return;
            };
            for path in ["assign_cost", "ai_value", "equipment_icons_window", "details_button_glow", "task_capacity_container", "size_icon_window/has_policy_icon"] {
                hide_by_name(instance, item, path);
            }
            set_text_by_name(instance, item, "name", name.clone());
            set_text_by_name(instance, item, "size_icon_window/size", team.size.to_string());
            let initial = team.initial.iter().find_map(|key| loc.get(key)).unwrap_or_default();
            set_text_by_name(instance, item, "initial_trait", format!("{}Y{initial}{}!", super::COLOR, super::COLOR));
            let icon = team.display.sprite.as_ref().filter(|icon| window.resources.sprite(icon.as_bytes()).is_some());
            set_sprite_by_name(instance, item, "icon", icon.map_or("GFX_idea_unknown", String::as_str));
        })?;
        let mut labels = BTreeMap::new();
        let mut views = BTreeMap::new();
        if let Some(button) = find_direct(item, "background_button") {
            labels.insert(button.path.clone(), name);
            views.insert(button.path.clone(), Edit { team: Some(id), menu: None, ..edit.clone() }.view());
        }
        if let Some(button) = find_direct(item, "details_button") {
            views.insert(button.path.clone(), format!("{}{id}", viewer_window_host::facts::OPEN_ORGANISATION));
        }
        let place = [x, y + slot as i32 * height];
        window.plan.sub_windows.push(ComposedSubWindow {
            views, labels, before_part: panel.before, parts: panel.place(place, &row),
            regions: panel.place_regions(place, &row.regions), diagnostics: row.diagnostics, root_window: template.to_owned(),
            path_prefix: format!("teams/{id}/"), close_paths: Vec::new(), tooltip_overrides: BTreeMap::new(),
        });
    }
    Ok(true)
}
