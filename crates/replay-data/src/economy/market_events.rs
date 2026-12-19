use super::{MarketEquipment, MarketEventRow, MarketPool};
use std::collections::BTreeMap;

pub const AMENDMENT: u8 = 0;
pub const SCHEDULE: u8 = 2;
pub const DELIVERED: u8 = 3;
pub const LOST: u8 = 4;
pub const FUEL: u8 = 5;
pub const REMOVED: u8 = 6;
pub const REQUEST_CREATED: u8 = 10;
pub const CONTRACT_CREATED: u8 = 11;
pub const CONTRACT_REMOVED: u8 = 12;
pub const CONTRACT_DELIVERED: u8 = 20;
pub const CONTRACT_PAYMENT: u8 = 21;
pub const REQUEST_TERMS: u8 = 35;
pub const DERIVED_TOTAL: u8 = 0x80;

pub fn fuel(event: MarketEventRow, amount: i64, lost: bool) -> MarketEventRow {
    MarketEventRow {
        mode: u8::from(lost),
        amount_raw: if lost { 0 } else { amount },
        auxiliary_raw: if lost { amount } else { 0 },
        ..event
    }
}

pub fn increments(
    previous: &MarketPool,
    current: &MarketPool,
    event: MarketEventRow,
    kind: u8,
    output: &mut Vec<MarketEventRow>,
) {
    let mut values = BTreeMap::<u64, (i64, i64)>::new();
    for item in &previous.items {
        values.entry(item.variant).or_default().0 = item.amount_raw;
    }
    for item in &current.items {
        values.entry(item.variant).or_default().1 = item.amount_raw;
    }
    for (variant, (before, total)) in values {
        let amount_raw = total.wrapping_sub(before);
        if amount_raw != 0 {
            output.push(MarketEventRow {
                kind,
                variant,
                amount_raw,
                total_raw: total,
                lost_total_raw: if kind == LOST { total } else { 0 },
                mode: 0,
                ordinal: 0,
                auxiliary_raw: 0,
                date: 0,
                flags: DERIVED_TOTAL,
                ..event
            });
        }
    }
}

pub fn contract_total(
    equipment: &MarketPool,
    progress: i64,
    completed: u32,
    cost: i64,
) -> MarketPool {
    use crate::fixed_point::{fixed5_to_q15, q15_to_fixed5};
    if progress == 0 && completed == 0 {
        return MarketPool::default();
    }
    let progress = fixed5_to_q15(progress);
    let cost = fixed5_to_q15(cost);
    let mut items = Vec::with_capacity(equipment.items.len());
    for item in &equipment.items {
        if item.amount_raw == 0 && progress != cost {
            continue;
        }
        let amount = if progress == cost {
            item.amount_raw
        } else if cost == 0 {
            0
        } else {
            let product = fixed5_to_q15(item.amount_raw).wrapping_mul(progress) & !0x7fff;
            q15_to_fixed5((i128::from(product) / i128::from(cost)) as i64)
        };
        if amount == 0 && progress != cost {
            continue;
        }
        items.push(MarketEquipment {
            variant: item.variant,
            amount_raw: i64::from((amount / 100_000) as i32) * 100_000,
        });
    }
    MarketPool {
        allow_zero: progress == cost && equipment.allow_zero,
        items,
    }
}
