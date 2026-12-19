mod agencies;
pub(in crate::native) mod completions;
mod networks;
mod operations;
mod operatives;
mod sources;
mod visibility;

use super::{Block, CaptureHour, Country, Game, Result, Snapshot};
use engine_native::{ccountry_intel as intel, cgame_state, country_intel_row as lane};
use engine_native_memory::{Memory, cpdx_array::Array};
use engine_sites::Rva;
pub(super) use networks::History;
use replay_data::rows::{
    CountryIntelRow, Recorded, ReservedCountryIntelSample, TableId, TableRows,
};

const COUNTRY_INTEL: Rva = Rva(0x43a7538);
const OPERATION: Rva = Rva(0x447ddc0);
const INTEL_TABLE: usize = 0xfc0;
pub(super) const COUNTRY_AGENCY: usize = 0xf98;
pub(super) const AGENCY: Rva = Rva(0x43aa048);
pub(super) const CRYPTOLOGY: Rva = Rva(0x43a9f58);
pub(super) const OPERATIVE: Rva = Rva(0x43ebc48);
pub(super) const STRATEGIC_MANAGER: usize = 0x690;
pub(super) const MANAGER: Rva = Rva(0x4489fc0);
pub(super) const STRATEGIC_OPERATIVE: Rva = Rva(0x4489c18);

impl Game {
    pub(super) fn intel(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
        capture: CaptureHour<'_>,
        snapshot: &mut Snapshot,
    ) -> Recorded<Option<ReservedCountryIntelSample>> {
        let CaptureHour { hour, full, .. } = capture;
        self.visibility(state, countries, links, hour, full, snapshot);
        self.agencies(state, countries, links, hour, full, snapshot);
        self.operations(state, countries, links, hour, full, snapshot);
        self.networks(state, countries, links, capture, snapshot);
        let mut sample = Recorded::NotRecorded;
        snapshot.scheduled(TableId::CountryIntel, hour, full, || {
            let result = self.country_intel(state, countries, links);
            sample = Recorded::Value(result.as_ref().ok().map(|&(_, vector_count)| {
                ReservedCountryIntelSample {
                    sample_hour: hour,
                    vector_count,
                }
            }));
            result.map(|(rows, _)| TableRows::CountryIntel(rows))
        });
        sample
    }

    fn reserved_intel_country(&self, state: usize) -> Result<Country> {
        let countries = self.array(state, cgame_state::COUNTRIES, 8)?;
        let slot = countries
            .element(0, 8)
            .ok_or("missing native reserved country slot")?;
        Ok(Country {
            id: 0,
            canonical_slot: 0,
            pointer: self.pointer(slot, 0)?,
        })
    }

    fn country_intel(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
    ) -> Result<(Vec<CountryIntelRow>, u32)> {
        let reserved = self.reserved_intel_country(state)?;
        let mut rows = Vec::new();
        let mut vector_count = 0;
        let mut buffer = [0_u8; 512 * lane::STRIDE];
        for country in countries.iter().chain([&reserved]) {
            let pointer = self.pointer(country.pointer, INTEL_TABLE)?;
            if pointer == 0 && country.id != 0 {
                continue;
            }
            let table = Block::<{ intel::DATA + 16 }>::read(self, pointer)?;
            if table.pointer(0)? != self.site(COUNTRY_INTEL)? {
                return Err("native country intel type mismatch");
            }
            self.verify_intel_owner(*country, table.field(intel::OWNER)?, links)?;
            let array = Array::from_header(table.field(intel::DATA)?, lane::STRIDE)
                .ok_or("invalid native country intel vector")?;
            if country.id == 0 {
                vector_count = array.count;
            }
            for first in (0..array.count).step_by(buffer.len() / lane::STRIDE) {
                let size = buffer
                    .len()
                    .min((array.count - first) as usize * lane::STRIDE);
                let address = array
                    .element(first, lane::STRIDE)
                    .ok_or("invalid native intel row offset")?;
                if !self.copy(address, &mut buffer[..size]) {
                    return Err("native country intel vector unreadable");
                }
                for (offset, bytes) in buffer[..size]
                    .as_chunks::<{ lane::STRIDE }>()
                    .0
                    .iter()
                    .enumerate()
                {
                    let index = first + offset as u32;
                    let row = lane::Row::from_bytes(country.id, index, bytes);
                    if row.is_zero() && index + 1 != array.count {
                        continue;
                    }
                    rows.push(CountryIntelRow {
                        owner_country: row.owner_country,
                        target_index: index,
                        civilian: row.civilian,
                        army: row.army,
                        navy: row.navy,
                        air: row.air,
                    });
                }
            }
        }
        Ok((rows, vector_count))
    }

    fn verify_intel_owner(&self, country: Country, owner: u32, links: Array) -> Result<()> {
        if country.id == owner {
            return Ok(());
        }
        if owner == 0
            || country.id == 0
            || country_slot(self, links, owner)? != country.canonical_slot
        {
            return Err("native country intel owner mismatch");
        }
        Ok(())
    }
}

fn country_slot(game: &Game, links: Array, id: u32) -> Result<u32> {
    let address = links
        .element(id, 4)
        .ok_or("native intelligence country out of range")?;
    let slot = game.field(address, 0)?;
    if slot == 0 {
        return Err("native intelligence country not registered");
    }
    Ok(slot)
}
