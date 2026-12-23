//! What the Rust table reader says about a game folder, as text. `tables.blood` writes the same.
//! usage: tables plan GAME  |  tables PLAN.txt GAME  |  tables files GAME...
use engine_executable::build::{self, ExecutableIdentity, RecordedBuild};
use engine_executable::executable_tables::{self as tables, ExecutableTables, auxiliary, commands, cursors, numeric, pe::PeImage, recorded, registries};
use engine_executable::fixed_tokens::FixedToken;
use engine_executable::availability::{Verified, Withheld};
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::Path;

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn sha(bytes: &[u8]) -> String { hex(&ExecutableIdentity::of(bytes).sha256) }

/// The classes of the commands' operands, as the recorded form lists them: tables of which nothing else is left hold them
/// behind 46 bytes of heading, six parts of 11 bytes, a mark, no commands and their number, before two parts more.
fn objects(tables: &ExecutableTables) -> Vec<(u32, u32)> {
    let mut left = recorded::decode(&recorded::encode(tables)).unwrap();
    fn gone<T>() -> Verified<T> { Err(Withheld::new("a", "b")) }
    (left.version, left.keywords, left.registries, left.auxiliary) = (gone(), gone(), gone(), gone());
    (left.variables, left.numeric, left.folding, left.cursors) = (gone(), gone(), gone(), gone());
    left.commands.as_mut().unwrap().kinds.clear();
    let bytes = recorded::encode(&left);
    let number = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let rows: Vec<_> = (121..bytes.len() - 22).step_by(8).map(|at| (number(at), number(at + 4))).collect();
    assert_eq!(rows.len(), number(117) as usize);
    rows
}

/// The digest of the commands with their place in the list as the last word on their order. The Rust one sorts by name
/// alone, and the raid commands share one name, so its order among them is that of an unstable sort. With one command a
/// name both must be the same.
fn commands_digest(tables: &ExecutableTables) -> [u8; 32] {
    let masks: Vec<u32> = objects(tables).iter().map(|row| row.1).collect();
    let mut single = recorded::decode(&recorded::encode(tables)).unwrap().commands.unwrap();
    let mut seen = HashSet::new();
    single.kinds.retain(|kind| seen.insert(kind.name.clone()));
    assert_eq!(digest_of(&single.kinds, masks.clone()), single.content_digest());
    digest_of(&tables.commands.as_ref().unwrap().kinds, masks)
}
fn digest_of(kinds: &[commands::Kind], mut masks: Vec<u32>) -> [u8; 32] {
    let mut kinds: Vec<_> = kinds.iter().collect();
    kinds.sort_by(|left, right| left.name.cmp(&right.name));
    let mut bytes = Vec::new();
    for kind in kinds {
        bytes.extend((kind.name.len() as u32).to_le_bytes());
        bytes.extend(kind.name.as_bytes());
        match kind.token {
            commands::Token::Constant(value) => { bytes.push(0); bytes.extend(value.to_le_bytes()); }
            commands::Token::Word(_) => bytes.push(1),
        }
        let (tag, field) = match kind.target {
            commands::Target::Unknown => (0, 0),
            commands::Target::Country(field) => (1, field),
            commands::Target::Group(field) => (2, field),
            commands::Target::Unit(field) => (3, field),
            commands::Target::Units(field) => (4, field),
            commands::Target::Wings(field) => (5, field),
            commands::Target::Sources(sources) => {
                bytes.extend([6, sources.len() as u8]);
                for source in sources {
                    use commands::Source;
                    let (tag, object, fields): (u8, Option<commands::Object>, Vec<u32>) = match *source {
                        Source::Country(at) => (0, None, vec![at]),
                        Source::Reference(at, object) => (1, Some(object), vec![at]),
                        Source::References(at, object) => (2, Some(object), vec![at]),
                        Source::Pointer(at, object) => (3, Some(object), vec![at]),
                        Source::Province(at) => (4, None, vec![at]),
                        Source::Building { definition, state } => (5, None, vec![definition, state]),
                        Source::NavalSide { combat, side } => (6, None, vec![combat, side]),
                        Source::ScriptCountry { pointer, length } => (7, None, vec![pointer, length]),
                    };
                    bytes.extend([tag, object.map_or(u8::MAX, |object| object as u8)]);
                    for field in fields { bytes.extend(field.to_le_bytes()); }
                }
                continue;
            }
        };
        bytes.push(tag);
        bytes.extend(u32::to_le_bytes(field));
    }
    masks.sort_unstable();
    for mask in masks { bytes.extend(mask.to_le_bytes()); }
    ExecutableIdentity::of(&bytes).sha256
}

