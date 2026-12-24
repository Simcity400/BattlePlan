//! What the Rust app's own code answers for unit C5. `compare.py` builds it against the libraries of the
//! reference checkout and sets its answers beside those of `main.blood`, line by line.
mod content;
mod pictures;
mod pure;
mod rest;
mod settings;
mod units;

use content_reader_layers::{self as layers, ResolvedLayers};
/// Its crate is not among the reference's libraries; its one file finds here what it uses.
#[path = "../../../../crates/content-reader-province-area/src/province_area.rs"]
mod province_area;
use content_reader_map::{province_geometry, terrain};
use content_reader_script::scope_tables;
use engine_executable::executable_tables;
use std::{fmt::Write as _, fs, path::Path};

pub struct Random(pub u64);
impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    pub fn below(&mut self, n: usize) -> usize { (self.next() % n as u64) as usize }
}

pub fn write_blocks(blocks: &[Vec<u8>], out: &Path) {
    let mut bytes = Vec::new();
    for block in blocks { bytes.extend((block.len() as u32).to_le_bytes()); bytes.extend(block); }
    fs::write(out, bytes).unwrap();
}
pub fn read_blocks(path: &Path) -> Vec<Vec<u8>> {
    let bytes = fs::read(path).unwrap();
    let (mut at, mut out) = (0, Vec::new());
    while at < bytes.len() {
        let length = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        out.push(bytes[at + 4..at + 4 + length].to_vec());
        at += 4 + length;
    }
    out
}
pub fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
pub fn one_line(text: &str) -> String { text.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r") }
pub fn said<T, E: ToString>(answer: Result<T, E>, show: impl FnOnce(T) -> String) -> String { match answer { Ok(value) => show(value), Err(why) => format!("!{}", one_line(&why.to_string())) } }
pub fn option<T>(value: Option<T>, show: impl FnOnce(T) -> String) -> String { value.map_or("-".into(), show) }

pub fn stack(work: &Path, game: &str, name: &str) -> ResolvedLayers {
    let options = layers::GatherOptions { game_dir: game.into(), user_dir: work.join("stacks").join(name), cache_dir: work.join("cache"), dlc_order: None };
    layers::gather(&options).unwrap().layers
}

/// usage: KIND WORK GAME OUT STACK
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (work, game) = (Path::new(&args[1]), args[2].as_str());
    let name = args.get(4).map_or("vanilla", String::as_str);
    let tables = executable_tables::installed(Path::new(game)).unwrap().tables;
    let mut out = String::new();
    std::thread::scope(|scope| {
        std::thread::Builder::new().stack_size(1 << 30).spawn_scoped(scope, || scope_tables(Some(tables), || match args[0].as_str() {
            "inputs" => {
                settings::inputs(work);
                pure::inputs(work);
                for name in ["vanilla", "campaign"] { units::inputs(work, &stack(work, game, name), name); }
                writeln!(out, "made").unwrap();
            }
            "settings" => settings::answers(&mut out, work, game),
            "documents" => settings::documents(&mut out, work),
            "pure" => pure::answers(&mut out, work),
            "rest" => rest::answers(&mut out, work, game),
            "moves" => units::answers(&mut out, work, name),
            "content" => content::answers(&mut out, &stack(work, game, name), &work.join("stacks").join(name)),
            "raids" => content::raids_told(&mut out, &stack(work, game, name)),
            "pools" => content::pools(&mut out, &stack(work, game, name)),
            "sprites" => pictures::sprites(&mut out, &if let Some(which) = name.strip_prefix("unproven-") { pictures::unproven(work, game, which) } else { stack(work, game, name) }),
            "aircraft" => pictures::aircraft(&mut out, &stack(work, game, name), work, game, name),
            _ => panic!("no such comparison"),
        })).unwrap().join().unwrap();
    });
    fs::write(&args[3], out).unwrap();
}
