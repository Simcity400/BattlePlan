//! What the readers of unit C5 make of the game's files and of a mod's.
use super::{province_area::ProvinceAreas, Random, hex, one_line, option, said, units::mixed};
use content_reader_abilities::abilities;
use content_reader_defines::defines;
use content_reader_equipment_graphics::equipment_graphics::{self as graphics, CandidateBranch, Context, SinglePlan, context};
use content_reader_focus::focus::{self, Database, FocusDefinition, StaticIcon};
use content_reader_key_names::{equipment, key_name_products::{KeyNameProducts, key_names_source}};
use content_reader_layers::ResolvedLayers;
use content_reader_map::{map, terrain};
use content_reader_naval_combat_defines::naval_combat_defines;
use content_reader_parser::{Diagnostic, parser::{Item, Kind, Operator, Value}};
use content_reader_raids::raids::{self, RaidGraphicsDefines, RaidType, TargetType, names::Groups};
use content_reader_script::{modifiers::Modifiers, scripted_keys::ScriptedKey};
use content_reader_settings::keybinds;
use content_reader_state_categories::state_categories;
use sha2::{Digest as _, Sha256};
use std::{fmt::Write as _, path::Path};

fn sha(bytes: &[u8]) -> String { hex(&Sha256::digest(bytes)[..8]) }
fn push_items(out: &mut Vec<u8>, items: &[Item]) { for item in items { push_item(out, item); } }
fn push_item(out: &mut Vec<u8>, item: &Item) {
    out.push(b'(');
    match &item.key { Some(key) => { out.push(if item.key_quoted { b'q' } else { b'k' }); out.extend(key); } None => out.push(b'-') }
    out.push(match item.operator { Operator::Equals => b'=', Operator::Less => b'<', Operator::Greater => b'>' });
    out.push(match item.kind { Kind::Bare => b'a', Kind::Quoted => b'b', Kind::Equals => b'c', Kind::Less => b'd', Kind::Greater => b'e', Kind::Open => b'f', Kind::Close => b'g', Kind::Other => b'h', Kind::End => b'i', Kind::Comment => b'j', Kind::Code => b'k' });
    match &item.value {
        Value::Scalar(text) => { out.push(b' '); out.extend(text); }
        Value::Block(items) => { out.push(b'{'); push_items(out, items); out.push(b'}'); }
        Value::Tagged { tag, items } => { out.push(b'#'); out.extend(tag); push_items(out, items); }
    }
    out.push(b')');
}
fn show_items(items: &[Item]) -> String {
    let mut out = Vec::new();
    push_items(&mut out, items);
    let start = String::from_utf8_lossy(&out[..out.len().min(120)]).into_owned();
    format!("{} {} {} {}", items.len(), out.len(), sha(&out), one_line(&start))
}
fn show_modifiers(m: &Modifiers) -> String {
    let values: Vec<String> = m.values.iter().map(|v| format!("{}/{}/{}/{}", v.key, v.name, v.text, v.value)).collect();
    let children: Vec<String> = m.children.iter().map(show_modifiers).collect();
    format!("[{} hidden {:?} tips {:?} listed {} unheld {:?} children {}]", values.join(" "), m.hidden, m.tooltips(), m.listed().count(), m.unheld.cause(), children.join(""))
}
fn text(value: &Option<String>) -> String { option(value.as_ref(), |value| one_line(value)) }
fn notes(out: &mut String, what: &str, notes: &[Diagnostic]) { for (kind, note) in notes { writeln!(out, "{what} note | {kind:?} | {}", one_line(note)).unwrap(); } }
fn answer(seed: u64, items: &[Item]) -> bool { let mut bytes = Vec::new(); push_items(&mut bytes, items); mixed(seed, 200, bytes.len() as u64, items.len() as u64) % 2 == 0 }

/// What was read, or a line with the reason and the end of what follows from it.
macro_rules! tried {
    ($out:expr, $name:expr, $read:expr) => { match $read { Ok(value) => value, Err(why) => { writeln!($out, "{} | !{}", $name, one_line(&why.to_string())).unwrap(); return; } } };
}

