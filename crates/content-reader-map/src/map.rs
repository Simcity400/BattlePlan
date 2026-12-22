use content_reader_script::key_names::{KeyNames, KeyNamesSource};
use std::{collections::BTreeMap, io, sync::Arc};

use content_reader_layers::{ResolvedLayers, content::Bytes};
use content_reader_parser::{fields::invalid, parser};
use crate::{movement::{bitmap::NativeBitmap, records::engine_number}, raster::{self, ProvinceRaster}};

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

    pub(crate) fn native_kind(&self) -> io::Result<ProvinceKind> {
        self.kind().ok_or_else(|| {
            invalid(format!(
                "definition.csv line {} has an unsupported province kind {:?}",
                self.line,
                String::from_utf8_lossy(&self.kind)
            ))
        })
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
}

pub fn read_definitions(input: &[u8]) -> io::Result<Definitions> {
    defined_provinces(&definition_rows(input)?).map(|provinces| Definitions { provinces })
}

fn defined_provinces(rows: &[DefinitionRow]) -> io::Result<BTreeMap<u32, ProvinceDefinition>> {
    require_positions(rows)?;
    if rows.is_empty() {
        return Err(invalid("definition.csv contains no provinces"));
    }
    rows.iter()
        .map(|row| {
            let id = u32::from(row.id);
            let kind = row.kind().ok_or_else(|| {
                invalid(format!(
                    "definition.csv line {} has province kind {:?}, which the game stores as kind 1; \
                     the map does not support it",
                    row.line,
                    String::from_utf8_lossy(&row.kind)
                ))
            })?;
            Ok((id, ProvinceDefinition { id, rgb: row.rgb, kind, continent: row.continent }))
        })
        .collect()
}

pub fn province_terrains(input: &[u8]) -> io::Result<BTreeMap<u32, Vec<u8>>> {
    let rows = definition_rows(input)?;
    require_positions(&rows)?;
    Ok(rows
        .into_iter()
        .map(|row| (u32::from(row.id), row.terrain))
        .collect())
}

fn read_raster(definitions: &Bytes, provinces: &Bytes) -> io::Result<Arc<ProvinceRaster>> {
    let bitmap = NativeBitmap::decode(provinces)?;
    let raster = ProvinceRaster::shared(definitions, provinces, &bitmap)?;
    if raster.count > 1 << 16 {
        return Err(invalid(format!(
            "{} province records exceed the native u16 province IDs",
            (1 << 16) + 1
        )));
    }
    Ok(raster)
}

pub(crate) fn read_provinces(layers: &ResolvedLayers) -> io::Result<(BTreeMap<u32, ProvinceDefinition>, Arc<ProvinceRaster>)> {
    let files = crate::terrain::read_default_map(layers)?;
    let definitions = layers.read(&files.file("definitions")?)?;
    let mut provinces = defined_provinces(&raster::shared_rows(&definitions)?)?;
    let raster = read_raster(&definitions, &layers.read(&files.file("provinces")?)?)?;
    provinces.extend(raster.added.iter().map(|&(id, rgb)| {
        (id, ProvinceDefinition { id, rgb, kind: ProvinceKind::Land, continent: 0 })
    }));
    Ok((provinces, raster))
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
    read_provinces(layers).map(|(definitions, _)| definitions)
}

pub fn load(layers: &ResolvedLayers, names: KeyNamesSource<'_, ResolvedLayers>) -> io::Result<MapData> {
    let (definitions, raster) = read_provinces(layers)?;
    Ok(MapData {
        width: raster.runs.width as u32,
        height: raster.runs.height as u32,
        province_ids: raster.runs.top_down()?,
        definitions,
        country_colors: read_country_colors(layers, names)?,
    })
}
