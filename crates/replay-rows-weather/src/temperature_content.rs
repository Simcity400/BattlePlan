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
replay_rows::structure!(TemperatureFacts {
    provinces: Vec<TemperatureFactProvince>,
    regions: Vec<TemperatureFactRegion>,
    settings: TemperatureFactSettings
});
impl Value for TemperatureFacts {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 3;
    const MINIMUM_ENCODED_BYTES: usize = 2 + TemperatureFactSettings::MINIMUM_ENCODED_BYTES;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.provinces)
            + Value::heap_bytes(&self.regions)
            + Value::heap_bytes(&self.settings)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let p_count = u32::try_from(self.provinces.len())
            .map_err(|_| invalid("nested collection count exceeds u32"))?;
        let r_count = u32::try_from(self.regions.len())
            .map_err(|_| invalid("nested collection count exceeds u32"))?;
        let mut size = replay_rows::codec::varint_u32_len(p_count);
        size = allocation::add(size, Value::encoded_many_bytes(&self.provinces)?)?;
        size = allocation::add(size, replay_rows::codec::varint_u32_len(r_count))?;
        size = allocation::add(size, Value::encoded_many_bytes(&self.regions)?)?;
        allocation::add(size, Value::encoded_bytes(&self.settings)?)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            provinces: Value::try_clone(&self.provinces)?,
            regions: Value::try_clone(&self.regions)?,
            settings: Value::try_clone(&self.settings)?,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        replay_rows::codec::put_varint_usize(output, self.provinces.len())?;
        Value::encode_many(&self.provinces, output)?;
        replay_rows::codec::put_varint_usize(output, self.regions.len())?;
        Value::encode_many(&self.regions, output)?;
        self.settings.encode_reserved(output)
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let p_count = input.varint_count(TemperatureFactProvince::MINIMUM_ENCODED_BYTES)?;
        let provinces = TemperatureFactProvince::decode_many(p_count, input)?;
        let r_count = input.varint_count(TemperatureFactRegion::MINIMUM_ENCODED_BYTES)?;
        let regions = TemperatureFactRegion::decode_many(r_count, input)?;
        let settings = TemperatureFactSettings::decode(input)?;
        Ok(Self { provinces, regions, settings })
    }
}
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
replay_rows::structure!(TemperatureFactProvince {
    active: bool,
    neighbours: Vec<u32>,
    region: Option<u32>,
    terrain: Option<i32>,
    terrain_refusal: Vec<u8>
});
impl Value for TemperatureFactProvince {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 5;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.neighbours) + Value::heap_bytes(&self.terrain_refusal)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1;
        if !self.neighbours.is_empty() {
            size = allocation::add(size, replay_rows::codec::u32_delta_list_len(&self.neighbours)?)?;
        }
        if let Some(region) = self.region {
            size = allocation::add(size, replay_rows::codec::varint_u32_len(region))?;
        }
        if let Some(terrain) = self.terrain {
            size = allocation::add(size, replay_rows::codec::zigzag_i32_len(terrain))?;
        }
        if !self.terrain_refusal.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.terrain_refusal)?)?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            active: self.active,
            neighbours: Value::try_clone(&self.neighbours)?,
            region: self.region,
            terrain: self.terrain,
            terrain_refusal: Value::try_clone(&self.terrain_refusal)?,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let flags = u8::from(self.active)
            | (u8::from(!self.neighbours.is_empty()) << 1)
            | (u8::from(self.region.is_some()) << 2)
            | (u8::from(self.terrain.is_some()) << 3)
            | (u8::from(!self.terrain_refusal.is_empty()) << 4);
        output.push(flags);
        if !self.neighbours.is_empty() {
            replay_rows::codec::put_u32_delta_list(output, &self.neighbours)?;
        }
        if let Some(region) = self.region {
            replay_rows::codec::put_varint_u32(output, region);
        }
        if let Some(terrain) = self.terrain {
            replay_rows::codec::put_zigzag_i32(output, terrain);
        }
        if !self.terrain_refusal.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.terrain_refusal)?;
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if flags & !31 != 0 {
            return Err(invalid("invalid temperature province flags"));
        }
        let active = flags & 1 != 0;
        let neighbours = if flags & 2 != 0 {
            let list = input.u32_delta_list()?;
            if list.is_empty() {
                return Err(invalid("noncanonical empty temperature province neighbours"));
            }
            list
        } else {
            Vec::new()
        };
        let region = if flags & 4 != 0 { Some(input.varint_u32()?) } else { None };
        let terrain = if flags & 8 != 0 { Some(input.zigzag_i32()?) } else { None };
        let terrain_refusal = if flags & 16 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() {
                return Err(invalid("noncanonical empty temperature terrain refusal"));
            }
            bytes
        } else {
            Vec::new()
        };
        Ok(Self { active, neighbours, region, terrain, terrain_refusal })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemperatureFactRegion {
    pub region: u32,
    pub periods: Vec<TemperatureFactPeriod>,
    pub refusal: Vec<u8>,
}
replay_rows::structure!(TemperatureFactRegion {
    region: u32,
    periods: Vec<TemperatureFactPeriod>,
    refusal: Vec<u8>
});
impl Value for TemperatureFactRegion {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 3;
    const MINIMUM_ENCODED_BYTES: usize = 2;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.periods) + Value::heap_bytes(&self.refusal)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1 + replay_rows::codec::varint_u32_len(self.region);
        if !self.periods.is_empty() {
            let count = u32::try_from(self.periods.len())
                .map_err(|_| invalid("nested collection count exceeds u32"))?;
            size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
            size = allocation::add(size, Value::encoded_many_bytes(&self.periods)?)?;
        }
        if !self.refusal.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.refusal)?)?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            region: self.region,
            periods: Value::try_clone(&self.periods)?,
            refusal: Value::try_clone(&self.refusal)?,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let flags = u8::from(!self.periods.is_empty()) | (u8::from(!self.refusal.is_empty()) << 1);
        output.push(flags);
        replay_rows::codec::put_varint_u32(output, self.region);
        if !self.periods.is_empty() {
            replay_rows::codec::put_varint_usize(output, self.periods.len())?;
            Value::encode_many(&self.periods, output)?;
        }
        if !self.refusal.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.refusal)?;
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if flags & !3 != 0 {
            return Err(invalid("invalid temperature region flags"));
        }
        let region = input.varint_u32()?;
        let periods = if flags & 1 != 0 {
            let count = input.varint_count(TemperatureFactPeriod::MINIMUM_ENCODED_BYTES)?;
            if count == 0 {
                return Err(invalid("noncanonical empty temperature periods"));
            }
            TemperatureFactPeriod::decode_many(count, input)?
        } else {
            Vec::new()
        };
        let refusal = if flags & 2 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() {
                return Err(invalid("noncanonical empty temperature region refusal"));
            }
            bytes
        } else {
            Vec::new()
        };
        Ok(Self { region, periods, refusal })
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemperatureFactPeriod {
    pub start: i32,
    pub end: i32,
    pub minimum: i64,
    pub maximum: i64,
}
replay_rows::structure!(TemperatureFactPeriod {
    start: i32,
    end: i32,
    minimum: i64,
    maximum: i64
});
impl Value for TemperatureFactPeriod {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 4;
    const MINIMUM_ENCODED_BYTES: usize = 4;

