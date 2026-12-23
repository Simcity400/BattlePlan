use super::edit::{self, LINE, REGIMENTAL, SUPPORT};
use replay_data::rows::{TemplateGrid, TemplateLayout};

const ONE: i64 = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Defines {
    pub change: i64,
    pub group: i64,
    pub support: i64,
    pub regimental: i64,
}

pub trait Price {
    fn factor(&self, token: u32, local: u8) -> Result<i64, String>;
    fn group(&self, token: u32, local: u8) -> Result<u32, String>;
}

fn scale(factor: i64, base: i64) -> i64 {
    factor.max(-ONE).wrapping_add(ONE).wrapping_mul(base) / ONE
}

fn cells(grid: &TemplateGrid) -> impl Iterator<Item = (u32, u8)> + '_ {
    (0..grid.columns).flat_map(move |column| (0..grid.rows).filter_map(move |row| edit::cell(grid, column, row).map(|cell| (cell.token, cell.local))))
}

fn brigade(before: &TemplateGrid, after: &TemplateGrid, price: &dyn Price, defines: &Defines) -> Result<i64, String> {
    let tally = |grid: &TemplateGrid| -> Result<(Vec<((u32, u8), i64)>, Vec<u32>), String> {
        let (mut units, mut groups): (Vec<((u32, u8), i64)>, Vec<u32>) = (Vec::new(), Vec::new());
        for unit in cells(grid) {
            match units.iter_mut().find(|(held, _)| held.0 == unit.0) {
                Some((_, count)) => *count += 1,
                None => units.push((unit, 1)),
            }
            let group = price.group(unit.0, unit.1)?;
            if !groups.contains(&group) {
                groups.push(group);
            }
        }
        Ok((units, groups))
    };
    let ((was, was_groups), (now, now_groups)) = (tally(before)?, tally(after)?);
    let (mut kept, mut before_total, mut after_total) = (0_i64, 0_i64, 0_i64);
    for index in 0..was.len().max(now.len()) {
        if let Some(&(unit, count)) = was.get(index) {
            let factor = price.factor(unit.0, unit.1)?;
            if let Some(&(_, still)) = now.iter().find(|(held, _)| held.0 == unit.0) {
                kept = kept.wrapping_add(scale(factor, count.min(still).wrapping_mul(defines.change)));
            }
            before_total = before_total.wrapping_add(scale(factor, count.wrapping_mul(defines.change)));
        }
        if let Some(&(unit, count)) = now.get(index) {
            after_total = after_total.wrapping_add(scale(price.factor(unit.0, unit.1)?, count.wrapping_mul(defines.change)));
        }
    }
    let mut groups = now_groups.iter().filter(|group| !was_groups.contains(group)).count() as i64;
    if was_groups.is_empty() && groups > 0 {
        groups -= 1;
    }
    Ok(after_total.max(before_total).wrapping_sub(kept).wrapping_add(groups.wrapping_mul(defines.group)))
}

fn support(before: &TemplateGrid, after: &TemplateGrid, price: &dyn Price, defines: &Defines) -> Result<i64, String> {
    let (was, now): (Vec<(u32, u8)>, Vec<(u32, u8)>) = (cells(before).collect(), cells(after).collect());
    let (mut kept, mut before_total, mut after_total) = (0_i64, 0_i64, 0_i64);
    for index in 0..was.len().max(now.len()) {
        if let Some(&(token, local)) = was.get(index) {
            let slot = scale(price.factor(token, local)?, defines.support);
            if now.iter().any(|held| held.0 == token) {
                kept = kept.wrapping_add(slot);
            }
            before_total = before_total.wrapping_add(slot);
        }
        if let Some(&(token, local)) = now.get(index) {
            after_total = after_total.wrapping_add(scale(price.factor(token, local)?, defines.support));
        }
    }
    Ok(after_total.max(before_total).wrapping_sub(kept))
}

fn regimental(before: &TemplateGrid, after: &TemplateGrid, price: &dyn Price, defines: &Defines) -> Result<i64, String> {
    let slot = |token: u32, local: u8| -> Result<i64, String> { Ok(scale(price.factor(token, local)?, defines.support).wrapping_mul(defines.regimental) / ONE) };
    let (mut kept, mut before_total, mut after_total) = (0_i64, 0_i64, 0_i64);
    for column in 0..after.columns {
        for row in 0..after.rows {
            let was = edit::cell(before, column, row);
            let now = edit::cell(after, column, row);
            if let Some(cell) = was {
                before_total = before_total.wrapping_add(slot(cell.token, cell.local)?);
            }
            if let Some(cell) = now {
                let cost = slot(cell.token, cell.local)?;
                after_total = after_total.wrapping_add(cost);
                if was.is_some_and(|old| old.token == cell.token) {
                    kept = kept.wrapping_add(cost);
                }
            }
        }
    }
    Ok(after_total.max(before_total).wrapping_sub(kept))
}

pub(crate) fn of_kind(kind: u8, recorded: &TemplateLayout, edited: &TemplateLayout, price: &dyn Price, defines: &Defines) -> Result<i64, String> {
    match kind {
        LINE => brigade(&recorded.regiments, &edited.regiments, price, defines),
        SUPPORT => support(&recorded.support, &edited.support, price, defines),
        REGIMENTAL => regimental(&recorded.regimental_support, &edited.regimental_support, price, defines),
        _ => Ok(0),
    }
}

pub fn total(recorded: &TemplateLayout, edited: &TemplateLayout, price: &dyn Price, defines: &Defines) -> Result<i64, String> {
    [LINE, SUPPORT, REGIMENTAL].into_iter().try_fold(0_i64, |sum, kind| Ok(sum.wrapping_add(of_kind(kind, recorded, edited, price, defines)?)))
}

const Q15: i64 = 1 << 15;
const Q15_WHOLE_LIMIT: i64 = 0x36f9_bfb2;

pub fn points(raw: i64) -> Option<i64> {
    let whole = raw >> 15;
    if !(-Q15_WHOLE_LIMIT + 1..Q15_WHOLE_LIMIT).contains(&whole) {
        return None;
    }
    let fraction = raw - whole * Q15;
    Some(whole * ONE + ((fraction * ONE + Q15 / 2) >> 15))
}

pub fn colour(cost: i64, total: &Result<i64, String>, funds: &Result<i64, String>) -> Result<char, String> {
    if cost == 0 {
        return Ok('Y');
    }
    let total = total.as_ref().map_err(Clone::clone)?;
    let funds = funds.as_ref().map_err(Clone::clone)?;
    Ok(if *funds < total.wrapping_add(cost) { 'R' } else { 'G' })
}

pub fn delta(kind: u8, recorded: &TemplateLayout, current: &TemplateLayout, proposed: &TemplateLayout, price: &dyn Price, defines: &Defines) -> Result<i64, String> {
    Ok(of_kind(kind, recorded, proposed, price, defines)?.wrapping_sub(of_kind(kind, recorded, current, price, defines)?))
}