/// The text of `executable-tables-check`, without its times and folder.
fn check(out: &mut String, tables: &ExecutableTables) {
    let _ = writeln!(out, "{}", if tables.recognised() { "recognised" } else { "unrecognised" });
    match &tables.version {
        Ok(version) => { let _ = writeln!(out, "  version: {version}"); }
        Err(error) => { let _ = writeln!(out, "  {error}"); }
    }
    for (name, digest) in tables.content_digests() {
        let digest = if name == "player command table" { digest.map(|_| commands_digest(tables)) } else { digest };
        match digest {
            Ok(digest) => { let _ = writeln!(out, "  {name}: verified, content {}", hex(&digest)); }
            Err(error) => { let _ = writeln!(out, "  {error}"); }
        }
    }
    for part in tables.withheld() { let _ = writeln!(out, "  withheld: {part}"); }
    if let Some(warning) = tables.build_warning() { let _ = writeln!(out, "  {warning}"); }
    let encoded = recorded::encode(tables);
    let _ = writeln!(out, "  recorded {} bytes {}", encoded.len(), sha(&encoded));
}

fn verified<T>(out: &mut String, name: &str, part: &Verified<T>, show: impl FnOnce(&mut String, &T)) {
    let _ = writeln!(out, "-- {name}");
    match part {
        Ok(part) => show(out, part),
        Err(withheld) => { let _ = writeln!(out, "{withheld}"); }
    }
}

