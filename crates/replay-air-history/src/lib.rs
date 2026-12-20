pub use engine_reference_values::native_values::air_history::WINDOW_SUM_LIMIT;
use replay_data::rows::{AIR_MENU_CHANNELS, AirNavalPatrolHistoryRow};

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

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AirMenuWindow {
    pub current: u32,
    pub wrapped: bool,
    pub records: Vec<[i64; AIR_MENU_CHANNELS]>,
}

pub fn menu_window(
    rows: &[AirNavalPatrolHistoryRow],
    ours: u32,
    region: u32,
    range: usize,
) -> Result<Option<AirMenuWindow>, String> {
    if rows
        .binary_search_by_key(&(ours, u32::MAX, 0, u32::MAX), |row| {
            (row.country, row.region, row.level, row.index)
        })
        .is_err()
    {
        return Err("the viewing country's air history availability was not recorded".into());
    }
    let first = rows.partition_point(|row| (row.country, row.region) < (ours, region));
    let end = rows.partition_point(|row| (row.country, row.region) <= (ours, region));
    let region_rows = &rows[first..end];
    if region_rows.is_empty() {
        return Ok(None);
    }
    let at = region_rows
        .binary_search_by_key(&(range as u8, u32::MAX), |row| (row.level, row.index))
        .map_err(|_| "air menu history range is unavailable")?;
    let marker = &region_rows[at];
    let state = marker
        .window
        .ok_or("air menu history ring metadata is unavailable")?;
    state.validate().map_err(|error| error.to_string())?;
    if !state.complete {
        return Err("air menu history channels were unreadable".into());
    }
    let mut window = AirMenuWindow {
        current: state.current,
        wrapped: state.wrapped,
        records: Vec::new(),
    };
    window
        .records
        .try_reserve_exact(state.capacity as usize)
        .map_err(|error| error.to_string())?;
    window.records.resize(
        state.capacity as usize,
        [0; AIR_MENU_CHANNELS],
    );
    let start = region_rows.partition_point(|row| row.level < range as u8);
    for row in &region_rows[start..at] {
        let slot = window
            .records
            .get_mut(row.index as usize)
            .ok_or("air menu history slot exceeds its ring")?;
        *slot = row.channels()?;
    }
    Ok(Some(window))
}
