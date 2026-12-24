//! What the Rust app's readers of politics and of military content answer for one user folder, a line for each thing
//! asked. `content.blood` writes the same lines. First it writes down the names that both sides ask for.
use content_reader_key_names::key_name_products::KeyNamesExt as _;
use content_reader_layers::ResolvedLayers;
use content_reader_military::{combat_tactics, doctrines, industrial_organisations, intelligence, leader_traits, mio_traits, scientist_traits, special_projects, technology, technology_sharing, unit_medals};
use content_reader_parser::{parser::{Item, Value}, tokens::Token};
use content_reader_politics::{autonomy, collections, country_scorers, decisions, dynamic_modifiers, faction_goals, faction_templates, faction_upgrades, idea_names, ideas, names, occupation_laws, occupation_modifiers, opinion_modifiers, power_balance, script_constants, static_modifiers};
use content_reader_script::modifiers;
use sha2::{Digest as _, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, fmt::{Debug, Display, Write as _}, fs, path::Path};

/// A folder, and down to which depth its names are asked for.
const ASKED: [(&str, usize); 25] = [
    ("common/autonomous_states", 2), ("common/collections", 1), ("common/scorers/country", 1), ("common/decisions", 2), ("common/dynamic_modifiers", 1), ("common/factions/goals", 1),
    ("common/factions/templates", 1), ("common/factions/member_upgrades", 1), ("common/ideas", 3), ("common/idea_tags", 2), ("common/occupation_laws", 1), ("common/resistance_compliance_modifiers", 1),
    ("common/opinion_modifiers", 2), ("common/bop", 2), ("common/script_constants", 3), ("common/modifiers", 1), ("common/combat_tactics.txt", 1), ("common/doctrines", 1),
    ("common/military_industrial_organization", 1), ("common/operations", 1), ("common/operation_tokens", 1), ("common/operation_phases", 1), ("common/intelligence_agency_upgrades", 2), ("common/country_leader", 2),
    ("common/technologies", 2),
];
const MORE: [(&str, usize); 6] = [("common/scientist_traits", 1), ("common/special_projects", 1), ("common/technology_sharing", 2), ("common/unit_medals", 2), ("common/technology_tags", 2), ("common/units/equipment", 2)];

fn keys(items: &[Item], depth: usize, before: &str, out: &mut BTreeSet<String>) {
    for item in items {
        let Some(key) = &item.key else { continue };
        let Ok(key) = std::str::from_utf8(key) else { continue };
        let path = if before.is_empty() { key.to_owned() } else { format!("{before}.{key}") };
        out.insert(path.clone());
        if depth > 1 && let Value::Block(inside) = &item.value { keys(inside, depth - 1, &path, out); }
    }
}
/// A name for each key, at the deeper levels with those around it: `outer.inner`.
fn asked(mounted: &ResolvedLayers) -> BTreeMap<&'static str, Vec<String>> {
    let mut all = BTreeMap::new();
    let paths = mounted.descriptor_paths("common", &[".txt"]).unwrap();
    for (folder, depth) in ASKED.into_iter().chain(MORE) {
        let mut found = BTreeSet::new();
        for path in &paths {
            let text = path.text().to_ascii_lowercase();
            if text != folder && !text.starts_with(&format!("{folder}/")) { continue; }
            let Ok(bytes) = path.read(mounted) else { continue };
            if let Ok((document, _)) = content_reader_parser::parser::parse_unclosed(&bytes) { keys(&document.items, depth, "", &mut found); }
        }
        let mut list: Vec<String> = found.into_iter().filter(|name| !name.contains(['\n', '\r', '\t'])).collect();
        let other: Vec<String> = list.iter().step_by(9).map(|name| name.to_ascii_uppercase()).collect();
        list.extend(other);
        list.extend(["no_such_name".to_owned(), String::new(), "1abc".to_owned()]);
        all.insert(folder, list);
    }
    all
}

