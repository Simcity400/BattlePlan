//! What works on plain values: resources of a state, tokens, the list of aircraft, findings.
use super::{Random, one_line, option, read_blocks, said, write_blocks};
use aircraft_catalogue::{AircraftEntry, AircraftKind, CatalogueIndex, CatalogueQuery, Origin, OriginFilter, PresentationVersion, Reference, Refusal, RefusalKind};
use content_reader_equipment_graphics::equipment_graphics::{Candidate, insert_legacy};
use content_reader_parser::parser::Operator;
use content_reader_raids::raids::RaidArrowKind;
use dashboard_tables::{fixed_round, fold_token, state_resources as state, table_access::TokenKeys};
use std::{fmt::Write as _, path::Path};

/// Words from which names, titles and spellings are put together.
const WORDS: [&str; 24] = ["GER", "ger", "fighter", "Fighter", "_entity", "-mesh", "_", "bf", "109", " ", "ä", "É", "ß", "İ", ".", "FACTION_AXIS", "europe", "l_", "a", "B", "ı", "\u{1f600}", "mesh", "_mesh"];
fn word(random: &mut Random) -> String { (0..random.below(6)).map(|_| WORDS[random.below(WORDS.len())]).collect() }

pub fn inputs(work: &Path) {
    let mut random = Random(0x7777_1234_9999_0001);
    let blocks: Vec<Vec<u8>> = (0..12_000).map(|_| word(&mut random).into_bytes()).collect();
    write_blocks(&blocks, &work.join("spelled.bin"));
}

fn amount(random: &mut Random) -> i64 {
    let x = random.next() as i64;
    match random.below(8) { 0 => 0, 1 => x, 2 => -100_000, 3 => i64::MAX, 4 => x >> 32, _ => x >> 44 }
}
fn entries(words: &[String], random: &mut Random) -> Vec<AircraftEntry> {
    let pick = |random: &mut Random| words[random.below(words.len())].clone();
    (0..random.below(40)).map(|_| {
        let references = (0..random.below(4)).map(|_| match random.below(5) {
            0 => Reference::Pool { bucket: pick(random), equipment: pick(random), file: pick(random) },
            1 => { let prefix = (random.below(2) == 0).then(|| pick(random)); Reference::Ladder { key: pick(random), prefix } }
            2 => Reference::Design { equipment: pick(random) },
            3 => Reference::CloneOf { of: pick(random) },
            _ => Reference::ClonedBy { by: pick(random) },
        }).collect();
        let name = pick(random);
        let titles = (0..random.below(3)).map(|_| pick(random)).collect();
        let variants = (0..random.below(3)).map(|_| pick(random)).collect();
        let refusal = (random.below(3) == 0).then(|| Refusal { kind: [RefusalKind::Unregistered, RefusalKind::Declaration, RefusalKind::NoGeometry, RefusalKind::OutsideReplay][random.below(4)], reason: "why".into() });
        AircraftEntry { kind: AircraftKind::Entity, label: String::new(), titles, variants, country: None, references, refusal, origin: origin(random), name }
    }).collect()
}
fn origin(random: &mut Random) -> Option<Origin> {
    match random.below(6) { 0 => None, 1 => Some(Origin::Game { dlc: Some("Two".into()) }), 2 | 3 => Some(Origin::Game { dlc: None }), x => Some(Origin::Mod { id: x.to_string(), name: format!("Mod {}", random.below(2)) }) }
}
fn show_origin(origin: &Origin) -> String { match origin { Origin::Game { dlc } => format!("game {}", option(dlc.clone(), |dlc| dlc)), Origin::Mod { id, name } => format!("mod {id} {name}") } }

