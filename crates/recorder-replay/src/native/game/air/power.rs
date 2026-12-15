use super::{Array, Block, Game, REGION, REGION_ID, Recorded, Result, TableRows};
use engine_native_memory::{Memory, read};
use engine_native_parts::cstrategic_region;
use replay_data::rows::{AirPowerContribution, AirPowerMenu, RaidAirScoreRow};
use std::sync::Arc;

const SCORES: usize = 0xe0;
const STRIDE: usize = 0xe0;
const FRIENDLY: usize = 0;
const ENEMY: usize = 8;
const COVERAGE: usize = 0x10;
const IMPACT: usize = 0x18;
const FRIENDLY_MISSIONS: usize = 0x28;
const ENEMY_MISSIONS: usize = 0x2a;
const REDUCTIONS: usize = 0x30;
const FRIENDLY_HEADER: usize = 0x58;
const ENEMY_HEADER: usize = 0x88;
const SPOTTING_SCALE: usize = 0xc0;
type Score = Block<STRIDE>;

impl Game {
    pub(super) fn regional_power(&self, regions: Array, roots: &[(u32, usize)]) -> Result<TableRows> {
        let mut ids = Vec::new();
        for (slot, pointer) in self.read_slots(regions)?.into_iter().enumerate() {
            if slot == 0 && pointer == 0 {
                ids.push(None);
                continue;
            }
            self.check(pointer, REGION, "native air power region type mismatch")?;
            if self.field::<u32>(pointer, cstrategic_region::RUNTIME_SLOT)? as usize != slot {
                return Err("native air power region slot mismatch");
            }
            ids.push(Some(self.field(pointer, REGION_ID)?));
        }
        let last = ids
            .iter()
            .rposition(Option::is_some)
            .ok_or("empty native air power roster")?;
        let mut buffer = vec![[0_u8; STRIDE]; 256];
        let mut rows = Vec::new();
        let empty = Arc::new(AirPowerMenu::default());
        for &(country, air) in roots {
            let scores = self.array(air, SCORES, STRIDE)?;
            if scores.count != regions.count {
                return Err("native air power array differs from region roster");
            }
            for first in (0..ids.len()).step_by(buffer.len()) {
                let count = buffer.len().min(ids.len() - first);
                let page = &mut buffer[..count];
                let address = scores
                    .element(first as u32, STRIDE)
                    .ok_or("native air power slot missing")?;
                if !self.copy(address, page.as_flattened_mut()) {
                    return Err("native air power array unreadable");
                }
                for (offset, &bytes) in page.iter().enumerate() {
                    let slot = first + offset;
                    let Some(region) = ids[slot] else { continue };
                    if let Some(row) = power_row(self, &Block(bytes), address + offset * STRIDE, slot == last, &empty)?
                    {
                        rows.push(RaidAirScoreRow { country, region, ..row });
                    }
                }
            }
        }
        rows.sort_unstable_by_key(|row| (row.country, row.region));
        Ok(TableRows::RaidAirScores(rows))
    }
}

fn power_row(
    memory: &impl Memory,
    score: &Score,
    address: usize,
    last: bool,
    empty: &Arc<AirPowerMenu>,
) -> Result<Option<RaidAirScoreRow>> {
    let friendly = score.field(FRIENDLY)?;
    let enemy = score.field(ENEMY)?;
    let friendly_missions = score.field(FRIENDLY_MISSIONS)?;
    let enemy_missions = score.field(ENEMY_MISSIONS)?;
    let scale = score.field(SPOTTING_SCALE)?;
    let menu = AirPowerMenu {
        coverage: score.field(COVERAGE)?,
        reductions: [
            score.field(REDUCTIONS)?,
            score.field(REDUCTIONS + 8)?,
            score.field(REDUCTIONS + 16)?,
            score.field(REDUCTIONS + 24)?,
        ],
        contributions: [
            contributions(memory, score, address, FRIENDLY_HEADER)?,
            contributions(memory, score, address, ENEMY_HEADER)?,
        ],
    };
    let menu = if menu.is_zero() {
        if !last && friendly == 0 && enemy == 0 && friendly_missions == 0 && enemy_missions == 0 && scale == 0 {
            return Ok(None);
        }
        Arc::clone(empty)
    } else {
        Arc::new(menu)
    };
    Ok(Some(RaidAirScoreRow {
        friendly,
        enemy,
        friendly_missions,
        enemy_missions,
        impact: Recorded::Value(score.field(IMPACT)?),
        air_spotting_scale: Some(scale),
        menu: Recorded::Value(Some(menu)),
        ..Default::default()
    }))
}

