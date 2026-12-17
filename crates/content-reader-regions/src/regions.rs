
use std::{collections::BTreeMap, io};

use content_reader_script::native::{self, Shape};
use crate::{
    ResolvedLayers,
    crt::{Scanned, scan_i32},
    fields::{block, invalid},
};

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StrategicRegion {
    pub id: u32,
    pub name_key: String,
    pub provinces: Vec<u32>,
    pub naval_terrain: Option<String>,
    pub static_modifiers: bool,
    pub static_modifier_names: Vec<String>,
    pub periods: Vec<weather_period::Period>,
    pub periods_refused: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StrategicRegions {
    pub regions: BTreeMap<u32, StrategicRegion>,
    pub notes: Vec<String>,
}

pub fn parse_file(input: &[u8]) -> io::Result<Vec<(i32, StrategicRegion)>> {
    #[derive(Clone, Copy)]
    enum Node {
        File,
        Region,
        Weather,
        Period,
        Modifiers,
    }
    let document = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::File(Node::File),
        None,
        &mut |node, field| {
            use Node::*;
            match (node, field.keyword().as_deref()) {
                (File, Some(b"strategic_region")) => Shape::Object(Region),
                (Region, Some(b"id" | b"name" | b"naval_terrain")) => Shape::One,
                (Region, Some(b"provinces")) => Shape::List,
                (Region, Some(b"weather")) => Shape::Object(Weather),
                (Region, Some(b"static_modifiers")) => Shape::Object(Modifiers),
                (Modifiers, _) => Shape::One,
                (Weather, Some(b"period")) => Shape::Object(Period),
                (Weather, Some(b"position")) => Shape::SkipIfOpen,
                (Weather, _) => Shape::SkipBreak,
                (Period, Some(b"between")) => Shape::List,
                (Period, Some(b"temperature")) => Shape::RawList,
                (Period, Some(b"temperature_day_night")) => Shape::SkipIfOpen,
                (
                    Period,
                    Some(
                        b"no_phenomenon" | b"rain_light" | b"rain_heavy" | b"snow" | b"blizzard"
                        | b"mud" | b"sandstorm" | b"arctic_water" | b"min_snow_level",
                    ),
                ) => Shape::One,
                _ => Shape::Skip,
            }
        },
    );
    document
        .items
        .iter()
        .filter(|item| item.keyword_is("strategic_region"))
        .map(parse_region)
        .collect()
}

fn parse_region(root: &crate::parser::Item) -> io::Result<(i32, StrategicRegion)> {
    let mut out = StrategicRegion::default();
    let mut id = -1;
    for item in block(&root.value, "strategic_region")? {
        if item.keyword_is("id") {
            id = match scan_i32(item.value.scalar().unwrap_or_default()) {
                Scanned::Stored(value) => value,
                _ => -1,
            };
        } else if item.keyword_is("name") {
            out.name_key = item
                .value
                .read_str()
                .map_err(|e| invalid(format!("strategic region name: {e}")))?
                .into();
        } else if item.keyword_is("naval_terrain") {
            out.naval_terrain = Some(
                item.value
                    .read_str()
                    .map_err(|e| invalid(format!("strategic region naval_terrain: {e}")))?
                    .into(),
            );
        } else if item.keyword_is("static_modifiers") {
            out.static_modifiers = true;
            for modifier in block(&item.value, "strategic region static_modifiers")? {
                let name = modifier.key_str().map_err(|error| {
                    invalid(format!("strategic region static modifier name: {error}"))
                })?;
                out.static_modifier_names.push(name.to_owned());
            }
        } else if item.keyword_is("provinces") {
            for province in block(&item.value, "strategic region provinces")? {
                let value = match scan_i32(province.value.scalar().unwrap_or_default()) {
                    Scanned::Stored(value) => value,
                    _ => 0,
                };
                if value <= 0 {
                    return Err(invalid(format!(
                        "strategic region provinces: unsupported province ID {value}"
                    )));
                }
                out.provinces.push(value as u32);
            }
        } else if item.keyword_is("weather") {
            for period in block(&item.value, "region weather")?
                .iter()
                .filter(|field| field.keyword_is("period"))
            {
                match parse_period(period)? {
                    Ok(period) => out.periods.push(period),
                    Err(reason) => {
                        out.periods_refused.get_or_insert(reason);
                    }
                }
            }
        }
    }
    if out.name_key == "{" {
        return Err(invalid(
            "strategic region has no name supported for localisation",
        ));
    }
    out.id = id as u32;
    Ok((id, out))
}

