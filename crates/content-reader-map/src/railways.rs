
use std::io;

use content_reader_layers::ResolvedLayers;
use content_reader_parser::{fields::invalid, fixed5::decimal_i32};
use content_reader_script::native::{self, Reader};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Railway {
    pub level: i32,
    pub provinces: Vec<i32>,
}

fn next(reader: &mut Reader) -> (bool, i32) {
    let read = reader.advance();
    reader.current = reader.resolve(reader.current.clone());
    (read, decimal_i32(&reader.current.text))
}

pub fn parse(input: &[u8]) -> Vec<Railway> {
    let mut reader = Reader::new(native::lex(input, native::Mode::KeepMark));
    let mut out = Vec::new();
    loop {
        let (read, level) = next(&mut reader);
        if !read {
            break;
        }
        let (_, count) = next(&mut reader);
        let provinces: Vec<i32> = (0..count.max(0)).map(|_| next(&mut reader).1).collect();
        if provinces.len() >= 2 {
            out.push(Railway { level, provinces });
        }
    }
    out
}

pub fn read(layers: &ResolvedLayers) -> io::Result<Vec<Railway>> {
    match layers.read("map/railways.txt") {
        Ok(bytes) => Ok(parse(&bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(invalid(format!("map/railways.txt: {error}"))),
    }
}
