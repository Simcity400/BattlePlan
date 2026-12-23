use crate::save;
use icu_normalizer::ComposingNormalizerBorrowed;
use icu_normalizer::properties::{CanonicalCombiningClassMapBorrowed, CanonicalCompositionBorrowed, CanonicalDecompositionBorrowed, Decomposed};
use icu_properties::props::{BidiMirroringGlyph, Script};
use icu_properties::script::ScriptWithExtensions;
use icu_properties::{CodePointMapData, PropertyNamesShortBorrowed};
use std::fmt::Write;
use unicode_bidi::{BidiDataSource, BidiInfo, HardcodedBidiData};
use unicode_segmentation::UnicodeSegmentation;

/// One line for each character that has anything to say. The Blood tables are made from this file.
pub fn tables(out: &str) {
    let scripts = CodePointMapData::<Script>::new();
    let names = PropertyNamesShortBorrowed::<Script>::new();
    let extensions = ScriptWithExtensions::new();
    let mirrors = CodePointMapData::<BidiMirroringGlyph>::new();
    let classes = CanonicalCombiningClassMapBorrowed::new();
    let composition = CanonicalCompositionBorrowed::new();
    let decomposition = CanonicalDecompositionBorrowed::new();
    let mut text = String::new();
    let mut pairs: Vec<(char, char, char)> = Vec::new();
    for c in '\0'..=char::MAX {
        let script = scripts.get(c);
        let mut own: Vec<String> = extensions.get_script_extensions_val(c).iter().map(|s| names.get(s).unwrap_or("?").to_owned()).collect();
        own.sort();
        let bracket = HardcodedBidiData.bidi_matched_opening_bracket(c).map_or("-".to_owned(), |b| format!("{:x}{}", u32::from(b.opening), if b.is_open { "o" } else { "c" }));
        let parts = match decomposition.decompose(c) {
            Decomposed::Default => "-".to_owned(),
            Decomposed::Singleton(a) => format!("{:x}", u32::from(a)),
            Decomposed::Expansion(a, b) => {
                if composition.compose(a, b) == Some(c) {
                    pairs.push((a, b, c));
                }
                format!("{:x},{:x}", u32::from(a), u32::from(b))
            }
        };
        writeln!(
            text,
            "{:x} {} {} {} {} {:?} {} {}",
            u32::from(c),
            names.get(script).unwrap_or("?"),
            own.join(","),
            mirrors.get(c).mirroring_glyph.map_or("-".to_owned(), |m| format!("{:x}", u32::from(m))),
            classes.get_u8(c),
            HardcodedBidiData.bidi_class(c),
            bracket,
            parts,
        )
        .expect("text");
    }
    for (a, b, c) in pairs {
        writeln!(text, "+ {:x} {:x} {:x}", u32::from(a), u32::from(b), u32::from(c)).expect("text");
    }
    save(out, &text);
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        write!(s, "{b:02x}").expect("text");
        s
    })
}

pub fn unhex(text: &str) -> String {
    let bytes: Vec<u8> = (0..text.len() / 2).map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).expect("hex")).collect();
    String::from_utf8(bytes).expect("UTF-8")
}

/// For each text: its composed form, its clusters, and its runs from left to right with their levels.
pub fn split(cases: &str, out: &str) {
    let mut text = String::new();
    for line in std::fs::read_to_string(cases).expect("read the cases").lines() {
        let case = unhex(line);
        let composed = ComposingNormalizerBorrowed::new_nfc().normalize(&case);
        write!(text, "{} |", hex(composed.as_bytes())).expect("text");
        for (at, _) in case.grapheme_indices(true) {
            write!(text, " {at}").expect("text");
        }
        text.push_str(" |");
        let info = BidiInfo::new(&case, None);
        for (paragraph, para) in info.paragraphs.iter().enumerate() {
            write!(text, " {}:{}", para.range.start, para.level.number()).expect("text");
            let forced = BidiInfo::new(&case[para.range.clone()], Some(info.paragraphs[paragraph / 2].level));
            for info in [&info, &forced] {
                for para in if std::ptr::eq(info, &raw const forced) { &info.paragraphs[..] } else { std::slice::from_ref(para) } {
                    let (levels, runs) = info.visual_runs(para, para.range.clone());
                    for run in runs {
                        write!(text, " {}-{}@{}", run.start, run.end, levels[run.start].number()).expect("text");
                    }
                    text.push_str(" ;");
                }
            }
        }
        text.push('\n');
    }
    save(out, &text);
}

pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Characters that take part in some rule of splitting, turning or composing, and some that take part in none.
const POOLS: &[&[(u32, u32)]] = &[
    &[(0x20, 0x7e)],
    &[(0x30, 0x39), (0x2b, 0x2e), (0x24, 0x25), (0xa3, 0xa3), (0xb0, 0xb1)],
    &[(0x5d0, 0x5ea), (0x5b0, 0x5c7), (0xfb1d, 0xfb4f)],
    &[(0x620, 0x65f), (0x660, 0x669), (0x6f0, 0x6f9), (0x670, 0x6d3), (0xfe8d, 0xfefc)],
    &[(0x28, 0x29), (0x5b, 0x5b), (0x5d, 0x5d), (0x7b, 0x7b), (0x7d, 0x7d), (0x2329, 0x232a), (0x3008, 0x3011), (0xab, 0xab), (0xbb, 0xbb)],
    &[(0x202a, 0x202e), (0x2066, 0x2069), (0x200e, 0x200f), (0x61c, 0x61c), (0x200b, 0x200d)],
    &[(0x300, 0x36f), (0x1dc0, 0x1dff), (0x20d0, 0x20f0), (0x591, 0x5af), (0x61, 0x7a)],
    &[(0xc0, 0x17f), (0x1e00, 0x1eff), (0x1f00, 0x1fff), (0x300, 0x345)],
    &[(0x1100, 0x11ff), (0xa960, 0xa97c), (0xd7b0, 0xd7fb), (0xac00, 0xac40)],
    &[(0xac00, 0xd7a3), (0x11a7, 0x11c2)],
    &[(0x1f1e6, 0x1f1ff), (0x1f3fb, 0x1f3ff), (0x1f466, 0x1f469), (0x200d, 0x200d), (0xfe0f, 0xfe0f), (0x2764, 0x2764), (0x1f600, 0x1f64f)],
    &[(0x900, 0x97f), (0x200c, 0x200d)],
    &[(0x980, 0x9ff), (0xb80, 0xbff), (0xd00, 0xd7f)],
    &[(0xe00, 0xe7f), (0x1780, 0x17f9)],
    &[(0x4e00, 0x4eff), (0x3041, 0x30ff), (0xf900, 0xfaff), (0x2f800, 0x2fa1d), (0x20bb7, 0x20bb7)],
    &[(0x0a, 0x0a), (0x0d, 0x0d), (0x85, 0x85), (0x2029, 0x2029), (0x1c, 0x1f), (0x09, 0x09), (0x2028, 0x2028)],
    &[(0xfe00, 0xfe0f), (0xe0100, 0xe01ef), (0x2600, 0x26ff)],
    &[(0x391, 0x3ff), (0x400, 0x4ff)],
    &[(0x700, 0x7ff), (0x10800, 0x10fff), (0x1e900, 0x1e95f)],
    &[(0x1d15e, 0x1d1c0), (0x11080, 0x110ba), (0x1133e, 0x11357), (0x114b0, 0x114c3)],
    &[(0x2010, 0x2026), (0x2212, 0x2212), (0x2265, 0x2265), (0xa0, 0xa0)],
    &[(0x1, 0x10ffff)],
];

pub fn cases(seed: &str, count: &str, out: &str) {
    let mut random = Random(seed.parse().expect("seed"));
    let mut text = String::new();
    for _ in 0..count.parse::<u32>().expect("count") {
        let mut case = String::new();
        let pools: Vec<_> = (0..1 + random.below(4)).map(|_| POOLS[random.below(POOLS.len() as u64) as usize]).collect();
        for _ in 0..1 + random.below(24) {
            let pool = pools[random.below(pools.len() as u64) as usize];
            let (from, to) = pool[random.below(pool.len() as u64) as usize];
            case.extend(char::from_u32(from + random.below(u64::from(to - from) + 1) as u32));
        }
        writeln!(text, "{}", hex(case.as_bytes())).expect("text");
    }
    save(out, &text);
}
