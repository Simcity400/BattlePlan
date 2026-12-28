mod card;
mod hinted;
mod made_up;
mod record;
mod recorder_panel;
mod surfaces;

use std::io::Write;
use std::path::Path;

#[derive(Clone, Copy)]
pub struct Digest(pub u64);

impl Digest {
    pub fn new() -> Self {
        Digest(0xcbf2_9ce4_8422_2325)
    }

    pub fn bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    pub fn number(&mut self, n: u32) {
        self.bytes(&n.to_le_bytes());
    }
}

pub fn save(path: &str, text: &str) {
    if let Some(folder) = Path::new(path).parent() {
        std::fs::create_dir_all(folder).expect("folder for the answers");
    }
    std::fs::File::create(path).and_then(|mut f| f.write_all(text.as_bytes())).expect("write the answers");
}

pub fn number(word: &str) -> u32 {
    word.parse().expect("a number")
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut words: Vec<&str> = args.iter().map(String::as_str).collect();
    let on_card = words.first() == Some(&"pictures");
    if on_card {
        words.remove(0);
    }
    let mut to = record::Record::new(on_card.then(card::Card::open));
    match words.as_slice() {
        ["hinted", font, index, level, sizes, weights, out] => hinted::digests(font, number(index), level, sizes, weights, out),
        ["fonts", list, level, sizes, weights, out] => hinted::fonts(list, level, sizes, weights, out),
        ["glyphs", font, index, level, size, weight, bin, out] => hinted::glyphs(font, number(index), level, number(size), number(weight), number(bin), out),
        ["surfaces", part, shapes, answers] => {
            surfaces::all(&mut to, part);
            to.save(shapes, answers);
        }
        ["recorder", shapes, answers] => {
            recorder_panel::all(&mut to);
            to.save(shapes, answers);
        }
        ["made-up", seed, count, shapes, answers] => {
            made_up::all(&mut to, number(seed), number(count));
            to.save(shapes, answers);
        }
        ["texts", list, seed, shapes, answers] => {
            made_up::texts(&mut to, list, number(seed), None, false);
            to.save(shapes, answers);
        }
        ["texts", list, seed, shapes, answers, font, index] => {
            made_up::texts(&mut to, list, number(seed), Some((font, number(index))), false);
            to.save(shapes, answers);
        }
        ["texts", list, seed, shapes, answers, font, index, "last"] => {
            made_up::texts(&mut to, list, number(seed), Some((font, number(index))), true);
            to.save(shapes, answers);
        }
        _ => {
            eprintln!("shapes-reference: unknown command {words:?}");
            std::process::exit(2);
        }
    }
}
