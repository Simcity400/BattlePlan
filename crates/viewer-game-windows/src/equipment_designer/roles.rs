use super::EquipmentDesignData;
use crate::compose::{find_direct, hide_by_name, set_text_by_name};
use crate::{ComposedPlan, ComposedSubWindow, DEFAULT_VIEWPORT, GameWindowError, GameWindowTooltip, layout_window};
use content_reader_gui::gui::native::{self, Element, Fields};
use content_reader_key_names::equipment::{Database, Equipment};
use content_reader_localisation::localisation::Localisation;
use content_reader_script::equipment_stats::category_mask;
use std::collections::BTreeMap;
use viewer_native_gui::native_gui::{Layout, Resources, lifecycle::Instance};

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

fn special_mask() -> u64 {
    SPECIAL.iter().filter_map(|name| category_mask(name)).fold(0, |all, mask| all | mask)
}

pub fn roles(flags: u64, archetype: &str, equipment: &Equipment, database: &Database, modules: &[String]) -> Vec<Role> {
    let special = special_mask();
    let base = flags & !special;
    let effective = modules.iter().filter_map(|module| database.module_category(module)).fold(database.category(equipment), |all, mask| all | mask);
    let forbidden = modules.iter().filter_map(|module| database.module_design(module)).fold(0, |all, design| all | design.forbid_types);
    let mut out = vec![Role { key: format!("tank_designer_{archetype}"), mask: base, allowed: base & forbidden == 0 }];
    for name in SPECIAL {
        let Some(mask) = category_mask(name) else { continue };
        if name == "amphibious" && !database.modules_add(mask) {
            continue;
        }
        out.push(Role { key: format!("tank_designer_{name}"), mask: base | mask, allowed: mask & forbidden == 0 && mask & effective == mask });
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
        if self.data.editing.edit.roles_open
            && let Some(expanded) = find_direct(root, EXPANDED)
        {
            let _ = instance.show(root, expanded);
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
        let Some(grid) = find_direct(root, GRID) else { return Ok(()) };
        let Fields::Grid(fields) = &grid.fields else { return Ok(()) };
        let Some(holder) = main_layout.holders.iter().find(|holder| holder.path == grid.path) else { return Ok(()) };
        let entry = guis.template(ENTRY.as_bytes()).ok_or_else(|| GameWindowError::refused(format!("'{ENTRY}' is missing from the interface files.")))?;
        let slot_h = fields.slot_size.size[1].value.max(1);
        let offset = [fields.position.x.value, fields.position.y.value];
        let recorded = self.data.editing.recorded_flags;
        let shown = self.data.category_mask;
        let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
        for (index, role) in self.roles.iter().enumerate() {
            let place = [offset[0], offset[1] + index as i32 * slot_h];
            let name = text(localisation, &role.key).unwrap_or_else(|| role.key.clone());
            let layout = layout_window(entry, resources, viewport, |instance| {
                set_text_by_name(instance, entry, "name", if role.allowed { name.clone() } else { format!("§R{name}§!") });
                hide_by_name(instance, entry, "role");
                if role.allowed {
                    hide_by_name(instance, entry, "forbidden");
                }
            })?;
            let target = find_direct(entry, "background").map_or_else(|| entry.path.clone(), |background| background.path.clone());
            let mut views = BTreeMap::new();
            let mut labels = BTreeMap::new();
            let mut tooltips = BTreeMap::new();
            if role.allowed {
                let chosen = if role.mask == shown { edit.toggling_roles() } else { edit.choosing_role(role.mask, recorded) };
                views.insert(target.clone(), chosen.view());
            } else if let Some(why) = text(localisation, &format!("{}_role_disallowed", role.key)) {
                tooltips.insert(target.clone(), GameWindowTooltip { title: name.clone(), body: Some(why), detail: None, missing: Vec::new() });
            }
            labels.insert(target, name);
            plan.sub_windows.push(ComposedSubWindow {
                labels,
                views,
                before_part: holder.before,
                parts: holder.place(place, &layout),
                regions: holder.place_regions(place, &layout.regions),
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
                tank_small_cannon = { category = tank_small_main_armament add_equipment_type = anti_tank }
                tank_flamethrower = { category = tank_flamethrower forbid_equipment_type = anti_tank }
            }"),
            ("common/units/equipment/t.txt", "equipments = {
                light_tank_chassis = { is_archetype = yes type = armor }
                light_tank_chassis_1 = { archetype = light_tank_chassis }
            }"),
        ]);
        let equipment = database.named("light_tank_chassis_1").unwrap();
        let armor = category_mask("armor").unwrap();
        let named = |modules: &[&str]| {
            let modules: Vec<String> = modules.iter().map(|module| (*module).to_owned()).collect();
            roles(armor, "light_tank_chassis", equipment, &database, &modules).into_iter().map(|role| (role.key, role.allowed)).collect::<BTreeMap<_, _>>()
        };
        let plain = named(&[]);
        assert_eq!(plain.get("tank_designer_light_tank_chassis"), Some(&true), "the chassis' own role is always offered");
        assert_eq!(plain.get("tank_designer_anti_tank"), Some(&false), "a role no module allows is offered but disallowed");
        assert_eq!(named(&["tank_small_cannon"]).get("tank_designer_anti_tank"), Some(&true));
        assert_eq!(named(&["tank_small_cannon", "tank_flamethrower"]).get("tank_designer_anti_tank"), Some(&false), "a forbidding module disallows it again");
    }
}
