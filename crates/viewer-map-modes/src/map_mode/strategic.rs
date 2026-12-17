use std::{collections::BTreeMap, io};

use super::{Inputs, Stock, color4, style};
use content_reader_defines::defines::Defines;
use content_reader_map::map::ProvinceKind;
use content_reader_regions::regions::StrategicRegion;
use replay_data::{rows::RaidAirScoreRow, rows::tables};

mod fold;

use map_display_data::landscape::StrategicLayer as Layer;

pub struct Content {
    pub regions: BTreeMap<u32, StrategicRegion>,
    fold: std::sync::Mutex<fold::Fold>,
    air: [[f32; 4]; 4],
    navy: [f32; 4],
}

impl Content {
    pub fn new(defines: &Defines, regions: &BTreeMap<u32, StrategicRegion>) -> io::Result<Self> {
        Ok(Self {
            regions: regions.clone(),
            fold: Default::default(),
            air: [
                color4(defines, "NGraphics", "STRATEGIC_AIR_COLOR_BAD")?,
                color4(defines, "NGraphics", "STRATEGIC_AIR_COLOR_GOOD")?,
                color4(defines, "NGraphics", "STRATEGIC_AIR_COLOR_AVERAGE")?,
                color4(defines, "NGraphics", "STRATEGIC_AIR_COLOR_NEUTRAL")?,
            ],
            navy: color4(defines, "NGraphics", "STRATEGIC_NAVY_COLOR_NEUTRAL")?,
        })
    }

    pub fn bind(&self, map: &std::sync::Arc<content_reader_map::map::MapData>) {
        self.fold
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .bank = Some(std::sync::Arc::downgrade(map));
    }
    pub fn layer(
        &self,
        mode: Stock,
        inputs: &Inputs,
        warnings: &mut Vec<String>,
    ) -> io::Result<Layer> {
        self.fold
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .read(self, mode, inputs, warnings)
    }
}

fn air_color(row: &RaidAirScoreRow, friendly_missions: u16) -> Result<usize, String> {
    if row.friendly == 0 && row.enemy == 0 {
        return Ok(if friendly_missions == 0 && row.enemy_missions == 0 {
            3
        } else if friendly_missions > row.enemy_missions {
            1
        } else {
            0
        });
    }
    let total = row.friendly.wrapping_add(row.enemy);
    if total == 0 || [i64::MIN, i64::MIN + 1, i64::MAX].contains(&row.friendly) {
        return Ok(1);
    }
    let ratio = row
        .friendly
        .wrapping_mul(100_000)
        .checked_div(total)
        .ok_or("air-superiority ratio division overflow")?;
    Ok(if ratio > 60_000 {
        1
    } else if ratio < 40_000 {
        0
    } else {
        2
    })
}
