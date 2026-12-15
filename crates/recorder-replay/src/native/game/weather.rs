use super::{Block, Game, Result};
use engine_native::{cgame_state, cweather_manager as weather};
use engine_native_memory::{Memory, cpdx_array::Array};
use engine_sites::Rva;
use replay_data::{
    day_night::Clock,
    rows::{
        DayNightClock, ProvinceTemperature, Recorded, TableRows, WeatherDisplay, WeatherProvinceRow, WeatherRegionRow,
    },
};

const MANAGER: Rva = Rva(0x448f978);
const PROVINCE: Rva = Rva(0x448f9d8);
const REGION: Rva = Rva(0x448fa50);
const MODIFIER: Rva = Rva(0x447a178);
const CURRENT_MAP: Rva = Rva(0x45b7418);
const MAP: Rva = Rva(0x44785b8);
const WEATHER_MANAGER: usize = 0x678;
const PROVINCE_STRIDE: usize = 0x170;
const CLOCK_STRIDE: usize = 0x320;
const CLOCK_MODIFIER: usize = 0x270;
const REGION_STRIDE: usize = 0x150;
const TEMPERATURE: usize = 0x108;
const RAW_MUD: usize = 0x120;
const LIGHT_RAIN: usize = 0xf8;
const HEAVY_RAIN: usize = 0x100;
const SNOW: usize = 0x108;
const BLIZZARD: usize = 0x110;
const SANDSTORM: usize = 0x118;
const ARCTIC_WATER: usize = 0x120;

pub(super) fn refreshing(reason: &str) -> bool {
    matches!(
        reason,
        weather::DISPLAY_REFRESHED | weather::REBUILD_QUEUED | weather::QUEUE_MOVED
    )
}

