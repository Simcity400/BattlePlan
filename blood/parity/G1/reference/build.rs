use std::path::Path;

fn main() {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../app-runtime/src/agent/ops/change.rs");
    println!("cargo:rerun-if-changed={}", from.display());
    let text = std::fs::read_to_string(&from).expect("the app's own list of its settings");
    let piece = |start: &str| {
        let at = text.find(start).unwrap_or_else(|| panic!("no {start} in the app's list of its settings"));
        let rest = &text[at..];
        let one_line = rest.find(";\n").map(|end| end + 2);
        let block = rest.find("\n}\n").map(|end| end + 3);
        let list = rest.find("\n];\n").map(|end| end + 4);
        let end = if start.starts_with("fn") || start.starts_with("struct") || start.starts_with("impl") { block } else if rest[..one_line.unwrap()].contains("[\n") { list } else { one_line };
        rest[..end.expect("an end")].to_owned()
    };
    let names = ["const SWITCH", "const GAME", "const UNSET", "const FOLDERS", "const DOCUMENTS", "const PLAIN", "struct Setting {", "impl Setting {", "fn token(", "fn folder<", "fn themes(", "fn map_names(", "fn volume_names(", "fn battle_sections(", "fn section_choices(", "fn listed("];
    let out: Vec<String> = names.iter().map(|name| piece(name)).collect();
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("change.rs"), out.join("\n")).unwrap();
}