pub fn answers(out: &mut String, work: &Path) {
    let mut random = Random(0x4242_4242_1357_2468);
    for at in 0..40_000 {
        let infrastructure = |random: &mut Random| (random.below(3) > 0).then(|| (random.next() as i32 >> (random.below(32) as u32), amount(random)));
        let stored = (random.below(5) > 0).then(|| [amount(&mut random), amount(&mut random), amount(&mut random), amount(&mut random)]);
        let origin = (random.below(3) > 0).then(|| (infrastructure(&mut random), random.below(2) == 0));
        let (template, gate, global, bonuses, grants) = (amount(&mut random), random.below(2) == 0, amount(&mut random), [amount(&mut random), amount(&mut random)], amount(&mut random));
        let operands = state::resource_operands(template, stored, gate, global, origin, bonuses, grants);
        let total = state::state_resource_amount(&operands);
        let wanted = random.next() as i32 >> 20;
        writeln!(out, "{at} state | {} {} {} | {} {} {}", state::base_amount(&operands), total, state::infrastructure_factor(origin.and_then(|origin| origin.0), bonuses[0]), state::resource_comparison(total, Operator::Less, wanted), state::resource_comparison(total, Operator::Greater, wanted), state::resource_comparison(total, Operator::Equals, wanted)).unwrap();
        let buildings: Vec<(u32, i16)> = (0..random.below(5)).map(|_| (random.below(4) as u32, random.next() as i16 >> random.below(14))).collect();
        let overrides: Vec<(u32, u32, u32, u32, i64)> = (0..random.below(6)).map(|at| (at as u32, random.below(4) as u32, random.below(3) as u32, random.below(3) as u32, amount(&mut random))).collect();
        let grant = [None, Some(amount(&mut random)), Some(amount(&mut random)), Some(100_000)];
        writeln!(out, "{at} grants | {} | {}", said(state::building_grants_from(&buildings, &overrides, at as u32 % 3, |building| if building == 3 && at % 7 == 0 { Err("unknown".to_owned()) } else { Ok(grant[building as usize]) }), |v| v.to_string()), fixed_round(total)).unwrap();
    }
    let words: Vec<String> = read_blocks(&work.join("spelled.bin")).into_iter().map(|word| String::from_utf8(word).unwrap()).collect();
    for (at, word) in words.iter().enumerate() { writeln!(out, "{at} word | {} | {}", one_line(&fold_token(word)), one_line(&aircraft_catalogue::model_label(word))).unwrap(); }
    for (turn, some) in words.chunks(60).enumerate() {
        let keys = TokenKeys::new(some);
        writeln!(out, "{turn} ambiguous | {:?}", keys.ambiguous().collect::<Vec<_>>()).unwrap();
        for word in some.iter().take(20).flat_map(|word| [word.clone(), word.to_uppercase(), format!("{word}x")]) { writeln!(out, "{turn} key | {:?} | {}", keys.keys(&word), said(keys.resolve(&word), |key| option(key, |key| one_line(key)))).unwrap(); }
        let version = PresentationVersion { recording_revision: "r".into(), content_stack_key: [7; 32], visual_mods: vec![], visual_revision: "v".into(), language: "english".into() };
        let available: Vec<Origin> = (0..random.below(6)).filter_map(|_| origin(&mut random)).collect();
        let index = CatalogueIndex::new(version, entries(some, &mut random), available, vec!["b".into(), "a".into(), "b".into()]);
        writeln!(out, "{turn} listed | {} | {} | {:?}", index.len(), index.origins().iter().map(show_origin).collect::<Vec<_>>().join(", "), index.warnings()).unwrap();
        for entry in index.entries() { writeln!(out, "{turn} entry | {} | {:?} | {} | {}", one_line(&entry.name), entry.also_titles(), option(aircraft_catalogue::country_tag(&entry.references), |tag| tag), entry.origin.as_ref().map_or("-".into(), |origin| format!("{} {:?}", show_origin(origin), origin.source_text()))).unwrap(); }
        for entry in index.entries() { writeln!(out, "{turn} found | {} | {} | {:?}", entry.is_flyable(), entry.refusal.as_ref().map_or("-", |own| own.kind.picker_text()), index.entry_by_name(&entry.name).map(|own| &own.titles)).unwrap(); }
        writeln!(out, "{turn} found | {}", index.entry_by_name("nobody").is_some()).unwrap();
        for _ in 0..12 {
            let query = CatalogueQuery { query: if random.below(3) == 0 { String::new() } else { some[random.below(some.len())].clone() }, first: random.below(8) as u32, count: random.below(6) as u32, origin: match random.below(7) { 0 => Some(OriginFilter::Game), 1 => Some(OriginFilter::Modded), 2 => Some(OriginFilter::Mod("4".into())), 3 => Some(OriginFilter::Unknown), _ => None } };
            writeln!(out, "{turn} page | {}", said(index.page(&query), |page| format!("{} {} {} {} {} | {} | {:?} | {}", page.matching, page.found, page.flyable, page.first, page.refused_count(), page.entries.iter().map(|entry| one_line(&entry.name)).collect::<Vec<_>>().join("/"), page.refusals.iter().map(|refusal| (refusal.label, refusal.count)).collect::<Vec<_>>(), page.origins.iter().map(|origin| format!("{} {}", show_origin(&origin.origin), origin.count)).collect::<Vec<_>>().join("/")))).unwrap();
        }
    }
    let mut random = Random(0x0246_8135_7913_5791);
    for turn in 0..400 {
        let mut all = Vec::new();
        let put: Vec<bool> = (0..random.below(14)).map(|_| { let entity = words[random.below(30)].clone(); insert_legacy(&mut all, Candidate { entity, weight: random.below(4) as i64 * 100_000 }) }).collect();
        writeln!(out, "{turn} legacy | {put:?} | {}", all.iter().map(|one| format!("{} {}", one_line(&one.entity), one.weight)).collect::<Vec<_>>().join("/")).unwrap();
    }
    writeln!(out, "arrows | {:?}", RaidArrowKind::ALL.map(RaidArrowKind::arrow_type)).unwrap();
}
