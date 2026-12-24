//! What the Rust app's own code answers for unit C2. `compare.py` builds it against the libraries of the
//! reference checkout and sets its answers beside those of `main.blood`, line by line.
use content_reader_key_names::key_name_products::KeyNameProducts;
use content_reader_layers::{self as layers, ResolvedLayers};
use content_reader_parser::parser::{self, Item, Kind, Operator, Value};
use content_reader_script::{
    autonomy_definitions, effect_keys, equipment_stats,
    key_names::KeyNames,
    localization_binding::{BoundLocalization, BoundValue, FormattedLocalization},
    modifiers::{self, Modifiers},
    native::{self, Lexed, Misread, Mode, NamePolicy, Read, RecoveryShape, Shape, Top},
    scope, scope_tables, scoped_variable, script_constants, scripted_keys::ScriptedKey,
    scripted_trigger_grammar::ScriptedTriggers,
    sub_units::SubUnits,
    terrain, trigger_grammar, trigger_keys, triggers, unit_stats, variable_builtins,
};
use engine_executable::executable_tables::{self, Tables, TriggerReader};
use sha2::{Digest as _, Sha256};
use std::{collections::BTreeSet, fmt::Write as _, fs, path::{Path, PathBuf}};

mod names;

struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize { (self.next() % n as u64) as usize }
}