pub struct Out(pub String);
impl Out {
    pub fn show(&mut self, title: &str, x: &impl Debug) { writeln!(self.0, "{title} | {x:?}").unwrap(); }
    pub fn say(&mut self, title: &str, name: &str, what: &str) { writeln!(self.0, "{title} | {name:?} | {what:?}").unwrap(); }
    pub fn found<T: Debug, E: Display>(&mut self, title: &str, name: &str, x: Result<Option<T>, E>) {
        let what = match x { Ok(Some(own)) => seal(&own), Ok(None) => "none".into(), Err(why) => format!("!{why}") };
        self.say(title, name, &what);
    }
    /// The database, or nothing and why.
    pub fn read<T, E: Display>(&mut self, title: &str, x: Result<T, E>) -> Option<T> {
        match x { Ok(own) => Some(own), Err(why) => { self.say(title, "", &format!("!{why}")); None } }
    }
}
/// Stands for everything that a value holds.
pub fn seal(x: &impl Debug) -> String { Sha256::digest(format!("{x:?}").as_bytes())[..8].iter().map(|byte| format!("{byte:02x}")).collect() }
/// An answer that depends on nothing but the question, so that both sides give the same.
fn verdict(text: &str, seed: u8) -> u8 { Sha256::digest(text.as_bytes())[0].wrapping_add(seed) % 5 }
/// The last name of `outer.inner`.
fn last(name: &str) -> &str { name.rsplit('.').next().unwrap() }

pub fn content(mounted: &ResolvedLayers, list: &Path, out: &mut Out) {
    let asked = asked(mounted);
    let mut text = String::new();
    for (folder, names) in &asked { for name in names { writeln!(text, "{folder}\t{name}").unwrap(); } }
    fs::write(list, text).unwrap();
    let ask = |folder: &str| asked[folder].iter().map(String::as_str);
    politics(mounted, &ask, out);
    military(mounted, &ask, out);
}
pub fn rules(out: &Path) {
    let mut text = String::new();
    for (name, label, default, fulfilled) in power_balance::rules().unwrap() { writeln!(text, "{default}\t{fulfilled}\t{name}\t{label}").unwrap(); }
    fs::write(out, text).unwrap();
}

