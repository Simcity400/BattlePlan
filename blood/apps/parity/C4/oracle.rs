//! What the Rust app's own code answers for unit C4. `oracle.py` builds it against the libraries of the reference
//! checkout; `compare.py` sets its answers beside those of `main.blood`.
use sha2::{Digest as _, Sha256};
use std::{fs, io::Write as _, path::Path};

mod content;
mod further;

/// The game's names by the number that stands for them in a binary save.
fn keywords(executable: &Path, out: &Path) {
    let tables = engine_executable::executable_tables::initialize_executable(executable).unwrap();
    engine_executable::executable_tables::enter(Some(tables));
    let keywords = engine_executable::executable_tables::keywords().unwrap();
    let mut file = std::io::BufWriter::new(fs::File::create(out).unwrap());
    for (id, name) in &keywords.names { writeln!(file, "{id}\t{name}").unwrap(); }
}

/// What a save says, each field on a line, or `!` and why it was refused.
fn told(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    match content_reader_save::parse(text) {
        Err(error) => write!(out, "!{error}").unwrap(),
        Ok(save) => {
            macro_rules! fields { ($($name:ident)*) => { $(writeln!(out, concat!(stringify!($name), ": {:?}"), save.$name).unwrap();)* } }
            fields!(date campaign_id version seed counters countries country_emissions states provinces divisions railway_guns division_templates division_template_owners war_relations war_goals wargoal_countries relation_opinions war_delivery_histories relation_tuples country_intel country_naval_launch factions faction_accounts player players land_combats fleets naval_management task_forces ships army_orders plans air_wings naval_combats naval_combat_participants equipment_definitions saved_event_targets air characters combat_log construction economy governance intel naval_history production projects session weather counter_inputs country_rosters naval_missions);
        }
    }
    out
}
/// Reads one save with many small changes, each by itself. An edit is a place, how many bytes go there and what comes instead.
fn edits(input: &str, list: &str, out: &str) {
    let (text, changes) = (fs::read(input).unwrap(), fs::read(list).unwrap());
    let word = |at: usize| u32::from_le_bytes(changes[at..at + 4].try_into().unwrap()) as usize;
    let mut file = Vec::new();
    let mut at = 0;
    while at < changes.len() {
        let (place, gone, length) = (word(at), word(at + 4), word(at + 8));
        let changed = [&text[..place], &changes[at + 12..at + 12 + length], &text[place + gone..]].concat();
        let answer = told(&changed);
        if answer[0] == b'!' { file.extend(answer) } else { file.extend(Sha256::digest(&answer)[..8].iter().flat_map(|byte| format!("{byte:02x}").into_bytes())) }
        file.push(b'\n');
        at += 12 + length;
    }
    fs::write(out, file).unwrap();
}

/// The readers of politics and military content on one user folder, or what a save says beside it.
fn stack(kind: &str, args: &[String]) {
    let [game, user, cache, list, out] = args else { panic!("content GAME USER CACHE NAMES OUT, further GAME USER CACHE SAVE OUT") };
    let tables = engine_executable::executable_tables::installed(Path::new(game)).unwrap().tables;
    let work = || content_reader_script::scope_tables(Some(tables), || {
        let options = content_reader_layers::GatherOptions { game_dir: game.into(), user_dir: user.into(), cache_dir: cache.into(), dlc_order: None };
        let mounted = content_reader_layers::gather(&options).unwrap().layers;
        let mut lines = content::Out(String::new());
        if kind == "further" {
            further::further(&mounted, &fs::read(list).unwrap(), &mut lines);
        } else {
            content::rules(&Path::new(list).with_file_name("rules.txt"));
            content::content(&mounted, Path::new(list), &mut lines);
        }
        fs::write(out, lines.0).unwrap();
    });
    std::thread::scope(|scope| std::thread::Builder::new().stack_size(1 << 30).spawn_scoped(scope, work).unwrap().join().unwrap());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args[0].as_str() {
        "keywords" => keywords(Path::new(&args[1]), Path::new(&args[2])),
        "save" => fs::write(&args[2], told(&fs::read(&args[1]).unwrap())).unwrap(),
        "content" | "further" => stack(&args[0], &args[1..]),
        "edits" => edits(&args[1], &args[2], &args[3]),
        other => panic!("no comparison called {other}"),
    }
}
