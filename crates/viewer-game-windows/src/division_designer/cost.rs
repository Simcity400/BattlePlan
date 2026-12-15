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

pub fn of_kind(kind: u8, recorded: &TemplateLayout, edited: &TemplateLayout, price: &dyn Price, defines: &Defines) -> Result<i64, String> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use replay_data::rows::TemplateCell;

    const DEFINES: Defines = Defines { change: 500_000, group: 2_500_000, support: 1_000_000, regimental: 50_000 };

    struct Country;

    impl Price for Country {
        fn factor(&self, token: u32, _: u8) -> Result<i64, String> {
            match token {
                7 => Ok(-5_000),
                8 => Ok(0),
                9 => Ok(-250_000),
                3 | 4 => Ok(100_000),
                _ => Err(format!("no factor for {token}")),
            }
        }

        fn group(&self, token: u32, _: u8) -> Result<u32, String> {
            Ok(if token == 9 { 21 } else { 20 })
        }
    }

    fn grid(columns: u32, rows: u32, filled: &[(u32, u32, u32)]) -> TemplateGrid {
        let mut cells = vec![TemplateCell::default(); (columns * rows) as usize];
        for &(column, row, token) in filled {
            cells[(rows * column + row) as usize] = TemplateCell { token, local: 1, occupied: true };
        }
        TemplateGrid { columns, rows, cells }
    }

    fn layout(line: &[(u32, u32, u32)], support: &[(u32, u32, u32)], regimental: &[(u32, u32, u32)]) -> TemplateLayout {
        TemplateLayout { regiments: grid(5, 5, line), support: grid(1, 5, support), regimental_support: grid(5, 1, regimental) }
    }

    #[test]
    fn an_edit_costs_what_the_game_charges_for_each_kind_of_slot() {
        let recorded = layout(&[(0, 0, 7), (0, 1, 7), (0, 2, 8)], &[(0, 0, 3)], &[]);
        assert_eq!(total(&recorded, &recorded, &Country, &DEFINES), Ok(0), "an unedited template costs nothing");
        let added = layout(&[(0, 0, 7), (0, 1, 7), (0, 2, 8), (0, 3, 7)], &[(0, 0, 3)], &[]);
        assert_eq!(
            of_kind(LINE, &recorded, &added, &Country, &DEFINES),
            Ok(475_000),
            "a battalion costs BASE_DIVISION_BRIGADE_CHANGE_COST scaled by one plus its country factor (5 \u{d7} 0.95)"
        );
        let removed = layout(&[(0, 0, 7), (0, 1, 7)], &[(0, 0, 3)], &[]);
        assert_eq!(of_kind(LINE, &recorded, &removed, &Country, &DEFINES), Ok(500_000), "the larger side of the edit is charged, so a removed battalion costs what it would to add");
        let swapped = layout(&[(0, 0, 7), (0, 1, 7), (0, 2, 7)], &[(0, 0, 3)], &[]);
        assert_eq!(of_kind(LINE, &recorded, &swapped, &Country, &DEFINES), Ok(500_000), "a replacement charges the dearer of what leaves and what arrives");
        let grouped = layout(&[(0, 0, 7), (0, 1, 7), (0, 2, 8), (1, 0, 9)], &[(0, 0, 3)], &[]);
        assert_eq!(
            of_kind(LINE, &recorded, &grouped, &Country, &DEFINES),
            Ok(2_500_000),
            "a battalion of a group the template did not hold adds BASE_DIVISION_BRIGADE_GROUP_COST, and one whose factor is -100% or less costs nothing itself"
        );
        let empty = layout(&[], &[], &[]);
        assert_eq!(of_kind(LINE, &empty, &layout(&[(0, 0, 8)], &[], &[]), &Country, &DEFINES), Ok(500_000), "the first group of an empty template is free");
        let cheap = layout(&[(0, 0, 7), (0, 1, 7), (0, 2, 8), (0, 3, 5)], &[(0, 0, 3)], &[]);
        assert!(of_kind(LINE, &recorded, &cheap, &Country, &DEFINES).unwrap_err().contains("no factor for 5"), "a factor the recording lacks is never guessed");
        let supported = layout(&[(0, 0, 7), (0, 1, 7), (0, 2, 8)], &[(0, 0, 3), (0, 1, 4)], &[]);
        assert_eq!(of_kind(SUPPORT, &recorded, &supported, &Country, &DEFINES), Ok(2_000_000), "a company costs BASE_DIVISION_SUPPORT_SLOT_COST scaled by its factor");
        let regimented = layout(&[(0, 0, 7), (0, 1, 7), (0, 2, 8)], &[(0, 0, 3)], &[(0, 0, 4)]);
        assert_eq!(
            of_kind(REGIMENTAL, &recorded, &regimented, &Country, &DEFINES),
            Ok(1_000_000),
            "a regimental company takes the support cost times REGIMENTAL_SUPPORT_SLOT_COST_MULTIPLIER"
        );
        assert_eq!(total(&recorded, &regimented, &Country, &DEFINES), Ok(1_000_000));
        assert_eq!(delta(SUPPORT, &recorded, &supported, &recorded, &Country, &DEFINES), Ok(-2_000_000), "a pick shows the change it makes to the edit's cost");
        assert_eq!(scale(-250_000, ONE), 0, "a factor below -100% counts as -100%");
    }

    #[test]
    fn a_cost_the_country_cannot_afford_with_the_edit_so_far_is_red() {
        let funds = Ok(1_000_000);
        assert_eq!(colour(0, &Err("no total".to_owned()), &Err("no experience".to_owned())), Ok('Y'), "a free change is yellow whatever is known");
        assert_eq!(colour(500_000, &Ok(500_000), &funds), Ok('G'), "the edit so far plus this change may spend every point");
        assert_eq!(colour(500_001, &Ok(500_000), &funds), Ok('R'));
        assert_eq!(colour(-500_000, &Ok(2_000_000), &funds), Ok('R'), "a refund that still leaves the edit dearer than the bank is red");
        assert_eq!(colour(-500_000, &Ok(1_500_000), &funds), Ok('G'));
        assert_eq!(colour(1, &Ok(0), &Err("no experience".to_owned())), Err("no experience".to_owned()), "an unknown bank is never guessed");
        assert_eq!(points(32_768), Some(100_000), "Q15 experience reads as the game converts it");
        assert_eq!(points(1), Some(3), "a fraction rounds half up (0.0000305 is 3 hundred-thousandths)");
        assert_eq!(points(-1), Some(-3), "and floors the whole part first");
        assert_eq!(points(5 * 32_768 + 16_384), Some(550_000));
        assert_eq!(points(i64::MAX), None, "beyond the game's fixed-point range is not converted");
    }
}
