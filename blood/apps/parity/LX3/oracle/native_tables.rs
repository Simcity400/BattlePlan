//! The Rust side of `parity_lx3 tables`: put into crates/engine-executable/examples of pull request #1949's checkout, on Linux.
use engine_executable::build::ExecutableIdentity;
use engine_executable::executable_tables::{self as tables, recorded, ExecutableTables};
use std::path::Path;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn check(tables: &ExecutableTables) {
    println!("{}", if tables.recognised() { "recognised" } else { "unrecognised" });
    match &tables.version {
        Ok(version) => println!("  version: {version}"),
        Err(error) => println!("  {error}"),
    }
    for (name, digest) in tables.content_digests() {
        match digest {
            Ok(_) if name == "player command table" => println!("  {name}: verified"),
            Ok(digest) => println!("  {name}: verified, content {}", hex(&digest)),
            Err(error) => println!("  {error}"),
        }
    }
    for withheld in tables.withheld() {
        println!("  withheld: {withheld}");
    }
    if let Some(warning) = tables.build_warning() {
        println!("  {warning}");
    }
    let encoded = recorded::encode(tables);
    println!("  recorded {} bytes {}", encoded.len(), hex(&ExecutableIdentity::of(&encoded).sha256));
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let path = Path::new(&arguments[0]);
    let whole = std::fs::read(path).unwrap();
    let folder = path.parent().unwrap();
    check(&tables::decode(ExecutableIdentity::of(&whole), whole.clone(), folder));
    for pair in arguments[1..].chunks_exact(2) {
        let place = usize::from_str_radix(&pair[0], 16).unwrap();
        let mut changed = whole.clone();
        changed[place] ^= u8::from_str_radix(&pair[1], 16).unwrap();
        print!("changed at {place:#x}: ");
        check(&tables::decode(ExecutableIdentity::of(&changed), changed, folder));
    }
}
