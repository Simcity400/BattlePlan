use super::edit::{self, Entry};
use super::{EquipmentDesignData, add_sprite, element_name, resolve_fitted_module_sprite, resolve_empty_slot_sprite};
use crate::compose::{find_direct, hide_by_name, set_frame_by_name, set_sprite_by_name, set_text_by_name};
use crate::{ComposedPlan, ComposedSubWindow, DEFAULT_VIEWPORT, GameWindowError, GameWindowRegion, GameWindowScroll, GameWindowScrollControl, GameWindowTooltip, layout_window};
use content_reader_gui::gui::native::{self, Element, Fields};
use content_reader_key_names::equipment::{Database, Equipment, ModuleSlot, ModuleXpRules};
use content_reader_localisation::localisation::Localisation;
use content_reader_parser::parser::Item;
use content_reader_layers::{ResolvedLayers, content::ResolvedContent};
use dashboard_text::scripted_text::ScriptedText;
use dashboard_text::triggers::Evaluator;
use replay_frame::frame::DecodedFrame;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;
use viewer_native_gui::native_gui::{Assets, Layout, Resources};

pub(super) const SELECTOR: &str = "module_selector_window";
const GRID: &str = "module_selector_window/gb_modules";
const BACK: &str = "module_selector_window/btn_back";
const MODULE_ENTRY: &str = "equipment_module_entry";
const CATEGORY_ENTRY: &str = "equipment_module_category_entry";
const REMOVE_SPRITE: &str = "GFX_remove_icon";
const SHIP_STAT_ICONS: [(&str, usize, &str); 5] = [
    ("stat_icon_torpedo", 0x1d, "EQUIPMENT_DESIGNER_TORPEDO_ATTACK_ICON_TOOLTIP"),
    ("stat_icon_light_gun", 0x19, "EQUIPMENT_DESIGNER_LG_ATTACK_ICON_TOOLTIP"),
    ("stat_icon_heavy_gun", 0x1b, "EQUIPMENT_DESIGNER_HG_ATTACK_ICON_TOOLTIP"),
    ("stat_icon_anti_air", 0x1f, "EQUIPMENT_DESIGNER_ANTI_AIR_ATTACK_ICON_TOOLTIP"),
    ("stat_icon_anti_sub", 0x1e, "EQUIPMENT_DESIGNER_ANTI_SUB_ATTACK_ICON_TOOLTIP"),
];

fn adds(database: &Database, module: &str, index: usize) -> bool {
    database.module_stats(module).is_some_and(|group| group.add.iter().any(|term| term.index == index && term.value > 0))
}

pub(super) fn slot_rule<'a>(equipment: Option<&'a Equipment>, slot: &str) -> Option<&'a ModuleSlot> {
    let equipment = equipment?;
    equipment.module_slots.iter().position(|name| name.eq_ignore_ascii_case(slot.as_bytes())).and_then(|at| equipment.module_slot_rules.get(at))
}

pub(super) struct Picking<'a> {
    pub data: &'a EquipmentDesignData,
    pub equipment: Option<&'a Equipment>,
    pub database: &'a Database,
    pub xp: Option<Result<&'a ModuleXpRules, String>>,
    pub factors: Option<super::ModuleFactors<'a>>,
    pub role_icons: Option<edit::RoleIcons>,
    pub admission: Option<Admission<'a>>,
}

pub(super) struct Admission<'a> {
    pub frame: &'a DecodedFrame,
    pub layers: &'a ResolvedLayers,
    pub content: &'a Arc<ResolvedContent>,
    pub language: &'a str,
    pub country: Result<u32, String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Admitted {
    pub blocked: BTreeMap<String, Option<String>>,
    pub warnings: Vec<String>,
}

