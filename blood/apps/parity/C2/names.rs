//! What the Rust app says of a mounted stack: its defines, all names, equipment, characters, commanders and events.
use super::*;
use content_reader_define_values::Defines;
use content_reader_events::{events::{Event, LazyEvents}, on_actions::AceEvents};
use content_reader_key_names::{
    buildings::{self, BuildingType, Buildings, Slot}, characters::{self, AdvisorRole, Authored, BuiltTemplate, Characters}, country_tags,
    equipment::{self, Amount, Assignment, CountKey, Database, DesignParts, Groups, MissionTerm, ModularDesigner, ModularPlane, ModuleCountLimit, ModuleDesign, ModuleProblem, ModuleXpRules, ResourcePool, StatComponents, StatContribution, StatGroup, StatSource, StatValue, UpgradeCurrency, UpgradeXpRules},
    equipment_facts, ideologies, key_name_products::{self, KeyNamesExt as _}, modifier_definitions, resources, scripted_effects, scripted_triggers, tag_aliases,
    unit_leader::{self, AirWings as _, Component, DivisionExperience, Leaders, TraitReference, needs::DesignerNeeds},
};
use content_reader_script::{key_names::SharedKeyNames, scripted_trigger_grammar::Template};
use game_base::equipment::ReworkTarget;
use std::{io, sync::Arc};

fn t(bytes: &[u8]) -> String { one_line(&String::from_utf8_lossy(bytes)) }
fn all<T>(list: impl IntoIterator<Item = T>, show: impl FnMut(T) -> String) -> String { list.into_iter().map(show).collect::<Vec<_>>().join(",") }
fn ts(list: &[Vec<u8>]) -> String { all(list, |one| t(one)) }
fn ss(list: &[String]) -> String { all(list, |one| one_line(one)) }
fn amount(value: &Amount) -> String { match value { Ok(value) => value.to_string(), Err(why) => format!("!{}", one_line(why)) } }
fn pool(pool: &ResourcePool) -> String { all(pool, |(name, value)| format!("{}={}", t(name), amount(value))) }
fn terms(terms: &[StatValue]) -> String { all(terms, |term| format!("{}:{}", term.index, term.value)) }
fn group(group: &StatGroup) -> String { format!("+{} ~{} *{} ?{}", terms(&group.add), terms(&group.average), terms(&group.multiply), all(&group.unread, |(at, why)| format!("{at}:{}", one_line(why)))) }
fn answer<T, E: ToString>(value: Result<T, E>, show: impl FnOnce(T) -> String) -> String { match value { Ok(value) => show(value), Err(why) => format!("!{}", one_line(&why.to_string())) } }
fn number<T: ToString>(value: Option<T>) -> String { value.map_or("-".into(), |value| value.to_string()) }

fn read_defines(layers: &ResolvedLayers) -> io::Result<Defines> { content_reader_defines::defines::read(layers) }
fn shared(layers: &ResolvedLayers) -> io::Result<SharedKeyNames> { key_name_products::shared_key_names(layers, read_defines) }

fn defines(out: &mut String, own: &Defines, work: &Path) {
    let float = |value: f64| format!("{value:?}");
    for line in lines(&work.join("defines.list")) {
        let (section, name) = line.split_once(' ').unwrap();
        writeln!(out, "define {line} | {} | {} | {} | {} | {} | {} | {} | {} | {}", answer(own.number(section, name), float), answer(own.int32(section, name), |v| v.to_string()), answer(own.boolean(section, name), |v| v.to_string()), answer(own.text(section, name), |v| one_line(&v)),
            answer(own.numbers(section, name), |v| all(v, float)), answer(own.number_lists(section, name), |v| all(v, |v| format!("[{}]", all(v, float)))), answer(own.strings(section, name), |v| ss(&v)), answer(own.fixed5(section, name), |v| v.to_string()), answer(own.fixed5_array(section, name), |v| all(v, |v| v.to_string()))).unwrap();
    }
}

fn building(b: &BuildingType) -> String {
    let flags: String = [b.always_shown, b.drawn_at_distance, b.disable_grow_animation, b.need_detection, b.anti_air, b.infrastructure, b.shares_slots, b.supply_node, b.is_port, b.naval_headquarter, b.only_costal, b.has_destroyed_mesh, b.air_base, b.gun_emplacement, b.radar, b.only_display_if_exists].map(|flag| if flag { '1' } else { '0' }).iter().collect();
    let numbers = [b.show_on_map_meshes, b.air_defence, b.land_fort, b.naval_fort, b.icon_frame, b.state_max, b.rocket_launch_capacity].map(|n| n.to_string()).join(" ");
    let texts = [&b.group_by.as_deref().map(t), &b.tooltip_refused, &b.spawn_point, &b.raid_refused].map(|text| option(text.as_ref(), |text| one_line(text))).join(" ");
    format!("{} {flags} {numbers} {} {} {} | {texts} | {} | {} | {} | {} | {} | {} | {} | {} | {}", b.name, number(b.show_on_map), number(b.province_max), b.detecting_intel_type, ss(&b.specializations), ts(&b.exclusive_with), ss(&b.specialization), ss(&b.tags), all(&b.local_resources, |(name, value)| format!("{name}={value}")), b.special_icon, show_items(&b.dlc_allowed), show_items(&b.state_modifiers),
        format_args!("{} {} {} {}", b.slot_name(), b.provincial(), b.destroyed_entity_name(), ss(&b.entity_names())))
}
fn show_buildings(out: &mut String, title: &str, b: &Buildings, own: &Defines) {
    for (name, kind) in &b.types {
        writeln!(out, "{title} {name} | {} | {} | {}", building(kind), answer(kind.base_maximum(own), |v| v.to_string()), all([-1, 0, 1, 3, 7, 15, 99], |level| kind.variant_for_level(level, 15).to_string())).unwrap();
        writeln!(out, "{title} slot {name} | {} | {} | {}", option(b.slot(name), |slot| match &slot { Slot::Bucket(s) => format!("bucket {}", s.name), Slot::Ambiguous(s) => format!("ambiguous {}", s.name) }), all(b.slot_candidates(name), |c| c.name.clone()), answer(b.by_token(&name.to_ascii_uppercase()), |found| option(found, |found| found.name.clone()))).unwrap();
    }
    for (name, s) in &b.spawn_points { writeln!(out, "{title} spawn {name} | {} {} {} {} {} | {} | {}", s.name, s.max, s.meshes, s.provincial, s.is_port, all(b.slot_candidates(name), |c| c.name.clone()), option(b.slot(name), |slot| matches!(slot, Slot::Bucket(_)).to_string())).unwrap(); }
    for (name, repeats) in &b.repeated_types { for repeat in repeats { writeln!(out, "{title} repeat {name} | {}", building(repeat)).unwrap(); } }
    let flags = |f: &buildings::FactoryFlags| format!("{} {} {} {} {}{}{}{}", f.military_production, f.naval_production, f.general_production, f.rocket_production, f.military(), f.naval(), f.civilian(), f.rocket());
    writeln!(out, "{title} rest | {} | {} | {} | {} | {} | {}", ss(&b.declaration_order), all(&b.ambiguous_slots, Clone::clone), all(&b.buckets, |(a, b)| format!("{a}={b}")), all(&b.factory_flags, |(name, f)| format!("{name}={}", flags(f))), all(&b.ambiguous_factory_types, Clone::clone), answer(b.infrastructure(), |found| option(found, |found| found.name.clone()))).unwrap();
}

