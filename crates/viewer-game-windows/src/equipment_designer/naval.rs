use super::{EditInputs, EquipmentDesignData, category_mask, defines};
use content_reader_script::equipment_stats::CARRIER_SIZE_STAT;
use dashboard_text::{catalogue::CachedResult, subunit_requirements::{Content, authored_fixed5}};

#[derive(Clone, Debug, Hash)]
pub(super) struct Readings {
    pub profile: Result<i64, String>,
    pub dominance: Result<i64, String>,
}

fn scaled(value: i64, factor: i64) -> i64 {
    value.wrapping_mul(factor) / 100_000
}

fn offset(value: i64, neutral: i64) -> i64 {
    if neutral == 0 { 0 } else { (value - neutral).wrapping_mul(100_000) / (2 * neutral) }
}

pub(super) fn readings(data: &EquipmentDesignData, inputs: &EditInputs<'_>) -> Readings {
    let rules = defines::for_layers(inputs.layers).map_err(|error| error.to_string());
    let rule = |key| rules.as_ref().map_err(Clone::clone)?.fixed5("NNavy", key).map_err(|error| error.to_string());
    let stat = |key| data.stats.residual(key).ok_or_else(|| format!("The ship's {key} is not recorded"));
    let profile = || -> Result<i64, String> {
        let unit = data.subunit.as_ref().ok_or("This hull has no matching sub-unit")?.as_ref().map_err(Clone::clone)?;
        let sheets = inputs.layers.derived::<CachedResult<Content>>().get_or_init(|| Content::load(inputs.layers)).map_err(|why| why.to_string())?;
        let sheet = sheets.subunit(&unit.key).ok_or_else(|| format!("Missing naval sub-unit {}", unit.key))?;
        let mult = sheet.sheet.words.iter().rev().find(|(word, _)| word.eq_ignore_ascii_case("hit_profile_mult"))
            .map(|(_, value)| authored_fixed5(value.as_bytes()).map_err(|_| format!("Invalid hit_profile_mult on {}", unit.key)))
            .transpose()?.unwrap_or(100_000);
        let underwater = stat("sub_visibility")?;
        let visibility = if underwater > 0 { underwater } else { stat("surface_visibility")? };
        let exposed = scaled(scaled(visibility, rule("HIT_PROFILE_MULT")?), mult);
        let speed = scaled(stat("naval_speed")?, rule("HIT_PROFILE_SPEED_FACTOR")?).max(10_000) + rule("HIT_PROFILE_SPEED_BASE")?;
        exposed.wrapping_mul(100_000).checked_div(speed).ok_or_else(|| "The hit profile speed divisor is zero".to_owned())
    };
    let dominance = || -> Result<i64, String> {
        let base = inputs.equipment.naval_dominance_factor.clone()
            .or_else(|| inputs.equipment.archetype.and_then(|at| inputs.equipment_db.equipment.get(at))?.naval_dominance_factor.clone())
            .ok_or_else(|| format!("Missing naval_dominance_factor on {}", data.equipment_key))??;
        let speed = offset(stat("naval_speed")?, rule("DOMINANCE_PER_SHIP_PER_SPEED_NEUTRAL")?);
        let range = offset(stat("naval_range")?, rule("DOMINANCE_PER_SHIP_PER_RANGE_NEUTRAL")?);
        let guns = scaled(stat("hg_attack")?, rule("DOMINANCE_PER_SHIP_PER_HEAVY_GUN_ATTACK")?);
        // The designer uses raw hangar slots, before converting to numbers of aircraft.
        let submarine = category_mask("submarine").ok_or("The game does not define the submarine equipment type")?;
        let hangar = CARRIER_SIZE_STAT + usize::from(data.category_mask & submarine != 0);
        let key = super::stat_metadata().get(hangar).ok_or("No carrier size stat")?.0;
        let carrier = scaled(stat(key)?, rule("DOMINANCE_PER_SHIP_PER_CARRIER_SIZE")?);
        Ok(scaled(base, 100_000 + speed + range + guns + carrier))
    };
    Readings { profile: profile(), dominance: dominance() }
}
