use super::{Block, Game, Result};
use engine_executable::modifier_keys;
use engine_native::{cgame_state, cweather_manager as weather, modifier_accumulator};
use engine_native_air::air_fuel_inputs;
use engine_native_memory::{Memory, cpdx_array::Array, modifier_cache::Value};
use engine_sites::Rva;
use replay_data::{
    day_night::Clock,
    rows::{
        DayNightClock, ProvinceModifierEntry, ProvinceStaticModifier, ProvinceStaticModifiers,
        ProvinceTemperature, ProvinceWeatherModifiers, Recorded, RegionCombatWeather, TableRows,
        TemperaturePass, TemperatureWitness, WeatherDaylight, WeatherDisplay, WeatherProvinceRow,
        WeatherRegionRow, Witnessed,
    },
    temperature,
};

pub(super) const MANAGER: Rva = Rva(0x448f978);
const PROVINCE: Rva = Rva(0x448f9d8);
const REGION: Rva = Rva(0x448fa50);
const MODIFIER: Rva = Rva(0x447a178);
const STATIC_MODIFIER: Rva = Rva(0x4479ff8);
const DAYLIGHT_SUBTRACT: Rva = Rva(0x45b9c98);
const REGION_PROVINCES: usize = 0x08;
const CURRENT_MAP: Rva = Rva(0x45b7418);
const MAP: Rva = Rva(0x44785b8);
pub(super) const WEATHER_MANAGER: usize = 0x678;
const PROVINCE_STRIDE: usize = 0x170;
const CLOCK_STRIDE: usize = 0x320;
const CLOCK_MODIFIER: usize = 0x270;
const NIGHT_APPLIED: usize = 0x268;
const REGION_STRIDE: usize = 0x150;
const TEMPERATURE: usize = 0x108;
const DRIFT: usize = 0x118;
const RAW_MUD: usize = 0x120;
const STATIC_MODIFIERS: usize = 0x138;
const STATIC_NAME: usize = 0x198;
const STAGED_TEMPERATURE: usize = 0x150;
const WORKING_DRIFT: usize = 0x160;
const LIGHT_RAIN: usize = 0xf8;
const HEAVY_RAIN: usize = 0x100;
const SNOW: usize = 0x108;
const BLIZZARD: usize = 0x110;
const SANDSTORM: usize = 0x118;
const ARCTIC_WATER: usize = 0x120;
const WEATHER_MODIFIER: usize = 0x48;
const AIR_DETECTION: u32 = 1;
const REGION_KEYS: [u32; 8] = [
    AIR_DETECTION,
    modifier_keys::NAVAL_DETECTION,
    modifier_keys::ARMY_SPEED_FACTOR,
    modifier_keys::AIR_ATTACK_FACTOR,
    modifier_keys::AIR_DEFENCE_FACTOR,
    modifier_keys::ARMY_ATTACK_FACTOR,
    modifier_keys::BREAKTHROUGH_FACTOR,
    modifier_keys::ARMY_ATTACK_SPEED_FACTOR,
];

pub(super) fn refreshing(reason: &str) -> bool {
    matches!(
        reason,
        weather::DISPLAY_REFRESHED | weather::REBUILD_QUEUED | weather::QUEUE_MOVED
    )
}

