use super::{
    ComposedPlan, ComposedSubWindow, DEFAULT_VIEWPORT, Edit, Editing, Element, GameWindowError, Instance,
    Layout, Localisation, Menu, Raw, Resources, country_name, disable_by_name, find_direct, hide_by_name,
    layout_window, loc_or, missing_window_refusal, native, native_gui, set_frame_by_name, set_text_by_name,
    short_name,
};
use std::collections::BTreeMap;
use content_art::equipment_icon::{Icon, IconHour, variant_icon};
use content_reader_layers::ResolvedLayers;

const PANEL: &str = "division_equipment_view";
const LIST: &str = "division_equipment_view/equipment_variants";
pub(super) const ENTRIES: [&str; 3] = ["division_equipment_archetype_entry", "division_equipment_type_entry", "division_equipment_entry"];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Panel {
    Unavailable,
    Closed,
    Open { allowances: [bool; 2], lines: Vec<Line> },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Line {
    Archetype(String),
    Equipment { key: String, allowed: usize, total: usize, expand: String, toggle: String },
    Variant { id: u64, key: String, name: String, suffix: String, allowed: bool, toggle: String, forbid: String },
}

fn toggle(edit: &Edit, editing: &Editing<'_>, ids: &[u64], enable: bool) -> String {
    let mut excluded = editing.excluded.to_vec();
    excluded.retain(|id| !ids.contains(id));
    if !enable {
        excluded.extend(ids);
    }
    let excluded = (excluded != editing.raw.excluded).then_some(excluded);
    Edit { excluded, ..edit.clone() }.view()
}

impl Panel {
    pub(super) fn new(edit: &Edit, raw: &Raw, editing: Option<&Editing<'_>>, layers: &ResolvedLayers) -> Self {
        let (Some([new, foreign]), Some(editing)) = (raw.allowances, editing) else { return Self::Unavailable };
        let Some(Menu::Equipment(expanded)) = &edit.menu else { return Self::Closed };
        let rows = editing.framed.rows();
        let mut lines = Vec::new();
        let mut by_type = BTreeMap::new();
        for entry in rows.rosters.iter().filter(|r| r.country == raw.owner && r.roster_kind != 2) {
            let Ok(at) = rows.variants.binary_search_by_key(&entry.variant, |row| row.id) else { continue };
            let variant = &rows.variants[at];
            let list = by_type.entry((variant.archetype_token, variant.equipment_token)).or_insert_with(Vec::new);
            if !list.iter().any(|row: &&replay_data::rows::VariantDefinitionRow| row.id == variant.id) {
                list.push(variant);
            }
        }
        let units = super::template_stats::grouped(&editing.layout(edit));
        let Ok(needs) = super::template_stats::needs(rows, raw.scope, &units) else { return Self::Unavailable };
        let db = super::EquipmentDatabase::shared(layers, content_reader_defines::defines::read).ok();
        for (token, amount) in needs {
            if amount <= 0 {
                continue;
            }
            let Ok(key) = editing.framed.literal(token) else { continue };
            lines.push(Line::Archetype(key));
            let mut types: Vec<_> = by_type.range((token, 0)..=(token, u32::MAX)).filter_map(|(&(_, kind), variants)| {
                let key = editing.framed.literal(kind).ok()?;
                let depth = db.as_ref().and_then(|db| db.named(&key)).map(|eq| eq.depth);
                Some((depth, kind, key, variants))
            }).collect();
            types.sort_by_key(|(depth, ..)| std::cmp::Reverse(*depth));
            for (_, kind, key, variants) in types {
                let ids: Vec<_> = variants.iter().map(|v| v.id).collect();
                let allowed = ids.iter().filter(|id| !editing.excluded.contains(id)).count();
                let mut next = expanded.clone();
                let show = next.contains(&kind);
                if show {
                    next.retain(|&id| id != kind);
                } else {
                    next.push(kind);
                }
                lines.push(Line::Equipment {
                    key: key.clone(),
                    allowed,
                    total: ids.len(),
                    expand: Edit { menu: Some(Menu::Equipment(next)), ..edit.clone() }.view(),
                    toggle: toggle(edit, editing, &ids, allowed < ids.len()),
                });
                if show {
                    for variant in variants {
                        let allowed = !editing.excluded.contains(&variant.id);
                        let suffix = if variant.append_variant_name != 0 { String::from_utf8_lossy(&variant.variant_name).into_owned() } else { String::new() };
                        lines.push(Line::Variant {
                            id: variant.id,
                            key: key.clone(),
                            name: String::from_utf8_lossy(&variant.display_name).into_owned(),
                            suffix,
                            allowed,
                            toggle: toggle(edit, editing, &[variant.id], !allowed),
                            forbid: toggle(edit, editing, &ids, false),
                        });
                    }
                }
            }
        }
        Self::Open { allowances: [edit.allow_new.unwrap_or(new), edit.allow_foreign.unwrap_or(foreign)], lines }
    }

    pub(super) fn open(&self) -> bool {
        matches!(self, Self::Open { .. })
    }

    pub(super) fn icons(&self, frame: &super::DecodedFrame, art: &super::Art, shared: &viewer_window_host::SharedInterface, assets: &mut super::Assets) -> BTreeMap<u64, Icon> {
        let Self::Open { lines, .. } = self else { return BTreeMap::new() };
        if !lines.iter().any(|line| matches!(line, Line::Variant { .. })) { return BTreeMap::new() }
        let Ok(db) = super::EquipmentDatabase::shared(&art.layers, content_reader_defines::defines::read) else { return BTreeMap::new() };
        let Ok(content) = shared.icon_content(&art.layers, &db, || dashboard_effects::read_scripted_content(art.content.clone(), art.language.clone())) else { return BTreeMap::new() };
        let Ok(hour) = IconHour::read(frame, &content) else { return BTreeMap::new() };
        let Ok(rows) = frame.complete::<super::tables::VariantDefinitions>() else { return BTreeMap::new() };
        lines.iter().filter_map(|line| {
            let Line::Variant { id, key, .. } = line else { return None };
            let at = rows.binary_search_by_key(id, |row| row.id).ok()?;
            let icon = variant_icon(&content, &hour, &rows[at], key).ok()??;
            crate::designer_menu::add_icon(assets, &icon);
            Some((*id, icon))
        }).collect()
    }

    pub(super) fn configure(&self, instance: &mut Instance, root: &Element, view: &str) {
        if let Self::Open { allowances, .. } = self {
            for (name, allowed) in ["is_allowed_button", "foreign_equipment_allowed_button"].into_iter().zip(allowances) {
                set_frame_by_name(instance, root, &format!("{PANEL}/{name}"), 1 + i32::from(*allowed));
            }
        } else {
            hide_by_name(instance, root, PANEL);
            if *self == Self::Unavailable {
                disable_by_name(instance, root, &format!("{view}/division_equipment_btn"));
            }
        }
    }

    #[expect(clippy::too_many_arguments, reason = "the division window and its installed equipment row templates")]
    pub(super) fn compose(&self, plan: &mut ComposedPlan, layout: &Layout, root: &Element, guis: &native::Guis, resources: &dyn Resources, loc: &Localisation, edit: &Edit, tag: &str, view: &str, icons: &BTreeMap<u64, Icon>) -> Result<(), GameWindowError> {
        let mut link = |path: &str, next: Edit| {
            if let Some(button) = find_direct(root, path) {
                plan.view_links.insert(button.path.clone(), next.view());
            }
        };
        let Self::Open { allowances: [new, foreign], lines } = self else {
            if *self == Self::Closed && edit.menu.is_none() && edit.open.is_none() {
                link(&format!("{view}/division_equipment_btn"), Edit { menu: Some(Menu::Equipment(Vec::new())), ..edit.clone() });
            }
            return Ok(());
        };
        link(&format!("{PANEL}/close_button"), edit.closed());
        link(&format!("{PANEL}/is_allowed_button"), Edit { allow_new: Some(!new), ..edit.clone() });
        link(&format!("{PANEL}/foreign_equipment_allowed_button"), Edit { allow_foreign: Some(!foreign), ..edit.clone() });
        if let Some(panel) = find_direct(root, PANEL) {
            plan.cover(layout, &panel.path);
        }
        let Some(grid) = find_direct(root, &format!("{LIST}/grid")) else { return Ok(()) };
        let Some(holder) = layout.holders.iter().find(|h| h.path == grid.path) else { return Ok(()) };
        let Some(fields) = grid.grid() else { return Ok(()) };
        let (origin, extent, _) = native_gui::grid_geometry(grid, fields, holder.content).map_err(GameWindowError::failed)?;
        let entries = ENTRIES.map(|name| guis.template(name.as_bytes()));
        let mut items = Vec::new();
        for line in lines {
            let at = match line {
                Line::Archetype(_) => 0,
                Line::Equipment { .. } => 1,
                Line::Variant { .. } => 2,
            };
            let entry = entries[at].ok_or_else(|| GameWindowError::refused(missing_window_refusal(ENTRIES[at])))?;
            let height = match entry.window().map(|w| w.size[1]) {
                Some(native::WindowExtent::Pixels(h)) => h,
                _ => layout_window(entry, resources, DEFAULT_VIEWPORT.map(|n| n as i32), |_| {})?.size[1],
            };
            items.push((line, entry, ENTRIES[at], height.max(1)));
        }
        let mut remaining = extent[1];
        let tail = items.iter().rev().take_while(|item| {
            remaining -= item.3;
            remaining >= 0
        }).count().max(1);
        let rect = find_direct(root, LIST).and_then(|list| layout.regions.iter().find(|r| r.path == list.path)).map(|r| r.rect);
        let first = rect.map_or(0, |rect| plan.scroll_steps(LIST, rect, items.len().saturating_sub(tail), tail));
        let mut y = 0;
        for (index, (line, entry, template, height)) in items.into_iter().enumerate().skip(first) {
            if y > 0 && y + height > extent[1] {
                break;
            }
            let mut views = BTreeMap::new();
            let mut action = |name: &str, next: &String| {
                if let Some(button) = find_direct(entry, name) {
                    views.insert(button.path.clone(), next.clone());
                }
            };
            let mut label = String::new();
            let row = layout_window(entry, resources, DEFAULT_VIEWPORT.map(|n| n as i32), |instance| {
                match line {
                    Line::Archetype(key) => {
                        label = short_name(loc, tag, key);
                        set_text_by_name(instance, entry, "archetype_name", label.clone());
                    }
                    Line::Equipment { key, allowed, total, expand, toggle } => {
                        label = loc_or(loc, key);
                        set_text_by_name(instance, entry, "type_name", label.clone());
                        set_text_by_name(instance, entry, "equipment_counter", format!("{allowed}/{total}"));
                        let frame = if *allowed == 0 { 1 } else if allowed == total { 2 } else { 3 };
                        set_frame_by_name(instance, entry, "is_type_allowed_button", frame);
                        action("is_type_allowed_button", toggle);
                        action("toggle_collapse_button", expand);
                    }
                    Line::Variant { id, key, name, suffix, allowed, toggle, .. } => {
                        label = if name.is_empty() { country_name(loc, tag, key) } else { loc_or(loc, name) };
                        if !suffix.is_empty() {
                            label.push(' ');
                            label.push_str(&loc_or(loc, suffix));
                        }
                        set_text_by_name(instance, entry, "name", label.clone());
                        set_frame_by_name(instance, entry, "is_allowed_button", 1 + i32::from(*allowed));
                        crate::designer_menu::set_icon(instance, entry, "equipment_icon", icons.get(id), resources);
                        hide_by_name(instance, entry, "equipment_niche_icon");
                        action("is_allowed_button", toggle);
                    }
                }
            })?;
            let path = format!("{LIST}:{index}");
            plan.text(&path, "Equipment", Ok(label));
            if let Line::Variant { forbid, .. } = line && let Some(button) = find_direct(entry, "is_allowed_button") {
                plan.modified_views.insert(format!("{path}/{}", button.path), vec![(super::Modifiers::SHIFT, forbid.clone())]);
            }
            let indent = entry.container().map_or(0, |window| window.position.x.value);
            let place = [origin[0] + indent, origin[1] + y];
            plan.sub_windows.push(ComposedSubWindow {
                labels: BTreeMap::new(),
                views,
                before_part: holder.before,
                parts: holder.place(place, &row),
                regions: holder.place_regions(place, &row.regions),
                diagnostics: row.diagnostics,
                root_window: template.to_owned(),
                path_prefix: format!("{path}/"),
                close_paths: Vec::new(),
                tooltip_overrides: BTreeMap::new(),
            });
            y += height;
        }
        Ok(())
    }
}