fn politics<'a, I: Iterator<Item = &'a str>>(mounted: &ResolvedLayers, ask: &impl Fn(&str) -> I, out: &mut Out) {
    let names = mounted.key_names(content_reader_defines::defines::read).unwrap();
    let defines = content_reader_defines::defines::read(mounted).unwrap();
    let registry = |key: &[u8]| modifiers::registered(key, Some(&names));
    if let Some((states, notes)) = out.read("autonomy", autonomy::read(mounted)) {
        out.show("autonomy", &states);
        out.show("autonomy notes", &notes);
        out.show("autonomy order", &states.ordered());
        out.show("autonomy gap", &states.gap());
        for name in ask("common/autonomous_states") { out.found("autonomy", last(name), states.get(last(name)).map_err(ToString::to_string)); }
    }
    if let Some(database) = out.read("collections", collections::read(mounted, &names)) {
        out.show("collections", &database);
        for name in ask("common/collections") {
            let item = Item { key: None, key_quoted: false, operator: content_reader_parser::parser::Operator::Equals, value: Value::Scalar(name.into()), kind: content_reader_parser::parser::Kind::Bare };
            let input = Item { key: Some(b"input".to_vec()), value: Value::Scalar(format!("collection:{name}").into_bytes()), ..item.clone() };
            let around = Item { key: Some(b"every_collection".to_vec()), value: Value::Block(vec![input.clone()]), kind: content_reader_parser::parser::Kind::Open, ..item.clone() };
            for (title, item) in [("collection", &item), ("collection input", &input), ("collection around", &around)] {
                out.found(title, name, collections::compile(item, Some(&database)).map(Some));
                out.found(title, name, collections::compile(item, None).map(Some));
            }
        }
    }
    if let Some(database) = out.read("scorers", country_scorers::read(mounted, &names)) {
        out.show("scorers", &database);
        for name in ask("common/scorers/country") { out.found("scorer", name, database.get(name.as_bytes())); }
    }
    for folder in ["common/scorers/country", "common/decisions"] {
        for path in mounted.directory_files(folder, ".txt").unwrap() {
            if let Ok((document, _)) = content_reader_parser::parser::parse_unclosed(&path.read(mounted).unwrap()) { targets(&document.items, out); }
        }
    }
    for (title, read) in [("decisions", decisions::read(mounted)), ("decisions stripped", decisions::read_stripped(mounted))] {
        let Some(database) = out.read(title, read) else { continue };
        for (id, decision) in &database.entries { out.show(title, &(id, decision)); }
        let mut rest = database.clone();
        rest.entries.clear();
        out.show(title, &rest);
        match database.roster() { Ok(all) => out.show(title, &all.count()), Err(why) => out.say(title, "roster", &format!("!{why}")) }
        for name in ask("common/decisions") {
            out.found("decision category", last(name), database.category(last(name).as_bytes()));
            out.found("decision", last(name), database.decision(last(name).as_bytes()));
            let Ok(Some(decision)) = database.decision(last(name).as_bytes()) else { continue };
            for seed in 0..3 {
                let cosmetic = ["", "GER_x", "ABC"][seed];
                out.found("decision name", last(name), decision.name_key("GER", cosmetic, "fascism", |key| verdict(key, seed as u8) == 0).map(Some));
                out.found("decision sprites", last(name), decision.sprite_candidates([None, Some(""), Some("own")][seed]).map(Some));
            }
        }
    }
    if let Some(database) = out.read("dynamic", dynamic_modifiers::read(mounted)) {
        out.show("dynamic", &database.definitions);
        out.show("dynamic notes", &database.notes);
        for name in ask("common/dynamic_modifiers") {
            let found = database.find(name);
            if let Ok(Some(dynamic)) = &found {
                for seed in 0..3 {
                    let checked = dynamic.check_description(|key| match verdict(&String::from_utf8_lossy(key), seed) { 0 => Ok(false), 1 => Err("not recorded".into()), _ => Ok(true) });
                    out.found("dynamic description", name, checked.map(|()| None::<u8>));
                }
            }
            out.found("dynamic", name, found);
        }
    }
    if let Some(catalog) = out.read("goals", faction_goals::read(mounted)) {
        out.show("goals", &catalog);
        for name in ask("common/factions/goals").chain(ask("common/factions/templates")) { out.found("goal", name, catalog.get(name)); }
    }
    let localisation = content_reader_localisation::localisation::read(mounted, "english").unwrap();
    if let Some(catalog) = out.read("templates", faction_templates::read(mounted)) {
        out.show("templates", &catalog);
        for name in ask("common/factions/templates") {
            out.found("template", name, catalog.get(name));
            out.found("template icon", name, catalog.icon(name));
            if let Ok(Some(bound)) = catalog.get(name) {
                for seed in 0..3 {
                    let text = faction_templates::bound_name(bound, &localisation, |key| match verdict(&String::from_utf8_lossy(key), seed) { 0 => Ok(None), 1 => Err("no token".into()), n => Ok(Some(u32::from(n))) });
                    out.say("template name", name, &text.unwrap_or_else(|why| format!("!{why}")));
                }
            }
        }
    }
    if let Some(catalog) = out.read("upgrades", faction_upgrades::cached(mounted)) {
        out.show("upgrades", &*catalog);
        for name in ask("common/factions/member_upgrades") {
            out.found("upgrade", name, catalog.upgrade(name.as_bytes()).map(Some));
            out.found("upgrade group", name, catalog.group(name.as_bytes()).map(Some));
            out.found("upgrade name", name, catalog.screen_name(name.as_bytes()).map(Some));
        }
    }
    let lists = out.read("names", names::read(mounted)).unwrap_or_default();
    out.show("names", &lists);
    let officers = defines.strings("NCharacter", "OFFICER_CORP_ADVISOR_ENTRIES_IN_MENU").unwrap();
    out.show("officers", &officers);
    if let Some(tags) = out.read("idea tags", ideas::read_tags(mounted)) {
        out.show("idea tags", &tags);
        out.show("idea tags", &tags.categories());
        for name in ask("common/idea_tags") { out.found("idea tag", last(name), tags.resolve(last(name)).map_err(ToString::to_string)); }
    }
    if let Some((content, advisors, notes)) = out.read("ideas", ideas::read(mounted, &officers)) {
        out.show("ideas", &content);
        out.show("idea notes", &notes);
        let (tokens, gap) = advisors.advisor_tokens();
        out.show("advisors", &(tokens.map(ToString::to_string).collect::<Vec<_>>(), gap));
        let (tokens, gap) = content.tokens();
        out.show("idea tokens", &(tokens.collect::<Vec<_>>(), gap));
        let fixed = content.to_static_lookup();
        for name in ask("common/ideas") {
            let name = last(name);
            let found = content.idea(name).map_err(ToString::to_string);
            let look = idea_names::CountryLook { name_tag: "GER", original_or_own_tag: Ok("GER"), cosmetic_tag: "", civil_war: Ok(false) };
            let looks = [None, Some(look), Some(idea_names::CountryLook { name_tag: "SOV", original_or_own_tag: Err("no original tag"), cosmetic_tag: "GER_x", civil_war: Err("no wars") })];
            if let Ok(Some(idea)) = &found {
                out.show("idea sprite", &(idea.sprite(), idea.sprite_candidates(None), idea.sprite_candidates(Some("GER"))));
                for (slot, look) in looks.into_iter().enumerate() {
                    let country = idea_names::IdeaCountry { tag: "GER", slot: slot as u32 * 7 + 1, look };
                    out.found("idea name", name, idea_names::idea_name(&content, &lists, &localisation, name, country).map(Some));
                    out.found("idea name fixed", name, idea_names::idea_name_static(&fixed, &lists, &localisation, name, country).map(Some));
                }
            }
            out.found("idea", name, found);
            let found = fixed.idea(name).map_err(ToString::to_string);
            if let Ok(Some(idea)) = &found { out.show("fixed idea", &(&idea.token, idea.group, fixed.group_of(idea), &idea.name, &idea.picture, idea.law, idea.designer, idea.level, idea.position, idea.sprite(), idea.sprite_candidates(Some("GER")))); }
            out.found("fixed idea", name, found.map(|idea| idea.map(|idea| idea.token.clone())));
        }
        for name in ask("common/idea_tags").map(last) {
            let (laws, gap) = content.laws(name);
            out.show("idea laws", &(name, laws.iter().map(|idea| &idea.token).collect::<Vec<_>>(), gap));
        }
    }
    if let Some(laws) = out.read("laws", occupation_laws::read(mounted)) {
        out.show("laws", &(&laws.definitions, &laws.warnings));
        for name in ask("common/occupation_laws") { out.found("law", name, laws.find(name)); }
    }
    if let Some(definitions) = out.read("compliance", occupation_modifiers::read(mounted)) {
        out.show("compliance", &definitions);
        for name in ask("common/resistance_compliance_modifiers") {
            if let Ok(Some(definition)) = definitions.find(name) { out.show("compliance core", &definition.kind.is_core()); }
            out.found("compliance", name, definitions.find(name));
        }
    }
    if let Some(database) = out.read("opinions", opinion_modifiers::read(mounted, &defines)) {
        out.show("opinions", &(&database.definitions, &database.notes));
        for name in ask("common/opinion_modifiers") { out.found("opinion", last(name), database.find(last(name))); }
    }
    for (title, read) in [("power balance", power_balance::read(mounted, &registry)), ("power balance texts", power_balance::read_descriptions(mounted))] {
        let Some(database) = out.read(title, read) else { continue };
        out.show(title, &database.notes);
        let all: Vec<&str> = ask("common/bop").map(last).collect();
        for name in &all {
            out.show(title, &(name, database.definition(name.as_bytes()), database.ranges(name.as_bytes())));
            let known = database.ranges(name.as_bytes()).is_some();
            for range in all.iter().step_by(if known { 1 } else { 40 }) { out.found(title, &format!("{name}/{range}"), database.range(name.as_bytes(), range.as_bytes())); }
        }
    }
    if let Some(constants) = out.read("constants", script_constants::read(mounted)) {
        for name in ask("common/script_constants") {
            let parts: Vec<&str> = name.split('.').collect();
            out.found("constant", name, constants.integer(&parts));
            out.found("constant fixed", name, constants.fixed(&parts));
            out.found("constant collection", name, constants.collection(&parts));
        }
    }
    let fixed: Vec<&str> = ask("common/modifiers").collect();
    if let Some(found) = out.read("static identifiers", static_modifiers::read_identifiers(mounted, &fixed)) { out.show("static identifiers", &found); }
    if let Some(blocks) = out.read("static blocks", static_modifiers::read_blocks(mounted, &fixed)) {
        out.show("static blocks", &blocks);
        let keys: Vec<(String, String)> = fixed.iter().zip(&blocks.blocks).flat_map(|(name, block)| {
            let mut keys: Vec<String> = block.as_ref().map(|block| block.values.iter().map(|value| value.key.clone()).collect()).unwrap_or_default();
            keys.push("no_such_key".into());
            keys.into_iter().map(|key| ((*name).to_owned(), key))
        }).collect();
        let requests: Vec<_> = keys.iter().map(|(modifier, key)| static_modifiers::Request { modifier, key }).collect();
        if let Some(values) = out.read("static values", static_modifiers::read(mounted, &requests)) { out.show("static values", &values); }
    }
    let descriptions = static_modifiers::Descriptions::default();
    for name in &fixed { out.found("static text", name, descriptions.get(mounted, name).map(Some)); }
    out.show("static texts", &descriptions.notes());
}