/// Every row of every table, and which classes are what for every `stride`th place that could hold a method table.
fn everything(out: &mut String, tables: &ExecutableTables, stride: usize) {
    let _ = writeln!(out, "identity {} {}", tables.identity().size, hex(&tables.identity().sha256));
    verified(out, "keywords", &tables.keywords, |out, table| {
        for (id, name) in &table.names { let _ = writeln!(out, "{id} {name}"); }
        for (place, name) in table.modifier_names.iter().enumerate() { let _ = writeln!(out, "modifier {place} {name}"); }
        for &token in FixedToken::ALL { let _ = writeln!(out, "{} {} {:?}", token.id(), table.proves(token), table.fixed(token)); }
        let _ = writeln!(out, "fixed modifiers {}", table.fixed_modifiers().map_or_else(|error| error.to_string(), |names| names.len().to_string()));
        for word in ["Always", "LIMIT", "tag\0rest", "no such word", "", "\u{e9}"] {
            let _ = writeln!(out, "{word:?} {:?} {:?}", table.id(word.as_bytes()), table.static_keyword(word.as_bytes()));
        }
        let _ = writeln!(out, "{:?} {:?}", table.by_id(0), table.by_id(u32::MAX));
    });
    verified(out, "registries", &tables.registries, |out, table| {
        for ((&(token, name), &(id, mask, reader)), &(own, key)) in table.triggers.iter().zip(&table.trigger_classes).zip(&table.trigger_key_readers) {
            let reader = match reader {
                registries::TriggerReader::Assign => "assign".to_owned(),
                registries::TriggerReader::Comparison => "comparison".to_owned(),
                registries::TriggerReader::Body => "body".to_owned(),
                registries::TriggerReader::Own(at) => format!("{at:#x}"),
            };
            let _ = writeln!(out, "trigger {token} {name} {id} {mask:#x} {reader} {own} {key:#x}");
        }
        for ((&(token, word), &(id, value, key)), &(own, name, class)) in table.effects.iter().zip(&table.effect_classes).zip(&table.effect_identities) {
            let _ = writeln!(out, "effect {token} {word} {id} {value:#x} {key:#x} {own} {name} {class:#x} {:?}", table.effect_class_name(class));
        }
        for class in [tables::effect_identity::CONTEXT, tables::effect_identity::SCRIPTED, 1] {
            let _ = writeln!(out, "context {class:#x} {:?}", table.effect_class_name(class));
        }
    });
    verified(out, "auxiliary", &tables.auxiliary, auxiliary_rows);
    verified(out, "variables", &tables.variables, |out, table| {
        for (scope, names) in [("global", &table.global), ("country", &table.country), ("state", &table.state), ("unit_leader", &table.unit_leader),
            ("organisation", &table.industrial_organisation), ("project", &table.project)] {
            for name in names { let _ = writeln!(out, "{scope} {name}"); }
        }
    });
    verified(out, "numeric", &tables.numeric, |out, table| {
        for property in &table.properties {
            let shown = match property.identity {
                numeric::NumericIdentity::Scope { scope, ordinal, handler_rva } => format!("scope {} {ordinal} {handler_rva:#x}", scope as u8),
                numeric::NumericIdentity::Callback { vtable_rva, value_reader_rva, input_reader_rva } => format!("callback {vtable_rva:#x} {value_reader_rva:#x} {input_reader_rva:#x}"),
            };
            let _ = writeln!(out, "{} {shown} {}", property.name, table.exact(property.name).is_some());
        }
    });
    verified(out, "commands", &tables.commands, |out, table| {
        for kind in &table.kinds {
            let token = match kind.token { commands::Token::Constant(value) => format!("constant {value}"), commands::Token::Word(at) => format!("word {at:#x}") };
            let target = match kind.target {
                commands::Target::Unknown => "unknown".to_owned(),
                commands::Target::Country(at) => format!("country {at}"),
                commands::Target::Group(at) => format!("group {at}"),
                commands::Target::Unit(at) => format!("unit {at}"),
                commands::Target::Units(at) => format!("units {at}"),
                commands::Target::Wings(at) => format!("wings {at}"),
                commands::Target::Sources(sources) => sources.iter().map(source_text).collect::<Vec<_>>().join(" and "),
            };
            let _ = writeln!(out, "{:#x} {} {token} {target} {:#x}", kind.vtable, kind.name, commands::class_hash(&kind.name));
        }
        let mut seen = 0;
        for class in (0x2790000..0x310d000).step_by(8 * stride) {
            let kinds: Vec<_> = commands::Object::ALL.iter().filter(|&&object| table.object(class, object)).map(|&object| object as u8).collect();
            if !kinds.is_empty() { seen += 1; let _ = writeln!(out, "object {class:#x} {kinds:?}"); }
        }
        let _ = writeln!(out, "{seen} objects");
        let secondary: Vec<_> = commands::Object::ALL.iter().map(|object| object.secondary()).collect();
        let _ = writeln!(out, "{secondary:?}");
    });
    verified(out, "folding", &tables.folding, |out, table| {
        for (point, letter) in &table.letters { let _ = writeln!(out, "{point:#x} {letter}"); }
    });
    verified(out, "cursors", &tables.cursors, |out, table| {
        for slot in &table.slots {
            let _ = match slot { cursors::CursorSlot::Path(path) => writeln!(out, "path {path}"), cursors::CursorSlot::Unusable(why) => writeln!(out, "unusable {why}") };
        }
        for action in cursors::CursorAction::ALL {
            let binding = match table.bindings.get(&action) { None => "none".to_owned(), Some(Ok(slot)) => slot.to_string(), Some(Err(why)) => why.clone() };
            let path = table.path_for(action).map_or_else(|why| format!("! {why}"), str::to_owned);
            let _ = writeln!(out, "{} {binding} {path}", action.name());
        }
    });
}

