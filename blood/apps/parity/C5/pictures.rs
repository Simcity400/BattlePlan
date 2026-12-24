use super::{Random, one_line, option, said};
use aircraft_catalogue::{AircraftEntry, CatalogueIndex, DesignRows, Origin, PresentationInput, PresentedCatalogue, RecordingIndex, Reference, VisualModKey, installed_entries};
use content_reader_gfx::gfx::{self, SpriteSet};
use content_reader_key_names::equipment::Database;
use content_reader_layers::{self as layers, ResolvedLayers, content::{facts::{self, Pack}, visual}};
use content_reader_localisation::localisation;
use content_reader_mesh::mesh::MeshProducts as _;
use replay_identity::{Dlc, Identity, Loaded, Mod, Roster, Verification};
use sha2::{Digest as _, Sha256};
use std::{collections::BTreeMap, fmt::Write as _, fs, path::Path, sync::{Arc, atomic::AtomicBool}};

fn show_sprite(set: &SpriteSet, name: &str) -> String {
    let sprite = said(set.find(name), |found| option(found, |own| format!("{} {} {} {} {} {} {}", one_line(&own.name), option(own.texture.as_ref(), |texture| one_line(texture)), own.frames, own.source_file, own.facts.load_type, own.facts.kind.keyword(), own.facts.refusals.len())));
    format!("{sprite} | {} | {} | {}", said(set.declared(name), |known| known.to_string()), option(set.refusal(name), |why| one_line(&why)), said(set.lookup(name), |own| own.frames.to_string()))
}
pub fn sprites(out: &mut String, layers: &ResolvedLayers) {
    let set = gfx::read(layers).unwrap();
    for line in &set.refused { writeln!(out, "refused | {}", one_line(line)).unwrap(); }
    writeln!(out, "misses | {}", option(set.misses(), one_line)).unwrap();
    let names: Vec<&str> = set.names().collect();
    writeln!(out, "names | {}", names.len()).unwrap();
    for (at, name) in names.iter().enumerate() {
        writeln!(out, "sprite {} | {}", one_line(name), show_sprite(&set, name)).unwrap();
        if at % 40 == 0 { let name = name.to_ascii_lowercase(); writeln!(out, "small {} | {}", one_line(&name), show_sprite(&set, &name)).unwrap(); }
    }
    for (name, why) in set.refused_names().filter(|(name, _)| !name.starts_with('\0')) {
        writeln!(out, "withheld {} | {} | {}", one_line(name), one_line(why), show_sprite(&set, name)).unwrap();
        let name = name.to_ascii_uppercase();
        writeln!(out, "large {} | {}", one_line(&name), show_sprite(&set, &name)).unwrap();
    }
    for name in ["", "GFX_no such sprite", "GFX_flag\0GER"] { writeln!(out, "none {} | {}", one_line(name), show_sprite(&set, name)).unwrap(); }
}
/// What a recording keeps of the made game with its mod.
fn record_made(game: &Path, user: &Path, cache: &Path, pack: &Path) {
    let found = layers::gather(&layers::GatherOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into(), dlc_order: None }).unwrap();
    let identity = Identity {
        game_version: "1".into(), exe_hash: Sha256::digest(fs::read(game.join("hoi4.exe")).unwrap()).into(), exe_size: 1, vanilla_hash: found.vanilla_hash, dlc: found.dlc.clone(), mods: found.mods.clone(),
        coverage_policy: 1, language: found.language.clone(), recorder_version: "1".into(), collector_hash: [1; 32], verification: Verification::Unchecked,
    };
    let source = facts::Source { layers: &found.layers, withheld: BTreeMap::new(), loaded: Loaded::default() };
    fs::write(pack, facts::write_manifest_only(&source, &identity, Err("no tables".into()), "no equipment").unwrap().0).unwrap();
}
pub fn unproven(work: &Path, game: &str, which: &str) -> ResolvedLayers {
    let (game, user, file) = if which == "made" { (work.join("made-game"), "refused", "pack-made.bin") } else { (game.into(), "campaign", "pack.bin") };
    let (user, file) = (work.join("stacks").join(user), work.join(file));
    if which == "made" { record_made(&game, &user, &work.join("cache"), &file); }
    let bytes = fs::read(file).unwrap();
    let length = bytes.len() as u64;
    let pack = Pack::open(Arc::new(bytes), 0, length).unwrap();
    let of = |role| pack.layers.iter().filter(move |layer| layer.role == role);
    let mut identity = Identity {
        game_version: "1".into(), exe_hash: pack.exe_hash, exe_size: 1, vanilla_hash: pack.vanilla_hash,
        dlc: of(layers::LayerRole::Dlc).map(|layer| Dlc { id: layer.id.clone(), hash: layer.hash, declared_checksum: None }).collect(),
        mods: of(layers::LayerRole::Mod).map(|layer| Mod { id: layer.id.clone(), display_name: format!("Mod {}", layer.id), declared_version: String::new(), hash: layer.hash }).collect(),
        coverage_policy: 1, language: pack.language.clone(), recorder_version: "1".into(), collector_hash: [1; 32], verification: Verification::Unchecked,
    };
    let unproven = match which.parse::<usize>() {
        Ok(at) => Roster { dlc: vec![identity.dlc[at].id.clone()], mods: Vec::new() },
        Err(_) => Roster { dlc: Vec::new(), mods: identity.mods.iter().map(|one| one.id.clone()).collect() },
    };
    identity.verification = Verification::Partial { reason: "seen".into(), launcher: Roster::default(), memory: Roster::default(), loaded: Loaded { unproven, ..Loaded::default() } };
    let options = layers::ResolveOptions { game_dir: game, user_dir: user, cache_dir: work.join("cache") };
    layers::playback(&identity, Ok(Arc::new(pack)), &options).unwrap().layers
}