/// What every block would say if it were one of a map mode's choices.
fn targets(items: &[Item], out: &mut Out) {
    for item in items {
        if let Value::Block(inside) = &item.value {
            out.say("script targets", &String::from_utf8_lossy(item.key.as_deref().unwrap_or_default()), &seal(&country_scorers::script_targets(inside)));
            targets(inside, out);
        }
    }
}

/// `TraitName` as both sides can tell it.
#[derive(Debug)]
#[allow(dead_code)]
struct TraitShown<'a> {
    token: &'a str,
    name: &'a str,
    icon: &'a str,
    position: Option<[i32; 2]>,
    relative_position: &'a Option<String>,
    parents: &'a [mio_traits::ParentGroup],
    mutually_exclusive: &'a [String],
    equipment_types: &'a [Vec<u8>],
    special_background: bool,
    available: &'a [Item],
    visible: &'a [Item],
    bonuses: &'a [mio_traits::Bonus],
    organisation_modifiers: &'a modifiers::Modifiers,
    resolved: Vec<Result<modifiers::Modifiers, String>>,
    candidates: Vec<String>,
}
fn trait_shown<'a>(organisation: &str, own: &'a mio_traits::TraitName) -> TraitShown<'a> {
    let resolved = (0..3).map(|seed| own.resolved_organisation_modifiers(|name| match verdict(name, seed) { 0 => Err(format!("{name} is not known")), n => Ok(n % 2 == 0) }).map(|found| found.into_owned())).collect();
    let mut candidates = own.name_candidates(organisation, &own.token, None);
    candidates.extend(own.name_candidates(organisation, "other", Some("GER")));
    TraitShown {
        token: &own.token, name: &own.name, icon: &own.icon, position: own.position, relative_position: &own.relative_position, parents: &own.parents, mutually_exclusive: &own.mutually_exclusive,
        equipment_types: &own.equipment_types, special_background: own.special_background, available: own.available(), visible: own.visible(), bonuses: &own.bonuses, organisation_modifiers: &own.organisation_modifiers, resolved, candidates,
    }
}
fn organisations<'a>(mounted: &ResolvedLayers, names: impl Iterator<Item = &'a str>, out: &mut Out) {
    let Some(catalog) = out.read("organisations", mio_traits::read(mounted)) else { return };
    out.show("organisations", &(&catalog.refusals, &catalog.warnings));
    for name in names {
        let tree = match catalog.tree(name) { Ok(Some(tree)) => tree, other => { out.found("organisation", name, other.map(|_| None::<u8>)); continue; } };
        out.show("organisation", &(name, tree.available, tree.visible, tree.equipment_types, tree.research_categories, tree.background, tree.icon, tree.tree_header_texts));
        out.show("organisation first", &tree.initial.map(|own| trait_shown(name, own)));
        for own in tree.traits {
            out.show("organisation trait", &trait_shown(name, own));
            out.found("trait place", &own.token, catalog.position(name, &own.token));
            out.found("trait", &own.token, catalog.trait_definition(name, &own.token.to_ascii_uppercase()).map(|own| own.map(|own| trait_shown(name, own))));
        }
        out.found("trait place", "no_such_trait", catalog.position(name, "no_such_trait"));
        out.found("trait", "no_such_trait", catalog.trait_definition(name, "no_such_trait").map(|own| own.map(|own| own.token.clone())));
    }
}