fn small(out: &mut String, mounted: &ResolvedLayers, own: &Defines) {
    let notes = |out: &mut String, title: &str, notes: &[content_reader_parser::Diagnostic]| for (kind, text) in notes { writeln!(out, "{title} note | {kind:?} {}", one_line(text)).unwrap(); };
    let (found, warnings) = ideologies::read(mounted).unwrap();
    notes(out, "ideology", &warnings);
    let (groups, gap) = found.groups();
    writeln!(out, "ideologies {} | {}", groups.len(), option(gap, |gap| gap.to_string())).unwrap();
    for one in groups {
        let color = answer(one.color.clone(), |color| color.map(|part| part.to_bits().to_string()).join(","));
        writeln!(out, "ideology {} | {color} | {} | {} | {}", one.token, ss(&one.types), answer(found.frame(&one.token), number), answer(found.get(&one.token.to_ascii_uppercase()), |one| option(one, |one| one.token.clone()))).unwrap();
        for kind in &one.types { writeln!(out, "ideology type {kind} | {}", answer(found.group_of(kind), |one| option(one, |one| one.token.clone()))).unwrap(); }
    }
    let (found, warnings) = resources::read(mounted).unwrap();
    notes(out, "resource", &warnings);
    writeln!(out, "resources {} | {}", found.numbered().len(), option(found.gap(), |gap| gap.to_string())).unwrap();
    for one in &found.declarations { writeln!(out, "resource {} | {} | {}", one.token, number(one.icon_frame), all(0..3, |nth| answer(found.declaration(&one.token, nth), |one| option(one, |one| number(one.icon_frame))))).unwrap(); }
    let (found, warnings) = modifier_definitions::read(mounted).unwrap();
    notes(out, "modifier", &warnings);
    for one in found.iter() { writeln!(out, "modifier {} | {} {} {} {} {}", one.token, one.flags, one.precision, one.postfix, one.postfix_key().unwrap_or("-"), found.get(&one.token.to_ascii_uppercase()).is_some_and(|two| two == one)).unwrap(); }
    match country_tags::country_tag_index(mounted) {
        Ok(index) => { for (tag, file) in &index.files { writeln!(out, "tag {tag} | {}", one_line(file)).unwrap(); } writeln!(out, "tags | {}", option(index.warning(), |text| one_line(&text))).unwrap(); }
        Err(error) => writeln!(out, "tags | !{error}").unwrap(),
    }
    match country_tags::read_definitions(mounted) {
        Ok(tags) => for (tag, own) in tags { writeln!(out, "tag definition {tag} | {} {}", one_line(&own.file), own.dynamic).unwrap(); },
        Err(error) => writeln!(out, "tag definitions | !{error}").unwrap(),
    }
    let aliases = tag_aliases::read(mounted, read_defines).unwrap();
    for (key, (name, one)) in &aliases.entries {
        writeln!(out, "alias {} {name} | {} {} | {} | {} | {} | {} | {} | {} | {} {} {} {}", t(key), option(one.original_tag.as_ref(), |tag| t(tag)), one.original_tag_assignments, ts(&one.targets), option(one.variable.as_ref(), |(kind, name)| format!("{kind:?} {}", t(name))), option(one.fallback.as_ref(), |tag| t(tag)),
            show_items(&one.limit), option(one.score.as_ref(), |items| show_items(items)), ss(&one.unported), one.targets_read, option(one.refused.as_ref(), |why| one_line(why)), one.checks_all(), one.scored().is_some()).unwrap();
    }
    writeln!(out, "aliases | {} | {}", ss(&aliases.unknown), aliases.get("xyz").is_some()).unwrap();
    writeln!(out, "factories | {}", answer(buildings::read_factory_flags(mounted), |flags| option(flags, |flags| all(flags, |(name, f)| format!("{name}={} {} {} {}", f.military_production, f.naval_production, f.general_production, f.rocket_production))))).unwrap();
    match DivisionExperience::read(own) {
        Ok(levels) => for value in [i64::MIN, i64::MIN + 1, -1, 0, 1, 9_999, 10_000, 25_000, 29_999, 30_000, 74_999, 75_000, 89_000, 90_000, 99_999, 100_000, 100_001, 1 << 60, i64::MAX] {
            let progress = levels.progress(value);
            writeln!(out, "experience {value} | {} {} {}", progress.level, progress.next_level_fraction, progress.combat_bonus).unwrap();
        },
        Err(error) => writeln!(out, "experience | !{error}").unwrap(),
    }
}

fn scripted(out: &mut String, mounted: &ResolvedLayers, names: &KeyNames) {
    for (name, body) in scripted_effects::read(mounted, names).unwrap().bodies { writeln!(out, "effect {} | {}", t(&name), answer(body, |items| show_items(&items))).unwrap(); }
    let template = |one: &Template| format!("{} {}", t(&one.name), answer(one.body.clone(), |items| show_items(&items)));
    let found = scripted_triggers::read(mounted, read_defines).unwrap();
    for (key, one) in &found.templates { writeln!(out, "trigger {} | {}", t(key), template(one)).unwrap(); }
    writeln!(out, "triggers | {}", short(&found.logged.join("; "))).unwrap();
    let described = scripted_triggers::read_descriptions(mounted, read_defines).unwrap();
    for (key, one) in &described.templates { writeln!(out, "described {} | {}", t(key), template(one)).unwrap(); }
    writeln!(out, "described | {}", short(&described.logged.join("; "))).unwrap();
    let lazy = scripted_triggers::LazyScriptedTriggers::load(mounted, read_defines).unwrap();
    for name in found.templates.keys().rev().chain([&b"no_such_trigger".to_vec()]) { writeln!(out, "lookup {} | {}", t(name), answer(lazy.lookup(mounted, &name.to_ascii_uppercase()), |one| option(one, |one| template(&one)))).unwrap(); }
}

