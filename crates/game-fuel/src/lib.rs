use game_base::fixed5::SCALE as ONE;
pub use game_base::fuel_demand::AirInputs;
pub use game_fuel_terms::capacity_gate;
use game_fuel_terms::{ace_term, current_term, modified_base, period_term, region_average};

#[cfg(feature = "recorded")]
pub mod recorded;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Weather {
    pub slot: u8,
    pub selector: i32,
    pub coefficients: [i64; 3],
    pub cell: [i64; 3],
    pub subtract: i64,
    pub scale: i64,
}

pub fn ace_count_factor(count: i32, numerator: i64, cap: i64) -> i64 {
    let denominator = i64::from(count).wrapping_mul(ONE);
    if denominator != 0
        && (numerator as u64).wrapping_add(0x7fff_ffff_ffff_fffe) < 0xffff_ffff_ffff_fffd
    {
        (numerator.wrapping_mul(ONE) / denominator).min(cap)
    } else {
        i64::from(u32::MAX).min(cap)
    }
}

fn ace_scale(input: &AirInputs) -> i64 {
    let Some(planes) = input.ace_assigned_planes.filter(|value| *value != 0) else {
        return 100_000;
    };
    ace_count_factor(planes, input.ace_count, input.ace_cap)
}

pub fn wing_rate(input: &AirInputs, weather: &[Weather]) -> Result<i64, &'static str> {
    if !input.reached {
        return Ok(0);
    }
    let sums = if input.region.is_some() && input.period != 2 {
        Some(context_sums(&input.context_counts, weather)?)
    } else {
        if !weather.is_empty() {
            return Err("fuel demand unreached context has occurrences");
        }
        None
    };
    wing_rate_with_context(input, sums.as_ref())
}

#[inline]
pub fn province_forecast(
    vector: [i64; 3],
    coefficients: [i64; 3],
    subtract: i64,
    scale: i64,
) -> i64 {
    let weighted = (coefficients[0].wrapping_mul(vector[0]) / ONE)
        .wrapping_add(coefficients[2].wrapping_mul(vector[2]) / ONE)
        .wrapping_add(coefficients[1].wrapping_mul(vector[1]) / ONE);
    (weighted.wrapping_sub(subtract).wrapping_mul(scale) / ONE).clamp(0, ONE)
}

pub fn context_sums(counts: &[i32; 24], weather: &[Weather]) -> Result<[i64; 24], &'static str> {
    let mut sums = [0_i64; 24];
    let mut samples = weather.iter();
    for (slot, &count) in counts.iter().enumerate() {
        for _ in 0..count.max(0) {
            let sample = samples
                .next()
                .filter(|sample| usize::from(sample.slot) == slot)
                .ok_or("fuel demand context occurrence missing or out of order")?;
            sums[slot] = sums[slot].wrapping_add(province_forecast(
                sample.cell,
                sample.coefficients,
                sample.subtract,
                sample.scale,
            ));
        }
    }
    if samples.next().is_some() {
        return Err("fuel demand context has extra occurrences");
    }
    Ok(sums)
}

pub fn wing_rate_with_context(
    input: &AirInputs,
    sums: Option<&[i64; 24]>,
) -> Result<i64, &'static str> {
    if !input.reached {
        return Ok(0);
    }
    let ace = if input.ace_alive != 0 {
        ace_term(
            input.ace_modifier.effective,
            ace_scale(input),
            input.ace_country_modifier.effective,
        )
    } else {
        0
    };
    let fuel = modified_base(input.base_fuel, ace, input.country_modifier.effective);
    let count = if input.mission_selected != 0 {
        input.active_count
    } else {
        input.planes
    };
    let mut term = current_term(
        fuel,
        input.air_weight,
        i64::from(count).wrapping_mul(input.mission_cost),
    );
    if input.region.is_some() && input.period != 2 {
        let sums = sums.ok_or("fuel demand context accumulated operands unavailable")?;
        let mut nights = 0;
        for (slot, &sum) in sums.iter().enumerate() {
            let average = region_average(sum, i64::from(input.context_counts[slot]));
            nights += u8::from(input.context_thresholds[slot] < average);
        }
        term = period_term(term, input.period, nights);
    } else if sums.is_some() {
        return Err("fuel demand unreached context has accumulated operands");
    }
    Ok(term)
}

pub fn daily_required(rate: i64) -> i64 {
    rate.wrapping_mul(2_400_000).wrapping_div(100_000)
}
