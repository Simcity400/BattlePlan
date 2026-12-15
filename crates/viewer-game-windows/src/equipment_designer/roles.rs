use super::{EquipmentDesignData, element_name};
use crate::compose::{find_direct, hide_by_name, set_text_by_name};
use crate::{ComposedPlan, ComposedSubWindow, DEFAULT_VIEWPORT, GameWindowError, GameWindowTooltip, layout_window};
use content_reader_gui::gui::native::{self, Element, Fields};
use content_reader_key_names::equipment::{Assignment, Database, Equipment};
use content_reader_localisation::localisation::Localisation;
use content_reader_script::equipment_stats::category_mask;
use std::collections::BTreeMap;
use viewer_native_gui::native_gui::{Layout, Resources, lifecycle::Instance};

const DROPDOWN: &str = "dropdown_tank_roles";
const EXPANDED: &str = "dropdown_tank_roles/expanded_window";
const GRID: &str = "dropdown_tank_roles/expanded_window/tank_role_grid";
const EXPAND: &str = "dropdown_tank_roles/expand_button";
const ENTRY: &str = "tank_designer_role_entry";
const SPECIAL: [&str; 6] = ["anti_tank", "artillery", "anti_air", "rocket", "amphibious", "flame"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    pub key: String,
    pub mask: u64,
    pub allowed: bool,
}

pub(super) fn special_mask() -> u64 {
    SPECIAL.iter().filter_map(|name| category_mask(name)).fold(0, |all, mask| all | mask)
}

pub fn roles(flags: u64, archetype: &str, equipment: &Equipment, database: &Database, modules: &[(String, String)]) -> Vec<Role> {
    let special = special_mask();
    let base = flags & !special;
    let assignments: Vec<Assignment<'_>> = modules.iter().map(|(slot, module)| Assignment { slot: slot.as_bytes(), module: module.as_bytes(), active: true }).collect();
    let permitted = |role: u64| database.role_permitted(equipment, &assignments, role).unwrap_or(false);
    let mut out = vec![Role { key: format!("tank_designer_{archetype}"), mask: base, allowed: permitted(database.equipment.get(equipment.family).map_or(0, |base| database.primary_category(base))) }];
    for name in SPECIAL {
        let Some(mask) = category_mask(name) else { continue };
        if name == "amphibious" && !database.modules_add(mask) && !database.all_module_designs().any(|(_, design, _)| design.allow_types & mask != 0) {
            continue;
        }
        out.push(Role { key: format!("tank_designer_{name}"), mask: base | mask, allowed: permitted(mask) });
    }
    out
}

pub(super) struct Dropdown<'a> {
    pub data: &'a EquipmentDesignData,
    pub roles: Vec<Role>,
}

fn text(localisation: &Localisation, key: &str) -> Option<String> {
    localisation.get(key)?;
    let (text, _) = localisation.localise_with_fallbacks(key.as_bytes(), &[]);
    text.ok().map(|text| crate::strip_markup(&text)).filter(|text| !text.is_empty())
}

