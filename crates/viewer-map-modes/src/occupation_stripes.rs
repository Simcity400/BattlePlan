use content_reader_defines::defines::Defines;
use content_reader_map::map::MapData;
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;
use std::collections::BTreeMap;
use viewer_foundation::color_inheritance::inheritance;

use super::air_assignment::Field;

#[derive(Clone, Copy, Debug)]
pub struct Alpha(f32);

impl Alpha {
    pub fn read(defines: &Defines) -> std::io::Result<Self> {
        let value = defines.number("NMapMode", "OCCUPATION_MAP_MODE_COUNTRY_STRIPE_ALPHA")? as f32;
        Ok(Self(if value.is_nan() {
            0.0
        } else {
            value.clamp(0.0, 1.0)
        }))
    }
}

fn note(out: &mut Field, why: impl Into<String>, count: usize) {
    *out.refused.entry(why.into()).or_default() += count;
}

pub fn read(
    frame: &DecodedFrame,
    viewer: u32,
    map: &MapData,
    state_provinces: &BTreeMap<u32, Vec<u32>>,
    alpha: Result<Alpha, &str>,
) -> Field {
    match prepare(frame, viewer, map, state_provinces, alpha) {
        Ok(field) => field,
        Err(why) => Field {
            refused: [(why, 1)].into(),
            ..Default::default()
        },
    }
}

fn prepare(
    frame: &DecodedFrame,
    viewer: u32,
    map: &MapData,
    state_provinces: &BTreeMap<u32, Vec<u32>>,
    alpha: Result<Alpha, &str>,
) -> Result<Field, String> {
    let countries = frame
        .complete::<tables::Countries>()
        .map_err(|error| error.to_string())?;
    let country = countries
        .iter()
        .find(|country| country.canonical_slot == viewer)
        .ok_or_else(|| format!("Occupation stripe viewer slot {viewer} has no Countries row"))?;
    let inputs = frame
        .complete::<tables::CountryCounterInputs>()
        .map_err(|error| error.to_string())?;
    let input = inputs
        .binary_search_by_key(&country.id, |row| row.country)
        .ok()
        .map(|at| &inputs[at])
        .ok_or("Occupation stripe viewing country has no CountryCounterInputs row")?;
    let roster = input
        .controlled_states
        .require("Occupation stripe controlled-state roster")?
        .as_ref()
        .ok_or("Occupation stripe controlled-state roster is unavailable")?;
    let mut out = Field::default();
    if roster.is_empty() {
        return Ok(out);
    }
    let links = frame
        .complete::<tables::CountryLinks>()
        .map_err(|error| error.to_string())?
        .iter()
        .map(|row| (row.id, row.canonical_slot))
        .collect::<BTreeMap<_, _>>();
    let provinces = frame
        .complete::<tables::Provinces>()
        .map_err(|error| error.to_string())?;
    let resistance = frame
        .complete::<tables::StateResistance>()
        .map_err(|error| error.to_string())?;
    let mut admitted = Vec::new();
    for state in roster {
        let Ok(at) = resistance.binary_search_by_key(state, |row| row.state) else {
            note(
                &mut out,
                format!("Occupation stripe state {state} has no StateResistance row"),
                1,
            );
            continue;
        };
        let occupied = resistance[at].country;
        if occupied as i32 <= 0 {
            continue;
        }
        let Some(members) = state_provinces.get(state) else {
            note(
                &mut out,
                format!("Occupation stripe state {state} has no content province roster"),
                1,
            );
            continue;
        };
        let mut eligible = Vec::new();
        for id in members {
            let Ok(at) = provinces.binary_search_by_key(id, |row| row.id) else {
                note(
                    &mut out,
                    format!("Occupation stripe province {id} has no Provinces row"),
                    1,
                );
                continue;
            };
            let controller = provinces[at].controller;
            if controller == 0 {
                continue;
            }
            match links.get(&controller) {
                Some(&slot) if slot == viewer => eligible.push(*id),
                Some(_) => {}
                None => note(
                    &mut out,
                    format!("Occupation stripe controller {controller} has no CountryLinks row"),
                    1,
                ),
            }
        }
        if !eligible.is_empty() {
            admitted.push((occupied, eligible));
        }
    }
    if admitted.is_empty() {
        return Ok(out);
    }
    let alpha = match alpha {
        Ok(alpha) => alpha,
        Err(why) => {
            let count = admitted.iter().map(|(_, ids)| ids.len()).sum();
            note(&mut out, why, count);
            return Ok(out);
        }
    };
    let inheritance = inheritance(map, frame, &links).map_err(|error| error.to_string())?;
    let appearance = frame
        .complete::<tables::CountryAppearance>()
        .map_err(|error| error.to_string())?;
    for (occupied, eligible) in admitted {
        let color = (|| {
            let slot = links.get(&occupied).copied().ok_or_else(|| {
                format!("Occupation stripe occupied country {occupied} has no CountryLinks row")
            })?;
            let source = inheritance.source(slot)?;
            let country = countries
                .iter()
                .find(|country| country.canonical_slot == source)
                .ok_or_else(|| {
                    format!("Occupation stripe colour source slot {source} has no Countries row")
                })?;
            let at = appearance
                .binary_search_by_key(&country.id, |row| row.country)
                .map_err(|_| {
                    format!(
                        "Occupation stripe colour source country {} has no CountryAppearance row",
                        country.id
                    )
                })?;
            let row = &appearance[at];
            Ok::<_, String>(super::map_mode::pack([
                f32::from_bits(row.red),
                f32::from_bits(row.green),
                f32::from_bits(row.blue),
                alpha.0,
            ]))
        })();
        match color {
            Ok(color) => {
                for id in eligible {
                    out.provinces.insert(id, color);
                }
            }
            Err(why) => note(&mut out, why, eligible.len()),
        }
    }
    Ok(out)
}
