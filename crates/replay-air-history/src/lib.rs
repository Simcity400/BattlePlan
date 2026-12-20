pub use engine_reference_values::native_values::air_history::WINDOW_SUM_LIMIT;
use replay_data::rows::AirNavalPatrolHistoryRow;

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
