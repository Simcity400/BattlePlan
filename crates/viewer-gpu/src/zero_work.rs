use content_reader_gui::pdxshader::program::{Program, Source};
use sha2::{Digest as _, Sha256};
use std::{collections::BTreeSet, fmt::Write as _, ops::Range, sync::Mutex};

enum Piece {
    Theirs(Range<usize>),
    Undeclared(usize),
    Ours(&'static str),
}
use Piece::{Ours, Theirs, Undeclared};

struct Function {
    name: &'static str,
    text: &'static str,
    top_level: bool,
    pieces: &'static [Piece],
}

const COLOUR_LAYERS: &[Function] = &[
    Function {
        name: "gradient_border_multisample_alpha",
        text: "1e4202fc53a631260de4b1400e8125417555d868cc8020407db9c834a35f87da",
        top_level: true,
        pieces: &[Theirs(0..21)],
    },
    Function {
        name: "gradient_border_process_channel",
        text: "2ea56401cb6590f2cdde5417f59570d8eb2523fdf4838e394a7bc39ab3659a0e",
        top_level: true,
        pieces: &[Theirs(0..45)],
    },
    Function {
        name: "gradient_border_apply",
        text: "624764c02fe417737f2602937758c78abd00c4bb017626fa6daff5bbb4e3a49c",
        top_level: false,
        pieces: &[
            Theirs(0..25),
            Ours("float vAlpha1 = 0.0f;"),
            Theirs(27..28),
            Ours("if ( TranspA > 0.0f )\n{"),
            Undeclared(25),
            Theirs(28..29),
            Ours("}\nfloat vAlpha2 = 0.0f;"),
            Theirs(32..33),
            Ours("if ( TranspB > 0.0f )\n{"),
            Undeclared(31),
            Theirs(33..34),
            Ours("}"),
            Theirs(34..43),
        ],
    },
];

const SNOW: &[Function] = &[
    Function {
        name: "GetSnow",
        text: "fa269c439d2bcd8db831e4bddf63ebdff1d036ef1d5b10563e2cd99b2fa5af7e",
        top_level: false,
        pieces: &[Theirs(0..4)],
    },
    Function {
        name: "ApplySnow",
        text: "849bdd4d95a5f000df6bf3f8e7d0ab0c8aa1a55287c912fa8afe57b8c54e71ca",
        top_level: false,
        pieces: &[
            Theirs(0..3),
            Ours(
                "float vAnySnow = max( vMudSnowColor.g, vMudSnowColor.b );
                vAnySnow = vAnySnow + abs( ddx_fine( vAnySnow ) ) + abs( ddy_fine( vAnySnow ) );
                vAnySnow = vAnySnow + abs( ddx_fine( vAnySnow ) ) + abs( ddy_fine( vAnySnow ) );
                if ( vAnySnow <= 0.0f )
                {
                    vNormal = normalize( vNormal );
                    vSnowAlphaOut = 0.0f;
                    return vColor;
                }",
            ),
            Theirs(3..38),
        ],
    },
];

const MUD: &[Function] = &[Function {
    name: "GetMudColor",
    text: "0ce1c9f500f6ec736470489beb6e9585d7445c8a9c47a7d10d2796c640a23874",
    top_level: false,
    pieces: &[
        Theirs(0..3),
        Ours(
            "float vAnyMud = max( vMudSnowColor.r, vMudSnowColor.a );
            vAnyMud = vAnyMud + abs( ddx_fine( vAnyMud ) ) + abs( ddy_fine( vAnyMud ) );
            vAnyMud = vAnyMud + abs( ddx_fine( vAnyMud ) ) + abs( ddy_fine( vAnyMud ) );
            if ( vAnyMud <= 0.0f )
            {
                vNormal = normalize( vNormal );
                return vResult;
            }",
        ),
        Theirs(3..21),
    ],
}];

pub fn rewrite(program: &Program) -> Option<Program> {
    let mut made = None;
    for functions in [COLOUR_LAYERS, SNOW, MUD] {
        let mut next = made.as_ref().unwrap_or(program).clone();
        match functions.iter().try_for_each(|function| function.apply(&mut next)) {
            Ok(()) => made = Some(next),
            Err(Unmatched::Different(name)) => note(&program.effect, name),
            Err(Unmatched::Absent(name)) if program.effect.ends_with("pdxmap.shader") => note(&program.effect, name),
            Err(Unmatched::Absent(_)) => {}
        }
    }
    made
}

enum Unmatched {
    Absent(&'static str),
    Different(&'static str),
}

fn note(effect: &str, name: &'static str) {
    static NOTED: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    if NOTED.lock().unwrap_or_else(|error| error.into_inner()).insert(name) {
        eprintln!("map shader {effect}: {name} is not the version the zero-amount test knows, so it runs as written");
    }
}

fn sources(program: &mut Program) -> impl Iterator<Item = &mut Source> {
    program
        .common
        .code
        .iter_mut()
        .chain(&mut program.vertex.code)
        .chain(&mut program.pixel.code)
}

impl Function {
    fn apply(&self, program: &mut Program) -> Result<(), Unmatched> {
        let mut unmatched = Unmatched::Absent(self.name);
        for source in sources(program).filter(|source| source.text.contains(self.name)) {
            let text = source.text.replace('\r', "");
            for at in definitions(&text, self.name) {
                if digest(&text[at.clone()]) == self.text {
                    source.text = format!("{}{}{}", &text[..at.start], self.rewritten(&text[at.clone()]), &text[at.end..]);
                    return Ok(());
                }
                unmatched = Unmatched::Different(self.name);
            }
        }
        Err(unmatched)
    }

    fn rewritten(&self, text: &str) -> String {
        let lines: Vec<&str> = text.split('\n').collect();
        let mut made: Vec<&str> = Vec::with_capacity(lines.len() + 16);
        for piece in self.pieces {
            match piece {
                Theirs(range) => made.extend(&lines[range.clone()]),
                Undeclared(line) => made.push(lines[*line].trim_start().trim_start_matches("float ")),
                Ours(text) => made.push(text),
            }
        }
        let made = made.join("\n");
        if self.top_level { made.replace("tex2D(", "tex2Dlod0(") } else { made }
    }
}

fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().fold(String::with_capacity(64), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

fn definitions<'a>(text: &'a str, name: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
    let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    text.match_indices(name).filter_map(move |(at, _)| {
        let bytes = text.as_bytes();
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
