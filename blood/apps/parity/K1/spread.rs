use crate::Draws;
use collector_extended_support::distribution::Distribution;
use std::{error::Error, fmt::Write as _};

pub fn run(seeds: u64, case: &str, out: &str) -> Result<(), Box<dyn Error>> {
    let (mut cases, mut text) = (Vec::new(), String::new());
    cases.extend_from_slice(&(seeds as u32).to_le_bytes());
    for seed in 0..seeds {
        let mut draws = Draws(seed * 104_729 + 3);
        let count = if seed < 210 { seed } else { draws.below(5000) };
        let most = 1 << draws.below(50);
        let mut spread = Distribution::default();
        cases.extend_from_slice(&(count as u32).to_le_bytes());
        for _ in 0..count {
            let ns = if draws.below(4000) == 0 { u64::MAX / 2 } else { draws.below(most) };
            cases.extend_from_slice(&ns.to_le_bytes());
            spread.record_ns(ns);
        }
        let ranks = spread.try_percentiles()?;
        writeln!(text, "{count} {} {} {} {} {}", spread.total_ns, ranks.p50_ns, ranks.p95_ns, ranks.p99_ns, ranks.max_ns)?;
    }
    std::fs::write(case, cases)?;
    std::fs::write(out, text)?;
    Ok(())
}