pub(super) fn stable<T>(mut read: impl FnMut() -> Result<T>, pending: impl Fn() -> bool) -> Result<T> {
    loop {
        match read() {
            Err(reason) if refreshing(reason) && pending() => {
                if reason == weather::REBUILD_QUEUED {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
            result => return result,
        }
    }
}

#[test]
fn recorder_oracle_native_weather_retries_a_refresh_within_the_same_hour() {
    let mut reads = [Err(weather::DISPLAY_REFRESHED), Ok(3)].into_iter();
    assert_eq!(stable(|| reads.next().unwrap(), || true), Ok(3));
    let mut reads = [Err(weather::REBUILD_QUEUED), Ok(4)].into_iter();
    assert_eq!(stable(|| reads.next().unwrap(), || false), Err(weather::REBUILD_QUEUED));
    let mut reads = [Err("invalid native region"), Ok(5)].into_iter();
    assert_eq!(stable(|| reads.next().unwrap(), || true), Err("invalid native region"));
}

impl Game {
    pub(super) fn weather(&self, state: usize) -> Result<[TableRows; 2]> {
        let manager = self.pointer(state, WEATHER_MANAGER)?;
        self.check(manager, MANAGER, "native weather manager type mismatch")?;
        let provinces = Provinces {
            rows: self.array(manager, weather::PROVINCES, PROVINCE_STRIDE)?,
            clocks: self.array(manager, weather::PROVINCE_CLOCKS, CLOCK_STRIDE)?,
            snow: self.array(manager, weather::DISPLAY_SNOW, 1)?,
            mud: self.array(manager, weather::DISPLAY_MUD, 1)?,
            province_type: self.site(PROVINCE)?,
            modifier_type: self.site(MODIFIER)?,
        };
        let regions = self.array(manager, weather::REGIONS, REGION_STRIDE)?;
        if provinces.rows.count != self.array(state, cgame_state::PROVINCES, 8)?.count
            || regions.count != self.array(state, cgame_state::STRATEGIC_REGIONS, 8)?.count
        {
            return Err("native weather coverage differs from the map");
        }
        let map = self.pointer(self.site(CURRENT_MAP)?, 0)?;
        self.check(map, MAP, "native weather map type mismatch")?;
        let grid = weather::read_display_grid_at_map(self, map, manager)?;
        let mut rows = provinces.read(self)?;
        let mut edges = vec![0; grid.edge_bytes()?];
        grid.read_edges(self, &mut edges)?;
        rows[0].display = Recorded::Value(Some(WeatherDisplay {
            width: grid.size[0],
            height: grid.size[1],
            refresh_identity: grid.refresh_identity,
            refresh_interval: grid.refresh_interval,
            edges,
        }));
        let max_snow = self.field(manager, weather::MAX_SNOW)?;
        let region_type = self.site(REGION)?;
        let mut flags = Vec::new();
        for id in 0..regions.count {
            let address = regions
                .element(id, REGION_STRIDE)
                .ok_or("native weather region outside roster")?;
            let region = Block::<REGION_STRIDE>(self.field(address, 0)?);
            if region.pointer(0)? != region_type || region.field::<u32>(weather::region_weather::ID)? != id {
                return Err("native weather region identity mismatch");
            }
            let sea = Array::from_header(region.field(weather::region_weather::CUSTOM_SEA)?, 2)
                .ok_or("invalid native custom sea weather")?;
            let mut custom = Vec::new();
            for slot in 0..sea.count {
                custom.push(self.field(sea.data, slot as usize * 2)?);
            }
            flags.push(WeatherRegionRow {
                id,
                max_snow,
                light_rain: region.field(LIGHT_RAIN)?,
                heavy_rain: region.field(HEAVY_RAIN)?,
                snow: region.field(SNOW)?,
                blizzard: region.field(BLIZZARD)?,
                sandstorm: region.field(SANDSTORM)?,
                arctic_water: region.field(ARCTIC_WATER)?,
                custom_sea: Recorded::Value(Some(custom)),
                attack: Recorded::NotRecorded,
                combat: Recorded::NotRecorded,
                air_detection: Recorded::NotRecorded,
                map_modifiers_known: Recorded::NotRecorded,
                naval_detection: Recorded::NotRecorded,
                air_attack: Recorded::NotRecorded,
                air_defence: Recorded::NotRecorded,
                air_efficiency: Recorded::NotRecorded,
            });
        }
        Ok([TableRows::WeatherProvinces(rows), TableRows::WeatherRegions(flags)])
    }
}

struct Provinces {
    rows: Array,
    clocks: Array,
    snow: Array,
    mud: Array,
    province_type: usize,
    modifier_type: usize,
}

impl Provinces {
    fn read(&self, memory: &impl Memory) -> Result<Vec<WeatherProvinceRow>> {
        use weather::province_weather as field;
        let count = self.rows.count;
        if count == 0
            || [self.clocks, self.snow, self.mud]
                .iter()
                .any(|array| array.count != count)
        {
            return Err("native weather province arrays differ in length");
        }
        const PAGE: usize = 256;
        let mut province_page = vec![0; PAGE * PROVINCE_STRIDE];
        let mut clock_page = vec![0; PAGE * CLOCK_STRIDE];
        let mut snow = [0; PAGE];
        let mut mud = [0; PAGE];
        let mut output = Vec::new();
        for first in (0..count).step_by(PAGE) {
            let length = PAGE.min((count - first) as usize);
            for (array, stride, dest) in [
                (self.rows, PROVINCE_STRIDE, province_page.as_mut_slice()),
                (self.clocks, CLOCK_STRIDE, clock_page.as_mut_slice()),
                (self.snow, 1, snow.as_mut_slice()),
                (self.mud, 1, mud.as_mut_slice()),
            ] {
                let start = array.element(first, stride).ok_or("invalid native weather offset")?;
                if !memory.copy(start, &mut dest[..length * stride]) {
                    return Err("native weather page unreadable");
                }
            }
            let provinces = province_page.as_chunks::<PROVINCE_STRIDE>().0;
            let clocks = clock_page.as_chunks::<CLOCK_STRIDE>().0;
            for j in 0..length {
                let id = first + j as u32;
                let row = Block(provinces[j]);
                let clock = Block(clocks[j]);
                if row.pointer(0)? != self.province_type
                    || row.field::<u32>(field::ID)? != id
                    || clock.pointer(CLOCK_MODIFIER)? != self.modifier_type
                {
                    return Err("native weather province or clock identity mismatch");
                }
                output.push(WeatherProvinceRow {
                    id,
                    snow: row.field(field::SNOW)?,
                    permanent_snow: row.field(field::PERMANENT_SNOW)?,
                    display_snow: snow[j],
                    display_mud: mud[j],
                    raw_mud: Recorded::Value(row.field(RAW_MUD)?),
                    temperature: ProvinceTemperature::historical(row.field(TEMPERATURE)?),
                    clock: DayNightClock::historical(Clock {
                        local_hour: clock.field(field::CLOCK_LOCAL_HOUR)?,
                        night_factor: clock.field(field::CLOCK_NIGHT_FACTOR)?,
                    }),
                    display: Recorded::Value(None),
                    temperature_pass: Recorded::NotRecorded,
                    modifiers: Recorded::NotRecorded,
                    daylight: Recorded::NotRecorded,
                    static_modifiers: Recorded::NotRecorded,
                });
            }
        }
        Ok(output)
    }
}

#[test]
fn recorder_oracle_native_weather_preserves_display_and_raw_values() {
    use engine_native_memory::memory::SliceMemory;
    let base = 0x1000;
    let province_type = 0x2220_usize;
    let modifier_type = 0x3330_usize;
    let mut bytes = vec![0u8; 0x1000];
    for slot in 0..2_usize {
        let province = 0x170 * slot;
        bytes[province..province + 8].copy_from_slice(&province_type.to_le_bytes());
        bytes[province + 8..province + 12].copy_from_slice(&(slot as u32).to_le_bytes());
        let clock = 0x400 + 0x320 * slot;
        bytes[clock + 0x270..clock + 0x278].copy_from_slice(&modifier_type.to_le_bytes());
    }
    let row = &mut bytes[0x170..];
    row[0x40..0x48].copy_from_slice(&3_600_000_i64.to_le_bytes());
    row[0x30..0x38].copy_from_slice(&75_000_i64.to_le_bytes());
    row[0x108..0x110].copy_from_slice(&(-651_291_i64).to_le_bytes());
    row[0x120] = 1;
    bytes[0x980] = 14;
    bytes[0xb01] = 128;
    bytes[0xc00] = 255;
    let slots = |offset| Array {
        data: base + offset,
        count: 2,
    };
    let source = Provinces {
        rows: slots(0),
        clocks: slots(0x400),
        snow: slots(0xb00),
        mud: slots(0xc00),
        province_type,
        modifier_type,
    };
    let read = |bytes: &[u8]| source.read(&SliceMemory { base, bytes });
    let rows = read(&bytes).unwrap();
    assert_eq!(rows[0].display_mud, 255);
    let row = &rows[1];
    assert_eq!((row.id, row.snow, row.permanent_snow), (1, 3_600_000, 75_000));
    assert_eq!(
        (row.display_snow, row.display_mud, row.raw_mud),
        (128, 0, Recorded::Value(1))
    );
    assert_eq!(row.temperature, ProvinceTemperature::historical(-651_291));
    assert_eq!(
        row.clock,
        DayNightClock::historical(replay_data::day_night::Clock {
            local_hour: 14,
            night_factor: 0
        })
    );
    assert_eq!(row.modifiers, Recorded::NotRecorded);
    for bad in [0x170, 0x178, 0x990] {
        bytes[bad] ^= 1;
        assert!(read(&bytes).is_err());
        bytes[bad] ^= 1;
    }
    assert!(read(&bytes[..0xc01]).is_err());
}