    fn heap_bytes(&self) -> usize {
        0
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        Ok(replay_rows::codec::zigzag_i32_len(self.start)
            + replay_rows::codec::zigzag_i64_len(i64::from(self.end) - i64::from(self.start))
            + replay_rows::codec::zigzag_i64_len(self.minimum)
            + replay_rows::codec::zigzag_i64_len(self.maximum.wrapping_sub(self.minimum)))
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(*self)
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        replay_rows::codec::put_zigzag_i32(output, self.start);
        replay_rows::codec::put_zigzag_i64(output, i64::from(self.end) - i64::from(self.start));
        replay_rows::codec::put_zigzag_i64(output, self.minimum);
        replay_rows::codec::put_zigzag_i64(output, self.maximum.wrapping_sub(self.minimum));
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let start = input.zigzag_i32()?;
        let end_delta = input.zigzag_i64()?;
        let end = i64::from(start)
            .checked_add(end_delta)
            .and_then(|value| i32::try_from(value).ok())
            .ok_or_else(|| invalid("temperature period end out of range"))?;
        let minimum = input.zigzag_i64()?;
        let span = input.zigzag_i64()?;
        let maximum = minimum.wrapping_add(span);
        Ok(Self { start, end, minimum, maximum })
    }
}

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
replay_rows::structure!(TemperatureFactSettings {
    variation: i64,
    max_change: i64,
    smoothing: i64,
    change_smoothing: i64,
    provinces_per_update: i32,
    terrain: Vec<TemperatureFactTerrain>
});
impl Value for TemperatureFactSettings {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 6;
    const MINIMUM_ENCODED_BYTES: usize = 6;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.terrain)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let count = u32::try_from(self.terrain.len())
            .map_err(|_| invalid("nested collection count exceeds u32"))?;
        let size = replay_rows::codec::zigzag_i64_len(self.variation)
            + replay_rows::codec::zigzag_i64_len(self.max_change)
            + replay_rows::codec::zigzag_i64_len(self.smoothing)
            + replay_rows::codec::zigzag_i64_len(self.change_smoothing)
            + replay_rows::codec::zigzag_i32_len(self.provinces_per_update)
            + replay_rows::codec::varint_u32_len(count);
        allocation::add(size, Value::encoded_many_bytes(&self.terrain)?)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            terrain: Value::try_clone(&self.terrain)?,
            ..*self
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        replay_rows::codec::put_zigzag_i64(output, self.variation);
        replay_rows::codec::put_zigzag_i64(output, self.max_change);
        replay_rows::codec::put_zigzag_i64(output, self.smoothing);
        replay_rows::codec::put_zigzag_i64(output, self.change_smoothing);
        replay_rows::codec::put_zigzag_i32(output, self.provinces_per_update);
        replay_rows::codec::put_varint_usize(output, self.terrain.len())?;
        Value::encode_many(&self.terrain, output)
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let variation = input.zigzag_i64()?;
        let max_change = input.zigzag_i64()?;
        let smoothing = input.zigzag_i64()?;
        let change_smoothing = input.zigzag_i64()?;
        let provinces_per_update = input.zigzag_i32()?;
        let count = input.varint_count(TemperatureFactTerrain::MINIMUM_ENCODED_BYTES)?;
        let terrain = TemperatureFactTerrain::decode_many(count, input)?;
        Ok(Self { variation, max_change, smoothing, change_smoothing, provinces_per_update, terrain })
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct TemperatureFactTerrain {
    pub terrain: i32,
    pub value: i64,
}
replay_rows::structure!(TemperatureFactTerrain {
    terrain: i32,
    value: i64
});
impl Value for TemperatureFactTerrain {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 2;
    const MINIMUM_ENCODED_BYTES: usize = 2;

    fn heap_bytes(&self) -> usize {
        0
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        Ok(replay_rows::codec::zigzag_i32_len(self.terrain)
            + replay_rows::codec::zigzag_i64_len(self.value))
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(*self)
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        replay_rows::codec::put_zigzag_i32(output, self.terrain);
        replay_rows::codec::put_zigzag_i64(output, self.value);
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        Ok(Self {
            terrain: input.zigzag_i32()?,
            value: input.zigzag_i64()?,
        })
    }
}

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