fn limit(one: &ModuleCountLimit) -> String { format!("{} {:?} {}", match &one.key { CountKey::Category(name) => format!("category {}", t(name)), CountKey::Module(name) => format!("module {}", t(name)) }, one.operator, one.count) }
fn design(one: &ModuleDesign) -> String {
    let conversions = all(&one.conversions, |c| format!("{}/{}/{}/{}", t(&c.module), t(&c.category), amount(&c.cost_ic), pool(&c.resources)));
    let missions = all(&one.mission_terms, |(missions, terms)| format!("[{}] {}", ts(missions), group(terms)));
    format!("{} {} {} {} | {} {} {} | {} | {} | {conversions} | {} {} {} {} | {} | {} | {missions} | {}", t(&one.category), t(&one.parent), t(&one.gui_category), t(&one.gfx), option(one.xp_cost.as_ref(), amount), option(one.dismantle_cost_ic.as_ref(), amount), option(one.manpower.as_ref(), amount), pool(&one.build_resources), pool(&one.dismantle_resources),
        one.allow_types, one.forbid_types, one.forbid_exact_types, all(&one.forbid_exact_for_category, |(name, mask)| format!("{}={mask}", t(name))), all(&one.allowed_module_categories, |(a, b)| format!("{}={}", t(a), t(b))), ts(&one.forbidden_categories), ts(&one.allow_missions))
}
fn problem(one: &ModuleProblem) -> String {
    match one {
        ModuleProblem::RequiredEmpty { slot } => format!("empty {}", t(slot)),
        ModuleProblem::ForbiddenBy { slot, category, module } => format!("forbidden {} {} {}", t(slot), t(category), t(module)),
        ModuleProblem::NotAllowedInSlot { slot, category } => format!("not allowed {} {}", t(slot), t(category)),
        ModuleProblem::MissingDependency { slot, category, providers } => format!("missing {} {} {}", t(slot), t(category), all(providers, |(a, b)| format!("{}+{}", t(a), t(b)))),
        ModuleProblem::Count { limit: own, actual } => format!("count {} {actual}", limit(own)),
    }
}
fn part(one: &StatContribution) -> String { format!("{}/{}/{}/{}", one.additive, one.average_sum, one.average_count, one.multiplier) }

