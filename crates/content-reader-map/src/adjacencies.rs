
use std::io;

use content_reader_parser::{fields::invalid, fixed5::decimal_i32};

pub const SEA_CROSSING: u8 = 1;
pub const RIVER: u8 = 2;
pub const LARGE_RIVER: u8 = 3;
pub const IMPASSABLE: u8 = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adjacency {
    pub from: u32,
    pub to: u32,
    pub kind: u8,
    pub through: i32,
    pub start: (i32, i32),
    pub stop: (i32, i32),
    pub rule: Option<Vec<u8>>,
}

struct Csv<'a> {
    bytes: &'a [u8],
    position: usize,
}

struct Field {
    text: Vec<u8>,
    ended: bool,
}

impl Csv<'_> {
    fn next(&mut self) -> Option<u8> {
        let byte = self.bytes.get(self.position).copied();
        self.position += 1;
        byte.filter(|byte| *byte != 0xFF)
    }

    fn field(&mut self) -> Field {
        let mut text = Vec::new();
        loop {
            match self.next() {
                None => {
                    text.push(0);
                    return Field { text, ended: false };
                }
                Some(b';' | b'\n') => return Field { text, ended: true },
                Some(byte) => text.push(byte),
            }
        }
    }

    fn integer(&mut self, value: &mut i32) -> bool {
        let field = self.field();
        if field.ended {
            *value = decimal_i32(&field.text);
        }
        field.ended
    }

    fn skip_line(&mut self) {
        loop {
            match self.next() {
                None | Some(b'\n') => return,
                Some(_) => {}
            }
        }
    }
}

pub fn parse(bytes: &[u8]) -> io::Result<Vec<Adjacency>> {
    let mut csv = Csv { bytes, position: 0 };
    csv.skip_line();
    let (mut to, mut through) = (0, 0);
    let mut rows = Vec::new();
    loop {
        let mut from = 0;
        if !csv.integer(&mut from) || from < 0 {
            break;
        }
        if from == 0 {
            continue;
        }
        csv.integer(&mut to);
        let kind = match csv.field().text.as_slice() {
            b"sea" => SEA_CROSSING,
            b"river" => RIVER,
            b"river_large" => LARGE_RIVER,
            b"impassable" => IMPASSABLE,
            _ => 0,
        };
        csv.integer(&mut through);
        let mut ends = [0; 4];
        for end in &mut ends {
            csv.integer(end);
        }
        let rule = csv.field().text;
        let target = u32::try_from(to).map_err(|_| {
            invalid(format!(
                "adjacency {from};{to} (row {}) names a negative To province, which the game uses unchecked as an index into its province table",
                rows.len() + 1
            ))
        })?;
        rows.push(Adjacency {
            from: from as u32,
            to: target,
            kind,
            through,
            start: (ends[0], ends[1]),
            stop: (ends[2], ends[3]),
            rule: (!rule.is_empty()).then_some(rule),
        });
        csv.skip_line();
    }
    Ok(rows)
}

pub fn read(layers: &content_reader_layers::ResolvedLayers) -> io::Result<Vec<Adjacency>> {
    parse(&layers.read(&content_reader_key_names::terrain::read_default_map(layers)?.file("adjacencies")?)?)
}
