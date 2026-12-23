//! What the Rust synthetic game writes to the disk and holds in its tables, as text. `synthetic.blood` writes the same.
//! usage: synthetic (the files are made in the folder that TMP and TEMP name and removed again)
use engine_executable::executable_tables::{commands::{Source, Object, Target, Token}, recorded, registries::TriggerReader};
use engine_executable::fixed_tokens::FixedToken;
use std::path::Path;
use synthetic_game::{Built, Dlc, Executable, Installation, Kind, Map, Part, Province, SETTINGS};

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn sha(bytes: &[u8]) -> String { hex(&engine_executable::build::ExecutableIdentity::of(bytes).sha256) }

fn walk(root: &Path, at: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(at).unwrap() {
        let path = entry.unwrap().path();
        let shown = path.strip_prefix(root).unwrap().to_str().unwrap().replace('\\', "/");
        if path.is_dir() { out.push(format!("{shown}/")); walk(root, &path, out); }
        else {
            let bytes = std::fs::read(&path).unwrap();
            let text = if bytes.len() < 400 { String::from_utf8_lossy(&bytes).replace('\n', "|") } else { String::new() };
            out.push(format!("{shown} {} {} {}", bytes.len(), sha(&bytes), if bytes.contains(&0) { "" } else { &text }));
        }
    }
}
fn show_built(name: &str, built: &Built) {
    let mut lines = Vec::new();
    walk(built.root(), built.root(), &mut lines);
    lines.sort();
    println!("{name}: {} entries", lines.len());
    for line in lines { println!("  {line}"); }
}

fn show(name: &str, made: Executable) {
    let tables = made.build();
    let bytes = recorded::encode(tables);
    println!("{name}: {} bytes {}", bytes.len(), sha(&bytes));
    if bytes.len() < 4000 { println!("  {}", hex(&bytes)); }
    for withheld in tables.withheld() { println!("  {withheld}"); }
    println!("  warning {}", tables.build_warning().unwrap_or_default());
    println!("  recognised {}", tables.recognised());
    if let Ok(keywords) = &tables.keywords {
        println!("  modifiers {}", keywords.fixed_modifiers().map_or_else(|error| error.to_string(), |names| names.len().to_string()));
        for token in FixedToken::ALL {
            println!("  {:#x} {} {} {}", token.id(), keywords.by_id(token.id()).unwrap_or("-"), keywords.proves(*token), keywords.fixed(*token).map_or_else(|error| error.to_string(), str::to_owned));
        }
    }
    if let Ok(cursors) = &tables.cursors { println!("  cursors {}", cursors.slots.len()); }
}

fn main() {
    show_built("plain", &Installation::new("plain").build());
    let full = Installation::new("full-1_A").executable(b"other bytes").language("l_german")
        .setting("volume", "3").file("common/a.txt", "first").file("common/a.txt", "second").file("deep/er/x.bin", [0u8, 1, 2])
        .localisation("l_german", "names", &[("KEY", "W\u{e4}rter"), ("OTHER", "say \"x\"")]).localisation("english", "plain", &[])
        .dlc(Dlc::new("dlc001_x", "First Pack").file("history/b.txt", "b")).dlc(Dlc::new("dlc002_y", "Second").disabled()).dlc(Dlc::new("dlc003_z", "Third").disabled())
        .with_map(&Map::quarters()).file("map/default.map", "replaced").build();
    show_built("full", &full);
    let wide = Map { width: 128, height: 64, provinces: vec![
        Province { id: 1, rgb: [1, 2, 3], kind: Kind::Sea, area: [0, 0, 100, 64] },
        Province { id: 2, rgb: [250, 0, 9], kind: Kind::Land, area: [100, 0, 128, 63] },
        Province { id: 3, rgb: [0, 0, 1], kind: Kind::Sea, area: [0, 0, 128, 64] },
    ] };
    for (path, bytes) in wide.facts().iter().chain(&wide.art()) { println!("wide {path} {} {}", bytes.len(), sha(bytes)); }
    println!("{SETTINGS:?}");

    show("empty", Executable::empty());
    let tokens: Vec<FixedToken> = FixedToken::ALL.iter().copied().step_by(3).collect();
    show("fixed", Executable::fixed_layout(&tokens).unproven(tokens[0]).unproven(tokens[30]));
    show("made up", Executable::empty().keyword(FixedToken::Unselected.id(), "made_up").keyword(FixedToken::ALL[7].id(), "other"));
    show("pinned only", Executable::empty().modifiers(["a", "b"]).pinned());
    show("unproven only", Executable::empty().unproven(FixedToken::ALL[1]));
    let rich = || Executable::empty().executable(b"game").version("9.9.9").keyword(7, "Seven").words(["army", "ARMY", "navy", "Seven"]).keyword(0x20_0000, "far").word("after_far")
        .trigger("has_war", 3, TriggerReader::Assign, 5).trigger_at(6, "early", 1, TriggerReader::Own(0xabc), 6).trigger("army", 9, TriggerReader::Comparison, 7).trigger("zz", 0, TriggerReader::Body, 1 << 40)
        .effect("add_x", 1, 2, 0xfeed).effect_at(5, "first_effect", 3, 4, 0).named_effect_class("army", 77)
        .auxiliary(|tables| {
            tables.equipment_categories = Ok(vec![(1, 2, "tank"), (9, 4, "plane")]);
            tables.missions = Ok(vec![("bomb", 3)]);
            tables.rules = Ok(vec![("zz_rule", "ZZ", true, false)]);
            tables.air_graph_scale = Ok(2.5);
        })
        .variables(|tables| { tables.country.push("stability"); tables.global.push("date"); })
        .command(0x300, "CLater", Token::Word(4), Target::Units(0x20)).command(0x100, "CFirst", Token::Constant(12), Target::Sources(&[Source::Country(8), Source::Reference(16, Object::ALL[1])]))
        .folds('\u{e4}', 'a').folds('\u{df}', 's').cursors(["gfx/cursors/a.cur", "", "gfx/b.ani"]);
    show("rich", rich());
    println!("tokens {:?} {:?} {:?}", rich().token("NAVY"), rich().token("far"), rich().token("nothing"));
    for (part, name) in [(Part::Version, "version"), (Part::Keywords, "keywords"), (Part::Registries, "registries"), (Part::Auxiliary, "auxiliary"), (Part::Variables, "variables"),
        (Part::Numeric, "numeric"), (Part::Commands, "commands"), (Part::Folding, "folding"), (Part::Cursors, "cursors")] {
        show(name, rich().withhold(part, "first reason").withhold(part, "last reason"));
    }
    show("two", rich().withhold(Part::Auxiliary, "own reason").withhold(Part::Keywords, "no words"));
}
