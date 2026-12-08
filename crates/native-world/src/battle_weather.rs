use std::collections::BTreeMap;

use game_model::calendar::{HOUR_EPOCH, HOURS_PER_DAY};
use replay_data::rows::WeatherRegionRow;

use crate::weather::condition_code;

pub const REGION_ABSENT: &str = "WeatherRegions holds no row for the battle's strategic region at this hour";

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather::{CLEAR, HEAVY_RAIN, LIGHT_RAIN};

    fn region(id: u32, light_rain: u8, heavy_rain: u8) -> WeatherRegionRow {
        WeatherRegionRow { id, light_rain, heavy_rain, ..WeatherRegionRow::default() }
    }

    #[test]
    fn each_day_takes_the_condition_most_of_its_hours_had_and_names_a_day_never_read() {
        let rows = [region(3, 0, 0), region(208, 1, 0)];
        assert_eq!(condition_at(Ok(&rows), 208), Ok(LIGHT_RAIN));
        assert_eq!(condition_at(Ok(&rows), 9), Err(REGION_ABSENT.to_owned()));
        let start = first_hour_of(100);
        let mut weather = BattleWeather::default();
        for hour in 0..10 {
            weather.push(start + hour, Ok(CLEAR));
        }
        for hour in 10..24 {
            weather.push(start + hour, Ok(HEAVY_RAIN));
        }
        weather.push(start + 24, Err("WeatherRegions not recorded at this hour".into()));
        weather.push(start + 48, Ok(LIGHT_RAIN));
        let days = weather.days(start + 48);
        assert_eq!(days.iter().map(|day| day.day).collect::<Vec<_>>(), [100, 101, 102]);
        assert_eq!(days[0].condition, Ok(HEAVY_RAIN));
        assert!(days[1].condition.as_ref().is_err_and(|why| why.contains("WeatherRegions")), "a day with no condition read keeps the reason");
        assert_eq!(weather.days(start + 30).len(), 2, "days after the playhead are not shown");
    }
}
