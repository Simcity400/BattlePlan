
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

pub fn parse_unit_stacks(input: &[u8]) -> io::Result<Vec<UnitStack>> {
    const WHAT: &str = "unitstacks.txt";
    let input = input.strip_prefix(b"\xef\xbb\xbf").unwrap_or(input);
    let text = std::str::from_utf8(input).map_err(|_| invalid(format!("{WHAT} is not UTF-8")))?;
    let mut stacks = Vec::with_capacity(input.len() / 32);
    for (index, line) in text.lines().enumerate() {
        if line.trim_start().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let line_number = index + 1;
        let mut fields = [""; 7];
        let mut count = 0;
        for field in line.split(';') {
            if let Some(slot) = fields.get_mut(count) {
                *slot = field.trim();
            }
            count += 1;
        }
        if count != fields.len() {
            return Err(invalid(format!("{WHAT} line {line_number} has {count} fields, not 7")));
        }
        let integer = |field: usize, name: &str| {
            let value = fields[field];
            value
                .parse::<u32>()
                .map_err(|_| invalid(format!("{WHAT} line {line_number} has a bad {name}: {value:?}")))
        };
        let float = |field: usize, name: &str| {
            let value = fields[field];
            if let Some((plain, end)) = content_reader_parser::crt::plain_f32(value.as_bytes())
                && end == value.len()
            {
                return Ok(plain);
            }
            let parsed: f32 = value
                .parse()
                .map_err(|_| invalid(format!("{WHAT} line {line_number} has a bad {name}: {value:?}")))?;
            if parsed.is_finite() {
                Ok(parsed)
            } else {
                Err(invalid(format!("{WHAT} line {line_number} has a non-finite {name}: {value:?}")))
            }
        };
        stacks.push(UnitStack {
            province: integer(0, "province")?,
            kind: integer(1, "type")?,
            x: float(2, "x")?,
            y: float(3, "y")?,
            z: float(4, "z")?,
            rotation: float(5, "rotation")?,
            scale: float(6, "scale")?,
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
    let mut buildings = Vec::with_capacity(input.len() / 48);
    let mut line_start = 0;
    for (index, line) in input.split(|byte| *byte == b'\n').enumerate() {
        let from = line_start;
        line_start += line.len() + 1;
        let mut starts = [0; 7];
        let mut fields: [&[u8]; 7] = [&[]; 7];
        let (mut count, mut start) = (0, 0);
        for field in line.split(|byte| *byte == b';') {
            if count < fields.len() {
                (fields[count], starts[count]) = (field, start);
            }
            count += 1;
            start += field.len() + 1;
        }
        if count != fields.len() {
            continue;
        }
        let number = index + 1;
        let integer = |field: usize| strtol(&input[from + starts[field]..]) as u32;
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
