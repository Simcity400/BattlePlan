//! Writes what the Rust drawing crates answer, for the Blood ones to be compared with.
mod controls;
mod geometry;
mod live;
mod marks;
mod style;
use std::{env, fs, path::PathBuf};

pub struct Random(pub u64);
impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    pub fn below(&mut self, n: u64) -> u64 { (self.next() >> 11) % n }
    pub fn unit(&mut self) -> f32 { (self.next() >> 40) as f32 / (1u64 << 24) as f32 }
    pub fn between(&mut self, lo: f32, hi: f32) -> f32 { lo + (hi - lo) * self.unit() }
    pub fn pick<T: Copy>(&mut self, of: &[T]) -> T { of[self.below(of.len() as u64) as usize] }
}

/// One line a case: the function, its inputs, what it answers.
#[derive(Default)]
pub struct Cases(pub String);
impl Cases {
    pub fn add(&mut self, name: &str, inputs: &[String], answer: String) {
        assert!(!answer.contains(['\t', '\n']) && inputs.iter().all(|i| !i.contains(['\t', '\n'])));
        self.0.push_str(name);
        for input in inputs {
            self.0.push('\t');
            self.0.push_str(input);
        }
        self.0.push('\t');
        self.0.push_str(&answer);
        self.0.push('\n');
    }
}
/// Neither language promises which NaN comes out, so there is one.
pub fn bits(v: f32) -> String { format!("{:08x}", if v.is_nan() { 0x7fc0_0000 } else { v.to_bits() }) }

fn main() {
    let folder = PathBuf::from(env::args().nth(1).expect("the folder to write to"));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("style.txt"), style::cases()).unwrap();
    for name in ["marks", "backdrop"] {
        let text = fs::read_to_string(format!("crates/scene-render/src/{name}.wgsl")).unwrap().replace('\r', "");
        fs::write(folder.join(format!("{name}_wgsl.txt")), text).unwrap();
    }
    // What both sides obey, and what the Rust scene answers.
    let scripts: Vec<Vec<String>> = (1..=400).map(marks::script).chain((501..=560).map(marks::leaving)).chain((601..=640).map(marks::rapid)).chain([marks::crowded()]).collect();
    fs::write(folder.join("marks.in"), scripts.iter().flatten().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    fs::write(folder.join("marks.txt"), scripts.iter().map(|s| marks::run(s)).collect::<String>()).unwrap();
    fs::write(folder.join("controls.txt"), controls::cases()).unwrap();
    fs::write(folder.join("geometry.txt"), geometry::cases()).unwrap();
    fs::write(folder.join("keys.txt"), marks::keys()).unwrap();
    fs::write(folder.join("motion.txt"), marks::motion_cases()).unwrap();
    // Last, because it changes the design for all that comes after.
    let source = |name: &str| fs::read_to_string(PathBuf::from("design").join(name)).unwrap().replace('\r', "");
    let (tokens, styles) = (source("tokens.json"), source("family-styles.json"));
    fs::write(folder.join("tokens.json"), &tokens).unwrap();
    fs::write(folder.join("family-styles.json"), &styles).unwrap();
    fs::write(folder.join("live.txt"), live::cases(&tokens, &styles)).unwrap();
}