pub(super) fn stable<T>(
    mut read: impl FnMut() -> Result<T>,
    pending: impl Fn() -> bool,
) -> Result<T> {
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

impl Game {
    pub(super) fn suspended_night(&self, state: usize, region: usize) -> Result<Option<i64>> {
        let manager = self.pointer(state, WEATHER_MANAGER)?;
        self.check(
            manager,
            MANAGER,
            "native patrol weather manager type mismatch",
        )?;
        if self.field::<[u8; 2]>(manager, weather::SUSPEND_FLAGS)? == [0, 0] {
            return Ok(None);
        }
        let provinces = self.array(region, REGION_PROVINCES, 8)?;
        let hour = self.field::<i32>(state, super::CURRENT_DATE + 8)?;
        let index = hour
            .wrapping_sub(43_800_000)
            .checked_rem(provinces.count as i32)
            .and_then(|value| u32::try_from(value).ok())
            .ok_or("invalid native patrol weather province index")?;
        let entry = provinces
            .element(index, 8)
            .ok_or("native patrol weather province missing")?;
        let province = self.pointer(entry, 0)?;
        self.check(
            province,
            super::PROVINCE,
            "native patrol weather province type mismatch",
        )?;
        let id = self.field(province, engine_native::cprovince::ID)?;
        let clock = self.province_clock(manager, id)?;
        self.field(clock, NIGHT_APPLIED).map(Some)
    }

    pub(super) fn raid_night(&self, state: usize, id: u32) -> Result<(i64, usize)> {
        let manager = self.pointer(state, WEATHER_MANAGER)?;
        self.check(manager, MANAGER, "native raid weather manager mismatch")?;
        let clock = self.province_clock(manager, id)?;
        let factor = self.field(clock, weather::province_weather::CLOCK_NIGHT_FACTOR)?;
        Ok((factor, clock + CLOCK_MODIFIER + 0x10))
    }

    fn province_clock(&self, manager: usize, id: u32) -> Result<usize> {
        let clocks = self.array(manager, weather::PROVINCE_CLOCKS, CLOCK_STRIDE)?;
        let clock = clocks
            .element(id, CLOCK_STRIDE)
            .ok_or("native weather clock missing")?;
        self.check(
            clock + CLOCK_MODIFIER,
            MODIFIER,
            "native weather clock type mismatch",
        )?;
        Ok(clock)
    }

    pub(in crate::native::game) fn weather_regions(&self, state: usize) -> Result<Array> {
        let manager = self.pointer(state, WEATHER_MANAGER)?;
        self.check(manager, MANAGER, "native weather manager type mismatch")?;
        self.array(manager, weather::REGIONS, REGION_STRIDE)
    }

    pub(super) fn province_weather_modifiers(&self, state: usize, province: u32) -> Result<usize> {
        let manager = self.pointer(state, WEATHER_MANAGER)?;
        self.check(manager, MANAGER, "native weather manager type mismatch")?;
        let provinces = self.array(manager, weather::PROVINCES, PROVINCE_STRIDE)?;
        let address = provinces.element(province, PROVINCE_STRIDE).ok_or("native province weather missing")?;
        self.check(address, PROVINCE, "native province weather type mismatch")?;
        if self.field::<u32>(address, weather::province_weather::ID)? != province {
            return Err("native province weather identity mismatch");
        }
        self.check(address + WEATHER_MODIFIER, MODIFIER, "native province weather modifier type mismatch")?;
        Ok(address + weather::province_weather::MODIFIERS)
    }

    pub(in crate::native::game) fn weather_modifiers(
        &self,
        regions: Array,
        id: u32,
    ) -> Result<usize> {
        let address = regions
            .element(id, REGION_STRIDE)
            .ok_or("native weather region outside roster")?;
        self.check(address, REGION, "native weather region type mismatch")?;
        if self.field::<u32>(address, weather::region_weather::ID)? != id {
            return Err("native weather region identity mismatch");
        }
        self.check(
            address + WEATHER_MODIFIER,
            MODIFIER,
            "native region weather modifier type mismatch",
        )?;
        Ok(address + weather::region_weather::MODIFIERS)
    }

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
        let updated = self.field::<[u8; 2]>(manager, weather::SUSPEND_FLAGS)? == [0, 0];
        let hour = self.field(state, super::CURRENT_DATE + 8)?;
        let cursor = self.field(manager, weather::UPDATE_CURSOR)?;
        let mut rows = provinces.read(self, updated, hour, cursor)?;
        rows[0].daylight = Recorded::Value(Some(self.weather_daylight(manager, updated)?));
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
        let mut flags = Vec::new();
        for id in 0..regions.count {
            let address = regions
                .element(id, REGION_STRIDE)
                .ok_or("native weather region outside roster")?;
            let region = Block::<REGION_STRIDE>(self.field(address, 0)?);
            let accumulator = self.weather_modifiers(regions, id)?;
            let mut values = [Value::default(); REGION_KEYS.len()];
            let modifiers =
                modifier_accumulator::lookup_many_at(self, accumulator, &REGION_KEYS, &mut values)
                    .ok()
                    .map(|()| values.map(|value| value.present.then_some(value.raw)));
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
                attack: Recorded::Value(Witnessed(None)),
                combat: Recorded::Value(modifiers.map(|terms| RegionCombatWeather {
                    army_attack_factor: terms[5],
                    breakthrough_factor: terms[6],
                    army_speed_factor: terms[2],
                    army_attack_speed_factor: terms[7],
                })),
                air_detection: Recorded::Value(modifiers.map(|terms| terms[0])),
                map_modifiers_known: Recorded::Value(modifiers.is_some()),
                naval_detection: Recorded::Value(modifiers.and_then(|terms| terms[1])),
                air_attack: Recorded::Value(modifiers.and_then(|terms| terms[3])),
                air_defence: Recorded::Value(modifiers.and_then(|terms| terms[4])),
                air_efficiency: Recorded::Value(
                    self.modifier_trees(
                        accumulator,
                        [engine_map_air::map_air_sortie_inputs::SORTIE_MODIFIER_KEY],
                    )
                    .ok()
                    .map(|[tree]| std::sync::Arc::new(tree)),
                ),
            });
        }
        Ok([
            TableRows::WeatherProvinces(rows),
            TableRows::WeatherRegions(flags),
        ])
    }

    fn weather_daylight(&self, manager: usize, updated: bool) -> Result<WeatherDaylight> {
        let mut daylight = WeatherDaylight {
            updated,
            ..Default::default()
        };
        if !updated {
            let (direction, feather) = self.held_daylight(manager)?;
            daylight.held = Some(direction);
            daylight.held_feather = Some(feather);
        }
        Ok(daylight)
    }

    fn held_daylight(&self, manager: usize) -> Result<([i64; 3], [i64; 2])> {
        let direction = Block::<24>::read(self, manager + weather::DAYLIGHT_DIRECTION)?;
        Ok((
            [
                direction.field(0)?,
                direction.field(8)?,
                direction.field(16)?,
            ],
            [
                self.field(self.site(DAYLIGHT_SUBTRACT)?, 0)?,
                self.field(self.site(engine_sites::linux::DAYLIGHT_SCALE)?, 0)?,
            ],
        ))
    }

    pub(super) fn forecast_nights(&self, state: usize, id: u32, threshold: i64) -> Result<u8> {
        let (count, sums) = self.forecast(state, id)?;
        Ok(sums
            .into_iter()
            .filter(|&sum| air_fuel_inputs::region_average(sum, count) > threshold)
            .count() as u8)
    }

    pub(super) fn forecast(&self, state: usize, id: u32) -> Result<(u32, [i64; 24])> {
        let roster = self.array(state, cgame_state::STRATEGIC_REGIONS, 8)?;
        let slot = roster
            .element(id, 8)
            .ok_or("native carrier forecast region outside roster")?;
        let region = self.pointer(slot, 0)?;
        if self.mission_region(region, roster)? != Some(id) {
            return Err("native carrier forecast region mismatch");
        }
        let members = self.pointers(region, REGION_PROVINCES)?;
        if members.is_empty() {
            return Ok((0, [0; 24]));
        }
        let manager = self.pointer(state, WEATHER_MANAGER)?;
        self.check(manager, MANAGER, "native forecast manager type mismatch")?;
        let (direction, [subtract, scale]) = self.held_daylight(manager)?;
        let provinces = self.array(state, cgame_state::PROVINCES, 8)?;
        let clocks = self.array(manager, weather::PROVINCE_CLOCKS, CLOCK_STRIDE)?;
        let mut sums = [0_i64; 24];
        for &province in &members {
            let id = self.province_id(province, provinces)?;
            let clock = clocks
                .element(id, CLOCK_STRIDE)
                .ok_or("native carrier forecast clock missing")?;
            let data = Block::<{ 24 * 24 }>::read(self, clock)?;
            for (hour, sum) in sums.iter_mut().enumerate() {
                let offset = hour * 24;
                let vector = [
                    data.field(offset)?,
                    data.field(offset + 8)?,
                    data.field(offset + 16)?,
                ];
                *sum = sum.wrapping_add(air_fuel_inputs::province_forecast(
                    vector, direction, subtract, scale,
                ));
            }
        }
        Ok((members.len() as u32, sums))
    }

    fn province_statics(&self, header: [u8; 16]) -> Result<ProvinceStaticModifiers> {
        use weather::province_weather as field;
        let list =
            field::static_modifier_list(header).ok_or("invalid native weather static modifiers")?;
        let mut entries = Vec::new();
        for ordinal in 0..list.count {
            let at = list
                .element(ordinal, field::STATIC_MODIFIER_STRIDE)
                .ok_or("native weather static modifier outside array")?;
            let entry = Block::<{ field::STATIC_MODIFIER_STRIDE }>::read(self, at)?;
            let definition = entry.pointer(0)?;
            self.check(
                definition,
                STATIC_MODIFIER,
                "native weather static modifier type mismatch",
            )?;
            entries.push(ProvinceStaticModifier {
                name: self.text(definition + STATIC_NAME)?,
                days: entry.field(field::STATIC_MODIFIER_DAYS)?,
            });
        }
        Ok(ProvinceStaticModifiers { entries })
    }
}