fn source_text(source: &commands::Source) -> String {
    use commands::Source;
    match *source {
        Source::Country(at) => format!("country {at}"),
        Source::Reference(at, object) => format!("reference {at} {}", object as u8),
        Source::References(at, object) => format!("references {at} {}", object as u8),
        Source::Pointer(at, object) => format!("pointer {at} {}", object as u8),
        Source::Province(at) => format!("province {at}"),
        Source::Building { definition, state } => format!("building {definition} {state}"),
        Source::NavalSide { combat, side } => format!("naval side {combat} {side}"),
        Source::ScriptCountry { pointer, length } => format!("script country {pointer} {length}"),
    }
}

fn auxiliary_rows(out: &mut String, table: &auxiliary::AuxiliaryTables) {
    verified(out, "equipment categories", &table.equipment_categories, |out, rows| for (id, mask, name) in rows { let _ = writeln!(out, "{id} {mask:#x} {name}"); });
    verified(out, "category names", &table.category_names, |out, rows| for (name, mask) in rows { let _ = writeln!(out, "{name} {mask:#x}"); });
    verified(out, "stats", &table.stat_metadata, |out, rows| for (name, kind, flag) in rows { let _ = writeln!(out, "{name} {kind} {flag}"); });
    for (title, part) in [("strategies", &table.ai_strategy_types), ("missions", &table.missions), ("equipment missions", &table.equipment_missions),
        ("execution types", &table.execution_types), ("order types", &table.order_types), ("selectors", &table.selectors)] {
        verified(out, title, part, |out, rows| for (name, value) in rows { let _ = writeln!(out, "{name} {value}"); });
    }
    verified(out, "rules", &table.rules, |out, rows| for (name, group, fulfilled, default) in rows { let _ = writeln!(out, "{name} {group} {fulfilled} {default}"); });
    verified(out, "channels", &table.air_graph_channels, |out, rows| { let _ = writeln!(out, "{rows:?}"); });
    verified(out, "colours", &table.air_graph_colors, |out, rows| for row in rows { let _ = writeln!(out, "{:?}", row.map(f32::to_bits)); });
    verified(out, "scale", &table.air_graph_scale, |out, scale| { let _ = writeln!(out, "{}", scale.to_bits()); });
    verified(out, "prefix", &table.air_detection_override_prefix, |out, prefix| { let _ = writeln!(out, "{prefix}"); });
    verified(out, "families", &table.category_families, |out, f| {
        let _ = writeln!(out, "{:#x} {:#x} {:#x} {:#x} {:#x} {:#x}", f.land, f.air, f.naval, f.ship_designer, f.tank_designer, f.plane_designer);
    });
}

/// A recorded form as it is read: what it means, and a digest of every row.
fn reread(out: &mut String, bytes: &[u8], stride: usize) {
    match recorded::decode(bytes) {
        Ok(read) => {
            check(out, &read);
            let mut rows = String::new();
            everything(&mut rows, &read, stride);
            let _ = writeln!(out, "  rows {}", sha(rows.as_bytes()));
        }
        Err(error) => { let _ = writeln!(out, "{error}"); }
    }
}

/// Recorded forms in which the lists that belong together have different lengths, or three words or classes the same number.
fn uneven(out: &mut String, encoded: &[u8]) {
    for list in 0..6 {
        for part in [2, usize::MAX] {
            let mut read = recorded::decode(encoded).unwrap();
            let Ok(table) = &mut read.registries else { return };
            match list {
                0 => table.triggers.truncate(table.triggers.len() / part),
                1 => table.trigger_classes.truncate(table.trigger_classes.len() / part),
                2 => table.trigger_key_readers.truncate(table.trigger_key_readers.len() / part),
                3 => table.effects.truncate(table.effects.len() / part),
                4 => table.effect_classes.truncate(table.effect_classes.len() / part),
                _ => table.effect_identities.truncate(table.effect_identities.len() / part),
            }
            let _ = write!(out, "shorter list {list}: ");
            reread(out, &recorded::encode(&read), 97);
        }
    }
    for token in FixedToken::ALL.iter().step_by(9) {
        let mut read = recorded::decode(encoded).unwrap();
        let Ok(table) = &mut read.keywords else { return };
        let Some(at) = table.names.iter().position(|row| row.0 == token.id()) else { continue };
        let places = [at.saturating_sub(1), at, (at + 2).min(table.names.len() - 1)];
        for place in places { table.names[place].0 = token.id(); }
        let words = places.map(|place| table.names[place].1);
        let again = recorded::decode(&recorded::encode(&read)).unwrap().keywords.unwrap();
        for word in words { let _ = writeln!(out, "{word:?} {:?}", again.static_keyword(word.as_bytes())); }
        let _ = write!(out, "number {} three times: ", token.id());
        reread(out, &recorded::encode(&read), 97);
    }
}