fn military<'a, I: Iterator<Item = &'a str>>(mounted: &ResolvedLayers, ask: &impl Fn(&str) -> I, out: &mut Out) {
    let names = mounted.key_names(content_reader_defines::defines::read).unwrap();
    let registry = |key: &[u8]| modifiers::registered(key, Some(&names));
    let constants = script_constants::read(mounted).ok();
    if let Some(database) = out.read("tactics", combat_tactics::read(mounted)) { out.show("tactics", &database); }
    if let Some(database) = out.read("doctrines", doctrines::read(mounted)) { doctrine(&database, ask, out); }
    if let Some(database) = out.read("templates of organisations", industrial_organisations::read(mounted, &names)) {
        out.show("templates of organisations", &(&database.templates, &database.policies, &database.notes));
        for name in ask("common/military_industrial_organization") {
            out.found("template of organisation", name, database.template(name.as_bytes()).map(Some));
            out.found("names of organisation", name, database.display_fields(name.as_bytes()).map(Some));
            out.found("policy", name, database.policies.policy(name.as_bytes()).map(Some));
        }
    }
    organisations(mounted, ask("common/military_industrial_organization"), out);
    if let Some(read) = out.read("operations", intelligence::read(mounted)) {
        out.show("operations", &(&read.operations, &read.operation_refusals, &read.notes, &read.warnings));
        for name in ask("common/operations") { out.found("operation", name, read.operation(name)); }
    }
    if let Some(read) = out.read("operation tokens", intelligence::read_operation_tokens(mounted)) {
        out.show("operation tokens", &(&read.definitions, &read.refusals, &read.warnings));
        for name in ask("common/operation_tokens") { out.found("operation token", name, read.token(name)); }
    }
    if let Some(read) = out.read("operation phases", intelligence::read_operation_phases(mounted)) {
        out.show("operation phases", &(&read.definitions, &read.refusals, &read.warnings));
        for name in ask("common/operation_phases") {
            if let Ok(Some(phase)) = read.phase(name) { out.show("phase picture", &phase.map_sprite()); }
            out.found("operation phase", name, read.phase(name));
        }
    }
    if let Some(read) = out.read("agency", intelligence::read_agency_upgrades(mounted)) {
        out.show("agency", &(&read.branches, &read.definitions, &read.branch_definitions, &read.refusals, &read.warnings));
        for name in ask("common/intelligence_agency_upgrades") {
            let (branch, token) = name.split_once('.').unwrap_or(("", name));
            out.found("agency", name, read.upgrade(token));
            out.found("agency", name, read.global_upgrade(token));
            out.found("agency branch", name, read.branch_upgrade(branch, token));
            out.found("agency branches", name, read.upgrade_branches(token).map(Some));
        }
    }
    if let Some((traits, notes)) = out.read("traits", leader_traits::read(mounted)) {
        out.show("traits", &traits);
        out.show("trait notes", &notes);
        for (at, name) in ask("common/country_leader").enumerate() {
            out.found("leader trait", last(name), traits.get(last(name)).map_err(ToString::to_string));
            out.found("leader trait number", last(name), traits.first_ordinal(last(name)).map_err(ToString::to_string));
            out.found("leader trait token", last(name), traits.by_token(&Token::c_str(last(name).as_bytes())).map_err(ToString::to_string));
            out.found("leader trait at", last(name), Ok::<_, String>(traits.by_ordinal(at as u32)));
        }
    }
    if let Some((traits, notes)) = out.read("scientists", scientist_traits::read(mounted)) {
        out.show("scientists", &notes);
        for name in ask("common/scientist_traits") {
            if let Ok(Some(found)) = traits.get(name) {
                out.show("scientist trait", found);
                out.found("scientist trait key", name, found.display_key().map(Some));
            }
            out.found("scientist trait", name, traits.get(name));
        }
    }
    if let Some(catalog) = out.read("projects", special_projects::Catalog::read(mounted)) { projects(&catalog, constants.as_ref(), ask, out); }
    technologies(mounted, ask, out);
    if let Some(read) = out.read("sharing", technology_sharing::read(mounted)) {
        out.show("sharing", &(&read.groups, &read.refusals, &read.warnings));
        for name in read.groups.values().map(|group| group.token.to_ascii_uppercase()).chain(["no_such_group".into()]) { out.found("sharing", &name, read.group(&name)); }
    }
    if let Some(medals) = out.read("medals", unit_medals::Medals::load(mounted, &registry)) {
        out.show("medals", &medals);
        for (at, name) in ask("common/unit_medals").enumerate() {
            let place = medals.definitions.iter().position(|medal| medal.name.eq_ignore_ascii_case(last(name).as_bytes()));
            out.found("medal", last(name), medals.get(place.map_or(at as i32 - 1, |place| place as i32 + 1), last(name).as_bytes()).map(Some));
        }
    }
}

