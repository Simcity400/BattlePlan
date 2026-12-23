
use crate::Hour;
use crate::rows::{AirCombatRecord, AirRegionCombatRow, Recorded};

pub const DAY: Hour = 24;

pub const CAUSES: usize = 11;

pub const UNPRUNED_CONTAINER: &str = "the daily pass does not prune a country without an owned state, so its retained air-combat records are unknown";

pub fn last_pass(hour: Hour) -> Option<Hour> {
    hour.checked_sub(hour.rem_euclid(DAY))
}

pub fn cutoff(pass: Hour, timeout: i32) -> i32 {
    pass.wrapping_sub(timeout)
}

pub(crate) fn pruning_cutoff(pass: Hour, timeout: i32) -> i32 {
    cutoff(pass, timeout).min(pass)
}

pub fn pruned(records: &[AirCombatRecord], cutoff: i32) -> &[AirCombatRecord] {
    let start = records
        .iter()
        .position(|record| record.date >= cutoff)
        .unwrap_or(records.len());
    &records[start..]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retained<'a> {
    pub own: &'a [AirCombatRecord],
    pub foreign: &'a [AirCombatRecord],
}

pub fn retained(row: &AirRegionCombatRow, hour: Hour, timeout: i32) -> Retained<'_> {
    retained_through(row, last_pass(hour), timeout)
}

pub fn visiting_pass(
    hour: Hour,
    first: Hour,
    mut visited: impl FnMut(Hour) -> Result<bool, String>,
) -> Result<Option<Hour>, String> {
    let mut pass = last_pass(hour);
    while let Some(at) = pass.filter(|&at| at > first) {
        if visited(at)? {
            return Ok(Some(at));
        }
        pass = at.checked_sub(DAY);
    }
    Ok(None)
}

pub fn pass_visited(pass: Hour, before: bool, after: bool) -> Result<bool, String> {
    if before != after {
        return Err(format!(
            "the daily air roster changed in the tick of the daily pass at hour {pass}"
        ));
    }
    Ok(after)
}

pub fn retained_through(
    row: &AirRegionCombatRow,
    pass: Option<Hour>,
    timeout: i32,
) -> Retained<'_> {
    retained_of(Retained { own: &row.own, foreign: &row.foreign }, pass, timeout)
}

