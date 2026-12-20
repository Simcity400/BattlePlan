pub use engine_reference_values::native_values::air_history::WINDOW_SUM_LIMIT;
use combat_readers::{PatrolTotals, ScenarioHistory, ScenarioTotals};
use replay_data::rows::{AIR_MENU_CHANNELS, AirNavalPatrolHistoryRow, Recorded};
use std::collections::BTreeMap;

pub fn window_sum(values: impl IntoIterator<Item = i64>) -> i64 {
    values.into_iter().fold(0_i64, |sum, value| {
        sum.wrapping_add(value).clamp(-WINDOW_SUM_LIMIT, WINDOW_SUM_LIMIT)
    })
}

pub fn summation_index(
    row: &AirNavalPatrolHistoryRow,
    rows: &[AirNavalPatrolHistoryRow],
) -> Result<Option<u32>, &'static str> {
    let at = rows
        .binary_search_by_key(&(row.country, row.region, row.level, u32::MAX), |row| {
            (row.country, row.region, row.level, row.index)
        })
        .map_err(|_| "air history window metadata missing")?;
    let state = rows[at]
        .window
        .ok_or("air history window metadata unavailable")?;
    state
        .validate()
        .map_err(|_| "air history window metadata invalid")?;
    if row.index >= state.capacity {
        return Err("air history native slot outside capacity");
    }
    Ok(if state.wrapped {
        Some(
            ((u64::from(row.index) + u64::from(state.capacity) - u64::from(state.current))
                % u64::from(state.capacity)) as u32,
        )
    } else {
        (row.index < state.current).then_some(row.index)
    })
}

pub fn channel_total(
    records: &[[i64; AIR_MENU_CHANNELS]],
    current: usize,
    wrapped: bool,
    channel: usize,
) -> i64 {
    let (past, future) = records.split_at(current);
    let first = if wrapped { future } else { &[] };
    window_sum(first.iter().chain(past).map(|row| row[channel]))
}

pub fn patrol_totals(histories: &[AirNavalPatrolHistoryRow]) -> Result<PatrolTotals, &'static str> {
    let mut entries = BTreeMap::<(u32, u32), Vec<(u32, i64, i64)>>::new();
    for row in histories {
        if row.is_availability_witness() || row.is_menu() {
            continue;
        }
        let Some(index) = summation_index(row, histories)? else {
            continue;
        };
        entries.entry((row.country, row.region)).or_default().push((
            index,
            row.enemy_ships_sunk_raw,
            row.our_fighters_lost_raw,
        ));
    }
    let mut sums = BTreeMap::new();
    for (key, mut rows) in entries {
        rows.sort_unstable();
        let sunk = window_sum(rows.iter().map(|row| row.1));
        let lost = window_sum(rows.iter().map(|row| row.2));
        sums.insert(key, (sunk, lost));
    }
    Ok(sums)
}

pub fn scenario_history(
    histories: &[AirNavalPatrolHistoryRow],
    viewer: u32,
) -> Result<ScenarioHistory, &'static str> {
    let records = histories.iter().filter(|row| row.country == viewer);
    if !records.clone().any(|row| {
        row.is_availability_witness()
            && row.scenario_channels == Recorded::Value(Some([0; 7]))
            && row.enemy_ships_sunk_raw == 0
            && row.our_fighters_lost_raw == 0
    }) {
        return Ok(Err("first-window aircraft scenario channels were not recorded"));
    }
    let mut regions = BTreeMap::<u32, Vec<(u32, [i64; 8])>>::new();
    let mut totals = ScenarioTotals::new();
    for row in records {
        if row.is_availability_witness() || row.is_menu() {
            continue;
        }
        let Some(index) = summation_index(row, histories)? else {
            continue;
        };
        let [a, b, c, d, e, f, g] = match row.scenario_channels {
            Recorded::Value(Some(values)) => values,
            Recorded::Value(None) => {
                totals.entry(row.region).or_insert(Err("first-window aircraft scenario channels unavailable"));
                continue;
            }
            Recorded::NotRecorded => {
                totals.entry(row.region).or_insert(Err("first-window aircraft scenario channels were not recorded"));
                continue;
            }
        };
        regions.entry(row.region).or_default().push((index, [a, b, row.our_fighters_lost_raw, c, d, e, f, g]));
    }
    for (region, mut records) in regions {
        totals.entry(region).or_insert_with(|| {
            records.sort_by_key(|record| record.0);
            Ok(std::array::from_fn(|channel| {
                window_sum(records.iter().map(|record| record.1[channel]))
            }))
        });
    }
    Ok(Ok(totals))
}
