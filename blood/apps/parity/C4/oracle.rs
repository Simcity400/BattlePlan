//! What the Rust app's own code answers for unit C4. `oracle.py` builds it against the libraries of the reference
//! checkout; `compare.py` sets its answers beside those of `main.blood`.
use std::{fs, io::Write as _, path::Path};

/// The game's names by the number that stands for them in a binary save.
fn keywords(executable: &Path, out: &Path) {
    let tables = engine_executable::executable_tables::initialize_executable(executable).unwrap();
    engine_executable::executable_tables::enter(Some(tables));
    let keywords = engine_executable::executable_tables::keywords().unwrap();
    let mut file = std::io::BufWriter::new(fs::File::create(out).unwrap());
    for (id, name) in &keywords.names { writeln!(file, "{id}\t{name}").unwrap(); }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args[0].as_str() {
        "keywords" => keywords(Path::new(&args[1]), Path::new(&args[2])),
        other => panic!("no comparison called {other}"),
    }
}
