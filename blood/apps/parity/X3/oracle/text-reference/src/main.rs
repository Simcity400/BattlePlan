//! What the Rust app makes of fonts and texts, written as text for the Blood port's comparison (unit X3).

mod masks;
mod texts;
mod unicode;

use std::io::Write;
use std::path::Path;

/// FNV-1a over 64 bits: short, and the same few lines on both sides.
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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["masks", font, index, level, sizes, weights, out] => masks::digests(font, index, level, sizes, weights, out),
        ["mask", font, index, level, size, weight, ink, glyph] => masks::one(font, index, level, size, weight, ink, glyph),
        ["outlines", font, index, size, weight, out] => masks::outlines(font, index, size, weight, out),
        ["same", sizes, weights] => masks::same_as_the_app(sizes, weights),
        ["face", font, index, out] => masks::face(font, index, out),
        ["damage", font, index, seed, count, out] => masks::damage(font, index, seed, count, out),
        ["pairs", font, index, out] => masks::pairs(font, index, out),
        ["tables", out] => unicode::tables(out),
        ["split", cases, out] => unicode::split(cases, out),
        ["cases", seed, count, out] => unicode::cases(seed, count, out),
        ["lay", kind, styles, cases, out] => texts::lay(kind, styles, cases, out, false),
        ["laid", kind, styles, cases, out] => texts::lay(kind, styles, cases, out, true),
        ["fonts", kind, out] => texts::fonts(kind, out),
        ["raw", font, weight, text] => texts::raw(font, weight, text),
        ["atlas", page, budget, steps, out] => texts::atlas(page, budget, steps, out),
        ["listed", list, out] => texts::listed(list, out),
        ["cjk", out] => texts::faces(out),
        ["tabular", out] => std::fs::write(out, scene_text::tabular_primary_font().expect("the numerals follow each other")).expect("write the font"),
        _ => {
            eprintln!("text-reference: unknown command {words:?}");
            std::process::exit(2);
        }
    }
}
