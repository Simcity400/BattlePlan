use super::*;
use crate::temperature::{Content, Province, Settings, TerrainModifier};
use std::collections::BTreeMap;
use weather_period::Period;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemperatureContentRow {
    pub slot: u32,
    pub content: Recorded<TemperatureFacts>,
}
typed_codec!(TemperatureContentRow, 32, |row| row.slot as u128, |key| Self { slot: key as u32, ..Default::default() },
{ 0 => (content): Opaque }, |_row| Ok(()));

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemperatureFacts {
    pub provinces: Vec<TemperatureFactProvince>,
    pub regions: Vec<TemperatureFactRegion>,
    pub settings: TemperatureFactSettings,
}
value_struct!(TemperatureFacts { provinces: Vec<TemperatureFactProvince>, regions: Vec<TemperatureFactRegion>, settings: TemperatureFactSettings });
replay_rows::opaque_value!(TemperatureFacts);

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemperatureFactProvince {
    pub active: bool,
    pub neighbours: Vec<u32>,
    pub region: Option<u32>,
    pub terrain: Option<i32>,
    pub terrain_refusal: Vec<u8>,
}
value_struct!(TemperatureFactProvince { active: bool, neighbours: Vec<u32>, region: Option<u32>, terrain: Option<i32>, terrain_refusal: Vec<u8> });

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemperatureFactRegion {
    pub region: u32,
    pub periods: Vec<TemperatureFactPeriod>,
    pub refusal: Vec<u8>,
}
value_struct!(TemperatureFactRegion { region: u32, periods: Vec<TemperatureFactPeriod>, refusal: Vec<u8> });

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemperatureFactPeriod {
    pub start: i32,
    pub end: i32,
    pub minimum: i64,
    pub maximum: i64,
}
value_struct!(TemperatureFactPeriod { start: i32, end: i32, minimum: i64, maximum: i64 });

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemperatureFactSettings {
    pub variation: i64,
    pub max_change: i64,
    pub smoothing: i64,
    pub change_smoothing: i64,
    pub provinces_per_update: i32,
    pub terrain: Vec<TemperatureFactTerrain>,
}
value_struct!(TemperatureFactSettings { variation: i64, max_change: i64, smoothing: i64, change_smoothing: i64, provinces_per_update: i32, terrain: Vec<TemperatureFactTerrain> });

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemperatureFactTerrain {
    pub terrain: i32,
    pub value: i64,
}
value_struct!(TemperatureFactTerrain { terrain: i32, value: i64 });

fn refusal(text: &[u8]) -> String {
    String::from_utf8_lossy(text).into_owned()
}

impl TemperatureFacts {
    pub fn of(content: &Content) -> Self {
        let provinces = content
            .provinces
            .iter()
            .map(|province| {
                let (terrain, terrain_refusal) = match &province.terrain {
                    Ok(terrain) => (*terrain, Vec::new()),
                    Err(why) => (None, why.clone().into_bytes()),
                };
                TemperatureFactProvince { active: province.active, neighbours: province.neighbours.clone(), region: province.region, terrain, terrain_refusal }
            })
            .collect();
        let regions = content
            .periods
            .iter()
            .map(|(&region, periods)| match periods {
                Ok(periods) => TemperatureFactRegion {
                    region,
                    periods: periods.iter().map(|period| TemperatureFactPeriod { start: period.start, end: period.end, minimum: period.minimum, maximum: period.maximum }).collect(),
                    refusal: Vec::new(),
                },
                Err(why) => TemperatureFactRegion { region, periods: Vec::new(), refusal: why.clone().into_bytes() },
            })
            .collect();
        let settings = &content.settings;
        Self {
            provinces,
            regions,
            settings: TemperatureFactSettings {
                variation: settings.variation,
                max_change: settings.max_change,
                smoothing: settings.smoothing,
                change_smoothing: settings.change_smoothing,
                provinces_per_update: settings.provinces_per_update,
                terrain: settings.terrain.iter().map(|modifier| TemperatureFactTerrain { terrain: modifier.terrain, value: modifier.value }).collect(),
            },
        }
    }

    pub fn content(&self) -> Content {
        let provinces = self
            .provinces
            .iter()
            .map(|province| Province {
                active: province.active,
                neighbours: province.neighbours.clone(),
                region: province.region,
                terrain: if province.terrain_refusal.is_empty() { Ok(province.terrain) } else { Err(refusal(&province.terrain_refusal)) },
            })
            .collect();
        let periods: BTreeMap<u32, Result<Vec<Period>, String>> = self
            .regions
            .iter()
            .map(|region| {
                let periods = if region.refusal.is_empty() {
                    Ok(region.periods.iter().map(|period| Period { start: period.start, end: period.end, minimum: period.minimum, maximum: period.maximum }).collect())
                } else {
                    Err(refusal(&region.refusal))
                };
                (region.region, periods)
            })
            .collect();
        let settings = &self.settings;
        Content {
            provinces,
            periods,
            settings: Settings {
                variation: settings.variation,
                max_change: settings.max_change,
                smoothing: settings.smoothing,
                change_smoothing: settings.change_smoothing,
                provinces_per_update: settings.provinces_per_update,
                terrain: settings.terrain.iter().map(|modifier| TerrainModifier { terrain: modifier.terrain, value: modifier.value }).collect(),
            },
        }
    }
}
