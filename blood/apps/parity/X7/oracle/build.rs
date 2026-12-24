use std::{env, fs, path::Path};

fn main() {
    let source = "../app-update/src/windows/mod.rs";
    println!("cargo::rerun-if-changed={source}");
    let text = fs::read_to_string(source).unwrap().replace("\r\n", "\n");
    let taken = |start: &str, end: &str| {
        let from = text.find(start).unwrap_or_else(|| panic!("{source} no longer has {start}"));
        let until = from + text[from..].find(end).unwrap() + end.len();
        text[from..until].to_owned()
    };
    let mut out = taken("const INTERNET_SETTINGS", ";\n");
    for name in ["fn wide(", "fn internet_setting_dword(", "fn internet_setting_text(", "pub(crate) fn system_proxy(", "fn proxy_from("] {
        out += &taken(name, "\n}\n");
    }
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("system_proxy.rs"), out).unwrap();
}