fn walk(folder: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    let mut entries: Vec<_> = entries.map(|entry| entry.unwrap().path()).collect();
    entries.sort();
    for path in entries { if path.is_dir() { walk(&path, out) } else { out.push(path) } }
}
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn sha(bytes: &[u8]) -> String { hex(&Sha256::digest(bytes)[..8]) }
fn lines(path: &Path) -> Vec<String> { fs::read_to_string(path).unwrap().lines().map(str::to_owned).collect() }
fn one_line(text: &str) -> String { text.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r") }
/// A long text by its start, its length and its hash.
fn short(text: &str) -> String {
    let text = one_line(text);
    if text.len() <= 400 { return text; }
    let mut end = 300;
    while !text.is_char_boundary(end) { end -= 1; }
    format!("{}.. {} {}", &text[..end], text.len(), sha(text.as_bytes()))
}
fn said<T>(answer: Result<T, String>, show: impl FnOnce(T) -> String) -> String { match answer { Ok(value) => show(value), Err(why) => format!("!{why}") } }
fn option<T>(value: Option<T>, show: impl FnOnce(T) -> String) -> String { value.map_or("-".into(), show) }

// --- inputs ---------------------------------------------------------------------------------------------------

fn write_tables(tables: Tables, out: &Path) {
    let mut text = String::new();
    let keywords = tables.keywords.as_ref().unwrap();
    for (id, name) in &keywords.names { writeln!(text, "word {id} {name}").unwrap(); }
    for name in &keywords.modifier_names { writeln!(text, "modifier {name}").unwrap(); }
    let registries = tables.registries.as_ref().unwrap();
    for (id, name) in &registries.triggers { writeln!(text, "trigger {id} {name}").unwrap(); }
    for (id, mask, reader) in &registries.trigger_classes {
        let reader = match reader { TriggerReader::Assign => "assign 0".into(), TriggerReader::Comparison => "comparison 0".into(), TriggerReader::Body => "body 0".into(), TriggerReader::Own(at) => format!("own {at}") };
        writeln!(text, "trigger-class {id} {mask} {reader}").unwrap();
    }
    for (id, at) in &registries.trigger_key_readers { writeln!(text, "trigger-keys {id} {at}").unwrap(); }
    for (id, name) in &registries.effects { writeln!(text, "effect {id} {name}").unwrap(); }
    for (id, value, key) in &registries.effect_classes { writeln!(text, "effect-class {id} {value} {key}").unwrap(); }
    for (id, name, class) in &registries.effect_identities { writeln!(text, "effect-identity {id} {class} {name}").unwrap(); }
    let auxiliary = tables.auxiliary.as_ref().unwrap();
    for (id, mask, name) in auxiliary.equipment_categories.as_ref().unwrap() { writeln!(text, "category {id} {mask} {name}").unwrap(); }
    for (name, mask) in auxiliary.category_names.as_ref().unwrap() { writeln!(text, "category-name {mask} {name}").unwrap(); }
    for (name, icon, more) in auxiliary.stat_metadata.as_ref().unwrap() { writeln!(text, "stat {more} {name} {icon}").unwrap(); }
    for (list, rows) in [("strategies", &auxiliary.ai_strategy_types), ("missions", &auxiliary.missions), ("equipment-missions", &auxiliary.equipment_missions), ("executions", &auxiliary.execution_types), ("orders", &auxiliary.order_types), ("selectors", &auxiliary.selectors)] {
        for (name, value) in rows.as_ref().unwrap() { writeln!(text, "{list} {value} {name}").unwrap(); }
    }
    let families = auxiliary.category_families.as_ref().unwrap();
    writeln!(text, "families {} {} {} {} {} {}", families.land, families.air, families.naval, families.ship_designer, families.tank_designer, families.plane_designer).unwrap();
    let variables = tables.variables.as_ref().unwrap();
    for (holder, names) in [("global", &variables.global), ("country", &variables.country), ("state", &variables.state), ("character", &variables.unit_leader), ("organisation", &variables.industrial_organisation), ("project", &variables.project)] {
        for name in names { writeln!(text, "{holder} {name}").unwrap(); }
    }
    fs::write(out, text).unwrap();
}

fn names_text(names: &KeyNames) -> String {
    let mut text = String::new();
    let mut set = |kind: &str, names: &BTreeSet<Vec<u8>>| for name in names { writeln!(text, "{kind} {}", hex(name)).unwrap(); };
    set("scripted", &names.scripted);
    set("scripted-effect", &names.scripted_effects);
    set("building", &names.counts.buildings);
    set("ideology", &names.counts.ideologies);
    set("ideology-type", &names.counts.ideology_types);
    set("resource", &names.counts.resources);
    set("country", &names.countries);
    set("alias", &names.aliases);
    set("character", &names.characters);
    set("terrain", &names.effects.terrains);
    set("equipment", &names.effects.equipment);
    set("upgrade", &names.effects.equipment_upgrades);
    set("modifier", &names.effects.modifiers);
    set("early-modifier", &names.effects.early_modifiers);
    let mut map = |kind: &str, names: &std::collections::BTreeMap<Vec<u8>, Option<bool>>| for (name, provincial) in names { writeln!(text, "{kind} {} {provincial:?}", hex(name)).unwrap(); };
    map("provincial", &names.counts.provincial);
    map("province-building", &names.province_buildings);
    for (kind, gap) in [("ideologies", &names.counts.ideologies_gap), ("resources", &names.counts.resources_gap), ("terrains", &names.effects.terrains_gap), ("equipment", &names.effects.equipment_gap), ("upgrades", &names.effects.equipment_upgrades_gap), ("modifiers", &names.effects.modifiers_gap), ("early-modifiers", &names.effects.early_modifiers_gap)] {
        if let Some(gap) = gap { writeln!(text, "gap {kind} {}", one_line(gap)).unwrap(); }
    }
    if let Some(columns) = &names.template_columns { writeln!(text, "columns {}", said(columns.clone(), |c| format!("{} {} {}", c[0], c[1], c[2]))).unwrap(); }
    text
}

fn stack(work: &Path, game: &str, name: &str) -> ResolvedLayers {
    let options = layers::GatherOptions { game_dir: game.into(), user_dir: work.join("stacks").join(name), cache_dir: work.join("cache"), dlc_order: None };
    layers::gather(&options).unwrap().layers
}
const STACKS: [&str; 2] = ["vanilla", "campaign"];

/// Scripts put together from pieces of real ones, with things missing, doubled and out of place.
fn made(texts: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let odd: [&[u8]; 40] = [b"{", b"}", b"=", b"<", b">", b"?=", b"\"", b"@x", b"@x = 5", b"@y = @x", b"@x = {", b"@z = }", b"#", b"!", b";", b"\xff", b"\xe9", b"rgb", b"hsv { 0.1 0.2 0.3 }", b"limit", b"else", b"else_if", b"if", b"NOT", b"\n", b"\\\"", b"-5", b"0x1f", b"yes", b"no", b"value", b"add", b"every_collection", b"named_collection", b"text", b"meta_effect", b"[a]", b"(", b"token_base = a", b"\0"];
    let pieces: Vec<Vec<Vec<u8>>> = texts.iter().map(|text| native::lex(text, Mode::KeepMark).tokens.iter().map(|token| if token.quoted { [b"\"".as_slice(), &token.text, b"\""].concat() } else { token.text.clone() }).collect()).collect();
    let mut out = Vec::new();
    while out.len() < 60_000 {
        let from = &pieces[random.below(pieces.len())];
        if from.len() < 8 { continue; }
        let start = random.below(from.len() - 4);
        let longest = if random.below(4) == 0 { 160 } else { 30 };
        let length = 3 + random.below(longest);
        let mut words: Vec<Vec<u8>> = from[start..(start + length).min(from.len())].to_vec();
        for _ in 0..random.below(4) {
            let at = random.below(words.len());
            match random.below(4) {
                0 => { words.remove(at); }
                1 => words.insert(at, odd[random.below(odd.len())].to_vec()),
                2 => { let other = &pieces[random.below(pieces.len())]; if !other.is_empty() { words[at] = other[random.below(other.len())].clone(); } }
                _ => { let other = random.below(words.len()); words.swap(at, other); }
            }
            if words.is_empty() { words.push(b"a".to_vec()); }
        }
        let mut text = Vec::new();
        for word in words { text.extend(word); text.push(if random.below(6) == 0 { b'\n' } else { b' ' }); }
        if random.below(3) > 0 {
            let depth = text.iter().fold(0_i64, |depth, byte| match byte { b'{' => depth + 1, b'}' => depth - 1, _ => depth });
            for _ in 0..depth { text.extend(b"} "); }
        }
        out.push(text);
    }
    out
}
fn write_blocks(blocks: &[Vec<u8>], out: &Path) {
    let mut bytes = Vec::new();
    for block in blocks { bytes.extend((block.len() as u32).to_le_bytes()); bytes.extend(block); }
    fs::write(out, bytes).unwrap();
}
fn read_blocks(path: &Path) -> Vec<Vec<u8>> {
    let bytes = fs::read(path).unwrap();
    let (mut at, mut out) = (0, Vec::new());
    while at < bytes.len() {
        let length = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        out.push(bytes[at + 4..at + 4 + length].to_vec());
        at += 4 + length;
    }
    out
}

fn inputs(work: &Path, game: &str, others: &[String]) {
    let tables = executable_tables::installed(Path::new(game)).unwrap().tables;
    write_tables(tables, &work.join("tables.txt"));
    scope_tables(Some(tables), || {
        for name in STACKS {
            let mounted = stack(work, game, name);
            let products = KeyNameProducts::read(&mounted, |layers| content_reader_defines::defines::read(layers)).unwrap();
            fs::write(work.join(format!("names-{name}.txt")), names_text(&products.names)).unwrap();
            let mut text = String::new();
            for path in content_reader_key_names::unit_leader::sub_unit_files(&mounted).unwrap() {
                let bytes = path.read(&mounted).unwrap();
                writeln!(text, "{} {}", path.text(), hex(&bytes)).unwrap();
            }
            fs::write(work.join(format!("units-{name}.txt")), text).unwrap();
        }
    });
    let mut files = Vec::new();
    for root in std::iter::once(game).chain(others.iter().map(String::as_str)) {
        for folder in ["common", "events", "history", "map"] { walk(&Path::new(root).join(folder), &mut files); }
    }
    files.retain(|path| path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("txt")));
    fs::write(work.join("files.list"), files.iter().map(|path| format!("{}\n", path.display())).collect::<String>()).unwrap();
    let texts: Vec<Vec<u8>> = files.iter().filter(|path| !path.to_string_lossy().contains("history")).map(|path| fs::read(path).unwrap()).filter(|text| text.len() < 400_000).collect();
    write_blocks(&made(&texts), &work.join("made.bin"));
    let mut words: BTreeSet<Vec<u8>> = BTreeSet::new();
    for text in &texts { words.extend(parser::scalars(text)); }
    let mut words: Vec<Vec<u8>> = words.into_iter().collect();
    let mut random = Random(77);
    for at in 0..words.len().min(60_000) {
        let other = words[random.below(words.len())].clone();
        let mark: &[u8] = [b".".as_slice(), b":", b"@", b"^", b"?", b"var:", b"constant:", b"event_target:", b"global.", b"temp_var:", b"token:", b"mio:", b"scope:", b"ROOT.", b"|"][random.below(15)];
        let own = words[at].clone();
        words.push([own.as_slice(), mark, &other].concat());
        if random.below(3) == 0 { words.push([mark, own.as_slice(), b".", &other].concat()); }
    }
    write_blocks(&words, &work.join("words.bin"));
}