fn province_modifiers(
    memory: &impl Memory,
    header: [u8; 16],
    bytes: &mut Vec<u8>,
) -> Result<ProvinceWeatherModifiers> {
    let list = Array::from_header(header, 16).ok_or("invalid native province weather modifiers")?;
    let length = list.count as usize * 16;
    bytes.clear();
    bytes
        .try_reserve(length)
        .map_err(|_| "native province weather modifier allocation failed")?;
    bytes.resize(length, 0);
    if length != 0 && !memory.copy(list.data, bytes) {
        return Err("native province weather modifiers unreadable");
    }
    modifier_accumulator::validate_snapshot(bytes)?;
    let entries = bytes
        .as_chunks::<16>()
        .0
        .iter()
        .map(|entry| ProvinceModifierEntry {
            key: u32::from_le_bytes(entry[..4].try_into().unwrap()),
            value: i64::from_le_bytes(entry[8..].try_into().unwrap()),
        })
        .collect();
    Ok(ProvinceWeatherModifiers { entries })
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
    fn read(
        &self,
        memory: &Game,
        updated: bool,
        hour: i32,
        cursor: i32,
    ) -> Result<Vec<WeatherProvinceRow>> {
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
        let mut output = Vec::with_capacity(count as usize);
        let mut modifier_bytes = Vec::new();
        let mut witness = 0u64;
        for first in (0..count).step_by(PAGE) {
            let length = PAGE.min((count - first) as usize);
            for (array, stride, dest) in [
                (self.rows, PROVINCE_STRIDE, province_page.as_mut_slice()),
                (self.clocks, CLOCK_STRIDE, clock_page.as_mut_slice()),
                (self.snow, 1, snow.as_mut_slice()),
                (self.mud, 1, mud.as_mut_slice()),
            ] {
                let start = array
                    .element(first, stride)
                    .ok_or("invalid native weather offset")?;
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
                    || row.pointer(WEATHER_MODIFIER)? != self.modifier_type
                    || clock.pointer(CLOCK_MODIFIER)? != self.modifier_type
                {
                    return Err("native weather province or clock identity mismatch");
                }
                let state = temperature::State {
                    temperature: row.field(TEMPERATURE)?,
                    drift: row.field(DRIFT)?,
                    staged: row.field(STAGED_TEMPERATURE)?,
                    working: row.field(WORKING_DRIFT)?,
                };
                witness =
                    witness.wrapping_add(temperature::province_witness(id, state.temperature));
                let clock = if id != 0 && updated {
                    DayNightClock::UPDATED
                } else {
                    DayNightClock::held(Clock {
                        local_hour: clock.field(field::CLOCK_LOCAL_HOUR)?,
                        night_factor: clock.field(field::CLOCK_NIGHT_FACTOR)?,
                    })
                };
                let modifiers =
                    province_modifiers(memory, row.field(field::MODIFIERS)?, &mut modifier_bytes);
                output.push(WeatherProvinceRow {
                    id,
                    snow: row.field(field::SNOW)?,
                    permanent_snow: row.field(field::PERMANENT_SNOW)?,
                    display_snow: snow[j],
                    display_mud: mud[j],
                    raw_mud: Recorded::Value(row.field(RAW_MUD)?),
                    temperature: ProvinceTemperature::anchored(state),
                    clock,
                    display: Recorded::Value(None),
                    temperature_pass: Recorded::Value(None),
                    modifiers: Recorded::Value(modifiers.ok()),
                    daylight: Recorded::Value(None),
                    static_modifiers: Recorded::Value(
                        memory.province_statics(row.field(STATIC_MODIFIERS)?).ok(),
                    ),
                });
            }
        }
        // Every external sample is an independent anchor. Advancing from an earlier
        // sample would require proving that every intervening weather update ran.
        output[0].temperature_pass = Recorded::Value(Some(TemperaturePass {
            anchor: hour,
            cursor,
            anchor_seed: None,
            hours: Vec::new(),
            witness: TemperatureWitness::new(witness),
        }));
        Ok(output)
    }
}