pub fn retained_of(read: Retained<'_>, pass: Option<Hour>, timeout: i32) -> Retained<'_> {
    match pass {
        Some(pass) => {
            let cutoff = pruning_cutoff(pass, timeout);
            Retained {
                own: pruned(read.own, cutoff),
                foreign: pruned(read.foreign, cutoff),
            }
        }
        None => read,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Received {
    pub amounts: [i64; CAUSES],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filter {
    pub missions: u32,
    pub window: i32,
    pub classification: u8,
}

pub(crate) const CAUSE_OUTSIDE: &str =
    "an air-combat damage cause lies outside the strategic air view's eleven entries";

fn add_vector(
    received: &mut Received,
    records: &[AirCombatRecord],
    now: Hour,
    filter: Filter,
    first_damage: bool,
) -> Result<(), &'static str> {
    let start = now.wrapping_sub(filter.window);
    let mut planes = 0_i32;
    for record in records.iter().rev() {
        if record.date < start {
            break;
        }
        if record.mission_mask & filter.missions == 0
            || record.classification != filter.classification
        {
            continue;
        }
        let damage = if first_damage {
            &record.first_damage
        } else {
            &record.second_damage
        };
        for entry in damage {
            let cause = usize::try_from(entry.cause)
                .ok()
                .filter(|&cause| cause < CAUSES)
                .ok_or(CAUSE_OUTSIDE)?;
            received.amounts[cause] = received.amounts[cause].wrapping_add(entry.amount);
        }
        planes = planes.wrapping_add(record.planes);
    }
    if planes > 0 {
        let amount = received.amounts[3];
        received.amounts[3] =
            if (amount as u64).wrapping_add(0x7fff_ffff_ffff_fffe) > 0xffff_ffff_ffff_fffc {
                0xffff_ffff
            } else {
                amount.wrapping_mul(100_000) / i64::from(planes).wrapping_mul(100_000)
            };
    }
    Ok(())
}

pub fn received(
    retained: Retained<'_>,
    now: Hour,
    enemy: bool,
    filter: Filter,
) -> Result<Received, &'static str> {
    let (first, second) = if enemy {
        (retained.foreign, retained.own)
    } else {
        (retained.own, retained.foreign)
    };
    let mut received = Received::default();
    add_vector(&mut received, first, now, filter, false)?;
    add_vector(&mut received, second, now, filter, true)?;
    Ok(received)
}

pub const DEFAULT_MISSIONS: u32 = 0x1f7fa;

pub const LAST_DAY: i32 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub cause: u32,
    pub amount: i64,
    pub flag: u32,
}

impl Item {
    pub fn ours(self) -> bool {
        self.flag.wrapping_sub(1) & 0xffff_fffd == 0
    }
}

fn items(
    received: &Received,
    causes: &[u32],
    filter_missions: u32,
    flag: u32,
    out: &mut Vec<Item>,
) {
    for &cause in causes {
        let mut amount = received.amounts[cause as usize];
        if cause == 4 {
            amount = amount.wrapping_add(received.amounts[9]);
        }
        if amount == 0 || cause == 9 {
            continue;
        }
        let allowed = match cause {
            0 | 7 => filter_missions >> 3 & 1 != 0,
            1 => filter_missions & 0x3190 != 0,
            2 => filter_missions >> 1 & 1 != 0,
            6 => filter_missions >> 9 & 1 != 0,
            _ => true,
        };
        if allowed {
            out.push(Item {
                cause,
                amount,
                flag,
            });
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grids {
    pub air: Vec<Item>,
    pub ground: Vec<Item>,
}

pub fn grids(retained: Retained<'_>, now: Hour, enemy: bool) -> Result<Grids, &'static str> {
    filtered_grids(retained, now, enemy, false, DEFAULT_MISSIONS)
}

pub fn filtered_grids(
    retained: Retained<'_>,
    now: Hour,
    enemy: bool,
    enemy_missions: bool,
    missions: u32,
) -> Result<Grids, &'static str> {
    let filter = |missions, classification| Filter {
        missions,
        window: LAST_DAY,
        classification,
    };
    let side = u32::from(enemy);
    let mut grids = Grids::default();
    let air = received(retained, now, enemy, filter(5, 0))?;
    items(&air, &[4, 5, 9], missions, side + 2, &mut grids.air);
    if enemy != enemy_missions {
        let first = received(retained, now, enemy, filter(5, 1))?;
        items(&first, &[4, 5, 9], missions, side, &mut grids.ground);
        let second = received(retained, now, enemy, filter(missions, 1))?;
        items(
            &second,
            &[2, 0, 1, 6, 7, 9],
            missions,
            side,
            &mut grids.ground,
        );
    } else {
        let ground = received(retained, now, enemy, filter(missions, 1))?;
        items(
            &ground,
            &[4, 5, 3, 9, 10],
            missions,
            side,
            &mut grids.ground,
        );
    }
    Ok(grids)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EquipmentOrder {
    pub archetype: usize,
    pub version: u8,
    pub equipment: usize,
    pub creator: u32,
    pub origin: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EquipmentPool {
    pub variants: Vec<(u64, i64)>,
    pub total_raw: i64,
}

pub type EquipmentPools = [EquipmentPool; 2];

pub fn equipment(
    retained: Retained<'_>,
    now: Hour,
    enemy: bool,
    filter: Filter,
    mut order: impl FnMut(u64) -> Result<EquipmentOrder, String>,
) -> Result<EquipmentPools, String> {
    use std::collections::{BTreeMap, BTreeSet};
    let records = if enemy {
        retained.foreign
    } else {
        retained.own
    };
    let start = now.wrapping_sub(filter.window);
    let first = records
        .iter()
        .rposition(|record| record.date < start)
        .map_or(0, |at| at + 1);
    let records = &records[first..];
    let mut best = BTreeMap::<u32, usize>::new();
    let prefixes: Vec<_> = records
        .iter()
        .enumerate()
        .map(|(at, record)| {
            let selected = best.entry(record.wing_id).or_insert(at);
            if record.planes >= records[*selected].planes {
                *selected = at;
            }
            *selected
        })
        .collect();
    let mut seen = BTreeSet::new();
    let mut groups = [
        Vec::<BTreeMap<(u8, usize, u32, u32), (u64, i64)>>::new(),
        Vec::new(),
    ];
    let mut indices = [BTreeMap::<usize, usize>::new(), BTreeMap::new()];
    let mut totals = [BTreeMap::<usize, i64>::new(), BTreeMap::new()];
    for (index, record) in records.iter().enumerate().rev() {
        if record.mission_mask & filter.missions == 0
            || record.classification != filter.classification
            || !seen.insert(record.wing_id)
        {
            continue;
        }
        let selected = &records[prefixes[index]];
        let equipment = match &selected.equipment {
            Recorded::Value(Some(equipment)) => equipment,
            Recorded::Value(None) => return Err("retained air-combat equipment pool was unreadable".into()),
            Recorded::NotRecorded => return Err("air-combat equipment was not recorded".into()),
        };
        let pool = usize::from(selected.selection != 0);
        for entry in equipment {
            let key = order(entry.variant)?;
            let total = totals[pool].entry(key.archetype).or_default();
            *total = total
                .wrapping_add(entry.amount_raw)
                .clamp(-0x53e2_d620_fb40, 0x53e2_d620_fb40);
            let group = *indices[pool].entry(key.archetype).or_insert_with(|| {
                groups[pool].push(BTreeMap::new());
                groups[pool].len() - 1
            });
            let value = groups[pool][group]
                .entry((key.version, key.equipment, key.creator, key.origin))
                .or_insert((entry.variant, 0));
            value.1 = value
                .1
                .wrapping_add(entry.amount_raw)
                .clamp(-0x53e2_d620_fb40, 0x53e2_d620_fb40);
        }
    }
    let mut groups = groups.into_iter();
    Ok(totals.map(|totals| EquipmentPool {
        variants: groups
            .next()
            .unwrap()
            .into_iter()
            .flat_map(BTreeMap::into_values)
            .collect(),
        total_raw: totals.into_values().fold(0_i64, |total, value| {
            total
                .wrapping_add(value)
                .clamp(-0x53e2_d620_fb40, 0x53e2_d620_fb40)
        }),
    }))
}
