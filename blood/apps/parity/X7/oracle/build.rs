use std::{env, fs, path::Path};

fn main() {
    let taken = |source: &str, start: &str, end: &str| {
        println!("cargo::rerun-if-changed={source}");
        let text = fs::read_to_string(source).unwrap().replace("\r\n", "\n");
        let from = text.find(start).unwrap_or_else(|| panic!("{source} no longer has {start}"));
        let until = from + text[from..].find(end).unwrap() + end.len();
        text[from..until].to_owned()
    };
    let (update, startup) = ("../app-update/src/windows/mod.rs", "../recorder-app/src/startup.rs");
    let mut out = taken(update, "const INTERNET_SETTINGS", ";\n") + &taken(startup, "const PERSONALIZE_KEY", ";\n") + &taken(startup, "pub(crate) fn light_taskbar(", "\n}\n");
    for name in ["fn wide(", "fn internet_setting_dword(", "fn internet_setting_text(", "pub(crate) fn system_proxy(", "fn proxy_from("] {
        out += &taken(update, name, "\n}\n");
    }
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("settings.rs"), out).unwrap();
    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "windows" {
        println!("cargo::rerun-if-changed=src/hand.c");
        cc::Build::new().file("src/hand.c").compile("parity_x7_played");
        for library in ["user32", "ole32", "shell32", "imm32"] {
            println!("cargo::rustc-link-lib={library}");
        }
    }
}