fn doctrine<'a, I: Iterator<Item = &'a str>>(database: &doctrines::Database, ask: &impl Fn(&str) -> I, out: &mut Out) {
    out.show("doctrines", &(&database.entries, &database.grand, &database.sub, &database.tracks));
    out.show("doctrine sources", &database.tactic_sources);
    out.show("doctrine looks", &(&database.folder_order, &database.folder_presentations, &database.grand_presentations, &database.sub_presentations, &database.track_presentations));
    out.show("doctrine notes", &database.notes);
    for name in ask("common/doctrines") {
        for kind in 0..3 {
            out.found("doctrine look", name, database.presentation(kind, name.as_bytes()));
            out.found("doctrine name", name, database.name(kind, name.as_bytes()));
        }
        out.found("doctrine folder look", name, database.folder_presentation(name.as_bytes()));
        for name in [name.to_owned(), format!("{name}_doctrine")] {
            out.found("doctrine folder", &name, database.folder(name.as_bytes()));
            out.found("doctrine folder exact", &name, database.folder_exact(name.as_bytes()));
        }
    }
    let Some(catalog) = &database.technologies else { return };
    for (at, definition) in catalog.definitions.iter().enumerate() {
        out.show("technology", definition);
        out.found("technology at", &at.to_string(), catalog.template(at as i32, &definition.id));
    }
    out.show("technology catalogue", &(&catalog.categories, &catalog.tactics, &catalog.effect_refusal, &catalog.notes, &catalog.refusal));
    for name in ask("common/technologies") { out.found("technology", last(name), catalog.get(last(name).as_bytes())); }
    for name in ask("common/technology_tags") { out.found("technology category", last(name), catalog.category(last(name).as_bytes())); }
    for name in catalog.categories.values() { let name = String::from_utf8_lossy(name).to_ascii_uppercase(); out.found("technology category", &name, catalog.category(name.as_bytes())); }
}

