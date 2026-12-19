use super::{
    Block, Country, Game, Result, Snapshot, TableId, TableRows,
    progress::{COUNTRY_EXPERIENCE, EXPERIENCE},
};
use engine_events::ccountry_experience_status as status;
use engine_native::ccountry;
use engine_sites::Rva;
use replay_data::rows::CountryExperienceGainRow;
use std::collections::{BTreeMap, HashMap};

const ARMY_FIELD: (Rva, Rva) = (Rva(0x45b0bf8), Rva(0x445e398));
const ARMY_TRAINING: (Rva, Rva) = (Rva(0x45b0ee8), Rva(0x445eda8));
const NAVY_FIELD: (Rva, Rva) = (Rva(0x45b2e08), Rva(0x44654e8));
const NAVY_TRAINING: (Rva, Rva) = (Rva(0x45b3318), Rva(0x4466668));

#[derive(Clone, Copy, Default)]
struct Counters {
    land_and_sea: [i64; 4],
    air: i64,
}

impl Counters {
    fn read(game: &Game, country: usize, pointer: usize) -> Result<Self> {
        let body = Block::<{ status::AIR_DAILY + 8 }>::read(game, pointer)?;
        if body.pointer(0)? != game.site(EXPERIENCE)? || body.pointer(status::COUNTRY)? != country {
            return Err("native experience status owner mismatch");
        }
        Ok(Self {
            land_and_sea: [
                body.field(status::ARMY_DAILY)?,
                body.field(status::ARMY_DAILY_TRAINING)?,
                body.field(status::NAVY_DAILY)?,
                body.field(status::NAVY_DAILY_TRAINING)?,
            ],
            air: body.field(status::AIR_DAILY)?,
        })
    }

    fn gains_since(self, before: Self, limits: [i64; 4]) -> Option<[i64; 3]> {
        let mut gains = [0_i64; 3];
        for (i, limit) in limits.into_iter().enumerate() {
            let start = before.land_and_sea[i];
            let end = self.land_and_sea[i];
            if start < 0 || end < start || end >= limit {
                return None;
            }
            gains[i / 2] = gains[i / 2].checked_add(end - start)?;
        }
        if before.air < 0 || self.air < before.air {
            return None;
        }
        gains[2] = self.air - before.air;
        Some(gains)
    }
}

struct Reading {
    country: Country,
    instance: u32,
    status: usize,
    counters: Counters,
}

pub(in crate::native) struct Census {
    limits: [i64; 4],
    countries: BTreeMap<u32, Reading>,
}

impl Census {
    pub(super) fn read(game: &Game, roster: &[Country]) -> Result<Self> {
        let limit = |(value, registry)| {
            game.scalar_define(value, registry)
                .ok_or("native experience daily limit unavailable")
        };
        let limits = [
            limit(ARMY_FIELD)?,
            limit(ARMY_TRAINING)?,
            limit(NAVY_FIELD)?,
            limit(NAVY_TRAINING)?,
        ];
        let mut countries = BTreeMap::new();
        for &country in roster {
            let status = game.pointer(country.pointer, COUNTRY_EXPERIENCE)?;
            let reading = Reading {
                country,
                instance: game.field(country.pointer, ccountry::SURRENDER_TARGET)?,
                status,
                counters: Counters::read(game, country.pointer, status)?,
            };
            countries.insert(country.id, reading);
        }
        Ok(Self { limits, countries })
    }
}

pub(in crate::native) struct Reset {
    country: usize,
    counters: Option<Counters>,
}

#[cfg(target_arch = "x86_64")]
impl Reset {
    pub(super) fn read(game: &Game, status: usize, country: usize) -> Result<Self> {
        if game.pointer(country, COUNTRY_EXPERIENCE)? != status {
            return Err("native experience reset status mismatch");
        }
        Ok(Self {
            country,
            counters: Some(Counters::read(game, country, status)?),
        })
    }

    pub(super) fn skipped(game: &Game, country: usize) -> Result<Self> {
        if game.field::<i32>(country, ccountry::OWNED_STATE_COUNT)? != 0 {
            return Err("native experience reset skipped an active country");
        }
        Ok(Self {
            country,
            counters: None,
        })
    }
}

#[derive(Default)]
pub(in crate::native) struct Output {
    previous: Option<Census>,
    resets: HashMap<usize, Option<Counters>>,
}

impl Output {
    pub(in crate::native) fn reset(&mut self, reset: Result<Reset>) {
        match reset {
            Ok(reset) => {
                if self.resets.insert(reset.country, reset.counters).is_some() {
                    self.lost();
                }
            }
            Err(reason) => {
                eprintln!("Native experience reset unavailable: {reason}");
                self.lost();
            }
        }
    }

    pub(in crate::native) fn lost(&mut self) {
        self.previous = None;
        self.resets.clear();
    }

    fn gains(&self, reading: &Reading, limits: [i64; 4], midnight: bool) -> Option<[i64; 3]> {
        let previous = self.previous.as_ref()?;
        let before = previous.countries.get(&reading.country.id)?;
        if previous.limits != limits
            || before.country != reading.country
            || before.status != reading.status
        {
            return None;
        }
        let reset = self.resets.get(&reading.country.pointer);
        if midnight != reset.is_some() {
            return None;
        }
        let Some(&Some(last)) = reset else {
            return reading.counters.gains_since(before.counters, limits);
        };
        let mut gains = last.gains_since(before.counters, limits)?;
        let after = reading.counters.gains_since(Counters::default(), limits)?;
        for (total, amount) in gains.iter_mut().zip(after) {
            *total = total.checked_add(amount)?;
        }
        Some(gains)
    }

    pub(in crate::native) fn assemble(
        &mut self,
        snapshot: &mut Snapshot,
        hour: i32,
        continuous: bool,
    ) {
        if !continuous {
            self.lost();
        }
        let census = snapshot
            .experience
            .take()
            .unwrap_or(Err("native experience census missing"));
        let result = census.map(|current| {
            let midnight = hour.rem_euclid(24) == 0;
            let mut rows = Vec::with_capacity(current.countries.len());
            for reading in current.countries.values() {
                let gains = self.gains(reading, current.limits, midnight);
                let [army_raw, navy_raw, air_raw] = gains.unwrap_or_default();
                rows.push(CountryExperienceGainRow {
                    country: reading.country.id,
                    instance: reading.instance,
                    complete: u8::from(gains.is_some()),
                    army_raw,
                    navy_raw,
                    air_raw,
                });
            }
            self.previous = Some(current);
            TableRows::CountryExperienceGains(rows)
        });
        if result.is_err() {
            self.previous = None;
        }
        self.resets.clear();
        snapshot.record(TableId::CountryExperienceGains, result);
    }
}
