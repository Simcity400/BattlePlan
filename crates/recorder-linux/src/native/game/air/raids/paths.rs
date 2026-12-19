use super::{Block, Game, Result, TableRows};
use replay_data::rows::{RaidPathDispatcher, RaidPathDistanceRow};

const NAVAL_MEMO: usize = 0x218;
const LAND_MEMO: usize = 0x238;
const COUNT: usize = 8;
const MASK: usize = 0xc;
const MAX_PROBE: usize = 0x10;
const LOCK: usize = 0x18;
const STRIDE: usize = 0x20;
const PROBE: usize = 4;
const END: u8 = 0xff;
const SOURCE: usize = 8;
const TARGET: usize = 0xc;
const DISTANCE: usize = 0x10;
const OK: usize = 0x18;

impl Game {
    pub(super) fn raid_paths(&self, system: usize) -> Result<TableRows> {
        let mut rows = Vec::new();
        for (dispatcher, offset) in [
            (RaidPathDispatcher::Land, LAND_MEMO),
            (RaidPathDispatcher::Naval, NAVAL_MEMO),
        ] {
            let memo = system + offset;
            let before = Block::<{ LOCK + 4 }>::read(self, memo)?;
            let buckets = before.pointer(0)?;
            let mask: u32 = before.field(MASK)?;
            let count: u32 = before.field(COUNT)?;
            let probe: u8 = before.field(MAX_PROBE)?;
            let size = mask
                .checked_add(1)
                .filter(|n| n.is_power_of_two())
                .ok_or("invalid native raid path mask")?;
            let slots = size as usize + usize::from(probe);
            if buckets == 0 || before.field::<u32>(LOCK)? != 0 || count as usize > slots {
                return Err("invalid or busy native raid path cache");
            }
            let start = rows.len();
            for index in 0..=slots {
                let bucket = Block::<STRIDE>::read(self, buckets + index * STRIDE)?;
                let occupied: u8 = bucket.field(PROBE)?;
                if index == slots {
                    if occupied != END {
                        return Err("native raid path cache end marker missing");
                    }
                    break;
                }
                if occupied == 0 {
                    continue;
                }
                let ok = bucket.field(OK)?;
                if occupied == END || occupied > probe || ok > 1 {
                    return Err("invalid native raid path bucket");
                }
                rows.push(RaidPathDistanceRow {
                    dispatcher,
                    source: bucket.field(SOURCE)?,
                    target: bucket.field(TARGET)?,
                    distance: bucket.field(DISTANCE)?,
                    ok,
                });
            }
            if rows.len() - start != count as usize
                || before.0 != self.field::<[u8; LOCK + 4]>(memo, 0)?
            {
                return Err("native raid path cache changed during read");
            }
        }
        rows.sort_unstable_by_key(|row| (row.dispatcher as u8, row.source, row.target));
        Ok(TableRows::RaidPathDistances(rows))
    }
}