fn equipment(out: &mut String, database: &Database, own: &Defines, names: &KeyNames) {
    writeln!(out, "database {} | {} | {}", database.equipment.len(), option(database.lost.as_ref(), |lost| one_line(lost)), short(&database.misreads.join("; "))).unwrap();
    for (at, note) in database.misreads.iter().enumerate() { writeln!(out, "misread {at} | {}", one_line(note)).unwrap(); }
    let modules: Vec<(&[u8], &ModuleDesign, Option<&StatGroup>)> = database.all_module_designs().collect();
    for (at, e) in database.equipment.iter().enumerate() {
        let flags = [e.is_archetype, e.supply_truck, e.carrier_capable, e.is_buildable, e.duplicate].map(|flag| if flag { "1" } else { "0" }).concat();
        let slots = e.module_slots.iter().zip(&e.module_slot_rules).map(|(name, rule)| format!("{}:{}:{}:{}", t(name), rule.required, ts(&rule.categories), t(&rule.gfx))).collect::<Vec<_>>().join(";");
        writeln!(out, "equipment {at} {} | {flags} {} {} {} {} {} {} {} {} | {} | {} | {slots} | {} | {} | {} | {} {} {} {} {} {} | {} {} {} {} {} | {} | {} | {} | {} | {} | {} | {} {} | {} | {} | {}", t(&e.name), number(e.archetype), e.parent, e.family, e.category, e.module_category, e.allowed_types, database.category(e), database.primary_category(e),
            number(database.get(&e.name)), all(&e.default_modules, |(a, b)| format!("{}={}", t(a), t(b))), all(&e.module_count_limits, limit), ts(&e.upgrades), ts(&e.can_convert_from), t(&e.type_override), t(&e.interface_category), t(&e.sprite), t(&e.model), t(&e.variant_name), t(&e.derived_variant_name),
            e.visual_level, e.air_map_icon_frame, e.visual_tech_level_addition, e.model_priority, e.depth, all(&e.stats, ToString::to_string), terms(&e.module_add_stats_multiplier), terms(&e.module_multiply_stats_multiplier), terms(&e.scaled_by_reliability), all(&e.unread_terms, |(at, why)| format!("{at}:{}", one_line(why))), all(&e.unread_multipliers, |(role, at, why)| format!("{role:?}:{at}:{}", one_line(why))),
            option(e.manpower.as_ref(), amount), option(e.naval_dominance_factor.as_ref(), amount), pool(&e.resources), ts(&e.off_sheet), answer(e.name_str(), str::to_owned)).unwrap();
        fits(out, database, at, &modules);
        composed(out, database, at);
    }
    for (at, (name, one, stats)) in modules.iter().enumerate() {
        let conditions = database.module_conditions(name).unwrap();
        writeln!(out, "module {} | {} | {} | {} {} | {} | {}", t(name), design(one), option(*stats, group), t(database.module(name).unwrap()), number(database.module_category(name)), option(conditions.limit.as_ref(), |items| show_items(items)), show_items(&conditions.allowed)).unwrap();
        let (other_name, other, _) = modules[(at + 1) % modules.len()];
        let rules = ModuleXpRules::load(own).unwrap();
        writeln!(out, "refit {} | {} | {}", t(name), option(one.conversion_from(other_name, other), |c| format!("{} {}", amount(&c.cost_ic), pool(&c.resources))), all([(true, true, true), (true, true, false), (true, false, true), (false, true, true), (false, false, true)], |(to, from, active)| answer(rules.slot(to.then_some((name, *one)), from.then_some((other_name, other)), active, 7_000), |v| v.to_string()))).unwrap();
    }
    let rules = UpgradeXpRules::load(own).unwrap();
    writeln!(out, "rules | {} {} {} | {}", all(rules.base, |v| v.to_string()), all(rules.ramp, |v| v.to_string()), rules.licensed_factor, all([(0, 0, false), (1_234_567, 5_000, true), (-300_000, -200_000, false), (700_000, -99_000, true)], |(raw, change, licensed)| format!("{} {}", rules.finish(raw, change, -2_000, 1_000, licensed), equipment::module_save_xp(raw, 300_000, licensed, 150_000, change, 1, 2, change)))).unwrap();
    for name in &names.effects.equipment_upgrades {
        let one = database.upgrade_design(name).unwrap();
        let currency = match one.currency { UpgradeCurrency::Land => "land", UpgradeCurrency::Naval => "naval", UpgradeCurrency::Air => "air" };
        writeln!(out, "upgrade {} | {currency} {} {} | {} | {} | {} | {}", t(name), option(one.linear.as_ref(), |costs| all(costs, amount)), number(one.max_level), all(&one.resource_thresholds, |(level, own)| format!("{level}:{}", pool(own))), all(&one.level_requirements, |(level, own)| format!("{level}:{}", answer(own.clone(), |own| ts(&own)))), group(database.upgrade_stats(name).unwrap()),
            all([(0, 1, false), (1, 5, true), (5, 2, false), (3, 3, true)], |(from, to, licensed)| answer(rules.change(one, from, to, licensed), |v| v.to_string()))).unwrap();
    }
    for name in [&b"cas"[..], b"AIR_SUPERIORITY", b"naval_bomber", b"port_strike", b"nothing", b"strategic_bomber", b"training"] { writeln!(out, "mission {} | {}", t(name), answer(equipment::mission_mask(name), |v| v.to_string())).unwrap(); }
    let families = equipment::category_families().unwrap();
    for bit in 0..64 {
        let designer = |one: Option<ModularDesigner>| option(one, |one| match one { ModularDesigner::Ship => "ship", ModularDesigner::Tank => "tank", ModularDesigner::Plane => "plane" }.into());
        writeln!(out, "family {bit} | {} | {} {} {}", if bit < 32 { answer(equipment::modular_categories(1 << bit), |v| v.to_string()) } else { "-".into() }, designer(families.modular_designer(1 << bit, u32::MAX)), designer(families.modular_designer(1 << bit, 0)), families.has_modular_designer(1 << bit)).unwrap();
    }
    for name in ["infantry_equipment_1", "INFANTRY_EQUIPMENT_1", "railway_gun_equipment_1", "nothing"] { writeln!(out, "technology {name} | {}", all([Ok(true), Ok(false), Err("unsure".to_owned())], |known| answer(database.technology_child(name, known), |one| option(one, |one| t(&one.name))))).unwrap(); }
}
/// Which modules go together: the modules that come with the equipment, and others put in by turns.
fn fits(out: &mut String, database: &Database, at: usize, modules: &[(&[u8], &ModuleDesign, Option<&StatGroup>)]) {
    let e = &database.equipment[at];
    let name = String::from_utf8_lossy(&e.name).into_owned();
    let rework = all([ReworkTarget::Archetype, ReworkTarget::Design { parent: Some(true), shared_ship_root: Some(true), domestic: Some(true) }, ReworkTarget::Design { parent: Some(true), shared_ship_root: None, domestic: Some(false) }, ReworkTarget::Design { parent: None, shared_ship_root: Some(false), domestic: None }], |target| answer(database.reworkable(&name, target), number));
    writeln!(out, "fit {name} | {} | {} | {rework}", answer(database.default_modules(e), |own| all(own, |(a, b)| format!("{}={}", t(a), t(b)))), answer(database.lineage(e), |own| all(own, |one| t(&one.name)))).unwrap();
    let own = database.default_modules(e).unwrap_or_default();
    let turn = |nth: usize| e.module_slots.iter().enumerate().map(|(slot, name)| (name.as_slice(), if modules.is_empty() || (slot + nth) % 5 == 4 { &b""[..] } else { modules[(at * 7 + slot * 3 + nth * 11) % modules.len()].0 })).collect::<Vec<_>>();
    let fitting = e.module_slots.iter().zip(&e.module_slot_rules).enumerate().map(|(slot, (name, rule))| {
        let fitting: Vec<&[u8]> = modules.iter().filter(|(_, one, _)| rule.categories.contains(&one.category)).map(|(name, _, _)| *name).collect();
        (name.as_slice(), if fitting.is_empty() { &b""[..] } else { fitting[(at + slot) % fitting.len()] })
    }).collect::<Vec<_>>();
    for (nth, rows) in [own, turn(0), turn(1), fitting].into_iter().enumerate() {
        if nth > 0 && rows.is_empty() { continue; }
        let rows: Vec<Assignment> = rows.iter().enumerate().map(|(row, (slot, module))| Assignment { slot, module, active: row % 4 != 3 }).collect();
        let roles = (0..64).map(|bit| answer(database.role_permitted(e, &rows, 1 << bit), |yes| if yes { "1".into() } else { "0".into() })).collect::<String>();
        writeln!(out, "modules {name} {nth} | {} | {}", if roles.len() == 64 { roles } else { answer(database.role_permitted(e, &rows, 1), |yes| yes.to_string()) }, answer(database.validate_modules(e, &rows), |valid| format!("{} {}", ss(&valid.failures), all(&valid.problems, problem)))).unwrap();
    }
}
fn composed(out: &mut String, database: &Database, at: usize) {
    let e = &database.equipment[at];
    let own = database.default_modules(e).unwrap_or_default();
    let modules: Vec<&StatGroup> = own.iter().filter_map(|(_, module)| database.module_stats(module)).collect();
    let missions: Vec<MissionTerm> = own.iter().filter_map(|(_, module)| Some((*module, database.module_design(module)?))).flat_map(|(module, design)| design.mission_terms.iter().map(move |(names, group)| MissionTerm { module, category: &design.category, mask: names.iter().filter_map(|name| equipment::mission_mask(name).ok()).fold(0, |all, one| all | one), group })).collect();
    let upgrades: Vec<(&StatGroup, u8)> = e.upgrades.iter().enumerate().filter_map(|(level, name)| Some((database.upgrade_stats(name)?, ((level + at) % 6) as u8))).collect();
    let bonuses = [vec![(at % 78, 5_000), (3, -2_500)], vec![((at * 3) % 78, 12_000)]];
    let organisation = [(0x25, 1_000), (5, 2_000)];
    let parts = DesignParts { equipment: e, stat_count: 78 + at % 3, bonuses: &bonuses, organisation: &organisation, upgrades: &upgrades, modules: &modules, plane: at % 2 == 0, modular_plane: (at % 3 > 0).then(|| ModularPlane { thrust_agility: 50_000, single_naval_armament: at % 2 == 0, missions: &missions }), committed: at % 4 < 2 };
    writeln!(out, "composed {} | {}", t(&e.name), answer(StatComponents::compose(&parts), |own| format!("{} | {} | {}", all(own.stats, |v| v.to_string()), all(own.missions, |one| format!("{}:{}", one.mask, all(one.stats, |(at, v)| format!("{at}={v}")))), all(own.excluded, |(name, mask)| format!("{}:{mask}", t(&name)))))).unwrap();
    let mut told = String::new();
    for index in 0..80 {
        let sources = match StatComponents::sources(&parts, index) { Ok(sources) => sources, Err(why) => { writeln!(told, "{index} !{why}").unwrap(); continue; } };
        let own: Vec<StatContribution> = sources.iter().map(|(_, own)| own.clone()).collect();
        let named: Vec<(String, StatContribution)> = sources.iter().map(|(source, own)| (match source { StatSource::Equipment => "equipment".into(), StatSource::Bonus(at) => format!("bonus {at}"), StatSource::DesignTeam => "team".into(), StatSource::Upgrade(at) => format!("upgrade {at}"), StatSource::Module(at) => format!("module {at}"), StatSource::Reliability => "reliability".into() }, own.clone())).collect();
        writeln!(told, "{index} {} = {} > {}", all(&named, |(name, own)| format!("{name} {}", part(own))), equipment::finished_stat(index, &own), all(equipment::ranked_lines(index, at % 2 == 0, named.clone(), vec![("last".into(), 77)]), |(name, v)| format!("{name} {v}"))).unwrap();
    }
    writeln!(out, "sources {} | {}", t(&e.name), short(&told)).unwrap();
    let mut raw = StatComponents::base(&e.stats);
    let applied = [raw.applied(true, 4, 900), raw.applied(false, 78, 0), raw.applied(false, 78, 1), raw.applied(true, 90, 1)].map(|said| answer(said, |()| "ok".into())).join(",");
    for group in &modules { raw.apply(group, 60_000).unwrap(); raw.apply_module(group, e).unwrap(); }
    writeln!(out, "raw {} | {applied} | {} | {} | {}", t(&e.name), sha(all(&raw.values, part).as_bytes()), sha(all(raw.finish(), |v| v.to_string()).as_bytes()), answer(raw.finish_for(e), |own| sha(all(own, |v| v.to_string()).as_bytes()))).unwrap();
    writeln!(out, "unread {} | {}", t(&e.name), all(&modules, |group| all(e.unread_multipliers_for(group), |(at, why)| format!("{at}:{why}")))).unwrap();
}
fn groups(out: &mut String, mounted: &ResolvedLayers, database: &Database, work: &Path) {
    let groups = Groups::load(mounted).unwrap();
    writeln!(out, "groups | {} | {}", ss(&groups.misreads), option(groups.lost.as_ref(), |lost| one_line(lost))).unwrap();
    for line in lines(&work.join("groups.list")) {
        let name = line.clone().into_bytes();
        let members = groups.expand(&[&name]).unwrap_or_default();
        writeln!(out, "group {line} | {} | {} | {} | {}", answer(groups.group(&name), |one| option(one, |one| format!("{} {} {} {}", t(&one.name), t(&one.description), t(one.key()), ts(&one.members)))), answer(groups.expand(&[&name, &b"extra".to_vec()]), |own| ts(&own)), answer(groups.expand_inclusive(&[&name]), |own| ts(&own)),
            all((0..database.equipment.len()).filter(|at| database.group_admits(&members, *at)), |at| at.to_string())).unwrap();
    }
}

