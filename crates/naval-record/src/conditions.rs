use crate::hour::{Held, rows, text};
use crate::{Notes, Source};
use content_reader_defines::defines;
use content_reader_map::province_geometry::ProvinceGeometry;
use game_base::naval_supremacy;
use game_values::calendar::{HOUR_EPOCH, game_date};
use naval_setup::SCALE;
use naval_setup::setup::{Conditions, Weather};
use recording::{At, Generation, TableId};
use recorded_content::RecordedStack;
use replay_data::day_night::{Defines, EPOCH, HourOperands, ProvinceClock};
use replay_data::rows::{Recorded, TableId as Table, WeatherRegionRow, tables};
use std::ops::RangeInclusive;

const HOURS: u8 = 24;

fn globe(source: &Source<'_>, province: u32) -> Result<([i64; 2], Defines), String> {
    let stack = RecordedStack::of(&source.facts.definitions).ok_or("the recording holds no map")?;
    let layers = &stack.content.layers;
    engine_executable::executable_tables::scope(stack.tables, || {
        let defines = defines::read(layers).map_err(|error| error.to_string())?;
        let defines = Defines::read(|section, name| defines.int32(section, name), |section, name| defines.fixed5(section, name))
            .map_err(|error| error.to_string())?;
        let geometry = ProvinceGeometry::shared(layers).map_err(|error| error.to_string())?;
        let centre = geometry.centroids.get(&province).copied().ok_or("the map does not place this battle")?;
        Ok((ProvinceClock::place(centre, [geometry.width, geometry.height], &defines), defines))
    })
}

fn daylight(source: &Source<'_>, province: u32, hour: i32) -> Result<([i64; 2], [u8; 3]), String> {
    let (place, defines) = globe(source, province)?;
    let clock = ProvinceClock::at(place);
    let local = |hour: i32| -> Result<(u8, bool), String> {
        let now = clock.update(&HourOperands::new(hour, &defines).map_err(str::to_owned)?);
        let at = u8::try_from(now.local_hour.rem_euclid(i32::from(HOURS))).map_err(|error| error.to_string())?;
        Ok((at, now.icon_frame() == 1))
    };
    let midnight = hour - (hour - EPOCH).rem_euclid(i32::from(HOURS));
    let mut light = [false; HOURS as usize];
    for hour in midnight..midnight + i32::from(HOURS) {
        let (at, day) = local(hour)?;
        light[usize::from(at)] = day;
    }
    let first = (0..HOURS).find(|&at| light[usize::from(at)]);
    let last = (0..HOURS).rev().find(|&at| light[usize::from(at)]);
    let (sunrise, sunset) = first.zip(last).map_or((0, 0), |(first, last)| (first, last + 1));
    Ok((place, [local(hour)?.0, sunrise, sunset]))
}

fn weather(row: &WeatherRegionRow, notes: &mut Notes) -> Weather {
    let falling = [
        (row.blizzard, Weather::Blizzard),
        (row.heavy_rain, Weather::HeavyRain),
        (row.sandstorm, Weather::Sandstorm),
        (row.snow, Weather::Snow),
        (row.light_rain, Weather::LightRain),
    ];
    let mut active = falling.into_iter().filter(|(on, _)| *on != 0).map(|(_, weather)| weather);
    let first = active.next().unwrap_or_default();
    if active.next().is_some() {
        notes.add("Several kinds of weather were active here, but a setup holds only one, so the harshest is used.");
    }
    first
}