fn cases(key: &ScriptedKey) -> String { key.cases.iter().map(|case| format!("{}:{}", one_line(&case.key), option(case.trigger.as_ref(), |items| show_items(items)))).collect::<Vec<_>>().join("; ") }
fn show_focus(focus: &FocusDefinition) -> String {
    let icons: Vec<String> = [Some(false), Some(true), None].into_iter().map(|alternate| said(focus.icon(alternate, |items| Ok(answer(5, items))), |icon| option(icon, |icon| icon.to_owned()))).collect();
    format!("{} | {} | {} | {} {} {} {} | {} | {} | {} | {:?}", one_line(&focus.localisation), one_line(&focus.description), option(focus.cost, |cost| cost.to_bits().to_string()), text(&focus.icon), focus.scripted_icon, focus.icon_present, focus.alternate_icon_present, cases(&focus.icons), cases(&focus.alternate_icons), icons.join(" / "), focus.button_sprite_overrides("a_token", Some("GER")))
}
fn focuses(out: &mut String, layers: &ResolvedLayers) {
    let source = key_names_source(defines::read);
    writeln!(out, "days | {}", said(focus::point_days(layers), |days| option(days, |days| days.to_bits().to_string()))).unwrap();
    let (all, told) = tried!(out, "focuses", focus::read(layers, &source));
    notes(out, "focus", &told);
    let (national, own) = tried!(out, "national", focus::read_national(layers, &source));
    writeln!(out, "national | {} {}", national.ids().count(), own.len()).unwrap();
    for database in [Database::National, Database::Continuous] {
        let shown = tried!(out, "static", focus::read_static(layers, database, &source));
        for id in all.ids_in(database) {
            writeln!(out, "focus {database:?} {id} | {}", said(all.get_in(database, id), |focus| option(focus, show_focus))).unwrap();
            writeln!(out, "still {database:?} {id} | {}", said(shown.get(id), |focus| option(focus, |focus| format!("{} {} {} {} {:?}", one_line(focus.localisation(id)), option(focus.cost, |cost| cost.to_bits().to_string()), focus.icon_present, match &focus.icon { StaticIcon::Chosen(icon) => option(icon.as_deref(), |icon| icon.to_owned()), StaticIcon::TriggerDependent(key) => format!("by trigger {}", key.cases.len()), StaticIcon::Error(why) => format!("!{why}") }, focus.button_sprite_overrides(id, None))))).unwrap();
        }
        writeln!(out, "known {database:?} | {}", all.known_in(database).count()).unwrap();
    }
    for id in all.ids().map(str::to_owned).collect::<Vec<_>>().iter().map(String::as_str).chain(["no such focus"]) { writeln!(out, "either {id} | {}", said(all.get(id), |focus| option(focus, |focus| one_line(&focus.localisation)))).unwrap(); }
}