fn authored(one: &Authored) -> String { match one { Authored::Missing => "missing".into(), Authored::Asset(name) => format!("={}", one_line(name)), Authored::Ambiguous(names) => format!("?{}", all(names, |name| one_line(name))), Authored::Unknown(why) => format!("!{}", one_line(why)) } }
fn role(one: &AdvisorRole) -> String { format!("{} {} {} {} {} {} {} {}", one.character, one.slot, one.idea_token, ss(&one.traits), number(one.cost), one.ledger, show_modifiers(&one.modifiers), all(&one.research_bonuses, |v| format!("{}={}", v.name, v.value))) }
fn people(out: &mut String, mounted: &ResolvedLayers, names: &KeyNames) {
    let mut start = Characters::default();
    if let Ok(officer) = characters::officer_template("Officer_One", "army_chief", &effects(b"name = Someone traits = { a b } modifier = { army_attack = 0.05 } cost = 100 research_bonus = { x = 0.1 }", Some(names)).items) { start.register(&officer); start.next_file(); start.merge(officer); }
    let (all_characters, warnings) = characters::read(mounted, read_defines, start).unwrap();
    for (kind, text) in &warnings { writeln!(out, "character note | {kind:?} {}", short(text)).unwrap(); }
    let templates = characters::leader_templates(mounted).unwrap();
    let mut tags = BTreeSet::new();
    for one in &templates {
        tags.insert(one.tag.clone());
        writeln!(out, "template {} {} | {} | {}", one.path.text(), one.tag, number(one.line), answer(one.role.clone(), |role| option(role, |items| show_items(&items)))).unwrap();
    }
    let looked_up = all_characters.to_static_lookup();
    for tag in tags.iter().map(String::as_str).chain(["Officer_One", "nobody"]) {
        writeln!(out, "character {tag} | {} | {} | {} | {}", answer(all_characters.name(tag), |one| option(one, authored)), answer(all_characters.portraits(tag), |own| option(own, |own| all(own, |((a, b), one)| format!("{a} {b} {}", authored(one))))), answer(all_characters.leader_roles(tag), |own| option(own, |own| all(own, |one| format!("{} {} {}", one.character, one.ideology, ss(&one.traits))))), all_characters.template_has_unconditional_startup(tag)).unwrap();
        writeln!(out, "static {tag} | {} | {} | {}", answer(looked_up.name(tag), |one| option(one, authored)), answer(looked_up.small_portraits(tag), |own| option(own, |own| all(own, |(at, one)| format!("{at} {}", authored(one))))), answer(all_characters.leader(tag, "despotism"), |one| option(one, |one| ss(&one.traits)))).unwrap();
    }
    let (ideas, gap) = all_characters.advisor_tokens();
    let ideas: Vec<String> = ideas.map(str::to_owned).collect();
    writeln!(out, "advisors {} | {}", ideas.len(), option(gap, |gap| gap.to_string())).unwrap();
    for idea in ideas.iter().map(String::as_str).chain(["nothing"]) {
        let found = all_characters.advisor(idea);
        writeln!(out, "advisor {idea} | {} | {}", answer(found, |one| option(one, role)), answer(looked_up.advisor(&idea.to_ascii_uppercase()), |one| option(one, |one| format!("{} {}", one.character, one.slot)))).unwrap();
        writeln!(out, "held {idea} | {}", answer(all_characters.held_advisor(idea, Err("no recording says so")), |one| option(one, role))).unwrap();
        if !matches!(all_characters.advisor(idea), Ok(None)) { continue; }
        for one in templates.iter().filter(|one| one.line.is_some()) {
            let built = |generated| BuiltTemplate { tag: one.tag.to_lowercase(), file: one.path.as_bytes().to_vec(), line: one.line.unwrap() as i32, generated };
            let told = answer(all_characters.held_advisor(idea, Ok(&built(false))), |one| option(one, role));
            if told.contains("no content character template") || told.contains("has no advisor role") { continue; }
            writeln!(out, "held {idea} | {} {} | {}", one.tag, number(one.line), answer(all_characters.held_advisor(idea, Ok(&built(true))), |one| option(one, role))).unwrap();
            writeln!(out, "held {idea} | {} | {told}", one.tag).unwrap();
        }
        let nowhere = BuiltTemplate { tag: "x".into(), file: b"common/characters/none.txt".to_vec(), line: -4, generated: false };
        writeln!(out, "held {idea} | {}", answer(all_characters.held_advisor(idea, Ok(&nowhere)), |one| option(one, role))).unwrap();
    }
    for path in characters::paths(mounted).unwrap() {
        let bytes = path.read(mounted).unwrap();
        let visible = |own: io::Result<Vec<characters::ScientistVisibilityTemplate>>| answer(own, |own| all(own, |one| format!("{} {}", one.line, answer(one.triggers, |items| show_items(&items)))));
        let (small, stop) = characters::portraits(&bytes, names, "army", "small").unwrap();
        writeln!(out, "people {} | {} | {} | {} {}", path.text(), short(&visible(characters::parse_scientist_visibility_templates(&bytes))), short(&visible(characters::parse_leader_visibility_templates(&bytes))), short(&all(small, |(name, one)| format!("{name} {}", authored(&one)))), option(stop, |why| one_line(&why))).unwrap();
        let (read, _) = characters::read_file(&bytes, names);
        writeln!(out, "people file {} | {}", path.text(), show_read(&read)).unwrap();
        for item in read.items.iter().flat_map(|item| item.value.items().unwrap_or_default()).take(3) {
            for field in item.value.items().unwrap_or_default() {
                let Some(fields) = field.value.items() else { continue };
                if field.keyword_is("country_leader") { writeln!(out, "role | {}", answer(characters::country_leader_role("somebody", fields), |one| format!("{} {} {}", one.character, one.ideology, ss(&one.traits)))).unwrap(); }
                if field.keyword_is("advisor") { writeln!(out, "role | {}", answer(characters::advisor_role("somebody", fields), |one| role(&one))).unwrap(); }
            }
        }
    }
}
/// Characters whose definitions are broken, doubled and at odds with each other.
fn odd_people(out: &mut String, work: &Path, names: &KeyNames) {
    for (at, text) in read_blocks(&work.join("people.bin")).iter().enumerate() {
        let (read, stop) = characters::read_file(text, names);
        writeln!(out, "odd {at} | {} | {}", show_read(&read), option(stop, |(at, why)| format!("{at} {}", one_line(&why)))).unwrap();
        let visible = |own: io::Result<Vec<characters::ScientistVisibilityTemplate>>| answer(own, |own| all(own, |one| format!("{} {}", one.line, answer(one.triggers, |items| show_items(&items)))));
        let (small, stop) = characters::portraits(text, names, "civilian", "large").unwrap();
        writeln!(out, "odd {at} seen | {} | {} | {} {}", visible(characters::parse_scientist_visibility_templates(text)), visible(characters::parse_leader_visibility_templates(text)), all(small, |(name, one)| format!("{} {}", one_line(&name), authored(&one))), option(stop, |why| one_line(&why))).unwrap();
    }
}

