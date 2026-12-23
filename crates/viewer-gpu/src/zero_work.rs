use content_reader_gui::pdxshader::program::{Program, Technique};
use std::{collections::BTreeSet, fmt::Write as _, ops::Range, sync::Mutex};

struct Checked {
    effect: &'static str,
    technique: &'static str,
    identity: &'static str,
}

const LAND: Checked = Checked { effect: "gfx/FX/pdxmap.shader", technique: "terrain", identity: "4a1d9980beac2328aec9f7f4e0ff7b199b7755f21519b2096313d6f17f396d6b" };
const WATER: Checked = Checked { effect: "gfx/FX/pdxwater.shader", technique: "water", identity: "8ca6f998996e83389c41a38117acc41bddbc846afbf4bf0ae53186a39ec4ef5f" };

enum Piece {
    Theirs(Range<usize>),
    Undeclared(usize),
    Ours(&'static str),
}
use Piece::{Ours, Theirs, Undeclared};

struct Function {
    name: &'static str,
    top_level: bool,
    pieces: &'static [Piece],
}

const COLOUR_LAYERS: [Function; 3] = [
    Function {
        name: "gradient_border_multisample_alpha",
        top_level: true,
        pieces: &[Theirs(0..21)],
    },
    Function {
        name: "gradient_border_process_channel",
        top_level: true,
        pieces: &[Theirs(0..45)],
    },
    Function {
        name: "gradient_border_apply",
        top_level: false,
        pieces: &[
            Theirs(0..25),
            Theirs(27..28),
            Theirs(32..33),
            Ours("float vAlpha1 = 0.0f;\nif ( TranspA > 0.0f )\n{"),
            Undeclared(25),
            Theirs(28..29),
            Ours("}\nfloat vAlpha2 = 0.0f;\nif ( TranspB > 0.0f )\n{"),
            Undeclared(31),
            Theirs(33..34),
            Ours("}"),
            Theirs(34..43),
        ],
    },
];

pub fn checked(program: &Program) -> bool {
    [LAND, WATER].iter().any(|checked| checked.effect == program.effect && checked.is(program))
}

pub fn edit(program: &Program, technique: &Technique) -> Option<Program> {
    let checked = [LAND, WATER].into_iter().find(|checked| {
        program.effect == checked.effect && technique.name.eq_ignore_ascii_case(checked.technique)
    })?;
    if !checked.is(program) {
        note(&checked);
        return None;
    }
    let mut edited = program.clone();
    COLOUR_LAYERS.iter().try_for_each(|function| function.apply(&mut edited))?;
    Some(edited)
}

impl Checked {
    fn is(&self, program: &Program) -> bool {
        program.identity.iter().fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        }) == self.identity
    }
}

fn note(checked: &Checked) {
    static NOTED: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    if NOTED.lock().unwrap_or_else(|error| error.into_inner()).insert(checked.effect) {
        eprintln!("map shader {}: not the program the empty-layer test was checked with, so it runs as written", checked.effect);
    }
}

impl Function {
    fn apply(&self, program: &mut Program) -> Option<()> {
        let source = program
            .common
            .code
            .iter_mut()
            .chain(&mut program.pixel.code)
            .find(|source| definition(&source.text, self.name).is_some())?;
        let at = definition(&source.text, self.name)?;
        let edited = self.edited(&source.text[at.clone()])?;
        source.text.replace_range(at, &edited);
        Some(())
    }

    fn edited(&self, text: &str) -> Option<String> {
        let lines: Vec<&str> = text.lines().collect();
        let mut made: Vec<&str> = Vec::with_capacity(lines.len() + 16);
        for piece in self.pieces {
            match piece {
                Theirs(range) => made.extend(lines.get(range.clone())?),
                Undeclared(line) => made.push(lines.get(*line)?.trim_start().strip_prefix("float ")?),
                Ours(text) => made.push(text),
            }
        }
        let made = made.join("\n");
        Some(if self.top_level { made.replace("tex2D(", "tex2Dlod0(") } else { made })
    }
}

fn definition(text: &str, name: &str) -> Option<Range<usize>> {
    let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    let bytes = text.as_bytes();
    text.match_indices(name).find_map(|(at, _)| {
        let after = at + name.len();
        if at.checked_sub(1).is_some_and(|before| word(bytes[before])) || !text[after..].trim_start().starts_with('(') {
            return None;
        }
        let parameters = closing(bytes, after, b'(', b')')?;
        if !text[parameters..].trim_start().starts_with('{') {
            return None;
        }
        Some(text[..at].rfind('\n').map_or(0, |line| line + 1)..closing(bytes, parameters, b'{', b'}')?)
    })
}

fn closing(bytes: &[u8], from: usize, open: u8, close: u8) -> Option<usize> {
    let mut depth = 0usize;
    for (at, &byte) in bytes.iter().enumerate().skip(from) {
        if byte == open {
            depth += 1;
        } else if byte == close {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(at + 1);
            }
        }
    }
    None
}
