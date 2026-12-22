
use std::io;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnitStack {
    pub province: u32,
    pub kind: u32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub rotation: f32,
    pub scale: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BuildingPosition {
    pub state: u32,
    pub kind: String,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub rotation: f32,
    pub adjacent_sea: u32,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn lines(input: &[u8], what: &str) -> io::Result<Vec<(usize, Vec<String>)>> {
    let input = input.strip_prefix(b"\xef\xbb\xbf").unwrap_or(input);
    let text = std::str::from_utf8(input).map_err(|_| invalid(format!("{what} is not UTF-8")))?;
    Ok(text
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty() && !line.trim_start().starts_with('#'))
        .map(|(index, line)| {
            (
                index + 1,
                line.split(';')
                    .map(|field| field.trim().to_owned())
                    .collect(),
            )
        })
        .collect())
}

fn field<'a>(fields: &'a [String], index: usize, what: &str, line: usize) -> io::Result<&'a str> {
    fields.get(index).map(String::as_str).ok_or_else(|| {
        invalid(format!(
            "{what} line {line} has only {} fields",
            fields.len()
        ))
    })
}

fn integer(
    fields: &[String],
    index: usize,
    what: &str,
    line: usize,
    name: &str,
) -> io::Result<u32> {
    let value = field(fields, index, what, line)?;
    value
        .parse()
        .map_err(|_| invalid(format!("{what} line {line} has a bad {name}: {value:?}")))
}

fn float(fields: &[String], index: usize, what: &str, line: usize, name: &str) -> io::Result<f32> {
    let value = field(fields, index, what, line)?;
    let parsed: f32 = value
        .parse()
        .map_err(|_| invalid(format!("{what} line {line} has a bad {name}: {value:?}")))?;
    if !parsed.is_finite() {
        return Err(invalid(format!(
            "{what} line {line} has a non-finite {name}: {value:?}"
        )));
    }
    Ok(parsed)
}

pub(crate) fn parse_unit_stacks(input: &[u8]) -> io::Result<Vec<UnitStack>> {
    let what = "unitstacks.txt";
    let mut stacks = Vec::new();
    for (line, fields) in lines(input, what)? {
        if fields.len() != 7 {
            return Err(invalid(format!(
                "{what} line {line} has {} fields, not 7",
                fields.len()
            )));
        }
        stacks.push(UnitStack {
            province: integer(&fields, 0, what, line, "province")?,
            kind: integer(&fields, 1, what, line, "type")?,
            x: float(&fields, 2, what, line, "x")?,
            y: float(&fields, 3, what, line, "y")?,
            z: float(&fields, 4, what, line, "z")?,
            rotation: float(&fields, 5, what, line, "rotation")?,
            scale: float(&fields, 6, what, line, "scale")?,
        });
    }
    Ok(stacks)
}

fn strtof(field: &[u8]) -> f32 {
    let text = content_reader_parser::parser::c_string(field);
    if let Some(value) = content_reader_parser::crt::scan_f32(text) {
        return value;
    }
    let space = text
        .iter()
        .take_while(|byte| matches!(byte, b' ' | b'\t'..=b'\r'))
        .count();
    let start = space + usize::from(matches!(text.get(space), Some(b'+' | b'-')));
    let rest = &text[start..];
    let named = |word: &[u8]| {
        rest.get(..word.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(word))
    };
    let end = if named(b"inf") || named(b"nan") {
        start + 3
    } else {
        let hexadecimal = matches!(rest, [b'0', b'x' | b'X', ..]);
        let radix = if hexadecimal { 16 } else { 10 };
        let digits = |from: usize| {
            rest[from..]
                .iter()
                .take_while(|byte| char::from(**byte).is_digit(radix))
                .count()
        };
        let mut at = if hexadecimal { 2 } else { 0 };
        let whole = digits(at);
        at += whole;
        let mut fraction = 0;
        if rest.get(at) == Some(&b'.') {
            fraction = digits(at + 1);
            at += 1 + fraction;
        }
        match (whole + fraction > 0, hexadecimal) {
            (true, _) => start + at,
            (false, true) => start + 1,
            (false, false) => return 0.0,
        }
    };
    content_reader_parser::crt::scan_f32(&text[..end]).unwrap_or(0.0)
}