fn terrains(mounted: &ResolvedLayers) -> terrain::TerrainDefinitions {
    let mut terrains = terrain::TerrainDefinitions::default();
    for path in mounted.directory_files(terrain::DEFINITIONS_DIRECTORY, ".txt").unwrap() { if terrains.append(&path.read(mounted).unwrap()).is_err() { break; } }
    terrains
}
fn category(terrains: &terrain::TerrainDefinitions, name: &str) -> Option<String> { terrains.categories.iter().find(|one| one.name.eq_ignore_ascii_case(name.as_bytes())).and_then(|one| String::from_utf8(one.name.clone()).ok()) }
fn leaders(out: &mut String, leaders: &Leaders<String>) {
    writeln!(out, "commanders | {} | {} | {}", leaders.conditional(), short(&leaders.misreads.join("; ")), ss(&leaders.traits.unsupported)).unwrap();
    let adjuster = |a: &unit_leader::Adjuster| format!("{} {} {} {}", a.key, a.attack, a.defence, a.movement);
    let conditions = |own: &[unit_leader::Conditional]| all(own, |one| one_line(&one.to_string()));
    for one in leaders.traits.iter() {
        writeln!(out, "trait {} | {} {} {} {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {}", one_line(&one.name), one.army_only, option(one.trait_type.as_ref(), Clone::clone), one.proximity_offset, one.required_experience(), ss(&one.override_tooltips), ss(&one.custom_tooltips), all(&one.blocks, show_modifiers), all(&one.adjusters, adjuster),
            all(&one.sub_units, |unit| format!("{} {}", adjuster(&unit.adjuster), show_modifiers(&unit.block))), all(one.skills, |v| v.to_string()), all(&one.experience_factors, |(name, v)| format!("{name}={v}")), option(one.advisor_slot.as_ref(), Clone::clone), all(&one.advisor_traits, |one| option(one.as_ref(), |one| match one { TraitReference::Name(name) => format!("={name}"), TraitReference::Null(name) => format!("0{name}") })), conditions(&one.conditions), format_args!("{} | {}", ss(&one.unsupported), ss(&one.ignored))).unwrap();
        let upper = one.name.to_ascii_uppercase();
        writeln!(out, "trait name {} | {} | {} | {} | {} | {}", one_line(&one.name), answer(leaders.traits.spelling(&upper), |name| option(name, str::to_owned)), answer(leaders.traits.name_key(&upper, "GER", |key| key.len() % 2 == 0), number), answer(leaders.traits.assignment_sprite(&upper), number), answer(leaders.traits.first_ordinal(upper.as_bytes()), number), leaders.traits.get(&upper).is_some() && leaders.traits.contains(upper.as_bytes())).unwrap();
    }
    for at in 0..400 { writeln!(out, "ordinal {at} | {}", number(leaders.traits.by_ordinal(at))).unwrap(); }
    let skills = &leaders.skills;
    writeln!(out, "skills | {} | {} | {}", ss(skills.warnings()), conditions(skills.conditions()), conditions(skills.component_conditions())).unwrap();
    for level in -1..15 { writeln!(out, "skill {level} | {}", all(-1..5, |kind| option(skills.next_required_experience(level, kind), number))).unwrap(); }
    match skills.components() { Ok(own) => for (component, kind, level, given) in own { writeln!(out, "component {component:?} {kind} {level} | {}", show_modifiers(given)).unwrap(); }, Err(why) => writeln!(out, "components | !{why}").unwrap() }
    writeln!(out, "component | {} | {}", answer(skills.component_modifiers(Component::Attack, 3, 1), |own| option(own, show_modifiers)), answer(skills.component_modifiers(Component::Planning, 3, 7), |own| option(own, show_modifiers))).unwrap();
}
fn commanders(out: &mut String, mounted: &ResolvedLayers, database: &Database, names: &KeyNames) {
    let terrains = terrains(mounted);
    let read = Leaders::<String>::load(mounted, read_defines, &|name| category(&terrains, name)).unwrap();
    leaders(out, &read);
    let registered = unit_leader::Traits::registered(mounted).unwrap();
    writeln!(out, "spellings | {}", registered.spellings().collect::<Vec<_>>() == read.traits.spellings().collect::<Vec<_>>()).unwrap();
    let units = names.sub_units.as_ref().unwrap();
    for name in units.registered() { writeln!(out, "wing {} | {} | {}", t(name), answer(units.air_carrier_capable(name, database), |v| v.to_string()), answer(units.air_wing_sizes(name, database), |own| all(own, |v| v.to_string()))).unwrap(); }
    let needs = DesignerNeeds::read(mounted, database).unwrap();
    for (name, own) in &needs.requirements.needs { writeln!(out, "need {name} | {} | {}", all(own, |(name, v)| format!("{name}={v}")), needs.requirements.get(&name.to_ascii_uppercase()).is_some()).unwrap(); }
    writeln!(out, "needs | {} | {}", ss(&needs.requirements.dropped), answer(equipment_facts::gather(mounted, read_defines), |bytes| format!("{} {}", bytes.len(), sha(&bytes)))).unwrap();
    for one in &database.equipment { if let Ok(name) = one.name_str() { writeln!(out, "counter {name} | {}", all(needs.counters_for(name), |one| format!("{} {} {}", one.unit, one.sprite, ss(&unit_leader::needs::counter_sprites(&one.unit, &one.sprite).collect::<Vec<_>>())))).unwrap(); } }
}

