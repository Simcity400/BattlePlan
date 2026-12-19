use engine_allocation::{collect_vec, copy_vec, owned_vec};
use engine_native_air::game_score_inputs as native;
use replay_data::rows;

pub fn country(
    row: &native::CountryRow,
    air: native::AirRead,
    sites: Option<&[native::AirSite]>,
    fleets: Option<&[native::FleetCount]>,
) -> rows::CountryGameScoreInputRow {
    let (army_count, army_error) = read_value(row.army_count);
    let (navy_count, navy_error) = read_value(row.navy_count);
    let (land_count, land_error) = read_value(row.land_count);
    let mut result = rows::CountryGameScoreInputRow {
        country: row.country,
        army_count,
        army_error,
        navy_count,
        navy_error,
        land_count,
        land_error,
        air_state: replay_air_state(air.state),
        air_error: error_bytes(air.error),
        first_sites: owned_vec(collect_vec(sites.unwrap_or(&[]).iter().map(|site| {
            let (value, error) = read_value(site.access);
            rows::GameScoreAirSite {
                base: site.base,
                access: match value {
                    None => rows::GameScoreAirSite::ACCESS_UNKNOWN,
                    Some(false) => rows::GameScoreAirSite::ACCESS_FALSE,
                    Some(true) => rows::GameScoreAirSite::ACCESS_TRUE,
                },
                error,
            }
        }))),
        fleets: owned_vec(collect_vec(fleets.unwrap_or(&[]).iter().map(|fleet| {
            let (task_forces, error) = read_value(fleet.task_forces);
            rows::GameScoreFleetCount {
                fleet: fleet.fleet,
                task_forces,
                error,
            }
        }))),
    };
    if sites.is_none() {
        result.air_state = rows::CountryGameScoreInputRow::AIR_UNKNOWN;
        result.air_error = error_bytes("game score first air-site span outside captured arena");
    }
    if fleets.is_none() {
        result.navy_count = None;
        result.navy_error = error_bytes("game score fleet span outside captured arena");
    }
    result
}

pub fn wing(row: &native::WingRow) -> rows::AirWingGameScoreStatsRow {
    let (planes, planes_error) = read_value(row.planes);
    let (stat_raw, stat_error) = read_value(row.stat_raw);
    let (mission_index, mission_error) = read_value(row.mission_index);
    rows::AirWingGameScoreStatsRow {
        id: row.id,
        planes,
        planes_error,
        stat_raw,
        stat_error,
        mission_index,
        mission_error,
    }
}

pub fn multipliers(row: &native::Multipliers) -> rows::GameScoreMultiplierRow {
    let (total_raw, total_error) = read_value(row.total_raw);
    let (army_raw, army_error) = read_value(row.army_raw);
    let (navy_raw, navy_error) = read_value(row.navy_raw);
    let (air_raw, air_error) = read_value(row.air_raw);
    let (industry_raw, industry_error) = read_value(row.industry_raw);
    let (land_raw, land_error) = read_value(row.land_raw);
    rows::GameScoreMultiplierRow {
        id: 0,
        total_raw,
        total_error,
        army_raw,
        army_error,
        navy_raw,
        navy_error,
        air_raw,
        air_error,
        industry_raw,
        industry_error,
        land_raw,
        land_error,
    }
}

fn replay_air_state(state: native::AirState) -> u8 {
    match state {
        native::AirState::Unknown => rows::CountryGameScoreInputRow::AIR_UNKNOWN,
        native::AirState::Absent => rows::CountryGameScoreInputRow::AIR_ABSENT,
        native::AirState::Present => rows::CountryGameScoreInputRow::AIR_PRESENT,
    }
}
fn error_bytes(error: &str) -> Vec<u8> {
    owned_vec(copy_vec(error.as_bytes()))
}
fn read_value<T>(read: Result<T, &'static str>) -> (Option<T>, Vec<u8>) {
    match read {
        Ok(value) => (Some(value), Vec::new()),
        Err(error) => (None, error_bytes(error)),
    }
}