impl Dropdown<'_> {
    fn changeable(&self) -> bool {
        !self.data.licensed && !self.roles.is_empty()
    }

    pub fn configure(&self, root: &Element, instance: &mut Instance) {
        if !self.changeable() {
            return;
        }
        if let Some(expand) = find_direct(root, EXPAND)
            && let Ok(bound) = instance.control(root, expand)
        {
            bound.enabled = Some(true);
        }
    }

    pub fn compose(&self, plan: &mut ComposedPlan, main_layout: &Layout, root: &Element, guis: &native::Guis, resources: &dyn Resources, localisation: &Localisation) -> Result<(), GameWindowError> {
        if !self.changeable() {
            return Ok(());
        }
        let edit = &self.data.editing.edit;
        if let Some(expand) = find_direct(root, EXPAND) {
            plan.view_links.insert(expand.path.clone(), edit.toggling_roles().view());
        }
        if !edit.roles_open {
            return Ok(());
        }
        let (Some(dropdown), Some(expanded)) = (find_direct(root, DROPDOWN), root.path_named(EXPANDED)) else { return Ok(()) };
        let inner = match &dropdown.fields {
            Fields::DropDown(drop) => Some(drop.inner.path.as_str()),
            _ => None,
        };
        let Some(head) = crate::container_holder(main_layout, &dropdown.path).or_else(|| inner.and_then(|inner| crate::container_holder(main_layout, inner))) else {
            plan.warnings.push(format!("{}: the role list has no laid-out header to open from.", dropdown.path));
            return Ok(());
        };
        let container = expanded.container().ok_or_else(|| GameWindowError::refused(format!("'{EXPANDED}' is not a window.")))?;
        let show = [container.show_position.x.value, container.show_position.y.value];
        let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
        let window = layout_window(expanded, resources, viewport, |instance| {
            let _ = instance.set_position(expanded, expanded, [0, 0]);
        })?;
        let at = shifted(&head, show);
        let size = [container.size.size[0].value, container.size.size[1].value];
        plan.covers.push((head.before, [at.origin[0], at.origin[1], size[0] as f32, size[1] as f32]));
        plan.sub_windows.push(ComposedSubWindow {
            labels: Default::default(),
            views: Default::default(),
            before_part: head.before,
            parts: at.place([0, 0], &window),
            regions: Vec::new(),
            diagnostics: window.diagnostics,
            root_window: element_name(expanded).to_owned(),
            path_prefix: "roles/".to_owned(),
            close_paths: Vec::new(),
            tooltip_overrides: BTreeMap::new(),
        });
        let Some(grid) = root.path_named(GRID) else { return Ok(()) };
        let Fields::Grid(fields) = &grid.fields else { return Ok(()) };
        let grid_at = window.holders.iter().find(|holder| holder.path == grid.path).map_or(at.clone(), |holder| shifted(&at, holder.logical));
        let entry = guis.template(ENTRY.as_bytes()).ok_or_else(|| GameWindowError::refused(format!("'{ENTRY}' is missing from the interface files.")))?;
        let slot_h = fields.slot_size.size[1].value.max(1);
        let recorded = self.data.editing.recorded_flags;
        let shown = self.data.category_mask;
        for (index, role) in self.roles.iter().enumerate() {
            let place = [0, index as i32 * slot_h];
            let name = text(localisation, &role.key).unwrap_or_else(|| role.key.clone());
            let layout = layout_window(entry, resources, viewport, |instance| {
                set_text_by_name(instance, entry, "name", if role.allowed { name.clone() } else { format!("§R{name}§!") });
                hide_by_name(instance, entry, "role");
                if role.allowed {
                    hide_by_name(instance, entry, "forbidden");
                }
            })?;
            let mut views = BTreeMap::new();
            let mut labels = BTreeMap::new();
            let mut tooltips = BTreeMap::new();
            for target in [Some(entry), entry.path_named("background")].into_iter().flatten() {
                if role.allowed {
                    let chosen = if role.mask == shown { edit.toggling_roles() } else { edit.choosing_role(role.mask, recorded) };
                    views.insert(target.path.clone(), chosen.view());
                } else if let Some(why) = text(localisation, &format!("{}_role_disallowed", role.key)) {
                    tooltips.insert(target.path.clone(), GameWindowTooltip { title: name.clone(), body: Some(why), detail: None, missing: Vec::new() });
                }
                labels.insert(target.path.clone(), name.clone());
            }
            let mut regions = grid_at.place_regions(place, &layout.regions);
            if regions.is_empty() {
                regions.push(viewer_native_gui::native_gui::Region {
                    path: entry.path.clone(),
                    owner: None,
                    background_index: None,
                    scroll: None,
                    slide: None,
                    rect: [grid_at.origin[0], grid_at.origin[1] + place[1] as f32, size[0] as f32, slot_h as f32],
                    clip: None,
                    hit: None,
                    disabled: false,
                });
            }
            plan.sub_windows.push(ComposedSubWindow {
                labels,
                views,
                before_part: head.before,
                parts: grid_at.place(place, &layout),
                regions,
                diagnostics: layout.diagnostics,
                root_window: ENTRY.to_owned(),
                path_prefix: format!("role:{index}/"),
                close_paths: Vec::new(),
                tooltip_overrides: tooltips,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_role_needs_a_module_that_allows_it_and_none_that_forbids_it() {
        let (database, _) = content_reader_key_names::equipment::fixture::load(&[
            ("common/units/equipment/modules/m.txt", "equipment_modules = {
                tank_small_cannon = { category = tank_small_main_armament allow_equipment_type = { anti_tank } }
                tank_flamethrower = { category = tank_flamethrower forbid_equipment_type = { anti_tank } }
            }"),
            ("common/units/equipment/t.txt", "equipments = {
                light_tank_chassis = { is_archetype = yes type = armor module_slots = { main_armament_slot = { required = no allowed_module_categories = { tank_small_main_armament } } special_type_slot_1 = { required = no allowed_module_categories = { tank_flamethrower } } } }
                light_tank_chassis_1 = { archetype = light_tank_chassis module_slots = inherit }
            }"),
        ]);
        let equipment = database.named("light_tank_chassis_1").unwrap();
        let armor = category_mask("armor").unwrap();
        let named = |modules: &[&str]| {
            let modules: Vec<(String, String)> = modules.iter().map(|module| (if module.contains("flame") { "special_type_slot_1" } else { "main_armament_slot" }.to_owned(), (*module).to_owned())).collect();
            roles(armor, "light_tank_chassis", equipment, &database, &modules).into_iter().map(|role| (role.key, role.allowed)).collect::<BTreeMap<_, _>>()
        };
        let plain = named(&[]);
        assert_eq!(plain.get("tank_designer_light_tank_chassis"), Some(&true), "the chassis' own role is always offered");
        assert_eq!(plain.get("tank_designer_anti_tank"), Some(&false), "a role no module allows is offered but disallowed");
        assert_eq!(named(&["tank_small_cannon"]).get("tank_designer_anti_tank"), Some(&true));
        assert_eq!(named(&["tank_small_cannon", "tank_flamethrower"]).get("tank_designer_anti_tank"), Some(&false), "a forbidding module disallows it again");
    }
}

fn shifted(holder: &viewer_native_gui::native_gui::Holder, by: [i32; 2]) -> viewer_native_gui::native_gui::Holder {
    let mut moved = holder.clone();
    moved.origin = [holder.origin[0] + by[0] as f32 * holder.scale, holder.origin[1] + by[1] as f32 * holder.scale];
    moved.logical = [holder.logical[0] + by[0], holder.logical[1] + by[1]];
    moved.clip = None;
    moved
}