fn event(one: &Event) -> String {
    let blocks = |own: &[Vec<Item>]| all(own, |items| show_items(items));
    let mut turn = one.id.len();
    let title = one.deterministic_title_key(|items| { turn += 1; if turn % 4 == 3 { Err("nobody knows".into()) } else { Ok((turn + items.len()) % 2 == 0) } });
    let key = |own: Result<Option<&[u8]>, String>| answer(own, |key| option(key, t));
    format!("{} {} {} {} | {} | {} | {} | {} | {} | {} | {} | {} {} {}", t(&one.id), one.source, t(&one.picture), one.hidden, show_items(&one.titles), show_items(&one.descriptions), short(&blocks(&one.option_triggers)), all(&one.original_recipient_only, |own| number(*own)), show_items(&one.immediate), short(&blocks(&one.options)), format_args!("{} {}", ts(&one.option_names), option(one.refused.as_ref(), |why| one_line(why))),
        key(one.sole_description_key()), key(one.sole_title_key()), answer(title, |own| format!("{} {}", option(own.key, t), option(own.unsettled, |why| why))))
}
fn events(out: &mut String, mounted: &ResolvedLayers, work: &Path) {
    let found = LazyEvents::new(Arc::new(mounted.clone()), shared);
    let ids = read_blocks(&work.join("events.bin"));
    for id in &ids { writeln!(out, "hidden {} | {}", t(id), answer(found.is_hidden(id), |v| v.to_string())).unwrap(); }
    for id in &ids { writeln!(out, "event {} | {}", t(id), answer(found.get(id), |one| event(&one))).unwrap(); }
    for name in read_blocks(&work.join("options.bin")) { writeln!(out, "option {} | {}", t(&name), answer(found.options(&name), |own| all(own, |(one, at)| format!("{} {at}", t(&one.id))))).unwrap(); }
    let aces = AceEvents::load(mounted, &shared).unwrap();
    writeln!(out, "aces | {} | {}", all(&aces.ids, |id| t(id)), ss(&aces.refusals)).unwrap();
    for id in &ids { if let Ok(id) = std::str::from_utf8(id) { if aces.holds(id) { writeln!(out, "ace {id}").unwrap(); } } }
}

/// What a mount says of a recording's tables (`Pack::tables`): of another program, cut short, not there.
fn tables(out: &mut String, game: &str) {
    let bytes = executable_tables::recorded::encode(executable_tables::installed(Path::new(game)).unwrap().tables);
    let cut = executable_tables::initialize_recorded(&bytes[..40]).err().unwrap();
    writeln!(out, "tables | the recorded tables are another executable's\ntables | the recorded tables cannot be read: {cut}\ntables | not carried").unwrap();
}

pub fn told(out: &mut String, work: &Path, game: &str, name: &str) {
    tables(out, game);
    let mounted = stack(work, game, name);
    let own = read_defines(&mounted).unwrap();
    defines(out, &own, work);
    let products = mounted.key_name_products(read_defines).unwrap();
    let triggers = mounted.trigger_key_names(read_defines).unwrap();
    let mut names = products.names.clone();
    names.counts.provincial = triggers.counts.provincial.clone();
    out.push_str(&names_text(&names));
    writeln!(out, "trigger counts | {}", names.counts == triggers.counts).unwrap();
    for line in show_units(products.names.sub_units.as_ref().unwrap()).lines() { writeln!(out, "unit | {}", short(line)).unwrap(); }
    small(out, &mounted, &own);
    if let Some(found) = &products.buildings { show_buildings(out, "building", found, &own); }
    show_buildings(out, "alone", &buildings::read(&mounted, read_defines).unwrap(), &own);
    scripted(out, &mounted, &products.names);
    let database = products.equipment_database().unwrap();
    equipment(out, database, &own, &products.names);
    groups(out, &mounted, database, work);
    commanders(out, &mounted, database, &products.names);
    people(out, &mounted, &products.names);
    odd_people(out, work, &products.names);
    events(out, &mounted, work);
}