pub(super) fn admit(
    database: &Database,
    unlocked_only: bool,
    modules: &[&str],
    mut decide: impl FnMut(&[Item]) -> Result<bool, String>,
    mut describe: impl FnMut(&[Item]) -> Result<String, String>,
) -> Admitted {
    let mut admitted = Admitted::default();
    let applies = |items: &[Item]| !items.is_empty() && (unlocked_only || edit::design_rule(items));
    for &module in modules {
        let Some(conditions) = database.module_conditions(module) else { continue };
        let mut allowed = true;
        for items in [conditions.limit.as_deref().unwrap_or_default(), conditions.allowed.as_slice()] {
            if !allowed || !applies(items) {
                continue;
            }
            match decide(items) {
                Ok(passed) => allowed = passed,
                Err(why) => admitted.warnings.push(format!("Module {module}: whether the country may fit it is not known: {why}")),
            }
        }
        if allowed {
            continue;
        }
        let described = match (!conditions.allowed.is_empty()).then(|| describe(&conditions.allowed)) {
            Some(Ok(written)) => Some(written),
            Some(Err(why)) => {
                admitted.warnings.push(format!("Module {module}: the game's text for its allowed trigger cannot be written: {why}"));
                None
            }
            None => None,
        };
        admitted.blocked.insert(module.to_owned(), described);
    }
    admitted
}

struct RoleText {
    allowed: String,
    forbidden: String,
}

impl Admission<'_> {
    fn decide(&self, localisation: &Localisation, database: &Database, unlocked_only: bool, modules: &[&str]) -> Admitted {
        let conditioned = modules.iter().any(|&module| database.module_conditions(module).is_some_and(|conditions| conditions.limit.as_deref().is_some_and(|limit| !limit.is_empty()) || !conditions.allowed.is_empty()));
        if !conditioned {
            return Admitted::default();
        }
        let prepared = (|| {
            let content = crate::industrial_organisation::cached_scripted_content(self.layers, self.content, self.language)?;
            let country = self.country.clone()?;
            Ok::<_, String>((content, country))
        })();
        let (content, country) = match prepared {
            Ok(prepared) => prepared,
            Err(why) => return Admitted { blocked: BTreeMap::new(), warnings: vec![format!("Whether the country may fit its modules is not known: {why}")] },
        };
        let text = ScriptedText::new(self.frame, localisation, &content, 0);
        let evaluator = match text.trigger_world() {
            Ok(world) => Evaluator::new(world, None),
            Err(why) => return Admitted { blocked: BTreeMap::new(), warnings: vec![format!("Whether the country may fit its modules is not known: {why}")] },
        };
        let scopes = match evaluator.fresh_country_scope(Some(country), None) {
            Ok(scopes) => scopes,
            Err(why) => return Admitted { blocked: BTreeMap::new(), warnings: vec![format!("Whether the country may fit its modules is not known: {why}")] },
        };
        let tactics = |_: &[u8]| -> Result<Vec<u8>, String> { Err("a module trigger names no tactic".to_owned()) };
        admit(
            database,
            unlocked_only,
            modules,
            |items| evaluator.evaluate(items, scopes).decided(),
            |items| {
                let mut refusals = BTreeMap::new();
                dashboard_text::triggers::description::describe(items, &evaluator, &text, localisation, scopes, &[], &tactics, &mut refusals)
            },
        )
    }
}