// --- answers --------------------------------------------------------------------------------------------------

fn push_items(out: &mut Vec<u8>, items: &[Item]) { for item in items { push_item(out, item); } }
fn push_item(out: &mut Vec<u8>, item: &Item) {
    out.push(b'(');
    match &item.key { Some(key) => { out.push(if item.key_quoted { b'q' } else { b'k' }); out.extend(key); } None => out.push(b'-') }
    out.push(match item.operator { Operator::Equals => b'=', Operator::Less => b'<', Operator::Greater => b'>' });
    out.push(b'a' + [Kind::Bare, Kind::Quoted, Kind::Equals, Kind::Less, Kind::Greater, Kind::Open, Kind::Close, Kind::Other, Kind::End, Kind::Comment, Kind::Code].iter().position(|kind| *kind == item.kind).unwrap() as u8);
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
fn show_notes(notes: &[Misread]) -> String {
    let all: Vec<String> = notes.iter().map(|note| format!("{:?} {note}", note.kind)).collect();
    format!("{} {}", notes.len(), short(&all.join("; ")))
}
fn show_read(read: &Read) -> String {
    let spans: Vec<String> = read.item_spans.iter().map(|(a, b)| format!("{a}-{b}")).collect();
    let own: Vec<String> = read.item_misreads.iter().enumerate().filter(|(_, notes)| !notes.is_empty()).map(|(at, notes)| format!("{at}:{}", notes.len())).collect();
    format!("{} | {} | {} | {} | {} | {} | {}", show_items(&read.items), short(&spans.join(" ")), read.has_variables, show_notes(&read.misreads), short(&own.join(" ")), show_notes(&read.unattributed_misreads), option(read.unsettled.as_ref(), |cause| one_line(&cause.to_string())))
}
fn show_tokens(lexed: &Lexed) -> String {
    let mut out = Vec::new();
    for token in &lexed.tokens { out.extend(format!("{:?} {} {} {} ", token.kind, token.line, token.quoted, token.byte_end).bytes()); out.extend(&token.text); out.push(b'\n'); }
    format!("{} {}", lexed.tokens.len(), sha(&out))
}

fn effects(text: &[u8], names: Option<&KeyNames>) -> Read { native::read(text, Mode::KeepMark, Top::File(()), names, &mut |(), field| effect_keys::shape(names, field)) }
fn conditions(text: &[u8], names: Option<&KeyNames>) -> Read {
    let mut shaper = trigger_grammar::Shaper::new(names);
    native::read(text, Mode::KeepMark, Top::File(trigger_grammar::Node::Trigger), names, &mut |node, field| shaper.shape(node, field))
}
/// Every other shape there is, by turns. In long texts what is no block is not read as one: every such field goes a level deeper.
fn shapes(text: &[u8], names: Option<&KeyNames>, first: usize) -> Read {
    let mut turn = first;
    native::read(text, Mode::SkipMark, Top::Persistent(0_u8), names, &mut |_, field| {
        turn += 1;
        if turn % 3 != 0 || text.len() > 4000 && !field.opens() { return if field.opens() || text.len() <= 4000 { Shape::Object(1) } else { Shape::One }; }
        match turn / 3 % 34 {
            0 => Shape::Current, 1 => Shape::ObjectAs(1, b"other".to_vec()), 2 => Shape::ObjectIfOpen(2), 3 => Shape::ObjectOrSkip(2), 4 => Shape::Twice(1), 5 => Shape::List, 6 => Shape::BoundedList(2), 7 => Shape::ListIfOpen,
            8 => Shape::Tokens, 9 => Shape::ListOrSkip, 10 => Shape::Pair(1), 11 => Shape::Strings, 12 => Shape::Discard, 13 => Shape::SkipIfOpen, 14 => Shape::Body(1), 15 => Shape::DiscardBody(1), 16 => Shape::Trigger, 17 => Shape::MtthModifier,
            18 => Shape::Effect, 19 => Shape::EffectIn(8), 20 => Shape::EffectByKey { trigger_limits: true }, 21 => Shape::ByKey, 22 => Shape::Color, 23 => Shape::Statements(1), 24 => Shape::RawList, 25 => Shape::RawListFirst, 26 => Shape::ValueList,
            27 => Shape::ObjectList(1), 28 => Shape::CheckedList { stores_value: turn % 2 == 0 }, 29 => Shape::Expression, 30 => Shape::LimitedBody(1), 31 => Shape::ScriptedKey, 32 => Shape::TechnologyEquipment,
            _ => match turn / 102 % 8 { 0 => Shape::Break, 1 => Shape::SkipBreak, 2 => Shape::RawText, 3 => Shape::TemplatePoint, 4 => Shape::EffectValueKeys(0x140BF5D60), 5 => Shape::RawSkip, 6 => native::untraced(field), _ => native::mean_time_to_happen(field) },
        }
    })
}
fn recovered(text: &[u8], first: usize) -> String {
    let found = native::recover_declared_names(text, Mode::KeepMark, first as u8 % 3, |node| match node { 0 => Some(NamePolicy::FirstExact), 1 => Some(NamePolicy::LastKeyword), _ => None }, |node, field| match (node as usize + field.key.text.len() + first) % 9 {
        0 => RecoveryShape::ObjectOrSkip(1),
        1 => RecoveryShape::OneOrSkip,
        2 | 3 => RecoveryShape::Exact(Shape::ByKey),
        4 => RecoveryShape::Exact(native::untraced(field)),
        5 => RecoveryShape::Exact(if field.opens() { Shape::Object(0) } else { Shape::One }),
        6 => RecoveryShape::Exact(Shape::ObjectIfOpen(1)),
        7 => RecoveryShape::Exact(Shape::ListOrSkip),
        _ => RecoveryShape::Exact(Shape::Skip),
    });
    let names: Vec<u8> = found.names.iter().flat_map(|name| [name.as_slice(), b"\n"].concat()).collect();
    format!("{} {} {}", found.exhausted, found.names.len(), sha(&names))
}

fn named(work: &Path, game: &str, name: &str) -> KeyNames {
    let mounted = stack(work, game, name);
    let mut names = KeyNameProducts::read(&mounted, |layers| content_reader_defines::defines::read(layers)).unwrap().names;
    names.sub_units = Some(units(work, name));
    names
}
fn units(work: &Path, name: &str) -> SubUnits {
    let mut units = SubUnits::default();
    for line in lines(&work.join(format!("units-{name}.txt"))) {
        let (path, bytes) = line.split_once(' ').unwrap();
        let bytes: Vec<u8> = (0..bytes.len() / 2).map(|at| u8::from_str_radix(&bytes[2 * at..2 * at + 2], 16).unwrap()).collect();
        units.read(&bytes, path);
    }
    units
}

fn read_all(out: &mut String, title: &str, text: &[u8], names: &KeyNames, at: usize) {
    writeln!(out, "{title} lex | {} | {}", show_tokens(&native::lex(text, Mode::SkipMark)), show_tokens(&native::lex_effect(text, Mode::KeepMark))).unwrap();
    writeln!(out, "{title} effects | {}", show_read(&effects(text, Some(names)))).unwrap();
    writeln!(out, "{title} triggers | {}", show_read(&conditions(text, Some(names)))).unwrap();
    writeln!(out, "{title} nameless | {} || {}", show_read(&effects(text, None)), show_read(&conditions(text, None))).unwrap();
    writeln!(out, "{title} shapes | {}", show_read(&shapes(text, Some(names), at))).unwrap();
}
fn files(out: &mut String, work: &Path, names: &KeyNames) {
    for (at, path) in lines(&work.join("files.list")).iter().enumerate() {
        let text = fs::read(path).unwrap();
        read_all(out, path, &text, names, at);
        if text.len() < 60_000 { writeln!(out, "{path} recovered | {}", recovered(&text, at)).unwrap(); }
    }
}
fn made_texts(out: &mut String, work: &Path, names: &KeyNames) {
    for (at, text) in read_blocks(&work.join("made.bin")).iter().enumerate() {
        let title = format!("{at} {:?}", String::from_utf8_lossy(&text[..text.len().min(100)]));
        read_all(out, &title, text, names, at);
        writeln!(out, "{title} recovered | {}", recovered(text, at)).unwrap();
        let body = effect_keys::read_body(text, names);
        writeln!(out, "{title} body | {}", said(body, |items| show_items(&items))).unwrap();
    }
}

/// What each effect and trigger of the game is to its readers, for every key that any of them has.
fn registry(out: &mut String, work: &Path) {
    let tables = executable_tables::get();
    let registries = tables.registries.as_ref().unwrap();
    let words: BTreeSet<Vec<u8>> = lines(&work.join("keys.list")).into_iter().map(String::into_bytes).collect();
    for (token, name) in &registries.effects {
        let own: Vec<String> = words.iter().filter(|key| effect_keys::is_own_field(name.as_bytes(), key) == Ok(true)).map(|key| String::from_utf8_lossy(key).into_owned()).collect();
        let chains: Vec<String> = words.iter().filter(|key| effect_keys::reads_scope_chain(name.as_bytes(), key) == Ok(true)).map(|key| String::from_utf8_lossy(key).into_owned()).collect();
        writeln!(out, "effect {name} {:?} | {} | {} | {} | {}", effect_keys::registered(name.to_uppercase().as_bytes()), said(effect_keys::native_class(name.as_bytes()), |class| option(class, |class| format!("{} {}", class.name, class.vtable))), said(effect_keys::is_own_field(name.as_bytes(), b"a"), |own| own.to_string()), own.join(" "), chains.join(" ")).unwrap();
        let _ = token;
    }
    for (token, name) in &registries.triggers {
        let reader = said(trigger_keys::key_reader(*token), |reader| {
            let list = |keys: &[trigger_keys::OwnKey]| { let mut keys: Vec<String> = keys.iter().map(|key| format!("{}{}", key.name(), if matches!(key, trigger_keys::OwnKey::Value(_)) { "" } else { "*" })).collect(); keys.sort(); keys.join(" ") };
            match reader { trigger_keys::KeyReader::ThenLoadKey(keys) => format!("then {}", list(keys)), trigger_keys::KeyReader::Only(keys) => format!("only {}", list(keys)), trigger_keys::KeyReader::Native(at) => format!("native {at}"), trigger_keys::KeyReader::Refused(at) => format!("refused {at}") }
        });
        let class = said(trigger_keys::trigger_class(*token), |class| option(class, |(mask, reader)| format!("{mask} {}", match reader { TriggerReader::Assign => "assign".into(), TriggerReader::Comparison => "comparison".into(), TriggerReader::Body => "body".into(), TriggerReader::Own(at) => format!("own {at}") })));
        writeln!(out, "trigger {name} {:?} | {class} | {reader}", trigger_keys::registered_trigger(name.as_bytes())).unwrap();
    }
    for bit in 0..64 { writeln!(out, "mask {bit} | {:?} | {:?}", equipment_stats::category_names(1 << bit), equipment_stats::category_names(3 << bit)).unwrap(); }
    writeln!(out, "available {:?}", content_reader_script::availability()).unwrap();
}

struct Known<'a>(&'a KeyNames);
impl scope::Names for Known<'_> {
    fn is_country(&self, tag: &str) -> bool { self.0.countries.contains(tag.as_bytes()) || self.0.aliases.contains(&tag.as_bytes().to_ascii_lowercase()) }
    fn is_character(&self, token: &str) -> bool { self.0.characters.contains(&token.as_bytes().to_ascii_lowercase()) }
    fn is_keyword(&self, text: &str) -> bool { text.eq_ignore_ascii_case("mio") || text.eq_ignore_ascii_case("sp") || text.eq_ignore_ascii_case("scope") }
}
struct Variables<'a>(&'a KeyNames, &'a script_constants::Constants);
impl scoped_variable::Content for Variables<'_> {
    fn is_country(&self, tag: &str) -> bool { self.0.countries.contains(tag.as_bytes()) }
    fn constant(&self, parts: &[&str]) -> scoped_variable::Constant { self.1.value(parts) }
}
fn show_variable(v: &scoped_variable::ScopedVariable) -> String {
    let inner = |v: &Option<Box<scoped_variable::ScopedVariable>>| option(v.as_ref(), |v| format!("[{}]", show_variable(v)));
    let text = |v: &Option<String>| option(v.as_ref(), |v| v.clone());
    format!("{} {} t={} u={} m={} o={} s={} {}{}{}{} e={} {} c={} st={} p={} ch={} n={} d={} at={} {} i={} {}", v.parsed, option(v.literal, |v| v.to_string()), text(&v.token), text(&v.unset), text(&v.mtth), text(&v.mio), text(&v.special_project),
        u8::from(v.random), u8::from(v.ai_random), u8::from(v.global), u8::from(v.temp), option(v.event_target, |kind| format!("{kind:?}")), text(&v.event_target_name), text(&v.country), option(v.state, |v| v.to_string()), inner(&v.prefix),
        v.chain.iter().map(|link| format!("{link:?}")).collect::<Vec<_>>().join(","), String::from_utf8_lossy(&v.name), inner(&v.default), inner(&v.target), v.num, inner(&v.index), v.invalid_syntax)
}
fn show_formatted(v: &FormattedLocalization) -> String { match v { FormattedLocalization::Key(key) => format!("key {}", hex(key)), FormattedLocalization::Formatter { formatter, token } => format!("formatter {} {}", hex(formatter), hex(token)), FormattedLocalization::Token(token) => format!("token {}", hex(token)) } }