/// The stacks `odd` and `lost`: commanders whose modifiers are given blocks, read again with what a recording could say of their
/// names, and buildings whose definitions disagree.
pub fn odd(out: &mut String, work: &Path, game: &str, name: &str) {
    let mounted = stack(work, game, name);
    let own = read_defines(&mounted).unwrap();
    let products = mounted.key_name_products(read_defines).unwrap();
    let names = &products.names;
    let found = products.buildings.as_ref().unwrap();
    show_buildings(out, "building", found, &own);
    let counts = key_name_products::count_trigger_names(found, &ideologies::read(&mounted).unwrap().0, &resources::read(&mounted).unwrap().0);
    for name in &counts.buildings { writeln!(out, "stands {} | {}", t(name), option(counts.is_provincial(&name.to_ascii_uppercase()), |known| known.to_string())).unwrap(); }
    let triggers = mounted.trigger_key_names(read_defines).unwrap();
    for (name, known) in &counts.provincial { if triggers.counts.provincial.get(name) != Some(known) { eprintln!("the Rust app at odds with itself: {} stands in a province: {known:?} by the buildings, {:?} by trigger_key_names", t(name), triggers.counts.provincial.get(name)); } }
    let terrains = terrains(&mounted);
    let read = Leaders::<String>::load(&mounted, read_defines, &|name| category(&terrains, name)).unwrap();
    leaders(out, &read);
    let real = |name: &[u8]| Some(modifiers::registered(name, Some(names)) == Some(true));
    let registries: [(&str, unit_leader::Registry<'_>); 5] = [("nobody knows", &|_| None), ("all", &|_| Some(true)), ("none", &|_| Some(false)), ("some", &|name| [None, Some(true), Some(false)][name.len() % 3]), ("real", &real)];
    for (title, registry) in registries {
        writeln!(out, "again {title}").unwrap();
        leaders(out, &read.reread(&|name| category(&terrains, name), registry));
    }
}

/// What the key of a condition stands for, where some scopes and some counts are not known.
fn dispatched(all: &trigger_keys::TriggerNames, names: &KeyNames, item: &Item) -> String {
    use trigger_keys::{Dispatch, ScopeStep};
    let step = |text: &[u8], quoted: bool| {
        let Ok(text) = std::str::from_utf8(text) else { return ScopeStep::Unknown("no text".to_owned()) };
        match scope::parse(text, quoted, &Known(names)) { scope::Scope::Unknown(_) if text.len() % 2 == 0 => ScopeStep::Unknown("nobody knows".to_owned()), scope::Scope::Unknown(_) => ScopeStep::NotScope, target => ScopeStep::Scope(target) }
    };
    let count = |text: &[u8]| if text.len() % 11 == 10 { Err("nobody counts".to_owned()) } else { names.counts.count_kind(text) };
    answer(all.dispatch(item, step, count), |told| format!("{} | {}", match told.dispatch { Dispatch::Coded => "coded".into(), Dispatch::Scope(target) => format!("scope {}", one_line(&target.to_string())), Dispatch::Count(kind) => trigger_keys::describe(kind).into(), Dispatch::Scripted(template) => format!("scripted {}", t(&template.name)), Dispatch::Absent => "absent".to_owned() }, option(told.unless_scope, |why| why)))
}

/// What nothing else asks for.
pub fn rest(out: &mut String, work: &Path, game: &str) {
    let mounted = stack(work, game, "vanilla");
    let own = read_defines(&mounted).unwrap();
    let products = mounted.key_name_products(read_defines).unwrap();
    let names = &products.names;
    let database = products.equipment_database().unwrap();
    writeln!(out, "graphics | {}", content_reader_defines::defines::graphics_for(&own, &mounted).number("NDefines", "NOTHING").is_err() && content_reader_defines::defines::graphics_for(&own, &mounted).int32("NMilitary", "MAX_DIVISION_BRIGADE_WIDTH").ok() == own.int32("NMilitary", "MAX_DIVISION_BRIGADE_WIDTH").ok()).unwrap();
    for choice in ["look", "broken"] {
        use content_reader_layers::content::visual::{self, Choice};
        let mut shown = stack(work, game, "vanilla");
        let options = layers::ResolveOptions { game_dir: game.into(), user_dir: work.join("stacks/looks"), cache_dir: work.join("cache") };
        let plan = visual::apply(&mut shown, &options, &[Choice { id: format!("mod/{choice}.mod"), name: choice.into() }], &[], &std::sync::atomic::AtomicBool::new(false)).unwrap();
        let (mixed, told) = content_reader_layers::content::observe_overlay_refusals(|| content_reader_defines::defines::graphics_for(&own, &shown));
        writeln!(out, "look {choice} | {} | {}", ss(&plan.warnings), shown.presentation_defines().is_some()).unwrap();
        for (section, name) in [("NGraphics", "ADJACENCY_RULE_DISTANCE_CUTOFF"), ("NGraphics", "NEW_ONE"), ("NMilitary", "MAX_DIVISION_BRIGADE_WIDTH"), ("NGraphics", "AIRBASE_ICON_DISTANCE_CUTOFF")] { writeln!(out, "look {choice} {name} | {}", answer(mixed.number(section, name), |v| format!("{v:?}"))).unwrap(); }
        writeln!(out, "look {choice} notes | {}", all(&told, |line| one_line(line))).unwrap();
    }
    for bit in 0..64 { writeln!(out, "adds {bit} | {}", database.modules_add(1 << bit)).unwrap(); }
    for token in 0..100_000 { if let Some(mask) = trigger_keys::equipment_category_mask(token).unwrap() { writeln!(out, "category {token} | {mask}").unwrap(); } }
    for mask in 0..4096 { writeln!(out, "scopes {mask} | {}", scope::TriggerScopes(mask).accepts(|kind| kind.bit() % 3 == 1)).unwrap(); }
    writeln!(out, "literal | {}", show_variable(&scoped_variable::ScopedVariable::literal(-7))).unwrap();
    for (name, one) in &products.buildings.as_ref().unwrap().spawn_points { writeln!(out, "spawn {name} | {}", option(products.buildings.as_ref().unwrap().slot(name), |slot| format!("{} {}", slot.spawn().name, slot.spawn().max == one.max))).unwrap(); }
    let groups = Groups::load(&mounted).unwrap();
    for line in lines(&work.join("groups.list")) { let mut into = vec![b"already".to_vec(), b"infantry_equipment_1".to_vec()]; let told = groups.expand_into(&[line.as_bytes()], &mut into); writeln!(out, "into {line} | {} | {}", answer(told, |()| "ok".into()), ts(&into)).unwrap(); }
    let dlcs: BTreeSet<String> = ["No Step Back", "Graveyard of Empires", "Waking the Tiger"].map(str::to_owned).into();
    for (name, one) in &scripted_triggers::read(&mounted, read_defines).unwrap().templates { if let Ok(items) = &one.body { writeln!(out, "dlc {} | {}", t(name), number(triggers::dlc_decided(items, &dlcs))).unwrap(); } }
    let triggers_known = trigger_keys::TriggerNames::new(scripted_triggers::read(&mounted, read_defines).unwrap(), names.counts.clone());
    for (at, text) in read_blocks(&work.join("made.bin")).iter().take(6000).enumerate() {
        let conditions = triggers::read(text, names);
        writeln!(out, "conditions {at} | {}", show_read(&conditions)).unwrap();
        for item in &conditions.items { writeln!(out, "dispatched {at} | {}", dispatched(&triggers_known, names, item)).unwrap(); }
        let read = native::read_in_effect_scope(text, Mode::KeepMark, Top::File(()), Some(names), 1 << (at % 12), &mut |(), field| effect_keys::shape(Some(names), field));
        writeln!(out, "scoped {at} | {}", show_read(&read)).unwrap();
        let mut shaper = trigger_grammar::Shaper::new(None);
        shaper.set_names(names);
        writeln!(out, "named {at} | {}", show_read(&native::read(text, Mode::KeepMark, Top::File(trigger_grammar::Node::Trigger), Some(names), &mut |node, field| shaper.shape(node, field)))).unwrap();
        let mut reader = native::Reader::new(native::lex(text, Mode::KeepMark));
        let mut walked = Vec::new();
        while reader.next_key() {
            walked.extend(format!("{:?} ", reader.key.kind).bytes()); walked.extend(&reader.key.text); walked.push(b'=');
            walked.extend(format!("{:?} {} ", reader.value.kind, reader.at_end()).bytes()); walked.extend(&reader.value.text); walked.push(b'\n');
            if at % 2 == 0 { reader.skip_current_block(); }
        }
        writeln!(out, "walked {at} | {} {}", walked.len(), sha(&walked)).unwrap();
        for item in &read.items {
            let mut scripted = ScriptedKey::default();
            let mut turn = 0;
            let told = scripted.append(&item.value).and_then(|()| scripted.select(|items| { turn += 1; if turn == 5 { Err("nobody knows".into()) } else { Ok(items.len() % 3 == 2) } }).map(|key| key.map(str::to_owned)));
            writeln!(out, "selected {at} | {}", answer(told, |key| option(key, |key| one_line(&key)))).unwrap();
        }
        if at < 2000 { let wrapped = [b"autonomy_state = { ".as_slice(), text, b" }"].concat(); writeln!(out, "settled {at} | {}", answer(autonomy_definitions::settled_definitions(&wrapped, names), |items| show_items(&items))).unwrap(); }
    }
    // The needs of sub-units that recordings carry, whole and damaged.
    for path in fs::read_to_string(work.join("packs.list")).unwrap_or_default().lines() {
        let bytes = fs::read(path).unwrap();
        let length = bytes.len() as u64;
        let Ok(pack) = content_reader_layers::content::facts::Pack::open(Arc::new(bytes), 0, length) else { writeln!(out, "pack | refused").unwrap(); continue };
        match equipment_facts::sub_unit_needs(&pack, &mounted, read_defines) {
            Ok(needs) => { for (name, own) in &needs.needs { writeln!(out, "pack need {name} | {}", all(own, |(name, v)| format!("{name}={v}"))).unwrap(); } writeln!(out, "pack | {} | {}", needs.needs.len(), ss(&needs.dropped)).unwrap(); }
            Err(why) => writeln!(out, "pack | !{}", one_line(&why)).unwrap(),
        }
    }
}