pub fn weather_changes(source: &Source<'_>, start: &Conditions, hour: i32, later: RangeInclusive<i32>, notes: &mut Notes) -> Vec<(i32, Weather)> {
    let Some(region) = start.region else { return Vec::new() };
    let generation = Generation::new(0);
    let mut batch = source.reader.batch(&generation);
    let at = |hour: i32| At { revision: source.reader.revision(), line: source.line.id, hour };
    let asked: Vec<_> = later.map(|hour| (hour, batch.rows(&at(hour), &[TableId::from(Table::WeatherRegions)]))).collect();
    let mut answers = batch.run(None);
    let mut changes: Vec<(i32, Weather)> = Vec::new();
    for (at, asked) in asked {
        let Ok(read) = answers.take(asked) else {
            notes.add("The recording does not hold the weather in some hours of this battle, so it stays as it was.");
            continue;
        };
        let Some(row) = rows::<tables::WeatherRegions>(&read).iter().find(|row| row.id == region) else { continue };
        let now = weather(row, notes);
        if now != changes.last().map_or(start.weather, |(_, weather)| *weather) {
            changes.push((at - hour, now));
        }
    }
    changes
}

fn terrain(held: &Held<'_>, combat: u64, province: u32, region: Option<u32>) -> Option<String> {
    let definitions = &held.source.facts.definitions;
    let members = held.rows::<tables::NavalCombatShips>();
    members
        .iter()
        .filter(|row| row.combat == combat)
        .find_map(|row| text(&row.weapon_context.terrain_name))
        .or_else(|| definitions.strategic_region(region?).ok().flatten()?.naval_terrain)
        .or_else(|| definitions.province_terrain(province).ok().flatten())
}

pub fn dominance(held: &Held<'_>, region: u32, country: u32) -> Option<i64> {
    let definitions = &held.source.facts.definitions;
    let stack = RecordedStack::of(definitions)?;
    let threshold = engine_executable::executable_tables::scope(stack.tables, || defines::read(&stack.content.layers)?.fixed5("NNavy", "DOMINANCE_CONTROLLED_THRESHOLD_RATIO")).ok()?;
    let terrain = definitions.strategic_region(region).ok()??.naval_terrain;
    let least = definitions.naval_terrain_minimum(terrain.as_deref()).ok()?;
    if !held.whole::<tables::NavalRegionControl>() {
        return None;
    }
    let row = held.rows::<tables::NavalRegionControl>().iter().find(|row| (row.viewer, row.region) == (country, region));
    let (own, enemy) = row.map_or(Some((0, 0)), |row| match (&row.friendly, &row.enemy) {
        (Recorded::Value(own), Recorded::Value(enemy)) => Some((*own, *enemy)),
        _ => None,
    })?;
    match naval_supremacy::control(own, enemy, least, threshold).ok()? {
        naval_supremacy::CONTROL_CONTESTED => Some(SCALE / 2),
        _ => naval_supremacy::share(own, enemy).ok(),
    }
}

pub fn read(held: &Held<'_>, combat: u64, province: u32, notes: &mut Notes) -> Conditions {
    let mut conditions = Conditions::default();
    if let Some(date) = game_date(held.hour) {
        (conditions.year, conditions.month, conditions.day) = (date.year, date.month, date.day);
        conditions.start_hour = date.hour % HOURS;
    }
    conditions.game_hour = Some(held.hour - HOUR_EPOCH);
    conditions.region = held.source.facts.definitions.province_strategic_region(province).ok().flatten();
    match terrain(held, combat, province, conditions.region) {
        Some(terrain) => conditions.terrain = terrain,
        None => notes.add(format!("The recording does not hold the sea terrain here, so it is {}.", conditions.terrain)),
    }
    match conditions.region.and_then(|region| held.row::<tables::WeatherRegions>(u128::from(region))) {
        Some(row) => {
            conditions.weather = weather(row, notes);
            conditions.arctic_water = row.arctic_water != 0;
        }
        None => notes.add("The recording does not hold the weather here, so it is clear."),
    }
    match daylight(&held.source, province, held.hour) {
        Ok((place, [start_hour, sunrise, sunset])) => {
            conditions.place = Some(place);
            (conditions.start_hour, conditions.sunrise, conditions.sunset) = (start_hour, sunrise, sunset);
        }
        Err(why) => notes.add(format!("Sunrise and sunset could not be worked out: {why}.")),
    }
    conditions
}