fn constant_files(work: &Path) -> Vec<(String, Vec<u8>)> { lines(&work.join("files.list")).into_iter().filter(|path| path.contains("script_constants")).map(|path| { let text = fs::read(&path).unwrap(); (path, text) }).collect() }
fn words(out: &mut String, work: &Path, names: &KeyNames) {
    let files = constant_files(work);
    let files: Vec<(&str, &[u8])> = files.iter().map(|(path, text)| (path.as_str(), text.as_slice())).collect();
    let constants = script_constants::parse(&files);
    for word in read_blocks(&work.join("words.bin")) {
        let shown = one_line(&String::from_utf8_lossy(&word));
        write!(out, "{shown} | {:?} {:?} {}", trigger_keys::registered_trigger(&word), effect_keys::registered(&word), option(modifiers::registered(&word, Some(names)), |known| known.to_string())).unwrap();
        write!(out, " | {} {} {} {}", said(names.counts.count_kind(&word), |kind| option(kind, |kind| trigger_keys::describe(kind).into())), names.counts.is_building(&word), option(names.counts.is_provincial(&word), |known| known.to_string()), said(names.counts.is_ideology_type(&word), |known| known.to_string())).unwrap();
        write!(out, " | {:?} {:?} {:?}", equipment_stats::category_mask(&word), equipment_stats::stat_index(&word), equipment_stats::unit_bonus_stat_index(&word)).unwrap();
        for (name, table) in [("g", &variable_builtins::GLOBAL), ("c", &variable_builtins::COUNTRY), ("s", &variable_builtins::STATE), ("h", &variable_builtins::CHARACTER), ("o", &variable_builtins::ORGANISATION), ("p", &variable_builtins::PROJECT)] { if variable_builtins::contains(table, &word) == Ok(true) { write!(out, " {name}").unwrap(); } }
        write!(out, " | {}", match unit_stats::stat_key(Some(&word), &names.effects.terrains) { unit_stats::StatKey::Scalar => "scalar", unit_stats::StatKey::Transport => "transport", unit_stats::StatKey::Adjuster => "adjuster", unit_stats::StatKey::Pool => "pool", unit_stats::StatKey::Battalion => "battalion", unit_stats::StatKey::Unknown => "unknown", unit_stats::StatKey::Withheld(_) => "withheld" }).unwrap();
        write!(out, " | {}", show_formatted(&FormattedLocalization::parse(&word))).unwrap();
        if let Ok(text) = std::str::from_utf8(&word) {
            write!(out, " | {} | {}", one_line(&scope::parse(text, false, &Known(names)).to_string()), one_line(&scope::parse(text, true, &Known(names)).to_string())).unwrap();
            write!(out, " | {}", one_line(&option(scoped_variable::parse(text, &Variables(names, &constants)), |v| show_variable(&v)))).unwrap();
            let parts: Vec<&str> = text.split('.').collect();
            write!(out, " | {:?} {:?} {:?}", constants.integer(&parts).ok(), constants.fixed(&parts).ok(), constants.collection(&parts).ok().map(|found| found.is_some())).unwrap();
        }
        out.push('\n');
    }
}

