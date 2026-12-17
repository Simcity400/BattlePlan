use crate::fixed_point::{fixed5_to_q15, q15_to_fixed5};
pub use game_base::war_participation::{DeliveryHistory, Scores};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Factors {
    pub industry_given: i64,
    pub fuel_given: i64,
    pub industry_received: i64,
    pub fuel_received: i64,
}
fn fuel_score(fuel: i64, factor: i64) -> i64 {
    let units = (fuel / 100_000) as i32;
    let weighted = i64::from(units).wrapping_mul(factor).wrapping_mul(100_000) / 100_000;
    if (weighted as u64).wrapping_add(0x7fff_ffff_ffff_fffe) < 0xffff_ffff_ffff_fffd {
        weighted.wrapping_mul(100_000) / 10_000_000
    } else {
        0xffff_ffff
    }
}

pub fn breakdown(
    ledgers: impl IntoIterator<Item = Scores>,
    histories: impl IntoIterator<Item = DeliveryHistory>,
    factors: Factors,
) -> Scores {
    let mut result = Scores::default();
    for ledger in ledgers {
        result.add(ledger);
    }
    let mut history = DeliveryHistory::default();
    for h in histories {
        history.industry_sent = history.industry_sent.wrapping_add(h.industry_sent);
        history.fuel_sent = history.fuel_sent.wrapping_add(h.fuel_sent);
        history.industry_received = history.industry_received.wrapping_add(h.industry_received);
        history.fuel_received = history.fuel_received.wrapping_add(h.fuel_received);
    }
    result.lend_lease_sent = result
        .lend_lease_sent
        .wrapping_add(history.industry_sent.wrapping_mul(factors.industry_given) / 100_000)
        .wrapping_add(fuel_score(history.fuel_sent, factors.fuel_given));
    result.lend_lease_received = result
        .lend_lease_received
        .wrapping_sub(
            history
                .industry_received
                .wrapping_mul(factors.industry_received)
                / 100_000,
        )
        .wrapping_sub(fuel_score(history.fuel_received, factors.fuel_received));
    result
}

pub fn share(selected: i64, scores: impl IntoIterator<Item = i64>) -> i64 {
    share_of(selected, share_denominator(scores))
}

pub fn share_denominator(scores: impl IntoIterator<Item = i64>) -> i64 {
    scores
        .into_iter()
        .fold(0_i64, |sum, score| sum.wrapping_add(fixed5_to_q15(score)))
}

pub fn share_of(selected: i64, denominator: i64) -> i64 {
    let ratio = if denominator == 0 {
        0
    } else {
        fixed5_to_q15(selected)
            .wrapping_shl(15)
            .wrapping_div(denominator)
    };
    q15_to_fixed5(ratio)
}
