use replay_data::rows::{FuelDemandRead, FuelDemandUnit, FuelDemandWing};

pub fn wing_rate(pack: &FuelDemandRead, wing: &FuelDemandWing) -> Result<i64, &'static str> {
    let inputs = wing
        .inputs
        .as_ref()
        .ok_or("fuel current wing operands unavailable")?;
    let sums = match wing.context {
        Some(index) => {
            let context = pack
                .contexts
                .get(index as usize)
                .filter(|context| Some(context.region) == inputs.region)
                .ok_or("fuel current wing context identity unavailable")?;
            Some(&context.sums)
        }
        None => None,
    };
    crate::wing_rate_with_context(inputs, sums)
}

pub fn native_rates(pack: &FuelDemandRead) -> [Result<i64, &'static str>; 3] {
    if !pack.reason.is_empty() {
        return [Err("fuel current demand read identity unavailable"); 3];
    }
    let units = |rows: &[FuelDemandUnit], reason: &[u8]| {
        if !reason.is_empty() {
            return Err("fuel current cached-unit census incomplete");
        }
        rows.iter().try_fold(0_i64, |sum, row| {
            row.rate_raw
                .map(|value| sum.wrapping_add(value))
                .ok_or("fuel current cached-unit rate unavailable")
        })
    };
    let air = (|| {
        if !pack.air_reason.is_empty() {
            return Err("fuel current air-site census incomplete");
        }
        pack.sites.iter().try_fold(0_i64, |sum, site| {
            if !site.reason.is_empty() {
                return Err("fuel current air-site closure incomplete");
            }
            site.wings.iter().try_fold(sum, |sum, wing| {
                wing_rate(pack, wing).map(|value| sum.wrapping_add(value))
            })
        })
    })();
    [
        units(&pack.divisions, &pack.army_reason),
        units(&pack.task_forces, &pack.navy_reason),
        air,
    ]
}