fn show_target(target: &TargetType) -> String {
    match target {
        TargetType::Provinces(ids) => format!("provinces {ids:?}"),
        TargetType::Building(b) => format!("building {:?} {:?} {:?} {:?} {}", b.types, b.tags, b.minimum_level, b.maximum_level, b.is_coastal),
        TargetType::State { ids, triggers } => format!("state {ids:?} {}", show_items(triggers)),
        TargetType::CapturedArmyLeader => "leader".into(),
    }
}
fn show_raid(kind: &RaidType) -> Vec<String> {
    let t = &kind.tooltip;
    let model = &kind.unit_model;
    vec![
        format!("{} {} {} {}", text(&kind.category), text(&kind.custom_map_icon), kind.base_icon(), text(&kind.icon(Some("inf"), |name| mixed(1, 201, name.len() as u64, 0) % 2 == 0))),
        [&kind.allowed, &kind.visible, &kind.show_target, &kind.available, &kind.launchable, &kind.launchable_from].map(|items| show_items(items)).join(" / "),
        format!("{} {} {}", kind.fire_only_once, kind.any_province, kind.target_types.iter().map(show_target).collect::<Vec<_>>().join("; ")),
        format!("{} {:?} {} {:?} {} {}", kind.command_power_raw, kind.essential_equipment, kind.nukes, kind.additional_equipment, kind.additional_nukes, kind.thermonuclear),
        format!("{:?} {:?} {}", kind.starting_point.types, kind.starting_point.building_types, kind.starting_point.allow_faction_buildings),
        kind.unit_requirements.iter().map(|r| format!("{} + {}", r.battalions.iter().map(|b| format!("{} {:?} {:?}", b.name, b.min, b.max)).collect::<Vec<_>>().join(", "), r.equipment.iter().map(|e| format!("{:?} {:?} {:?} {:?}", e.types, e.modules, e.min, e.max)).collect::<Vec<_>>().join(", "))).collect::<Vec<_>>().join("; "),
        format!("{:?} {} {} {} {}", kind.max_distance_raw, kind.range_factor_raw, kind.unlimited_ai_range, kind.speed_multiplier_raw, kind.arrow.arrow_type()),
        format!("{} {} {} {} {}", model.equipment, text(&model.entity), text(&model.default_entity), model.start_offset_raw, model.scale_raw),
        kind.unit_animations.iter().map(|stage| format!("{} {} {}", stage.state, text(&stage.intro), stage.at_progress_raw)).collect::<Vec<_>>().join(", "),
        format!("{} {} {} {} {:?}", t.days_to_prepare, t.target_loc_key, t.success.base, text(&t.refused), t.misreads),
        t.success.modifiers.iter().map(|m| format!("{} {} {} {} {} {}", m.name, m.weight, m.reference, m.start_weight, m.start_reference, show_items(&m.custom))).collect::<Vec<_>>().join("; "),
    ]
}
pub fn raids_told(out: &mut String, layers: &ResolvedLayers) {
    let catalog = tried!(out, "raids", raids::read(layers));
    for (name, category) in &catalog.categories { writeln!(out, "raid category {name} | {} | {} | {} | {}", category.name, show_items(&category.visible), show_items(&category.available), category.free_targeting).unwrap(); }
    for kind in &catalog.types { writeln!(out, "raid {} | {}", kind.name, show_raid(kind).join(" | ")).unwrap(); }
    for name in &catalog.refused { writeln!(out, "raid refused | {name}").unwrap(); }
    for (name, why) in &catalog.unsupported { writeln!(out, "raid unsupported | {name} | {}", one_line(why)).unwrap(); }
    for kind in &catalog.uncertain { writeln!(out, "raid uncertain | {} | {:?} | {} | {}", kind.name, kind.kind, one_line(&kind.reason), kind.declarations.iter().map(|kind| show_raid(kind).join(" / ")).collect::<Vec<_>>().join(" // ")).unwrap(); }
    notes(out, "raid", &catalog.misreads);
    let database = equipment::Database::shared(layers, defines::read).unwrap();
    writeln!(out, "raid caps | {}", said(catalog.essential_caps(&database), |caps| caps.iter().map(|(name, most)| format!("{} {most}", String::from_utf8_lossy(name))).collect::<Vec<_>>().join(", "))).unwrap();
    let numbers = defines::read(layers).unwrap();
    writeln!(out, "raid looks | {}", said(RaidGraphicsDefines::read(&numbers), |d| {
        let mut floats: Vec<f32> = [d.preparing_color, d.ready_color, d.active_color].concat();
        floats.extend([d.ballistic_shape, d.ballistic_max_height, d.ballistic_max_segment_length, d.air_height, d.air_source_steepness, d.air_source_length, d.air_target_steepness, d.air_target_length, d.air_max_segment_length, d.unit_base_scale]);
        floats.extend(d.unit_offset);
        let path = |p: &raids::PathArrowDefines| format!("{} {} {}", p.subdivisions, p.sharp_turn_smoothness.to_bits(), p.use_midpoints);
        format!("{:?} {} {} {} {} {}", floats.iter().map(|x| x.to_bits()).collect::<Vec<_>>(), d.ballistic_max_segments, d.air_max_segments, path(&d.naval), path(&d.land), d.speed_multiplier_raw)
    })).unwrap();
}
fn name_groups(out: &mut String, layers: &ResolvedLayers) {
    let groups = tried!(out, "name groups", Groups::read(layers));
    notes(out, "name group", &groups.warnings);
    for (name, why) in groups.refused() { writeln!(out, "name group refused | {name} | {why}").unwrap(); }
    for key in ["GER_INF_01", "GER_Inf_01", "USA_INF_01", "SOV_INF_01", "no such group", ""] { for order in [-1, 0, 1, 3, 77] { for ordered in [false, true] { writeln!(out, "name {key} {order} {ordered} | {}", said(groups.name(key, order, ordered), |name| one_line(&name))).unwrap(); } } }
}

