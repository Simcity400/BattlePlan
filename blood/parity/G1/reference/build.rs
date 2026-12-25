use std::path::Path;

fn text(from: &Path) -> String {
    println!("cargo:rerun-if-changed={}", from.display());
    std::fs::read_to_string(from).unwrap_or_else(|error| panic!("{}: {error}", from.display()))
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> &'a str {
    let at = text.find(start).unwrap_or_else(|| panic!("no {start}")) + start.len();
    &text[at..at + text[at..].find(end).unwrap_or_else(|| panic!("no end of {start}"))]
}

fn main() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let out = std::env::var("OUT_DIR").unwrap();
    let settings = text(&crates.join("app-runtime/src/agent/ops/change.rs"));
    let piece = |start: &str| {
        let at = settings.find(start).unwrap_or_else(|| panic!("no {start} in the app's list of its settings"));
        let rest = &settings[at..];
        let one_line = rest.find(";\n").map(|end| end + 2);
        let block = rest.find("\n}\n").map(|end| end + 3);
        let list = rest.find("\n];\n").map(|end| end + 4);
        let end = if start.starts_with("fn") || start.starts_with("struct") || start.starts_with("impl") { block } else if rest[..one_line.unwrap()].contains("[\n") { list } else { one_line };
        rest[..end.expect("an end")].to_owned()
    };
    let names = ["const SWITCH", "const GAME", "const UNSET", "const FOLDERS", "const DOCUMENTS", "const PLAIN", "struct Setting {", "impl Setting {", "fn token(", "fn folder<", "fn themes(", "fn map_names(", "fn volume_names(", "fn battle_sections(", "fn section_choices(", "fn listed("];
    std::fs::write(Path::new(&out).join("change.rs"), names.map(piece).join("\n")).unwrap();

    let shell = text(&crates.join("app-runtime/src/shell.rs"));
    std::fs::write(Path::new(&out).join("load.rs"), format!("fn restored{}\n}}\n", between(&shell, "\nfn restored", "\n}\n"))).unwrap();

    let layout = text(&crates.join("app-state/src/layout.rs"));
    let two = between(&layout, "fn two_column_overview", "\n}\n");
    let mut old = format!("const FIRST: &[(&str, &str, u32, u16, u32, u16)] = &[{}];\n", between(between(&layout, "fn original_overview", "\n}\n"), "let previous = [", "\n    ];"));
    old += &format!("const OVERVIEW: &[(&str, &str, u16, u16, u32)] = &[{}];\n", between(two, "== \"overview\" {\n        &[", "\n        ]"));
    old += &format!("const COUNTRY: &[(&str, &str, u16, u16, u32)] = &[{}];\n", between(two, "} else {\n        &[", "\n        ]"));
    let saved = between(&layout, "fn matches_saved_default", "_ => return false");
    let hashes: Vec<String> = saved.split('"').filter(|word| word.len() == 64).map(|word| format!("{word:?}")).collect();
    old += &format!("const HASHES: &[&str] = &[{}];\n", hashes.join(", "));
    let tests = text(&crates.join("app-shell/tests/integration/acceptance.rs"));
    for name in ["previous_politics", "restore_category_timeline", "restore_tile_order", "restore_air_order", "restore_navy_order", "restore_occupation_layout", "previous_army_defaults", "previous_loss_defaults", "place_view"] {
        old += &format!("fn {name}{}\n}}\n", between(&tests, &format!("\nfn {name}"), "\n}\n").replace("app_shell::catalogue", "app_base::catalogue"));
    }
    std::fs::write(Path::new(&out).join("old.rs"), old).unwrap();
}