// libstdc++ embeds the sentinel in each map. Children terminate at null,
// and only the root links back to the sentinel.
fn contributions(
    memory: &impl Memory,
    score: &Score,
    address: usize,
    header: usize,
) -> Result<Vec<AirPowerContribution>> {
    const PARENT: usize = 8;
    const LEFT: usize = 0x10;
    const RIGHT: usize = 0x18;
    const COUNT: usize = 0x20;
    const COUNTRY: usize = 0x20;
    const AMOUNT: usize = 0x28;
    let count = score.field::<u64>(header + COUNT)?;
    let mut current = score.pointer(header + PARENT)?;
    let first = score.pointer(header + LEFT)?;
    let last = score.pointer(header + RIGHT)?;
    let sentinel = address + header;
    if count == 0 {
        if current != 0 || first != sentinel || last != sentinel {
            return Err("native empty air contribution map has stale links");
        }
        return Ok(Vec::new());
    }
    let mut stack = Vec::new();
    let mut rows: Vec<AirPowerContribution> = Vec::new();
    let mut parent = sentinel;
    loop {
        while current != 0 {
            if (stack.len() + rows.len()) as u64 >= count {
                return Err("native air contribution map has excess nodes");
            }
            let node = Block::<48>(read(memory, current).ok_or("native air contribution unreadable")?);
            if node.pointer(PARENT)? != parent {
                return Err("native air contribution parent mismatch");
            }
            let left = node.pointer(LEFT)?;
            stack.push((current, node));
            parent = current;
            current = left;
        }
        let Some((pointer, node)) = stack.pop() else { break };
        let country = node.field(COUNTRY)?;
        if (rows.is_empty() && pointer != first)
            || (rows.len() as u64 + 1 == count && pointer != last)
            || rows.last().is_some_and(|row| row.country >= country)
        {
            return Err("native air contribution map out of order");
        }
        rows.push(AirPowerContribution {
            country,
            amount: node.field(AMOUNT)?,
        });
        current = node.pointer(RIGHT)?;
        parent = pointer;
    }
    if rows.len() as u64 != count {
        return Err("native air contribution map incomplete");
    }
    Ok(rows)
}

#[test]
fn recorder_oracle_native_air_power_preserves_sparse_scores_and_validates_contributors() {
    use engine_native_memory::memory::SliceMemory;

    let put = |bytes: &mut [u8], at: usize, value: u64| {
        bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
    };
    let read = |bytes: &[u8], last| {
        let memory = SliceMemory { base: 0x1000, bytes };
        let score = Block(bytes[..STRIDE].try_into().unwrap());
        power_row(&memory, &score, 0x1000, last, &Arc::default())
    };
    let mut data = vec![0; 0x300];
    for offset in [0x58, 0x88] {
        put(&mut data, offset + 16, (0x1000 + offset) as u64);
        put(&mut data, offset + 24, (0x1000 + offset) as u64);
    }
    assert!(read(&data, false).unwrap().is_none());
    assert!(read(&data, true).unwrap().is_some());
    put(&mut data, 0x28, 3 << 16);
    assert_eq!(read(&data, false).unwrap().unwrap().enemy_missions, 3);
    put(&mut data, 0x28, 0);
    put(&mut data, 0xc0, 97000);
    assert_eq!(read(&data, false).unwrap().unwrap().air_spotting_scale, Some(97000));
    put(&mut data, 0xc0, 0);
    put(&mut data, 0x60, 0x1100);
    put(&mut data, 0x68, 0x1200);
    put(&mut data, 0x70, 0x1100);
    put(&mut data, 0x78, 2);
    put(&mut data, 0x108, 0x1058);
    put(&mut data, 0x110, 0x1200);
    put(&mut data, 0x120, 44);
    put(&mut data, 0x128, 170);
    put(&mut data, 0x208, 0x1100);
    put(&mut data, 0x220, 16);
    put(&mut data, 0x228, 260);
    let row = read(&data, false).unwrap().unwrap();
    let Recorded::Value(Some(menu)) = row.menu else {
        panic!("missing air power menu")
    };
    assert_eq!(
        menu.contributions[0],
        [
            AirPowerContribution {
                country: 16,
                amount: 260
            },
            AirPowerContribution {
                country: 44,
                amount: 170
            },
        ]
    );
    assert!(menu.contributions[1].is_empty());
    put(&mut data, 0x208, 0x1058);
    assert!(read(&data, false).is_err());
    put(&mut data, 0x208, 0x1100);
    put(&mut data, 0x78, 1);
    assert!(read(&data, false).is_err());
    put(&mut data, 0x78, 2);
    put(&mut data, 0x220, 44);
    assert!(read(&data, false).is_err());
}