fn abilities_told(out: &mut String, layers: &ResolvedLayers) {
    let all = tried!(out, "abilities", abilities::read(layers));
    notes(out, "ability", &all.warnings);
    for (token, definition) in &all.definitions {
        let adjusters: Vec<String> = definition.adjusters.iter().map(|a| format!("{} {} {} {}", a.key, a.attack, a.defence, a.movement)).collect();
        writeln!(out, "ability {} | {} {} {} | {} | {} | {}", String::from_utf8_lossy(token), option(all.sprite(token), |sprite| sprite.to_owned()), option(all.name_key(token), |key| key.to_owned()), String::from_utf8_lossy(&definition.description), definition.modifiers.iter().map(show_modifiers).collect::<Vec<_>>().join(" "), adjusters.join(", "), definition.effects.iter().map(|items| show_items(items)).collect::<Vec<_>>().join(" / ")).unwrap();
    }
}
fn categories_told(out: &mut String, layers: &ResolvedLayers) {
    let categories = tried!(out, "categories", state_categories::read(layers));
    for note in &categories.notes { writeln!(out, "category note | {}", one_line(note)).unwrap(); }
    for name in categories.names.iter().map(Vec::as_slice).chain([b"none such".as_slice()]) {
        let bits = |color: [f32; 4]| format!("{:?}", color.map(f32::to_bits));
        writeln!(out, "category {} | {} | {}", String::from_utf8_lossy(name), said(categories.find(&name.to_ascii_uppercase()), |found| option(found, |found| String::from_utf8_lossy(found).into_owned())), said(categories.color(name), |color| option(color, bits))).unwrap();
    }
}
fn small_ones(out: &mut String, layers: &ResolvedLayers) {
    let areas = ProvinceAreas::read(layers).unwrap();
    writeln!(out, "areas | {} {} {}", areas.land.len(), areas.land.iter().sum::<i64>(), sha(areas.land.iter().map(|area| format!("{area} ")).collect::<String>().as_bytes())).unwrap();
    writeln!(out, "sea | {}", said(naval_combat_defines::read(layers), |d| format!("{:?} {:?} {:?} {} {} {:?} {} {} {} {:?} {:?}", d.summary_fixed, d.summary_integer, d.silhouette_planes, d.screen_cap_reduction_factor, d.plane_stacking_penalty_effect, d.sortie_stance_ratios, d.base_carrier_sortie_efficiency, d.selected_sortie_initial_time, said(d.piercing.clone(), |p| format!("{:?} {:?}", p.thresholds, p.critical_values)), d.positioning_impacts, [-1, 0, 2, 99].map(|mission| d.mission_factor(mission))))).unwrap();
    let default_map = terrain::read_default_map(layers).unwrap();
    let provinces = map::load_definitions(layers).unwrap();
    let continents = context::Content::load(layers, &default_map, &provinces, &defines::read(layers).unwrap()).unwrap();
    for state in 0..1_200 { writeln!(out, "continent {state} | {}", said(continents.state_continent(state), |name| option(name, |name| name))).unwrap(); }
}