fn show_modifiers(m: &Modifiers) -> String {
    let values: Vec<String> = m.values.iter().map(|v| format!("{}/{}/{}/{}", v.key, v.name, v.text, v.value)).collect();
    let children: Vec<String> = m.children.iter().map(show_modifiers).collect();
    format!("[{} hidden {:?} tips {:?} listed {} unheld {:?} children {}]", values.join(" "), m.hidden, m.tooltips(), m.listed().count(), m.unheld.cause(), children.join(""))
}
fn show_bound(bound: &BoundLocalization) -> String {
    bound.nodes.iter().map(|node| format!("({} {})", show_formatted(&node.key), node.arguments.iter().map(|argument| format!("{}={}", hex(&argument.name), match &argument.value { BoundValue::Localization(text) => show_formatted(text), BoundValue::Node(at) => format!("#{at}") })).collect::<Vec<_>>().join(" "))).collect()
}
/// Every reader of single blocks, on every block there is.
fn blocks(out: &mut String, items: &[Item], names: &KeyNames, failures: &mut modifiers::ScanFailures, depth: usize) {
    for item in items {
        let Some(inner) = item.value.items() else { continue };
        let name = one_line(&String::from_utf8_lossy(item.key.as_deref().unwrap_or(b"-")));
        let read = modifiers::values(inner);
        let targeted = modifiers::targeted(inner);
        write!(out, "{name} | {} | {:?} {:?}", short(&show_modifiers(&read)), targeted.tag, targeted.operand.as_ref().map(|text| hex(text))).unwrap();
        let mut unheld = parser::Unheld::default();
        let bonuses: Vec<String> = modifiers::equipment_bonuses(inner, &mut unheld).iter().map(|bonus| format!("{} {} {}", bonus.equipment, bonus.instant, bonus.values.iter().map(|v| format!("{}={}", v.name, v.value)).collect::<Vec<_>>().join(","))).collect();
        write!(out, " | {} | {} {:?}", short(&bonuses.join("; ")), modifiers::research_bonuses(inner, &mut unheld).len(), unheld.cause()).unwrap();
        write!(out, " | {:?} {:?}", read.effectively_empty(&mut |name| Ok(name.contains('_'))), read.copied().tooltips()).unwrap();
        let mut kept = read.clone();
        kept.retain_values(|value, scalar| scalar && value.value != 0);
        write!(out, " | {}", short(&show_modifiers(&kept))).unwrap();
        failures.idea_modifiers(&name, &read, names);
        write!(out, " | {}", short(&show_bound(&BoundLocalization::from_value(&item.value)))).unwrap();
        let mut scripted = ScriptedKey::default();
        write!(out, " | {} {} {}", said(scripted.append(&item.value), |()| scripted.cases.len().to_string()), option(triggers::decided_by(inner, &|item| (item.key.as_ref()?.len() % 3 != 0).then_some(item.key.as_ref()?.len() % 2 == 0)), |known| known.to_string()), triggers::Body::of(inner).items() == inner).unwrap();
        write!(out, " | {} | {} | {}", short(&said(effect_keys::adds_child(item, names), |adds| adds.to_string())), short(&said(effect_keys::description_fields(item), |items| show_items(&items))), show_items(&effect_keys::random_member_fields(item))).unwrap();
        if item.keyword_is("random_list") { write!(out, " | {}", said(effect_keys::random_list_members(item), |items| show_items(&items))).unwrap(); }
        out.push('\n');
        if depth > 0 { blocks(out, inner, names, failures, depth - 1); }
    }
}

