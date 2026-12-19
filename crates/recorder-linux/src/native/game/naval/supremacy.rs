use super::{Array, Block, Game, Result, TableRows};
use engine_native::cstrategic_region;
use engine_native_memory::{pdx_robin_hood_bucket as bucket, pdx_robin_hood_table as table};
use engine_naval_history::{cdominance_values as values, cnaval_region_dominance as dominance};
use engine_sites::Rva;
use replay_data::rows::NavalSupremacyRow;

const NAVAL_DOMINANCE: usize = 0xf0;
const DOMINANCE: Rva = Rva(0x4422858);
const VALUES: Rva = Rva(0x44227e0);
const STRIDE: usize = bucket::VALUE + values::DECLINE_FROM + 8;

impl Game {
    pub(super) fn naval_supremacy(&self, regions: Array) -> Result<TableRows> {
        let mut rows = Vec::new();
        for (slot, pointer) in self.read_slots(regions)?.into_iter().enumerate().skip(1) {
            let Some(region) = self.mission_region(pointer, regions)? else {
                continue;
            };
            let region_slot = self.field::<u32>(pointer, cstrategic_region::RUNTIME_SLOT)?;
            if region_slot as usize != slot {
                return Err("native naval supremacy region slot mismatch");
            }
            let root = self.pointer(pointer, NAVAL_DOMINANCE)?;
            let header =
                Block::<{ dominance::ENTRIES + table::MAX_DISTANCE + 1 }>::read(self, root)?;
            if header.pointer(0)? != self.site(DOMINANCE)?
                || header.pointer(dominance::REGION)? != pointer
            {
                return Err("native naval supremacy owner mismatch");
            }

            // Linux stores CDominanceValues inline in each occupied hash bucket.
            let count = header.field::<u32>(dominance::ENTRIES + table::SIZE)?;
            if count == 0 {
                continue;
            }
            let mask = header.field::<u32>(dominance::ENTRIES + table::CAPACITY_OR_MASK)?;
            let distance = header.field::<u8>(dominance::ENTRIES + table::MAX_DISTANCE)?;
            let data = header.pointer(dominance::ENTRIES + table::DATA)?;
            if data == 0 || count > mask {
                return Err("invalid native naval supremacy storage");
            }
            let span = mask as usize + 1 + usize::from(distance);
            data.checked_add(span * STRIDE)
                .ok_or("native naval supremacy storage overflow")?;
            let first = rows.len();
            for index in 0..span {
                let entry = Block::<STRIDE>::read(self, data + index * STRIDE)?;
                match entry.field::<u8>(bucket::DISTANCE_PLUS_ONE)? {
                    bucket::EMPTY_DISTANCE => continue,
                    bucket::ITERATOR_SENTINEL_DISTANCE => {
                        return Err("native naval supremacy early sentinel");
                    }
                    _ => {}
                }
                let country = entry.field::<u32>(bucket::KEY)?;
                if entry.pointer(bucket::VALUE)? != self.site(VALUES)?
                    || entry.field::<u32>(bucket::VALUE + values::COUNTRY)? != country
                    || entry.pointer(bucket::VALUE + values::REGION)? != pointer
                {
                    return Err("native naval supremacy entry identity mismatch");
                }
                rows.push(NavalSupremacyRow {
                    region,
                    region_slot,
                    country,
                    current: entry.field(bucket::VALUE + values::CURRENT)?,
                    base_target: entry.field(bucket::VALUE + values::BASE_TARGET)?,
                    target: entry.field(bucket::VALUE + values::TARGET)?,
                    individual_ratio: entry.field(bucket::VALUE + values::INDIVIDUAL_RATIO)?,
                    previous: entry.field(bucket::VALUE + values::PREVIOUS)?,
                    decline_from: entry.field(bucket::VALUE + values::DECLINE_FROM)?,
                });
            }
            if rows.len() - first != count as usize {
                return Err("native naval supremacy bucket count mismatch");
            }
            rows[first..].sort_unstable_by_key(|row| row.country);
        }
        Ok(TableRows::NavalSupremacy(rows))
    }
}