fn projects<'a, I: Iterator<Item = &'a str>>(catalog: &special_projects::Catalog, constants: Option<&content_reader_script::script_constants::Constants>, ask: &impl Fn(&str) -> I, out: &mut Out) {
    out.show("projects", catalog);
    for (name, project) in &catalog.projects {
        for constants in [constants, None] {
            out.found("project time", name, project.prototype_time(constants).map(Some));
            out.found("project complexity", name, project.complexity(constants, 7).map(Some));
        }
        for (at, reward) in project.reward_order.iter().enumerate() {
            let token = match reward { special_projects::RewardOccurrence::Inline(own) => own.token.clone(), special_projects::RewardOccurrence::Reference(token) => token.key().to_ascii_uppercase() };
            out.found("project reward", &token, catalog.reward_named(&name.to_ascii_uppercase(), &token).map(Some));
            out.found("project reward at", &token, catalog.reward_at(name, at as u32, &token).map(Some));
            out.found("project reward at", &token, catalog.reward_at(name, at as u32 + 1, &token).map(Some));
        }
        out.found("project reward", "no_such_reward", catalog.reward_named(name, "no_such_reward").map(Some));
    }
    out.found("project reward", "no_such_project", catalog.reward_named("no_such_project", "a").map(Some));
    out.found("specializations", "", catalog.specializations_in_order().map(Some));
    for name in ask("common/special_projects") { out.found("specialization", name, catalog.specialization(&Token::c_str(name.as_bytes()))); }
    let mut state = 1_u32;
    for count in (0..60).chain([100, 300, 1000, 5000]) {
        let tokens: Vec<u32> = (0..count).map(|_| { state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); if count % 2 == 0 { state >> 8 } else { state >> 26 } }).collect();
        out.show("specialization order", &special_projects::specialization_order(&tokens));
    }
}