fn strtol(text: &[u8]) -> i32 {
    let space = text
        .iter()
        .take_while(|byte| matches!(byte, b' ' | b'\t'..=b'\r'))
        .count();
    let sign = usize::from(matches!(text.get(space), Some(b'+' | b'-')));
    let digits = text[space + sign..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    content_reader_parser::fixed5::decimal_i32(&text[..space + sign + digits])
}

pub(crate) fn parse_buildings(input: &[u8]) -> io::Result<Vec<BuildingPosition>> {
    let what = "buildings.txt";
    let mut buildings = Vec::new();
    let mut line_start = 0;
    for (index, line) in input.split(|byte| *byte == b'\n').enumerate() {
        let fields: Vec<&[u8]> = line.split(|byte| *byte == b';').collect();
        let from = line_start;
        line_start += line.len() + 1;
        if fields.len() != 7 {
            continue;
        }
        let number = index + 1;
        let integer = |field: usize| {
            let offset: usize = fields[..field].iter().map(|text| text.len() + 1).sum();
            strtol(&input[from + offset..]) as u32
        };
        let float = |field: usize, name: &str| {
            let value = strtof(fields[field]);
            if value.is_finite() {
                Ok(value)
            } else {
                Err(invalid(format!(
                    "{what} line {number} has a non-finite {name}: {:?}",
                    String::from_utf8_lossy(fields[field])
                )))
            }
        };
        buildings.push(BuildingPosition {
            state: integer(0),
            kind: std::str::from_utf8(fields[1])
                .map_err(|_| {
                    invalid(format!(
                        "{what} line {number} has a building type that is not UTF-8"
                    ))
                })?
                .to_owned(),
            x: float(2, "x")?,
            y: float(3, "y")?,
            z: float(4, "z")?,
            rotation: float(5, "rotation")?,
            adjacent_sea: integer(6),
        });
    }
    Ok(buildings)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeatherPosition {
    pub line: usize,
    pub region: i32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub small: bool,
}

pub fn parse_weather_positions(input: &[u8]) -> (Vec<WeatherPosition>, Vec<(usize, usize)>) {
    let mut anchors = Vec::new();
    let mut skipped = Vec::new();
    for (index, line) in input.split(|byte| *byte == b'\n').enumerate() {
        if line.is_empty() {
            continue;
        }
        let line = line.split(|byte| *byte == b'\r').next().unwrap_or_default();
        let fields: Vec<&[u8]> = line.split(|byte| *byte == b';').collect();
        let [region, x, y, z, size] = fields[..] else {
            skipped.push((index + 1, fields.len()));
            continue;
        };
        let size = size
            .iter()
            .map(u8::to_ascii_lowercase)
            .skip_while(|byte| matches!(byte, b' ' | b'\t'..=b'\r'))
            .take(5)
            .collect::<Vec<_>>();
        anchors.push(WeatherPosition {
            line: index + 1,
            region: strtol(region),
            x: strtof(x),
            y: strtof(y),
            z: strtof(z),
            small: size == b"small",
        });
    }
    (anchors, skipped)
}

pub fn read_unit_stacks(layers: &content_reader_layers::ResolvedLayers) -> io::Result<Vec<UnitStack>> {
    layers
        .recorded_product("unit stack positions", 1, &[], |layers| {
            let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
            hasher.update_str("unit_stacks/v1");
            hasher.update_fixed(&layers.context_digest());
            let key = hasher.finish();
            layers.cached_bytes(
                "positions",
                "unit_stacks",
                1,
                key,
                |layers| parse_unit_stacks(&layers.read("map/unitstacks.txt")?),
                |stacks| {
                    let mut out = Vec::with_capacity(stacks.len() * 28);
                    for s in stacks {
                        out.extend_from_slice(&s.province.to_le_bytes());
                        out.extend_from_slice(&s.kind.to_le_bytes());
                        out.extend_from_slice(&s.x.to_le_bytes());
                        out.extend_from_slice(&s.y.to_le_bytes());
                        out.extend_from_slice(&s.z.to_le_bytes());
                        out.extend_from_slice(&s.rotation.to_le_bytes());
                        out.extend_from_slice(&s.scale.to_le_bytes());
                    }
                    Some(out)
                },
                |bytes| {
                    if !bytes.len().is_multiple_of(28) {
                        return None;
                    }
                    let mut stacks = Vec::with_capacity(bytes.len() / 28);
                    for c in bytes.chunks_exact(28) {
                        stacks.push(UnitStack {
                            province: u32::from_le_bytes(c[0..4].try_into().ok()?),
                            kind: u32::from_le_bytes(c[4..8].try_into().ok()?),
                            x: f32::from_le_bytes(c[8..12].try_into().ok()?),
                            y: f32::from_le_bytes(c[12..16].try_into().ok()?),
                            z: f32::from_le_bytes(c[16..20].try_into().ok()?),
                            rotation: f32::from_le_bytes(c[20..24].try_into().ok()?),
                            scale: f32::from_le_bytes(c[24..28].try_into().ok()?),
                        });
                    }
                    Some(stacks)
                },
            )
        })
        .map(|value| value.as_ref().clone())
}

pub fn read_buildings(layers: &content_reader_layers::ResolvedLayers) -> io::Result<Vec<BuildingPosition>> {
    match layers.read("map/buildings.txt") {
        Ok(bytes) => parse_buildings(&bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}
