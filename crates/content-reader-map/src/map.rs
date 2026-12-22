use content_reader_script::key_names::{KeyNames, KeyNamesSource};
use std::{
    collections::{BTreeMap, HashMap},
    io,
};

use content_reader_layers::ResolvedLayers;
use content_reader_parser::{fields::invalid, parser};
use crate::movement::{bitmap::NativeBitmap, records::engine_number};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ProvinceKind {
    Land,
    Sea,
    Lake,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProvinceDefinition {
    pub id: u32,
    pub rgb: [u8; 3],
    pub kind: ProvinceKind,
    pub continent: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CountryColors {
    pub use_overlord_color: BTreeMap<Vec<u8>, bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProvinceImage {
    pub width: u32,
    pub height: u32,
    pub province_ids: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapData {
    pub width: u32,
    pub height: u32,
    pub province_ids: Vec<u32>,
    pub definitions: BTreeMap<u32, ProvinceDefinition>,
    pub country_colors: CountryColors,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefinitionRow {
    pub line: usize,
    pub id: u16,
    pub rgb: [u8; 3],
    pub kind: Vec<u8>,
    pub coastal: bool,
    pub terrain: Vec<u8>,
    pub continent: u8,
}

impl DefinitionRow {
    pub fn kind(&self) -> Option<ProvinceKind> {
        match self.kind.as_slice() {
            b"land" => Some(ProvinceKind::Land),
            b"sea" => Some(ProvinceKind::Sea),
            b"lake" => Some(ProvinceKind::Lake),
            _ => None,
        }
    }
}

pub fn definition_rows(input: &[u8]) -> io::Result<Vec<DefinitionRow>> {
    let text = parser::c_string(input);
    let mut rows = Vec::new();
    let mut line_start = 0;
    for (index, line) in text.split(|byte| *byte == b'\n').enumerate() {
        let start = line_start;
        line_start += line.len() + 1;
        let row = line.split(|byte| *byte == b'\r').next().unwrap_or_default();
        let mut columns = Vec::with_capacity(8);
        let mut column_start = start;
        for column in row.split(|byte| *byte == b';').take(8) {
            columns.push((column_start, column));
            column_start += column.len() + 1;
        }
        let line = index + 1;
        match columns.len() {
            0..=2 => continue,
            3 => {
                return Err(invalid(format!(
                    "definition.csv line {line} has three columns; the native blue channel is \
                     not determined by the file"
                )));
            }
            _ => {}
        }
        let number = |at: usize| engine_number(&text[columns[at].0..]);
        rows.push(DefinitionRow {
            line,
            id: number(0) as u16,
            rgb: [1, 2, 3].map(|at| number(at) as u8),
            kind: columns.get(4).map_or(Vec::new(), |(_, kind)| kind.to_vec()),
            coastal: columns
                .get(5)
                .is_some_and(|(_, coastal)| *coastal == b"true"),
            terrain: columns
                .get(6)
                .map_or(b"unknown".to_vec(), |(_, terrain)| terrain.to_vec()),
            continent: if columns.len() > 7 {
                number(7) as u8
            } else {
                0
            },
        });
    }
    Ok(rows)
}

fn color_key([red, green, blue]: [u8; 3]) -> u32 {
    (u32::from(red) << 16) | (u32::from(green) << 8) | u32::from(blue)
}

pub(crate) fn require_positions(rows: &[DefinitionRow]) -> io::Result<()> {
    match rows
        .iter()
        .enumerate()
        .find(|(position, row)| usize::from(row.id) != *position)
    {
        Some((position, row)) => Err(invalid(format!(
            "definition.csv line {} declares province {} at native record {position}; records whose ID differs from their position are unsupported",
            row.line, row.id
        ))),
        None => Ok(()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definitions {
    pub provinces: BTreeMap<u32, ProvinceDefinition>,
    colors: HashMap<u32, u32>,
}

pub fn read_definitions(input: &[u8]) -> io::Result<Definitions> {
    let rows = definition_rows(input)?;
    require_positions(&rows)?;
    let mut provinces = BTreeMap::new();
    let mut colors = HashMap::new();
    for row in &rows {
        let id = u32::from(row.id);
        let kind = row.kind().ok_or_else(|| {
            invalid(format!(
                "definition.csv line {} has province kind {:?}, which the game stores as kind 1; \
                 the map does not support it",
                row.line,
                String::from_utf8_lossy(&row.kind)
            ))
        })?;
        provinces.insert(
            id,
            ProvinceDefinition {
                id,
                rgb: row.rgb,
                kind,
                continent: row.continent,
            },
        );
        if id != 0 {
            colors.insert(color_key(row.rgb), id);
        }
    }
    if provinces.is_empty() {
        return Err(invalid("definition.csv contains no provinces"));
    }
    Ok(Definitions { provinces, colors })
}

pub fn province_terrains(input: &[u8]) -> io::Result<BTreeMap<u32, Vec<u8>>> {
    let rows = definition_rows(input)?;
    require_positions(&rows)?;
    Ok(rows
        .into_iter()
        .map(|row| (u32::from(row.id), row.terrain))
        .collect())
}


pub(crate) fn decode_provinces_bmp(
    input: &[u8],
    definitions: &mut Definitions,
) -> io::Result<ProvinceImage> {
    let bitmap = NativeBitmap::decode(input)?;
    bitmap.require_rgb()?;
    let count = bitmap
        .width
        .checked_mul(bitmap.height)
        .ok_or_else(|| invalid("BMP pixel count overflows"))?;
    let mut province_ids = Vec::new();
    province_ids
        .try_reserve_exact(count)
        .map_err(|_| invalid("province image exceeds available memory"))?;
    province_ids.resize(count, 0);
    read_provinces(&bitmap, definitions, |file_row, x, id| {
        province_ids[(bitmap.height - 1 - file_row) * bitmap.width + x] = id;
    })?;
    Ok(ProvinceImage {
        width: bitmap.width as u32,
        height: bitmap.height as u32,
        province_ids,
    })
}

fn read_provinces(
    bitmap: &NativeBitmap,
    definitions: &mut Definitions,
    mut pixel: impl FnMut(usize, usize, u32),
) -> io::Result<()> {
    let mut next_id = definitions.provinces.len();
    let mut added_colors = HashMap::new();
    let mut added_provinces = Vec::new();
    for file_row in 0..bitmap.height {
        let mut previous = None;
        for (x, rgb) in bitmap.rgb_row(file_row).enumerate() {
            if let Some((held, id)) = previous && held == rgb {
                pixel(file_row, x, id);
                continue;
            }
            let key = color_key(rgb);
            let id = match definitions
                .colors
                .get(&key)
                .or_else(|| added_colors.get(&key))
                .copied()
            {
                Some(id) => id,
                None => {
                    let id = u16::try_from(next_id).map_err(|_| {
                        invalid(format!(
                            "{} province records exceed the native u16 province IDs",
                            next_id + 1
                        ))
                    })?;
                    let id = u32::from(id);
                    next_id += 1;
                    added_colors.insert(key, id);
                    added_provinces.push(ProvinceDefinition {
                        id,
                        rgb,
                        kind: ProvinceKind::Land,
                        continent: 0,
                    });
                    id
                }
            };
            pixel(file_row, x, id);
            previous = Some((rgb, id));
        }
    }
    definitions.colors.extend(added_colors);
    for province in added_provinces {
        definitions.provinces.insert(province.id, province);
    }
    Ok(())
}

fn apply_autonomy_colors(
    colors: &mut CountryColors,
    input: &[u8],
    names: &KeyNames,
) -> io::Result<()> {
    for item in content_reader_script::autonomy_definitions::settled_definitions(input, names)? {
        let Some(items) = item.value.items() else {
            continue;
        };
        let mut id = None;
        let mut inherit = false;
        for field in items {
            if field.keyword_is("id") {
                id = Some(
                    field
                        .value
                        .read_str()
                        .map_err(|error| invalid(format!("autonomy id: {error}")))?,
                );
            } else if field.keyword_is("use_overlord_color") {
                inherit = field
                    .value
                    .scalar()
                    .and_then(content_reader_parser::parser::read_bool)
                    .unwrap_or(inherit);
            }
        }
        let id = id.ok_or_else(|| invalid("autonomy_state has no id"))?;
        colors
            .use_overlord_color
            .insert(id.as_bytes().to_vec(), inherit);
    }
    Ok(())
}

pub fn read_country_colors(layers: &ResolvedLayers, names: KeyNamesSource<'_, ResolvedLayers>) -> io::Result<CountryColors> {
    let mut colors = CountryColors::default();
    let names = names(layers)?;
    for path in content_reader_layers::script_files::paths(layers, "common/autonomous_states/", Some(".txt"))? {
        apply_autonomy_colors(&mut colors, &path.read(layers)?, &**names)?;
    }
    Ok(colors)
}

pub fn load_definitions(layers: &ResolvedLayers) -> io::Result<BTreeMap<u32, ProvinceDefinition>> {
    let files = crate::terrain::read_default_map(layers)?;
    let mut definitions = read_definitions(&layers.read(&files.file("definitions")?)?)?;
    let bitmap = NativeBitmap::decode(&layers.read(&files.file("provinces")?)?)?;
    bitmap.require_rgb()?;
    read_provinces(&bitmap, &mut definitions, |_, _, _| {})?;
    Ok(definitions.provinces)
}

pub fn load(layers: &ResolvedLayers, names: KeyNamesSource<'_, ResolvedLayers>) -> io::Result<MapData> {
    let files = crate::terrain::read_default_map(layers)?;
    let mut definitions = read_definitions(&layers.read(&files.file("definitions")?)?)?;
    let image = decode_provinces_bmp(&layers.read(&files.file("provinces")?)?, &mut definitions)?;
    Ok(MapData {
        width: image.width,
        height: image.height,
        province_ids: image.province_ids,
        definitions: definitions.provinces,
        country_colors: read_country_colors(layers, names)?,
    })
}