/// The same for the classes of the commands' operands, changed in the recorded form itself.
fn uneven_objects(out: &mut String, encoded: &[u8]) {
    let read = recorded::decode(encoded).unwrap();
    if read.commands.is_err() { return; }
    let objects = objects(&read);
    let bytes: Vec<u8> = objects.iter().flat_map(|row| [row.0.to_le_bytes(), row.1.to_le_bytes()].concat()).collect();
    let from = encoded.windows(bytes.len()).position(|window| window == bytes).unwrap();
    let differ = |at: &usize| objects[at - 1].1 != objects[*at].1 && objects[*at].1 != objects[at + 2].1 && objects[at - 1].1 != objects[at + 2].1;
    for at in (1..objects.len() - 2).filter(differ).take(3) {
        let mut damaged = encoded.to_vec();
        for place in [at - 1, at + 2] { damaged[from + 8 * place..][..4].copy_from_slice(&objects[at].0.to_le_bytes()); }
        let _ = write!(out, "class {:#x} three times: ", objects[at].0);
        reread(out, &damaged, 1);
    }
}

/// Places whose bytes the decoders look at: the words they find, the code that names them, and the method tables.
fn plan(game: &Path) {
    let file = std::fs::read(game.join("hoi4.exe")).unwrap();
    let decoded = tables::decode(ExecutableIdentity::of(&file), file.clone(), game);
    let pe = u32::from_le_bytes(file[0x3c..0x40].try_into().unwrap()) as usize;
    let word = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
    let table = pe + 24 + (word(pe + 20) & 0xffff);
    let sections: Vec<_> = (0..word(pe + 4) >> 16).map(|index| table + 40 * index).map(|row| (word(row + 12), word(row + 16), word(row + 20))).collect();
    let raw = |rva: usize| sections.iter().find(|&&(at, size, _)| rva >= at && rva < at + size).map(|&(at, _, raw)| rva - at + raw);
    let rva = |at: usize| sections.iter().find(|&&(_, size, raw)| at >= raw && at < raw + size).map(|&(rva, _, raw)| at - raw + rva);
    let mut texts: Vec<String> = Vec::new();
    let mut tables_at: Vec<usize> = Vec::new();
    if let Ok(a) = &decoded.auxiliary {
        if let Ok(rows) = &a.equipment_categories { texts.extend(rows.iter().map(|row| row.2.to_owned())); }
        if let Ok(rows) = &a.category_names { texts.extend(rows.iter().map(|row| row.0.to_owned())); }
        if let Ok(rows) = &a.stat_metadata { texts.extend(rows.iter().map(|row| row.0.to_owned())); }
        if let Ok(rows) = &a.rules { texts.extend(rows.iter().map(|row| row.0.to_owned())); }
        for rows in [&a.ai_strategy_types, &a.missions, &a.equipment_missions, &a.execution_types, &a.order_types, &a.selectors].into_iter().flatten() {
            texts.extend(rows.iter().map(|row| row.0.to_owned()));
        }
    }
    if let Ok(n) = &decoded.numeric {
        texts.extend(n.properties.iter().map(|property| property.name.to_owned()));
        for property in &n.properties {
            if let numeric::NumericIdentity::Callback { vtable_rva, .. } = property.identity { tables_at.push(vtable_rva as usize); }
        }
    }
    if let Ok(c) = &decoded.commands { tables_at.extend(c.kinds.iter().map(|kind| kind.vtable as usize)); }
    if let Ok(c) = &decoded.cursors {
        for slot in &c.slots { if let cursors::CursorSlot::Path(path) = slot { texts.push(path.clone()); } }
    }
    if let Ok(k) = &decoded.keywords { texts.extend(k.names.iter().step_by(1500).map(|row| row.1.to_owned())); }
    texts.sort();
    texts.dedup();
    // Every address that code loads.
    let mut loads: Vec<(usize, usize)> = Vec::new();
    for at in sections[0].2 + 1..sections[0].2 + sections[0].1 - 6 {
        if file[at] == 0x8d && file[at - 1] & 0xfb == 0x48 && file[at + 1] & 0xc7 == 5 {
            let next = rva(at).unwrap() + 6;
            loads.push(((next as i64 + i64::from(word(at + 2) as u32 as i32)) as usize, at - 1));
        }
    }
    loads.sort_unstable();
    let mut places: Vec<(usize, u8)> = Vec::new();
    let mut turn = 0usize;
    for text in texts.iter().step_by((texts.len() / 60).max(1)) {
        let wanted = [&[0], text.as_bytes(), &[0]].concat();
        let Some(at) = file.windows(wanted.len()).position(|window| window == wanted).map(|at| at + 1) else { continue };
        if turn % 6 == 0 { places.push((at, 1)); }
        let from = rva(at).unwrap_or(0);
        for &(_, lea) in loads.iter().filter(|load| load.0 == from).take(2) {
            places.push((lea + [1, 3, 7, 8, 9, 11, 14, 0x13][turn % 8], [1, 4, 0x20, 0x80, 0x10][turn % 5]));
            turn += 1;
        }
    }
    for vtable in tables_at.iter().step_by((tables_at.len() / 24).max(1)) {
        let slot = 8 * (turn % 5);
        if let Some(at) = raw(vtable + slot) { places.push((at + turn % 3, 0x10)); }
        if let Some(function) = raw(u64::from_le_bytes(file[raw(vtable + slot).unwrap()..][..8].try_into().unwrap()).wrapping_sub(0x1_4000_0000) as usize) {
            places.push((function + turn % 9, 2));
        }
        turn += 1;
    }
    for shape in [&[0x8b, 0x10, 0x48, 0x8d, 0x0d][..], &[0x8b, 0x08, 0xe8][..]] {
        let found: Vec<_> = file.windows(shape.len()).enumerate().filter(|(_, window)| *window == shape).map(|(at, _)| at).collect();
        for (n, at) in found.iter().step_by((found.len() / 9).max(1)).enumerate() { places.push((at + [0, 3, 6, 9, 11, 2, 8, 12, 1][n % 9] - 7, 1)); }
    }
    // The registries: words beside functions that only trigger and effect classes use.
    if let Ok(r) = &decoded.registries {
        for i in (0..r.trigger_key_readers.len()).step_by((r.trigger_key_readers.len() / 12).max(1)) {
            if let registries::TriggerReader::Own(at) = r.trigger_classes[i].2 {
                if let Some(at) = raw((at & 0xffff_ffff).wrapping_sub(0x4000_0000) as usize) { places.push((at + 4, 1)); }
            }
        }
    }
    // The headers.
    for at in [0, 0x3c, pe, pe + 4, pe + 6, pe + 20, pe + 24, pe + 24 + 31, pe + 24 + 33, pe + 24 + 57, pe + 24 + 61, pe + 24 + 109, pe + 24 + 112 + 24, pe + 24 + 112 + 28, table + 9, table + 13, table + 17, table + 21, table + 39] {
        places.push((at, 0x40));
    }
    if let Some(at) = raw(word(pe + 24 + 112 + 24)) { places.extend([(at + 1, 1), (at + 12, 0x80), (at + 20, 4)]); }
    places.sort_unstable();
    places.dedup();
    for (at, flip) in places { println!("{at:x} {flip:x}"); }
}

