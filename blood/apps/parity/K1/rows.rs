mod cost;
mod pages;
mod spread;
mod tell;
mod trace;
mod walk;
mod watch;
mod words;

use std::{error::Error, path::Path};

pub struct Draws(pub u64);
impl Draws {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 11
    }
    pub fn below(&mut self, n: u64) -> u64 { if n == 0 { 0 } else { self.next() % n } }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words[..] {
        ["tell", rows, to, first, seeds, hours] => tell::run(Path::new(rows), Path::new(to), first.parse()?, seeds.parse()?, hours.parse()?),
        ["walk", game, trace, captures, seeds, rate, out] => walk::run(game, trace, captures.parse()?, seeds.parse()?, rate.parse()?, out),
        ["spread", seeds, case, out] => spread::run(seeds.parse()?, case, out),
        ["watch", seeds, looks, case, out] => watch::run(seeds.parse()?, looks.parse()?, case, out),
        ["words", game, out] => words::run(game, out),
        ["cost", out] => cost::run(out),
        _ => Err("rows tell ROWS OUT FIRST SEEDS HOURS | rows walk GAME TRACE CAPTURES SEEDS RATE OUT | rows watch SEEDS LOOKS CASE OUT | rows spread SEEDS CASE OUT | rows words GAME OUT | rows cost OUT".into()),
    }
}