fn show_origin(origin: &Origin) -> String { match origin { Origin::Game { dlc } => format!("game {}", option(dlc.as_ref(), String::clone)), Origin::Mod { id, name } => format!("mod {id} {name}") } }
fn show_reference(reference: &Reference) -> String {
    match reference {
        Reference::Pool { bucket, equipment, file } => format!("pool {bucket} {equipment} {file}"),
        Reference::Ladder { key, prefix } => format!("ladder {key} {}", option(prefix.as_ref(), String::clone)),
        Reference::Design { equipment } => format!("design {equipment}"),
        Reference::CloneOf { of } => format!("clone of {of}"),
        Reference::ClonedBy { by } => format!("cloned by {by}"),
    }
}
fn show_entry(out: &mut String, what: &str, entry: &AircraftEntry) {
    let references: Vec<String> = entry.references.iter().map(show_reference).collect();
    writeln!(out, "{what} entry {} | {:?} | {} | {:?} | {:?} | {} | {} | {} | {}", one_line(&entry.name), entry.kind, one_line(&entry.label), entry.titles, entry.variants, option(entry.country.as_ref(), |tag| tag.to_string()), one_line(&references.join("; ")), option(entry.refusal.as_ref(), |own| format!("{:?} {}", own.kind, one_line(&own.reason))), option(entry.origin.as_ref(), show_origin)).unwrap();
}
fn show_index(out: &mut String, what: &str, index: &CatalogueIndex) {
    let version = index.version();
    writeln!(out, "{what} version | {} | {} | {} | {} | {}", version.recording_revision, version.visual_mods.len(), version.visual_revision, version.language, index.len()).unwrap();
    writeln!(out, "{what} origins | {}", index.origins().iter().map(show_origin).collect::<Vec<_>>().join(", ")).unwrap();
    for warning in index.warnings() { writeln!(out, "{what} warning | {}", one_line(warning)).unwrap(); }
    for entry in index.entries() { show_entry(out, what, entry); }
}
fn made_designs(layers: &ResolvedLayers, file: &Path) -> DesignRows {
    let roster = layers.descriptor_roster().unwrap();
    let database = Database::shared_complete(layers, content_reader_defines::defines::read).unwrap();
    let mut models: Vec<String> = roster.entity_names().map(str::to_owned).chain(roster.mesh_definitions().keys().cloned()).collect();
    models.sort();
    models.extend(["PAR_nowhere_entity", "", "GFX_odd name"].map(str::to_owned));
    let kinds: Vec<String> = database.equipment.iter().map(|own| String::from_utf8(own.name.clone()).unwrap()).chain(["no such equipment".to_owned()]).collect();
    let words = ["Bf 109", " Spitfire ", "", "Zero\tA6M", "\u{c9}clair", "I-16"];
    let mut random = Random(0x3333_1111_7777_5555);
    let (mut rows, mut lines) = (DesignRows::default(), String::new());
    for _ in 0..6_000 {
        let (kind, model) = (&kinds[random.below(kinds.len())], &models[random.below(models.len())]);
        let names: Vec<&str> = (0..random.below(4)).map(|_| words[random.below(words.len())]).collect();
        rows.note(kind, model.as_bytes(), names.iter().map(|name| name.as_bytes()));
        writeln!(lines, "{kind}|{model}|{}", names.join("|")).unwrap();
    }
    fs::write(file, lines).unwrap();
    rows
}
pub fn aircraft(out: &mut String, layers: &ResolvedLayers, work: &Path, game: &str, stack: &str) {
    let rows = made_designs(layers, &work.join(format!("designs-{stack}.txt")));
    let mods = BTreeMap::from([("3747646769".to_owned(), "As it was recorded".to_owned())]);
    let designs = rows.designs("r1".into(), mods, "l_English", vec!["a warning".into(), "a warning".into()]);
    for design in &designs.designs { writeln!(out, "design | {} | {} | {:?}", design.equipment, design.model, design.variants).unwrap(); }
    let texts = localisation::read(layers, "english").unwrap();
    let index = RecordingIndex::build(designs, layers, Some(&texts));
    show_index(out, "recorded", index.recorded_catalogue());
    show_index(out, "plain", PresentedCatalogue::build(&index, &PresentationInput::recorded(layers, None, "French")).index());
    let options = layers::ResolveOptions { game_dir: game.into(), user_dir: work.join("stacks").join(stack), cache_dir: work.join("cache") };
    let never = AtomicBool::new(false);
    let chosen: Vec<visual::Choice> = visual::installed(&options, &never).unwrap().into_iter().filter(|own| own.name.starts_with("Parity")).map(|own| visual::Choice { id: own.id, name: own.name }).collect();
    let mut shown = layers.clone();
    let plan = visual::apply(&mut shown, &options, &chosen, &[], &never).unwrap();
    for warning in &plan.warnings { writeln!(out, "plan warning | {}", one_line(warning)).unwrap(); }
    let keys: Vec<VisualModKey> = chosen.iter().map(|own| VisualModKey { id: own.id.clone(), name: own.name.clone() }).collect();
    let warnings = ["over it".to_owned()];
    let input = PresentationInput { layers: &shown, localisation: Some(&texts), language: "english", visual_mods: &keys, visual_revision: "v2", visual_warnings: &warnings };
    show_index(out, "shown", PresentedCatalogue::build(&index, &input).index());
    for own in chosen.iter().map(|own| format!("visual:{}", own.id)).chain(["none".to_owned()]) {
        match installed_entries(&index, &input, &own, &never) { Ok(entries) => for entry in &entries { show_entry(out, &format!("installed {own}"), entry); }, Err(why) => writeln!(out, "installed {own} | !{}", one_line(&why.to_string())).unwrap() }
    }
}