/// Folders in which something is missing or damaged.
fn files(folders: &[String]) {
    for folder in folders {
        let folder = Path::new(folder);
        println!("{}", folder.file_name().unwrap().to_str().unwrap());
        for file in tables::installed_files(folder) { println!("  {}", file.strip_prefix(folder).unwrap().to_str().unwrap().replace('\\', "/")); }
        match tables::installed(folder) {
            Err(error) => println!("  {:?}", error.kind()),
            Ok(installed) => {
                println!("  read whole {}", installed.read_whole);
                for warning in installed.tables.warnings() { println!("  {warning}"); }
            }
        }
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments[0] == "files" { return files(&arguments[1..]); }
    let game = Path::new(&arguments[1]);
    if arguments[0] == "plan" { return plan(game); }
    let mut out = String::new();
    let file = std::fs::read(game.join("hoi4.exe")).unwrap();
    let identity = ExecutableIdentity::of(&file);
    let decoded = tables::decode(identity.clone(), file.clone(), game);
    check(&mut out, &decoded);
    everything(&mut out, &decoded, 1);
    let encoded = recorded::encode(&decoded);
    let again = recorded::decode(&encoded).unwrap();
    check(&mut out, &again);
    for at in (0..encoded.len()).step_by(encoded.len() / 200 + 1) {
        let mut damaged = encoded.clone();
        damaged[at] ^= 0x41;
        let _ = write!(out, "recorded byte {at}: ");
        reread(&mut out, &damaged, 97);
        if let Err(error) = recorded::decode(&encoded[..at]) { let _ = writeln!(out, "cut to {at}: {error}"); }
    }
    uneven(&mut out, &encoded);
    uneven_objects(&mut out, &encoded);
    let _ = writeln!(out, "{:?}", RecordedBuild { version: "1.2.3", identity: ExecutableIdentity::of(b"x") }.warning((&identity, None)));
    let _ = writeln!(out, "{:?}", RecordedBuild { version: "1.2.3", identity: ExecutableIdentity::of(b"x") }.warning((&identity, Some("9.9"))));
    let _ = writeln!(out, "{:?}", RecordedBuild { version: "1.2.3", identity: identity.clone() }.warning((&identity, None)));
    for known in [build::BUILD_1_19_4_2, build::BUILD_1_19_5, build::BUILD_1_20_1, build::BUILD_1_20_2, build::BUILD_1_20_2_1] {
        let _ = writeln!(out, "{} {}", known.version, known.matches(&identity));
    }
    match PeImage::parse(file.clone()) {
        Err(error) => { let _ = writeln!(out, "{error}"); }
        Ok(image) => {
            let _ = writeln!(out, "functions {} ranges {:?} classes {}", image.functions().len(), image.executable_ranges(), image.classes().len());
            for class in image.classes().iter().step_by(53) { let _ = writeln!(out, "{:#x} {} {:#x} {:?}", class.locator, class.offset, class.vtable, image.type_name(class.descriptor)); }
            for &(start, end) in image.functions().iter().step_by(4001) {
                let shown = image.instructions(start, end).map_or_else(|error| error.to_string(), |code| code.len().to_string());
                let _ = writeln!(out, "{start:#x} {end:#x} {shown}");
            }
        }
    }
    match tables::registry_identities_source(file.clone()) {
        Ok(source) => { let _ = writeln!(out, "pinned {} lines", source.lines().count()); for line in source.lines().filter(|line| line.contains("0x") && !line.contains("super")) { let _ = writeln!(out, "{}", line.trim()); } }
        Err(error) => { let _ = writeln!(out, "pinned: {error}"); }
    }
    print!("{out}");
    for line in std::fs::read_to_string(&arguments[0]).unwrap().lines() {
        let (at, flip) = line.split_once(' ').unwrap();
        let (at, flip) = (usize::from_str_radix(at, 16).unwrap(), u8::from_str_radix(flip, 16).unwrap());
        let mut damaged = file.clone();
        damaged[at] ^= flip;
        let mut out = format!("changed at {at:#x}: ");
        // The identity stays that of the build, so that nothing but the change makes a difference.
        check(&mut out, &tables::decode(identity.clone(), damaged, game));
        print!("{out}");
    }
}