fn technologies<'a, I: Iterator<Item = &'a str>>(mounted: &ResolvedLayers, ask: &impl Fn(&str) -> I, out: &mut Out) {
    let evaluate = |items: &[Item], seed: u8| match verdict(&format!("{items:?}"), seed) { 0 => Err("not decided".to_owned()), n => Ok(n % 2 == 0) };
    if let Some(database) = out.read("technologies", technology::Database::read(mounted)) {
        for template in &database.definitions { out.show("template", template); }
        out.show("technologies", &(&database.tokens, &database.equipment_warnings, &database.inventory_warnings, &database.unread, database.equipment()));
        for template in &database.definitions {
            let Ok(presentation) = &template.presentation else { continue };
            for seed in 0..10 {
                let resolve = |name: &str| match verdict(name, seed) { 0 => Err(format!("{name} is not known")), 1 => Ok(None), 2 => Ok(Some("shared".to_owned())), _ => Ok(Some(name.to_ascii_uppercase())) };
                out.found("template children", &template.token, presentation.children(|items| evaluate(items, seed), resolve).map(Some));
                out.found("template name", &template.token, presentation.name(|items| evaluate(items, seed), resolve).map(Some));
            }
        }
    }
    if let Some(read) = out.read("technology equipment", technology::read_equipment(mounted)) { out.show("technology equipment", &read); }
    presentations(out);
    if let Some(folders) = out.read("technology folders", technology::read_folders(mounted)) {
        out.show("technology folders", &folders);
        let some: BTreeSet<String> = ["No Step Back", "By Blood Alone", "Man the Guns", "Arms Against Tyranny"].map(str::to_owned).into();
        for folder in &folders.folders { out.show("technology folder", &(folder.shown(&some), folder.shown(&BTreeSet::new()))); }
    }
    for seed in 0..5 {
        let Some(enablers) = out.read("enablers", technology::read_enablers(mounted, |items| evaluate(items, seed))) else { continue };
        out.show("enablers", &enablers);
        for name in ask("common/units/equipment") { out.found("enabler", last(name), enablers.single(last(name))); }
    }
}
/// Technologies made up of few names and conditions, because real ones hardly ever have two of a name.
fn presentations(out: &mut Out) {
    let mut state = 7_u32;
    let mut below = |n: u32| { state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (state >> 16) % n };
    for at in 0..4000 {
        let equipment = (0..below(6)).map(|_| technology::EquipmentName {
            name: ["gun", "Gun", "GUN", "tank", "Tank", "plane"][below(6) as usize].into(),
            limits: (0..below(3)).map(|_| vec![Item { key: None, key_quoted: false, operator: content_reader_parser::parser::Operator::Equals, value: Value::Scalar(vec![b'0' + below(5) as u8]), kind: content_reader_parser::parser::Kind::Bare }]).collect(),
        }).collect();
        let own = technology::PresentationName { template: "tech".into(), equipment, force_small: below(20) == 0 };
        let mut asked = Vec::new();
        let resolve = |name: &str| { asked.push(name.to_owned()); match verdict(name, (at / 100) as u8) { 0 => Err(format!("{name} is not known")), 1 => Ok(None), 2 => Ok(Some("shared".to_owned())), _ => Ok(Some(name.to_ascii_uppercase())) } };
        let children = own.children(|items| match &items[0].value { Value::Scalar(text) if text[0] == b'0' => Ok(false), Value::Scalar(text) if text[0] == b'1' => Ok(true), Value::Scalar(text) => Err(format!("open {}", text[0])), _ => unreachable!() }, resolve);
        out.show("made up", &(children, asked));
    }
}