fn content(out: &mut String, work: &Path, names: &KeyNames, name: &str) {
    let paths = lines(&work.join("files.list"));
    let of = |folder: &str| -> Vec<(String, Vec<u8>)> { paths.iter().filter(|path| path.replace('\\', "/").contains(folder)).map(|path| (path.clone(), fs::read(path).unwrap())).collect() };
    for (path, text) in of("common/") {
        if text.len() > 600_000 { continue; }
        writeln!(out, "== {path}").unwrap();
        let mut failures = modifiers::ScanFailures::distinct();
        blocks(out, &effects(&text, Some(names)).items, names, &mut failures, 5);
        writeln!(out, "failures | {}", option(failures.warning(), |text| short(&text))).unwrap();
        let mut items = conditions(&text, Some(names)).items;
        let mut logged = Vec::new();
        trigger_grammar::empty_scalar_groups("here", &mut items, &mut logged);
        writeln!(out, "groups | {} | {}", show_items(&items), short(&logged.join("; "))).unwrap();
    }
    for (path, text) in of("common/terrain/").into_iter().chain(read_blocks(&work.join("made.bin")).into_iter().take(9000).enumerate().map(|(at, text)| (at.to_string(), [b"terrain = { a = { ".as_slice(), &text, b" } } categories = { b = { ", &text, b" } }"].concat()))) {
        let mut terrain = terrain::TerrainDefinitions::default();
        let refused = terrain.append(&text).err().map(|error| error.to_string());
        let again = terrain.append(&text).is_ok();
        let show = |a: &terrain::TerrainAdjuster| format!("{},{},{}", a.movement, a.attack, a.defence);
        let categories: Vec<String> = terrain.categories.iter().map(|c| format!("{} {} {:?} {} {} {} {} {} {} {} {} {} {}", hex(&c.name), c.naval, c.control_weight, c.movement_cost, c.combat_width, c.combat_support_width, c.supply_flow_penalty_factor, c.minimum_seazone_dominance, show(&c.common_adjuster), c.class_adjusters.iter().map(show).collect::<Vec<_>>().join(";"), said(c.color(), |color| color.map(|part| part.to_bits().to_string()).join(",")), show_modifiers(&c.modifiers), c.classes.iter().map(|(name, m)| format!("{}{}", hex(name), show_modifiers(m))).collect::<String>())).collect();
        let palette: Vec<String> = terrain.palette.iter().map(|(at, t)| format!("{at} {} {:?} {} {} {}", t.name, t.category, t.atlas_index, t.perm_snow, t.spawn_city)).collect();
        writeln!(out, "terrain {path} | {refused:?} {again} | {} | {} | {} | {:?}", short(&categories.join("; ")), short(&palette.join("; ")), short(&terrain.skipped.join("; ")), terrain.naval_category(Some("deep_ocean"))).unwrap();
    }
    for (path, text) in of("map/default.map").into_iter().chain([("made".into(), b"definitions = \"a\" provinces = b terrain = c rivers = d heightmap = e tree_definition = f tree = { 3 4 x } positions = p seasons = q seasons = r".to_vec()), ("few".into(), b"definitions = a tree = { 300 }".to_vec()), ("less".into(), b"definitions = a".to_vec())]) {
        match terrain::parse_default_map(&text) {
            Ok(map) => writeln!(out, "map {path} | {} {} {} {} {} {} {:?} {:?} | {:?} {:?}", map.definitions, map.provinces, map.terrain, map.rivers, map.heightmap, map.tree_definition, map.tree_indices, map.other, map.file("seasons").ok(), map.file("none").err().map(|error| error.to_string())).unwrap(),
            Err(error) => writeln!(out, "map {path} | !{error}").unwrap(),
        }
    }
    for (path, text) in of("common/autonomous_states/").into_iter().chain(read_blocks(&work.join("made.bin")).into_iter().take(9000).enumerate().map(|(at, text)| (at.to_string(), [b"autonomy_state = { ".as_slice(), &text, b" } autonomy_state = { modifier = { ", &text, b" } }"].concat()))) {
        let (definitions, cause) = autonomy_definitions::read_definitions(&text, names);
        writeln!(out, "autonomy {path} | {} | {}", show_items(&definitions), option(cause, |why| short(&why))).unwrap();
    }
    let show_triggers = |triggers: &ScriptedTriggers| triggers.templates.iter().map(|(key, template)| format!("{} {} {}\n", hex(key), hex(&template.name), match &template.body { Ok(items) => show_items(items), Err(why) => format!("!{why}") })).collect::<String>() + &triggers.logged.join("\n");
    let scripted = of("common/scripted_triggers/");
    let list: Vec<(&str, &[u8])> = scripted.iter().map(|(path, text)| (path.as_str(), text.as_slice())).collect();
    for line in show_triggers(&ScriptedTriggers::parse(&list, names)).lines() { writeln!(out, "scripted | {}", short(line)).unwrap(); }
    for (at, texts) in read_blocks(&work.join("made.bin")).chunks(3).take(4000).enumerate() {
        let list: Vec<(&str, &[u8])> = texts.iter().map(|text| ("made", text.as_slice())).collect();
        writeln!(out, "scripted {at} | {}", short(&show_triggers(&ScriptedTriggers::parse(&list, names)))).unwrap();
        writeln!(out, "constants {at} | {}", short(&format!("{:?}", { let c = script_constants::parse(&list); ["a", "b"].map(|word| c.integer(&[word, "c"]).is_err()) }))).unwrap();
        let mut units = SubUnits::default();
        for text in texts { units.read(&[b"sub_units = { inf = { ".as_slice(), text, b" type = infantry group = g } ", text, b" } "].concat(), "made"); }
        writeln!(out, "units {at} | {}", short(&show_units(&units))).unwrap();
    }
    for line in show_units(&units(work, name)).lines() { writeln!(out, "unit | {}", short(line)).unwrap(); }
}
fn show_units(units: &SubUnits) -> String {
    let mut out = String::new();
    for name in units.registered() {
        let text = String::from_utf8_lossy(name).into_owned();
        write!(out, "{text} {:?} {:?} {:?} {:?} {:?} {:?} {:?}", units.get(&text), units.artillery(name), units.special_forces(name), units.support(name), units.group(name), units.category(name), units.naval(name)).unwrap();
        writeln!(out, " {} {:?}", said(units.air_wing(name).map(Clone::clone), |wing| format!("{:?} {:?}", wing.sizes, wing.first_requirement)), units.token_name(&content_reader_parser::tokens::Token::c_str(name))).unwrap();
    }
    let hexes = |names: Vec<&[u8]>| names.into_iter().map(hex).collect::<Vec<_>>().join(" ");
    writeln!(out, "order {}", hexes(units.in_content_order().collect())).unwrap();
    writeln!(out, "categories {}", hexes(units.categories().iter().map(Vec::as_slice).collect())).unwrap();
    for name in units.categories() { write!(out, "{:?} ", units.category_name(&content_reader_parser::tokens::Token::Name(name.clone()))).unwrap(); }
    writeln!(out, "\nmodifiers {}", hexes(units.modifiers().iter().map(Vec::as_slice).collect())).unwrap();
    writeln!(out, "gap {:?} {:?} {:?} {:?}", units.gap(), units.get("none"), units.name(3), units.support(b"none")).unwrap();
    for warning in units.warnings() { writeln!(out, "{warning}").unwrap(); }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (work, game) = (Path::new(&args[1]), args[2].as_str());
    if args[0] == "inputs" { return inputs(work, game, &args[3..]); }
    let tables = executable_tables::installed(Path::new(game)).unwrap().tables;
    let mut out = String::new();
    std::thread::Builder::new().stack_size(1 << 30).spawn_scoped_or_run(|| scope_tables(Some(tables), || {
        let name = args.get(4).map_or("vanilla", String::as_str);
        if args[0] == "rest" { return names::rest(&mut out, work, game); }
        if args[0] == "odd" { return names::odd(&mut out, work, game, name); }
        if args[0] == "names" { return names::told(&mut out, work, game, name); }
        let names = named(work, game, name);
        match args[0].as_str() {
            "files" => files(&mut out, work, &names),
            "made" => made_texts(&mut out, work, &names),
            "registry" => registry(&mut out, work),
            "words" => words(&mut out, work, &names),
            "content" => content(&mut out, work, &names, name),
            _ => panic!("no such comparison"),
        }
    }));
    fs::write(&args[3], out).unwrap();
}
trait SpawnOrRun { fn spawn_scoped_or_run(self, work: impl FnOnce() + Send); }
impl SpawnOrRun for std::thread::Builder {
    fn spawn_scoped_or_run(self, work: impl FnOnce() + Send) { std::thread::scope(|scope| { self.spawn_scoped(scope, work).unwrap().join().unwrap(); }); }
}
