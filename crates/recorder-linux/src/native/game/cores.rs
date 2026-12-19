mod conflicts;
mod territory;

use super::{Block, Game, Result, StateBody};
pub(super) use conflicts::{conflict_countries, conflict_groups};
use engine_native::cstate;
use engine_native_memory::{
    Memory,
    cpdx_array::{self, Array},
};
use replay_data::rows::{Recorded, StateCoreRow};
use std::collections::HashMap;
pub(super) use territory::{Continents, areas};

pub(super) const STATE_PROVINCES: usize = 0x08;
const STATE_LOCATIONS: usize = 0x7b0;
const PROVINCE_LOCATIONS: usize = 0x160;

#[derive(Default)]
pub(super) struct Cores {
    states: Vec<(StateCoreRow, Array)>,
    provinces: HashMap<usize, (u32, u32, Array)>,
}

pub(super) fn words(memory: &impl Memory, array: Array) -> Result<Vec<u32>> {
    let mut out = engine_allocation::filled(array.count as usize, 0)
        .map_err(|_| "cannot allocate native link list")?;
    cpdx_array::copy_u32s(memory, array, &mut out, "unreadable native links")?;
    Ok(out)
}

fn pair(first: u32, second: u32) -> u64 {
    u64::from(first) << 32 | u64::from(second)
}

impl Cores {
    pub(super) fn state(&mut self, game: &Game, state: u32, body: &StateBody) -> Result<()> {
        let list = |offset, stride| {
            Array::from_header(body.field(offset)?, stride).ok_or("invalid native state links")
        };
        let provinces = list(STATE_PROVINCES, 8)?;
        let locations = list(STATE_LOCATIONS, cstate::STRATEGIC_LOCATION_STRIDE)?;
        let mut pairs = Vec::new();
        for ordinal in 0..locations.count {
            let address = locations
                .element(ordinal, cstate::STRATEGIC_LOCATION_STRIDE)
                .ok_or("native strategic location outside state")?;
            let entry = Block::<8>::read(game, address)?;
            pairs.push(pair(entry.field(0)?, entry.field(4)?));
        }
        let row = StateCoreRow {
            state,
            cores: words(game, list(cstate::CORES, 4)?)?,
            claims: Recorded::Value(words(game, list(cstate::CLAIMS, 4)?)?),
            strategic_locations: Recorded::Value(pairs),
            province_strategic_locations: Recorded::NotRecorded,
        };
        self.states.push((row, provinces));
        Ok(())
    }

    pub(super) fn province<const N: usize>(
        &mut self,
        pointer: usize,
        state: u32,
        id: u32,
        body: &Block<N>,
    ) -> Result<()> {
        let tokens = Array::from_header(body.field(PROVINCE_LOCATIONS)?, 4)
            .ok_or("invalid native province strategic locations")?;
        self.provinces.insert(pointer, (state, id, tokens));
        Ok(())
    }

    pub(super) fn finish(mut self, game: &Game) -> Result<Vec<StateCoreRow>> {
        let mut rows = Vec::with_capacity(self.states.len());
        for (mut row, provinces) in self.states {
            let mut locations = Vec::new();
            for pointer in game.read_slots(provinces)? {
                let (state, id, tokens) = self
                    .provinces
                    .remove(&pointer)
                    .ok_or("missing or duplicate province in native state")?;
                if state != row.state {
                    return Err("native province disagrees with state");
                }
                if tokens.count != 0 {
                    locations.extend(
                        words(game, tokens)?
                            .into_iter()
                            .map(|token| pair(id, token)),
                    );
                }
            }
            row.province_strategic_locations = Recorded::Value(locations);
            rows.push(row);
        }
        if !self.provinces.is_empty() {
            return Err("native state roster omits a province");
        }
        Ok(rows)
    }
}