impl Picking<'_> {
    fn listing(&self) -> Option<(String, edit::Listing)> {
        let editing = &self.data.editing;
        let pick = editing.edit.pick.as_ref()?;
        let rule = slot_rule(self.equipment, &pick.slot)?;
        let offered: Cow<'_, [String]> = if editing.unlocked_only { Cow::Borrowed(editing.unlocked.as_ref()?.as_ref().ok()?.as_slice()) } else { Cow::Owned(edit::every_module(self.database, rule)) };
        let current = editing.edit.module(&pick.slot, editing.recorded.get(&pick.slot).map(String::as_str));
        Some((pick.slot.clone(), edit::listing(self.database, rule, &offered, current, pick.category.as_deref())))
    }

    fn current(&self) -> Vec<(&str, Option<&str>)> {
        let editing = &self.data.editing;
        self.data.module_slots.iter().map(|(slot, _)| (slot.as_str(), editing.edit.module(slot, editing.recorded.get(slot).map(String::as_str)))).collect()
    }

    fn fitting(&self) -> Option<edit::Fitting<'_>> {
        Some(edit::Fitting { database: self.database, equipment: self.equipment?, slots: self.current() })
    }

    fn admitted(&self, localisation: &Localisation, listing: &edit::Listing) -> Admitted {
        let Some(admission) = &self.admission else { return Admitted::default() };
        let modules: Vec<&str> = listing.entries.iter().filter_map(|entry| match entry {
            Entry::Module(module) => Some(module.as_str()),
            Entry::Remove | Entry::Category(_) => None,
        }).collect();
        admission.decide(localisation, self.database, self.data.editing.unlocked_only, &modules)
    }

    pub(super) fn shown_module<'s>(&'s self, slot: &str) -> Option<&'s str> {
        let editing = &self.data.editing;
        match &editing.hover {
            Some(hover) if hover.slot == slot => hover.module.as_deref(),
            _ => editing.edit.module(slot, editing.recorded.get(slot).map(String::as_str)),
        }
    }

    fn role_text(&self, module: &str) -> Option<RoleText> {
        let icons = self.role_icons.as_ref()?;
        let design = self.database.module_design(module)?;
        let fitted = self.current().into_iter().filter_map(|(_, held)| self.database.module_design(held?));
        Some(RoleText { allowed: icons.allowed(design), forbidden: icons.forbidden(design, fitted) })
    }

    pub(crate) fn module_sprite(&self, module: &str, has: impl Fn(&str) -> bool) -> String {
        let gfx = self.database.module_design(module).and_then(|design| std::str::from_utf8(&design.gfx).ok()).unwrap_or("");
        resolve_fitted_module_sprite(module, gfx, has)
    }

    fn category_sprite(category: &str, has: impl Fn(&str) -> bool) -> String {
        ["GFX_SMI_", "GFX_EMI_"].iter().map(|prefix| format!("{prefix}{category}")).find(|name| has(name)).unwrap_or_else(|| "GFX_EMI_unknown".to_owned())
    }

    fn experience_kind(&self) -> edit::Experience {
        edit::Experience::of(self.data.category_mask)
    }

    pub fn assets(&self, guis: &native::Guis, localisation: &Localisation, has: &dyn Fn(&str) -> bool, extra: &mut Assets) {
        let Some((_, listing)) = self.listing() else { return };
        for template in [MODULE_ENTRY, CATEGORY_ENTRY] {
            if let Some(root) = guis.template(template.as_bytes()) {
                super::merge_assets(extra, viewer_native_gui::native_gui::assets_in(root, &|name| guis.template(name), localisation));
            }
        }
        add_sprite(extra, REMOVE_SPRITE);
        extra.add_text(&format!("{}{} ", viewer_native_gui::native_text::ICON, self.experience_kind().icon()));
        for entry in &listing.entries {
            match entry {
                Entry::Remove => {}
                Entry::Category(category) => add_sprite(extra, &Self::category_sprite(category, has)),
                Entry::Module(module) => {
                    add_sprite(extra, &self.module_sprite(module, has));
                    if let Some(text) = self.role_text(module) {
                        extra.add_text(&text.allowed);
                        extra.add_text(&text.forbidden);
                    }
                }
            }
        }
        if let Some(pick) = &self.data.editing.edit.pick {
            match self.shown_module(&pick.slot) {
                Some(module) => add_sprite(extra, &self.module_sprite(module, has)),
                None => {
                    let gfx = slot_rule(self.equipment, &pick.slot).map(|rule| String::from_utf8_lossy(&rule.gfx).into_owned()).unwrap_or_default();
                    add_sprite(extra, &resolve_empty_slot_sprite(&pick.slot, &gfx, has));
                }
            }
        }
    }

    pub fn header(&self, root: &Element, resources: &dyn Resources, localisation: &Localisation, instance: &mut viewer_native_gui::native_gui::lifecycle::Instance) {
        let Some(pick) = &self.data.editing.edit.pick else {
            hide_by_name(instance, root, SELECTOR);
            return;
        };
        let has = |name: &str| resources.sprite_info(name.as_bytes()).is_some();
        let slot_name = edit::slot_name(localisation, &pick.slot);
        let (title, _) = localisation.localise_with_fallbacks(b"SHIP_DESIGNER_MODULE_SELECTION", &[("NAME", content_reader_localisation::localisation::Argument::Text(&slot_name))]);
        if let Ok(title) = title {
            set_text_by_name(instance, root, &format!("{SELECTOR}/slot_name"), title);
        }
        let sprite = match self.shown_module(&pick.slot) {
            Some(module) => self.module_sprite(module, has),
            None => {
                let gfx = slot_rule(self.equipment, &pick.slot).map(|rule| String::from_utf8_lossy(&rule.gfx).into_owned()).unwrap_or_default();
                resolve_empty_slot_sprite(&pick.slot, &gfx, has)
            }
        };
        set_sprite_by_name(instance, root, &format!("{SELECTOR}/icon_module_slot"), &sprite);
    }

    fn experience(&self, slot: &str, target: Option<&str>) -> Option<Result<i64, String>> {
        let xp = match self.xp.as_ref()? {
            Ok(xp) => *xp,
            Err(why) => return Some(Err(why.clone())),
        };
        let factors = self.factors?;
        Some(edit::experience(xp, self.database, target, self.data.editing.recorded.get(slot).map(String::as_str), &|module: &str| factors.of(module)))
    }

    fn resources(&self, localisation: &Localisation, module: &str) -> Vec<(String, String)> {
        self.database
            .module_design(module)
            .map(|design| {
                design
                    .build_resources
                    .iter()
                    .filter_map(|(name, amount)| {
                        let amount = amount.clone().ok().filter(|amount| *amount != 0)?;
                        let name = String::from_utf8_lossy(name);
                        let label = localisation.get(&name).map(str::to_owned).filter(|text| !text.is_empty()).unwrap_or_else(|| name.clone().into_owned());
                        Some((label, super::format_fixed5(amount, 0)))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn tooltip(&self, localisation: &Localisation, slot: &str, module: &str, blocked: Option<String>) -> GameWindowTooltip {
        let fitting = self.fitting();
        let archetype = self.equipment.and_then(|equipment| edit::family_archetype(self.database, equipment)).unwrap_or_default();
        let context = fitting.as_ref().map(|fitting| edit::TipContext {
            fitting,
            slot,
            category: self.data.category_mask,
            archetype,
            weapons: super::roles::special_mask(),
            ship: self.data.kind == super::DesignerKind::Ship,
            blocked,
        });
        let tip = edit::module_tip(localisation, self.database, &self.data.tag, module, self.experience(slot, Some(module)).and_then(Result::ok).map(|cost| (cost, self.experience_kind())), &self.resources(localisation, module), context.as_ref());
        GameWindowTooltip { title: tip.title, body: (!tip.body.is_empty()).then(|| tip.body.join("\n")), detail: None, missing: Vec::new() }
    }

    pub(crate) fn slot_tooltip(&self, localisation: &Localisation, slot: &str, module: Option<&str>) -> GameWindowTooltip {
        let text = |key: &str, args: &[(&str, content_reader_localisation::localisation::Argument<'_>)]| {
            let (text, _) = localisation.localise_with_fallbacks(key.as_bytes(), args);
            text.ok().filter(|text| !text.is_empty())
        };
        let slot_name = edit::slot_name(localisation, slot);
        let title = text("EQUIPMENT_DESIGNER_SLOT_NAME_TOOLTIP", &[("NAME", content_reader_localisation::localisation::Argument::Text(&slot_name))]).unwrap_or(slot_name);
        let mut body = Vec::new();
        match module {
            Some(module) => {
                let name = edit::full_name(localisation, &self.data.tag, module);
                body.extend(text("EQUIPMENT_DESIGNER_SLOT_MODULE_TOOLTIP", &[("NAME", content_reader_localisation::localisation::Argument::Text(&name))]));
                let tip = edit::module_tip(localisation, self.database, &self.data.tag, module, None, &self.resources(localisation, module), None);
                body.extend(tip.body);
            }
            None => body.extend(text("EQUIPMENT_DESIGNER_SLOT_EMPTY_TOOLTIP", &[])),
        }
        if let Some(rule) = slot_rule(self.equipment, slot) {
            body.extend(text("EQUIPMENT_DESIGNER_SLOT_ALLOWED_CATEGORIES_TOOLTIP", &[]));
            body.extend(rule.categories.iter().map(|category| edit::category_name(localisation, &String::from_utf8_lossy(category))));
            if rule.required {
                body.extend(text("EQUIPMENT_DESIGNER_SLOT_REQUIRED_TOOLTIP", &[]).map(|line| if module.is_none() { edit::coloured('R', &line) } else { line }));
            }
        }
        GameWindowTooltip { title, body: (!body.is_empty()).then(|| body.join("\n")), detail: None, missing: Vec::new() }
    }

    pub fn compose(&self, plan: &mut ComposedPlan, main_layout: &Layout, root: &Element, guis: &native::Guis, resources: &dyn Resources, localisation: &Localisation) -> Result<(), GameWindowError> {
        let editing = &self.data.editing;
        let Some(pick) = &editing.edit.pick else { return Ok(()) };
        if let Some(back) = find_direct(root, BACK) {
            let back_to = match (&pick.category, self.listing().map(|(_, listing)| listing.groups.len())) {
                (Some(_), Some(categories)) if categories > 1 => editing.edit.browsing(None),
                _ => editing.edit.closed(),
            };
            plan.view_links.insert(back.path.clone(), back_to.view());
        }
        let selector = main_layout.regions.iter().find(|region| region.path.ends_with(SELECTOR) && !region.path.contains("/gb_")).map(|region| region.rect);
        if let Some(window) = find_direct(root, SELECTOR) {
            plan.cover(main_layout, &window.path);
        }
        let (slot, listing) = match (&editing.unlocked, self.listing()) {
            (Some(Err(why)), _) if editing.unlocked_only => {
                plan.warnings.push(format!("The modules this country has unlocked are not known: {why}"));
                return Ok(());
            }
            (_, Some(found)) => found,
            _ => return Ok(()),
        };
        let grid = find_direct(root, GRID).ok_or_else(|| GameWindowError::refused(format!("The designer's module picker is missing '{GRID}'.")))?;
        let Fields::Grid(fields) = &grid.fields else {
            return Err(GameWindowError::refused(format!("'{GRID}' is not a grid box.")));
        };
        let holder = main_layout.holders.iter().find(|holder| holder.path == grid.path).ok_or_else(|| GameWindowError::refused(format!("'{GRID}' produced no layout holder.")))?;
        let module_root = guis.template(MODULE_ENTRY.as_bytes()).ok_or_else(|| GameWindowError::refused(format!("'{MODULE_ENTRY}' is missing from the interface files.")))?;
        let category_root = guis.template(CATEGORY_ENTRY.as_bytes()).ok_or_else(|| GameWindowError::refused(format!("'{CATEGORY_ENTRY}' is missing from the interface files.")))?;
        let columns = usize::try_from(fields.max_slots[0]).ok().filter(|&columns| columns > 0).unwrap_or(1);
        let [slot_w, slot_h] = [fields.slot_size.size[0].value, fields.slot_size.size[1].value];
        let offset = [fields.position.x.value, fields.position.y.value];
        let visible_rows = selector.map_or(5, |rect| ((rect[3] as i32 - offset[1]) / slot_h.max(1)).max(1)) as usize;
        let rows = listing.entries.len().div_ceil(columns);
        let range = rows.saturating_sub(visible_rows);
        let first = (plan.scroll_position(SELECTOR).round().max(0.0) as usize).min(range);
        let has = |name: &str| resources.sprite_info(name.as_bytes()).is_some();
        let recorded = editing.recorded.get(&slot).map(String::as_str);
        let current = editing.edit.module(&slot, recorded);
        let fitting = self.fitting();
        let admitted = self.admitted(localisation, &listing);
        plan.warnings.extend(admitted.warnings.iter().cloned());
        let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
        let mut costless = std::collections::BTreeSet::new();
        for (index, entry) in listing.entries.iter().enumerate() {
            let row = index / columns;
            if row < first || row >= first + visible_rows {
                continue;
            }
            let place = [offset[0] + (index % columns) as i32 * slot_w, offset[1] + (row - first) as i32 * slot_h];
            let blocked = match entry {
                Entry::Module(module) => admitted.blocked.get(module),
                Entry::Remove | Entry::Category(_) => None,
            };
            let (template, view, tooltip, label) = match entry {
                Entry::Remove => (module_root, editing.edit.fitting(&slot, None, recorded), None, super::loc_or(localisation, "DESIGNER_REMOVE")),
                Entry::Category(category) => (category_root, editing.edit.browsing(Some(category)), None, edit::category_name(localisation, category)),
                Entry::Module(module) => (module_root, editing.edit.fitting(&slot, Some(module), recorded), Some(self.tooltip(localisation, &slot, module, blocked.cloned().flatten())), edit::short_name(localisation, &self.data.tag, module)),
            };
            let preview = match entry {
                Entry::Remove => Some(None),
                Entry::Module(module) => Some(Some(module.as_str())),
                Entry::Category(_) => None,
            }
            .filter(|module| *module != current)
            .map(|module| editing.edit.hovering(&slot, module).view());
            let validity = fitting.as_ref().and_then(|fitting| match entry {
                Entry::Remove => None,
                Entry::Module(module) => fitting.validity(&slot, Some(module)),
                Entry::Category(category) => {
                    let members = listing.groups.iter().find(|(name, _)| name == category).map_or(&[][..], |(_, members)| members.as_slice());
                    fitting.fixed_by_any(&slot, members.iter().map(String::as_str)).then_some(edit::Validity::Fixes)
                }
            });
            let role_text = match entry {
                Entry::Module(module) => self.role_text(module),
                Entry::Remove | Entry::Category(_) => None,
            };
            let cost = match entry {
                Entry::Remove => recorded.and_then(|_| self.experience(&slot, None)),
                Entry::Module(module) if recorded != Some(module.as_str()) => self.experience(&slot, Some(module)),
                Entry::Module(_) | Entry::Category(_) => None,
            };
            let cost = match cost {
                Some(Err(why)) => {
                    costless.insert(why);
                    None
                }
                known => known.and_then(Result::ok).filter(|_| blocked.is_none()),
            };
            let layout = layout_window(template, resources, viewport, |instance| {
                match validity {
                    Some(validity) => set_frame_by_name(instance, template, "validity_icon", validity.frame()),
                    None => hide_by_name(instance, template, "validity_icon"),
                }
                match entry {
                    Entry::Remove => {
                        set_sprite_by_name(instance, template, "equipment_icon", REMOVE_SPRITE);
                        set_text_by_name(instance, template, "name", super::loc_or(localisation, "DESIGNER_REMOVE"));
                        hide_by_name(instance, template, "stat_icons");
                        match cost.and_then(|cost| edit::cost_text(localisation, true, cost, self.experience_kind())) {
                            Some(cost) => set_text_by_name(instance, template, "cost", cost),
                            None => hide_by_name(instance, template, "cost"),
                        }
                    }
                    Entry::Category(category) => {
                        set_sprite_by_name(instance, template, "equipment_icon", &Self::category_sprite(category, has));
                        set_text_by_name(instance, template, "name", edit::category_name(localisation, category));
                    }
                    Entry::Module(module) => {
                        set_sprite_by_name(instance, template, "equipment_icon", &self.module_sprite(module, has));
                        set_text_by_name(instance, template, "name", edit::short_name(localisation, &self.data.tag, module));
                        let cost = match blocked {
                            Some(_) => Some(super::loc_or(localisation, "EQUIPMENT_MODULE_NOT_ALLOWED")),
                            None => cost.and_then(|cost| edit::cost_text(localisation, false, cost, self.experience_kind())),
                        };
                        match cost {
                            Some(cost) => set_text_by_name(instance, template, "cost", cost),
                            None => hide_by_name(instance, template, "cost"),
                        }
                        let mut x = 0;
                        let mut previous: Option<i32> = None;
                        if let Some(icons) = find_direct(template, "stat_icons") {
                            for (name, index, _) in SHIP_STAT_ICONS {
                                let Some(icon) = icons.children.iter().find(|child| element_name(child) == name) else { continue };
                                let own = match &icon.fields {
                                    Fields::Icon(fields) => fields.position[0] as i32,
                                    _ => 0,
                                };
                                if adds(self.database, module, index) {
                                    if let Ok(bound) = instance.control(template, icon) {
                                        bound.position = Some([x, 0]);
                                    }
                                    x += previous.map_or(20, |before| own - before).max(0);
                                } else {
                                    let _ = instance.hide(template, icon);
                                }
                                previous = Some(own);
                            }
                        }
                        let (allowed, forbidden) = role_text.map_or_else(Default::default, |text| (text.allowed, text.forbidden));
                        set_text_by_name(instance, template, "allow_role_text", allowed);
                        set_text_by_name(instance, template, "forbid_role_text", forbidden);
                    }
                }
            })?;
            let background = template.path_named("background").map(|background| background.path.as_str());
            let target = [background, Some(template.path.as_str())].into_iter().flatten().find(|path| layout.regions.iter().any(|region| region.path == *path)).or(background).unwrap_or(template.path.as_str()).to_owned();
            let views: BTreeMap<String, String> = blocked.is_none().then(|| (target.clone(), view.view())).into_iter().collect();
            let labels = BTreeMap::from([(target.clone(), label)]);
            let mut overrides: BTreeMap<String, GameWindowTooltip> = tooltip.map(|tooltip| (target.clone(), tooltip)).into_iter().collect();
            if let Entry::Module(module) = entry
                && let Some(icons) = find_direct(template, "stat_icons")
            {
                for (name, index, key) in SHIP_STAT_ICONS {
                    if let Some(icon) = icons.children.iter().find(|child| element_name(child) == name).filter(|_| adds(self.database, module, index)) {
                        overrides.insert(icon.path.clone(), GameWindowTooltip { title: super::loc_or(localisation, key), body: None, detail: None, missing: Vec::new() });
                    }
                }
            }
            let path_prefix = format!("module:{index}/");
            if let Some(preview) = preview {
                plan.previews.insert(format!("{path_prefix}{target}"), preview);
            }
            let mut regions = holder.place_regions(place, &layout.regions);
            if blocked.is_some() {
                for region in regions.iter_mut() {
                    region.disabled = true;
                }
            }
            if !regions.iter().any(|region| region.path == target) {
                regions.push(viewer_native_gui::native_gui::Region {
                    path: target,
                    owner: None,
                    background_index: None,
                    scroll: None,
                    slide: None,
                    rect: [holder.origin[0] + place[0] as f32, holder.origin[1] + place[1] as f32, slot_w as f32, slot_h as f32],
                    clip: holder.clip,
                    hit: None,
                    disabled: blocked.is_some(),
                });
            }
            plan.sub_windows.push(ComposedSubWindow {
                labels,
                views,
                before_part: holder.before,
                parts: holder.place(place, &layout),
                regions,
                diagnostics: layout.diagnostics,
                root_window: element_name(template).to_owned(),
                path_prefix,
                close_paths: Vec::new(),
                tooltip_overrides: overrides,
            });
        }
        plan.warnings.extend(costless.into_iter().map(|why| format!("A module entry's experience cost cannot be worked out: {why}")));
        if range > 0
            && let Some(rect) = selector
        {
            plan.extra_regions.push(GameWindowRegion {
                label: None,
                path: SELECTOR.to_owned(),
                rect,
                clip: None,
                disabled: false,
                close: false,
                passthrough: true,
                view: None,
                preview: None,
                modified_views: Vec::new(),
                tooltip: None,
                alpha_mask: None,
                scroll: Some(GameWindowScroll { list: SELECTOR.to_owned(), vertical: true, position: first as f32, range: range as f32, step: 1.0, page: visible_rows as f32, control: GameWindowScrollControl::List }),
            });
        }
        Ok(())
    }
}