fn parse_period(
    period: &crate::parser::Item,
) -> io::Result<Result<weather_period::Period, String>> {
    use weather_period::{PERIOD_DEFAULT_DATE, PERIOD_DEFAULT_TEMPERATURE, apply_bound};
    let [mut minimum, mut maximum] = PERIOD_DEFAULT_TEMPERATURE;
    let mut bounds = [PERIOD_DEFAULT_DATE; 2];
    for field in block(&period.value, "region weather period")? {
        if field.keyword_is("temperature") {
            let Some(values) = field.value.items() else {
                return Ok(Err("weather period temperature is not a list".into()));
            };
            let [low, high, ..] = values else {
                return Err(invalid(
                    "strategic region weather temperature: native range reads uninitialized values with fewer than two entries",
                ));
            };
            let fixed = |value: &crate::parser::Item| {
                value
                    .value
                    .scalar()
                    .and_then(crate::fixed5::script_fixed5)
                    .unwrap_or(0)
            };
            [minimum, maximum] = [fixed(low), fixed(high)];
        } else if field.keyword_is("between") {
            let Some(values) = field.value.items() else {
                return Ok(Err("weather period between is not a list".into()));
            };
            if values.len() != 2 {
                continue;
            }
            for (bound, value) in bounds.iter_mut().zip(values) {
                let Some(text) = value.value.scalar() else {
                    return Ok(Err("weather period between bound is a block".into()));
                };
                let parts: Vec<&[u8]> = crate::parser::c_string(text)
                    .split(|&byte| byte == b'.')
                    .collect();
                if let [day, month] = parts[..] {
                    match apply_bound(
                        *bound,
                        crate::fixed5::decimal_i32(day),
                        crate::fixed5::decimal_i32(month),
                    ) {
                        Ok(date) => *bound = date,
                        Err(reason) => {
                            return Ok(Err(format!(
                                "weather period bound {}: {reason}",
                                String::from_utf8_lossy(text)
                            )));
                        }
                    }
                }
            }
        }
    }
    Ok(Ok(weather_period::Period {
        start: bounds[0],
        end: bounds[1],
        minimum,
        maximum,
    }))
}

impl StrategicRegion {
    pub fn native_provinces(&self, exists: impl Fn(u32) -> bool) -> Vec<u32> {
        let mut seen = std::collections::BTreeSet::new();
        self.provinces
            .iter()
            .copied()
            .filter(|&province| exists(province) && seen.insert(province))
            .collect()
    }
}

pub fn read(layers: &ResolvedLayers) -> io::Result<StrategicRegions> {
    layers.recorded_product("strategic regions", 1, &[], read_regions).map(|regions| regions.as_ref().clone())
}

fn read_regions(layers: &ResolvedLayers) -> io::Result<StrategicRegions> {
    let mut database = StrategicRegions::default();
    let mut sources: BTreeMap<u32, String> = BTreeMap::new();
    for path in layers.directory_files("map/strategicregions", ".txt")? {
        let regions = parse_file(&path.read(layers)?).map_err(|error| {
            let layer = layers.layer_index(path.as_bytes()).and_then(|at| layers.layers.get(at)).and_then(|layer| layer.display_name.as_deref()).unwrap_or("an unnamed layer");
            invalid(format!("{path} (from {layer}): {error}"))
        })?;
        for (id, region) in regions {
            if id < 1 {
                database.notes.push(format!(
                    "{path}: strategic region with id {id} is deleted by the game because its id is not positive"
                ));
                continue;
            }
            if let Some(previous) = sources.insert(region.id, path.to_string()) {
                database.notes.push(format!(
                    "{path}: strategic region {id} replaces the one {previous} defined"
                ));
            }
            database.regions.insert(region.id, region);
        }
    }
    Ok(database)
}
