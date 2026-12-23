use std::collections::BTreeMap;

use game_model::calendar::{HOUR_EPOCH, HOURS_PER_DAY};
use replay_data::rows::WeatherRegionRow;

use crate::weather::condition_code;

pub(crate) const REGION_ABSENT: &str = "Weather was not recorded for this battle's region at this hour";

pub fn day_of(hour: i32) -> i32 {
    (hour - HOUR_EPOCH).div_euclid(HOURS_PER_DAY)
}

pub fn first_hour_of(day: i32) -> i32 {
    HOUR_EPOCH + day * HOURS_PER_DAY
}

pub fn condition_at(rows: Result<&[WeatherRegionRow], String>, region: u32) -> Result<i64, String> {
    let rows = rows?;
    let row = rows.binary_search_by_key(&region, |row| row.id).ok().map(|at| &rows[at]).ok_or_else(|| REGION_ABSENT.to_owned())?;
    let flag = |value: u8| Some(i64::from(value));
    condition_code(flag(row.light_rain), flag(row.heavy_rain), flag(row.snow), flag(row.blizzard), flag(row.sandstorm), flag(row.arctic_water)).ok_or_else(|| crate::weather::FLAGS_MISSING.to_owned())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Day {
    pub day: i32,
    pub condition: Result<i64, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BattleWeather {
    hours: BTreeMap<i32, Result<i64, String>>,
}

impl BattleWeather {
    pub fn push(&mut self, hour: i32, condition: Result<i64, String>) {
        self.hours.insert(hour, condition);
    }

    pub fn days(&self, at: i32) -> Vec<Day> {
        let mut days: BTreeMap<i32, (BTreeMap<i64, u32>, Option<String>)> = BTreeMap::new();
        for (&hour, condition) in self.hours.range(..=at) {
            let (counts, why) = days.entry(day_of(hour)).or_default();
            match condition {
                Ok(code) => *counts.entry(*code).or_default() += 1,
                Err(reason) => {
                    why.get_or_insert_with(|| reason.clone());
                }
            }
        }
        days.into_iter()
            .map(|(day, (counts, why))| {
                let most = counts.iter().max_by_key(|&(code, hours)| (*hours, *code)).map(|(&code, _)| code);
                Day { day, condition: most.ok_or_else(|| why.unwrap_or_else(|| REGION_ABSENT.to_owned())) }
            })
            .collect()
    }
}