fn show_branch(branch: &CandidateBranch) -> String { format!("{} {} {}", branch.truncated, branch.items.len(), branch.items.join(" ")) }
fn show_plan(plan: &SinglePlan) -> String { format!("{} | {} | {}", plan.branches.iter().map(show_branch).collect::<Vec<_>>().join(" // "), text(&plan.ambiguity), said(plan.resolve(|item| mixed(3, 202, item.len() as u64, item.as_bytes().first().copied().unwrap_or(0).into()) % 3 == 0), |item| text(&item))) }
pub fn pools(out: &mut String, layers: &ResolvedLayers) {
    let default_map = terrain::read_default_map(layers).unwrap();
    let mut warnings = Vec::new();
    let names = graphics::Names::read(layers, &default_map, &mut warnings).unwrap();
    for warning in &warnings { writeln!(out, "pool warning | {}", one_line(warning)).unwrap(); }
    writeln!(out, "pool names | {:?} | {:?}", names.countries, names.continents).unwrap();
    let content = tried!(out, "pools", graphics::Content::load(layers, &names));
    let models: Vec<_> = content.models().collect();
    for model in &models { writeln!(out, "model | {} | {} | {} | {}", model.bucket, model.equipment, model.file, model.model).unwrap(); }
    for (file, why) in content.refusals() { writeln!(out, "pool refusal | {file} | {}", one_line(&why)).unwrap(); }
    let mut kinds: Vec<&str> = models.iter().map(|model| model.equipment).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let countries: Vec<&str> = names.countries.iter().map(String::as_str).collect();
    let continents: Vec<&str> = names.continents.iter().map(String::as_str).collect();
    let mut random = Random(0x1212_3434_5656_7878);
    for turn in 0..20_000 {
        let kind = |random: &mut Random| { let name = kinds[random.below(kinds.len())]; if random.below(8) == 0 { name.to_ascii_uppercase() } else { name.to_owned() } };
        let equipment = kind(&mut random);
        let archetype = (random.below(2) == 0).then(|| kind(&mut random));
        let family = (random.below(3) == 0).then(|| if random.below(4) == 0 { equipment.clone() } else { kind(&mut random) });
        let family_archetype = (random.below(2) == 0).then(|| kind(&mut random));
        let subunit = [None, Some("infantry"), Some("Light_Armor")][random.below(3)];
        let ideology = [None, Some("fascism"), Some("Communism"), Some("democratic")][random.below(4)];
        let culture = [None, Some("western_european_gfx"), Some("asian_gfx")][random.below(3)];
        let country = (random.below(6) > 0).then(|| countries[random.below(countries.len())]);
        let faction_tags: Vec<String> = (0..random.below(3)).map(|_| countries[random.below(countries.len())].to_owned()).collect();
        let capital_continent = match random.below(4) { 0 => Err("the capital is unknown"), 1 => Ok(None), _ => Ok(Some(continents[random.below(continents.len())])) };
        let context = Context { equipment: &equipment, archetype: archetype.as_deref(), family: family.as_deref().map(|name| (name, family_archetype.as_deref())), subunit, ideology, culture, country, faction_tags: &faction_tags, capital_continent };
        let has_dlc = |name: &str| match mixed(turn, 203, name.len() as u64, 0) % 9 { 0 => None, x => Some(x % 2 == 0) };
        writeln!(out, "{turn} models {equipment} {} | {}", option(country, |tag| tag.to_owned()), said(content.lookup(&context, has_dlc, |name| mixed(turn, 204, name.len() as u64, 0) % 4 > 0), |all| all.iter().map(|one| format!("{} {}", one.entity, one.weight)).collect::<Vec<_>>().join(" "))).unwrap();
        writeln!(out, "{turn} icons | {}", said(content.lookup_icon_plan(&context, has_dlc), |plan| show_plan(&plan))).unwrap();
        writeln!(out, "{turn} own | {}", said(content.aircraft_override(&context, &has_dlc, |name| mixed(turn, 205, name.len() as u64, 0) % 3 == 0), |name| text(&name))).unwrap();
        writeln!(out, "{turn} first | {}", said(content.find_icon_known_continent(&context, has_dlc, |name| match mixed(turn, 206, name.len() as u64, 0) % 12 { 0 => Err(format!("{name} is broken")), 1..=5 => Ok(Some(name.to_owned())), _ => Ok(None) }), |name| text(&name))).unwrap();
        writeln!(out, "{turn} continents | {:?}", content.relevant_icon_continents(&context, has_dlc)).unwrap();
        let assumed = (random.below(3) > 0).then(|| continents[random.below(continents.len())]);
        writeln!(out, "{turn} branch | {}", said(content.lookup_icon_branch(&context, assumed, has_dlc), |branch| show_branch(&branch))).unwrap();
    }
}

pub fn answers(out: &mut String, layers: &ResolvedLayers, user: &Path) {
    let _ = KeyNameProducts::read(layers, |layers| defines::read(layers)).unwrap();
    focuses(out, layers);
    raids_told(out, layers);
    name_groups(out, layers);
    abilities_told(out, layers);
    categories_told(out, layers);
    small_ones(out, layers);
    pools(out, layers);
    super::rest::resources(out, layers);
    for user in std::iter::once(user.to_owned()).chain(super::rest::players(user.ancestors().nth(2).unwrap())) { writeln!(out, "layered binds {} | {}", user.file_name().unwrap().display(), said(keybinds::read_layered(layers, &user), |binds| super::rest::show_binds(&binds))).unwrap(); }
}
